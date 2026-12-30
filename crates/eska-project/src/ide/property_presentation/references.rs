//! Explicit reference syntax is interpreted only in schema-defined property contexts.

use super::{MD, Presenter, READABLE, key_is, plain_record, reference_context, text, unique_index};
pub(super) use eska_project_core::project::metadata_edit::reference_parts;
use eska_project_core::project::{
    metadata_model::{
        LocalizedText, MetadataKind, MetadataProperty, MetadataValue, ObjectId, PropertyKey,
    },
    metadata_parser::{LocatedProperty, ParsedObject},
    metadata_workspace::{
        ChoiceValueLocation, ConfigurationSelector, FieldLinkList, FieldLinkMember,
        FieldPropertyMember, FieldTypeSelections, FormSelectors, ListMember, MemberIssue,
        ObjectSummary, OwnFieldList, OwnFieldMember, SavedSelector, StandardFieldLink,
        StandardFieldMember, accounting_flag_properties, configuration_scalar_properties,
        direct_reference_type_profile, is_direct_reference_type_candidate, is_empty_fill_reference,
        is_enum_fill_candidate, is_predefined_fill_candidate, is_root_type_members_candidate,
        root_scalar_properties, root_type_members_profile, standard_empty_profile,
        standard_link_list, supports_characteristic_fields, supports_command_group,
        supports_field_links, supports_picture_reference,
    },
};
use serde_json::{Value, json};

impl Presenter<'_> {
    /// Resolve explicit annotations or audited selectors, including their nested fields.
    pub(super) fn reference(
        &mut self,
        field: &MetadataProperty,
        path: &[&PropertyKey],
    ) -> Option<Value> {
        if path.is_empty()
            && field.key.namespace.as_deref() == Some(MD)
            && matches!(
                (self.owner, field.key.name.as_str()),
                (MetadataKind::EventSubscription, "Handler")
                    | (MetadataKind::ScheduledJob, "MethodName")
            )
        {
            return self.procedure_reference(text(&field.value)?.trim());
        }
        if let MetadataValue::TypedText { key, .. } = &field.value
            && key_is(key, READABLE, "DesignTimeRef")
        {
            return self.design_reference(text(&field.value)?.trim());
        }
        let explicit = matches!(&field.value, MetadataValue::TypedText { key, .. }
            if key_is(key, READABLE, "MDObjectRef"));
        if !explicit && !reference_context::is_reference(self.owner, &field.key, path) {
            return None;
        }
        let raw = text(&field.value)?.trim();
        if raw.is_empty() {
            return Some(
                json!({"kind":"empty", "caption": self.caption("platform-presentation-unset")}),
            );
        }
        if let Some((owner, name)) = raw.rsplit_once(".StandardAttribute.") {
            return self.standard_attribute(owner, name);
        }
        let parts = reference_parts(raw)?;
        self.resolved_reference(raw, &parts)
    }

    /// Use the same projection in a one-shot inspection and in an IDE session.
    pub(in crate::ide) fn annotate_forms(
        &mut self,
        id: &ObjectId,
        forms: &FormSelectors<'_>,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        if self.owner == MetadataKind::Configuration {
            self.annotate_configuration_selectors(id, fields, forms, values);
        } else {
            self.annotate_root_scalars(id, fields, forms, values);
        }
        let forms = forms.resolve(self.project, id);
        if forms.is_empty() {
            return;
        }
        let Ok(owner) = self.project.object(id) else {
            return;
        };
        let detail = self.localized(|locale| reference_name(owner, locale.locale().as_str()));
        for form in forms {
            let mut result = self.reference_label(MetadataKind::Form, form.name);
            self.reference_result(&mut result, form.target);
            result["detail"] = detail.clone();
            if let Some((&first, others)) = form.indices.split_first() {
                for &index in others {
                    values[index]["presentation"] = result.clone();
                }
                values[first]["presentation"] = result;
            }
        }
    }

    pub(in crate::ide) fn annotate_members(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        if self.owner == MetadataKind::AddressingAttribute {
            self.annotate_addressing_dimension(id, fields, values);
        }
        if matches!(self.owner, MetadataKind::Operation | MetadataKind::Method) {
            self.annotate_service_routine(id, fields, values);
        }
        if self.owner == MetadataKind::WebService {
            self.annotate_web_service_packages(id, fields, values);
        }
        self.annotate_accounting_flags(id, fields, values);
        self.annotate_saved_selectors(id, fields, values);
        self.annotate_own_fields(id, fields, values);
        self.annotate_standard_overrides(id, fields, values);
        if supports_field_links(self.owner) {
            self.annotate_field_members(id, fields, values);
        } else if root_type_members_profile(self.owner) {
            self.annotate_root_type_members(id, fields, values);
        }
        if supports_characteristic_fields(self.owner) {
            self.annotate_characteristic_fields(id, fields, values);
        }
        if self.owner == MetadataKind::Catalog {
            self.annotate_catalog_owners(id, fields, values);
        }
        if matches!(
            self.owner,
            MetadataKind::EventSubscription | MetadataKind::ScheduledJob
        ) {
            self.annotate_module_methods(id, fields, values);
            return;
        }
        if matches!(
            self.owner,
            MetadataKind::Document | MetadataKind::Catalog | MetadataKind::BusinessProcess
        ) {
            self.annotate_members_for(id, fields, values, true);
        }
        self.annotate_members_for(id, fields, values, false);
    }

    fn annotate_service_routine(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let labels = self.labels;
        self.project
            .service_routine_module(id, fields, |method, member| {
                let Some(value) = member.index.and_then(|index| values.get_mut(index)) else {
                    return;
                };
                let Some(mut result) = member_reference(
                    &member,
                    labels.caption(match member.kind {
                        MetadataKind::HTTPService => "platform-presentation-http-service-handler",
                        _ => "platform-presentation-web-service-procedure",
                    }),
                ) else {
                    return;
                };
                result["kind"] = json!("module-reference");
                result["moduleRole"] = json!("module");
                result["detail"] = result["caption"].clone();
                result["caption"] = json!({"ru-RU":method,"en-US":method});
                value["presentation"] = result;
            });
    }

    fn annotate_web_service_packages(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let Some(index) = unique_index(fields, "XDTOPackages") else {
            return;
        };
        let Some(rows) = plain_record(&fields[index].property) else {
            return;
        };
        let labels = self.labels;
        self.project
            .web_service_package_members(id, rows, |member| {
                let Some(value) = member
                    .index
                    .and_then(|i| values[index]["value"]["fields"].get_mut(i))
                    .and_then(|row| row["value"]["fields"].get_mut(2))
                else {
                    return;
                };
                if let Some(result) =
                    member_reference(&member, labels.caption("platform-kind-xdto-package"))
                {
                    value["presentation"] = result;
                }
            });
    }

    fn annotate_saved_selectors(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        if !supports_picture_reference(self.owner) {
            return;
        }
        if supports_command_group(self.owner)
            && let Some(index) = unique_index(fields, "Group")
            && fields[index].property.qualifiers.is_empty()
            && matches!(&fields[index].property.value,MetadataValue::Text(raw) if raw.is_empty())
        {
            values[index]["presentation"] =
                json!({"kind":"empty","caption":self.caption("platform-presentation-unset")});
        }
        let labels = self.labels;
        self.project
            .saved_selector_members(id, fields, |selector, member| {
                let Some(property) = member.index.and_then(|index| values.get_mut(index)) else {
                    return;
                };
                let (value, category) = match selector {
                    SavedSelector::Picture(reference) => (
                        property["value"]["fields"].get_mut(reference),
                        "platform-kind-common-picture",
                    ),
                    SavedSelector::CommandGroup => (Some(property), "platform-kind-command-group"),
                };
                if let Some(value) = value
                    && let Some(result) = member_reference(&member, labels.caption(category))
                {
                    value["presentation"] = result;
                }
            });
    }

    fn annotate_configuration_selectors(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        forms: &FormSelectors<'_>,
        values: &mut [Value],
    ) {
        for &(name, _) in configuration_scalar_properties() {
            if let Some(index) = unique_index(fields, name)
                && fields[index].property.qualifiers.is_empty()
                && matches!(&fields[index].property.value, MetadataValue::Text(raw) if raw.is_empty())
            {
                values[index]["presentation"] =
                    json!({"kind":"empty","caption":self.caption("platform-presentation-unset")});
            }
        }
        let labels = self.labels;
        self.project
            .configuration_selector_members(id, fields, forms, |selector, member| {
                let Some(index) = member.index else { return };
                let value = match selector {
                    ConfigurationSelector::Scalar => values.get_mut(index),
                    ConfigurationSelector::DefaultRoles(property) => {
                        values[property]["value"]["fields"].get_mut(index)
                    }
                };
                if let Some(value) = value
                    && let Some(result) = member_reference(
                        &member,
                        labels.caption(&format!("platform-kind-{}", member.kind.as_str())),
                    )
                {
                    value["presentation"] = result;
                }
            });
    }

    fn annotate_root_scalars(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        forms: &FormSelectors<'_>,
        values: &mut [Value],
    ) {
        for &(name, _) in root_scalar_properties(self.owner) {
            if let Some(index) = unique_index(fields, name) {
                let field = &fields[index].property;
                if field.qualifiers.is_empty()
                    && matches!(&field.value, MetadataValue::Text(raw) if raw.is_empty())
                {
                    values[index]["presentation"] = json!({"kind":"empty","caption":self.caption("platform-presentation-unset")});
                }
            }
        }
        let labels = self.labels;
        self.project
            .root_scalar_and_nonlocal_form_members(id, fields, forms, |member| {
                let Some(field) = member.index.and_then(|index| values.get_mut(index)) else {
                    return;
                };
                let category = labels.caption(&format!("platform-kind-{}", member.kind.as_str()));
                if let Some(result) = member_reference(&member, category) {
                    field["presentation"] = result;
                }
            });
    }

    fn annotate_accounting_flags(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let supported = accounting_flag_properties(self.owner);
        if supported.is_empty() {
            return;
        }
        for &(name, _) in supported {
            if let Some(index) = unique_index(fields, name)
                && fields[index].property.qualifiers.is_empty()
                && matches!(&fields[index].property.value, MetadataValue::Text(raw) if raw.is_empty())
            {
                values[index]["presentation"] =
                    json!({"kind":"empty","caption":self.caption("platform-presentation-unset")});
            }
        }
        let labels = self.labels;
        self.project.accounting_flag_members(id, fields, |member| {
            if let Some(field) = member.index.and_then(|index| values.get_mut(index))
                && let Some(result) = member_reference(
                    &member,
                    labels.caption(&format!("platform-kind-{}", member.kind.as_str())),
                )
            {
                field["presentation"] = result;
            }
        });
    }

    fn annotate_addressing_dimension(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        if let Some(index) = unique_index(fields, "AddressingDimension")
            && fields[index].property.qualifiers.is_empty()
            && matches!(&fields[index].property.value, MetadataValue::Text(raw) if raw.is_empty())
        {
            values[index]["presentation"] =
                json!({"kind":"empty","caption":self.caption("platform-presentation-unset")});
        }
        let labels = self.labels;
        self.project
            .addressing_dimension_member(id, fields, |member| {
                if let Some(field) = member.index.and_then(|index| values.get_mut(index))
                    && let Some(result) =
                        member_reference(&member, labels.caption("platform-kind-dimension"))
                {
                    field["presentation"] = result;
                }
            });
    }

    fn annotate_standard_overrides(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        if !matches!(
            self.owner,
            MetadataKind::Catalog
                | MetadataKind::AccountingRegister
                | MetadataKind::BusinessProcess
                | MetadataKind::ChartOfAccounts
                | MetadataKind::ChartOfCharacteristicTypes
        ) {
            return;
        }
        let Some(index) = unique_index(fields, "StandardAttributes") else {
            return;
        };
        let Some(rows) = plain_record(&fields[index].property) else {
            return;
        };
        let labels = self.labels;
        self.project
            .standard_field_members(id, None, rows, |member| {
                let (row, property) = standard_indices(&member);
                let Some(ri) = row else { return };
                let Some(property) = values[index]["value"]["fields"]
                    .get_mut(ri)
                    .and_then(|r| r["value"]["fields"].get_mut(property))
                else {
                    return;
                };
                apply_standard_member(labels, property, &member);
            });
    }

    pub(in crate::ide) fn annotate_virtual_standard_links(
        &mut self,
        id: &ObjectId,
        name: &str,
        fields: &[MetadataProperty],
        values: &mut [Value],
    ) {
        if standard_link_list(self.owner, name).is_none()
            && !standard_empty_profile(self.owner, name)
        {
            return;
        }
        let labels = self.labels;
        self.project
            .standard_field_members(id, Some(name), fields, |member| {
                let (_, index) = standard_indices(&member);
                let Some(property) = values.get_mut(index) else {
                    return;
                };
                apply_standard_member(labels, property, &member);
            });
    }

    fn annotate_root_type_members(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let Some(index) = unique_index(fields, "Type") else {
            return;
        };
        let field = &fields[index].property;
        if !is_root_type_members_candidate(self.owner, field) {
            return;
        }
        let Some((count, items)) = self.declared_type_items(field) else {
            return;
        };
        let labels = self.labels;
        let mut presentation = DeclaredReferencePresentation {
            index,
            count,
            items,
            field,
        };
        self.project
            .root_type_members(id, field, |member| presentation.apply(labels, &member));
        presentation.finish(values);
    }

    fn annotate_field_members(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let locate = |list: FieldLinkList| {
            let index = unique_index(fields, list.property())?;
            let rows = plain_record(&fields[index].property)?;
            (!rows.is_empty()).then_some((index, rows))
        };
        let link = locate(FieldLinkList::Type);
        let choice = locate(FieldLinkList::ChoiceParameters);
        let fill = unique_index(fields, "FillValue").map(|index| (index, &fields[index].property));
        if let Some((index, field)) = fill
            && is_empty_fill_reference(field)
        {
            values[index]["presentation"] = json!({
                "kind":"empty",
                "caption":self.caption("platform-presentation-empty-reference")
            });
        }
        let fill = fill.filter(|(_, field)| {
            is_enum_fill_candidate(field) || is_predefined_fill_candidate(field)
        });
        let choice_values = unique_index(fields, "ChoiceParameters").and_then(|index| {
            let rows = plain_record(&fields[index].property)?;
            (!rows.is_empty()).then_some((index, rows))
        });
        let choice_form = if self.owner == MetadataKind::Attribute {
            unique_index(fields,"ChoiceForm").filter(|&index|matches!(&fields[index].property.value,MetadataValue::Text(raw) if !raw.is_empty())).zip(unique_index(fields,"Type")).map(|(index,ty)|(index,&fields[index].property,&fields[ty].property))
        } else {
            None
        };
        let declared_reference = unique_index(fields, "Type")
            .filter(|&index| {
                is_direct_reference_type_candidate(&fields[index].property)
                    && direct_reference_type_profile(id)
            })
            .map(|index| (index, &fields[index].property));
        if declared_reference.is_none()
            && link.is_none()
            && choice.is_none()
            && fill.is_none()
            && choice_values.is_none()
            && choice_form.is_none()
        {
            return;
        }
        let lists = [
            (FieldLinkList::Type, link.map_or(&[][..], |(_, rows)| rows)),
            (
                FieldLinkList::ChoiceParameters,
                choice.map_or(&[][..], |(_, rows)| rows),
            ),
        ];
        let labels = self.labels;
        let mut indices = FieldPresentationIndices {
            link: link.map(|(index, _)| index),
            choice: choice.map(|(index, _)| index),
            fill: fill.map(|(index, _)| index),
            choice_values: choice_values.map(|(index, _)| index),
            choice_form: choice_form.map(|(index, _, _)| index),
            declared_reference: declared_reference.and_then(|(index, field)| {
                let (count, items) = self.declared_type_items(field)?;
                Some(DeclaredReferencePresentation {
                    index,
                    count,
                    items,
                    field,
                })
            }),
        };
        self.project.field_property_members(
            id,
            &lists,
            fill.map(|(_, field)| field),
            choice_values.map_or(&[][..], |(_, rows)| rows),
            FieldTypeSelections {
                choice_form: choice_form.map(|(_, field, ty)| (field, ty)),
                declared_reference: declared_reference.map(|(_, field)| field),
            },
            |projection| indices.apply(labels, values, projection),
        );
        if let Some(declared) = indices.declared_reference {
            declared.finish(values);
        }
    }

    fn annotate_characteristic_fields(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let Some(index) = unique_index(fields, "Characteristics") else {
            return;
        };
        let Some(rows) = plain_record(&fields[index].property) else {
            return;
        };
        let labels = self.labels;
        self.project.characteristic_fields(id, rows, |link| {
            let Some(row) = values[index]["value"]["fields"]
                .get_mut(link.row)
                .and_then(|r| r["value"]["fields"].get_mut(link.group))
                .and_then(|g| g["value"]["fields"].get_mut(link.field))
            else {
                return;
            };
            let category = labels.caption(&format!("platform-kind-{}", link.member.kind.as_str()));
            let Some(mut result) = member_reference(&link.member, category) else {
                return;
            };
            if let Some(name) = link.standard {
                let Some(caption) =
                    super::reference_values::standard_attribute_caption(labels, name)
                else {
                    return;
                };
                result = super::reference_values::standard_attribute_presentation(
                    labels,
                    result,
                    link.member.name,
                    caption,
                );
            }
            row["presentation"] = result;
        });
    }

    fn annotate_catalog_owners(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let Some(index) = unique_index(fields, "Owners") else {
            return;
        };
        let Some(rows) = plain_record(&fields[index].property) else {
            return;
        };
        let labels = self.labels;
        self.project.catalog_owner_members(id, rows, |member| {
            let Some(row) = member
                .index
                .and_then(|i| values[index]["value"]["fields"].get_mut(i))
            else {
                return;
            };
            let category = labels.caption(&format!("platform-kind-{}", member.kind.as_str()));
            if let Some(result) = member_reference(&member, category) {
                row["presentation"] = result;
            }
        });
    }

    fn annotate_own_fields(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let locate = |list: OwnFieldList| {
            if !list.supports(self.owner) {
                return None;
            }
            let index = unique_index(fields, list.property())?;
            let rows = plain_record(&fields[index].property)?;
            (!rows.is_empty()).then_some((index, rows))
        };
        let input = locate(OwnFieldList::InputByString);
        let lock = locate(OwnFieldList::DataLockFields);
        if input.is_none() && lock.is_none() {
            return;
        }
        let lists = [
            (
                OwnFieldList::InputByString,
                input.map_or(&[][..], |(_, rows)| rows),
            ),
            (
                OwnFieldList::DataLockFields,
                lock.map_or(&[][..], |(_, rows)| rows),
            ),
        ];
        let labels = self.labels;
        self.project.own_field_members(id, &lists, |list, item| {
            let Some((index, _)) = (match list {
                OwnFieldList::InputByString => input,
                OwnFieldList::DataLockFields => lock,
            }) else {
                return;
            };
            let (member, standard) = match item {
                OwnFieldMember::Attribute(member) => (member, None),
                OwnFieldMember::Standard { name, owner } => (owner, Some(name)),
            };
            let Some(row) = member
                .index
                .and_then(|i| values[index]["value"]["fields"].get_mut(i))
            else {
                return;
            };
            let category = labels.caption(&format!("platform-kind-{}", member.kind.as_str()));
            let Some(mut result) = member_reference(&member, category) else {
                return;
            };
            if let Some(name) = standard {
                let Some(caption) =
                    super::reference_values::standard_attribute_caption(labels, name)
                else {
                    return;
                };
                result = super::reference_values::standard_attribute_presentation(
                    labels,
                    result,
                    member.name,
                    caption,
                );
            }
            row["presentation"] = result;
        });
    }

    fn annotate_members_for(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
        based_on: bool,
    ) {
        let name = if based_on {
            Some("BasedOn")
        } else {
            match self.owner {
                MetadataKind::FunctionalOption
                | MetadataKind::FilterCriterion
                | MetadataKind::CommonAttribute
                | MetadataKind::Subsystem => Some("Content"),
                MetadataKind::FunctionalOptionsParameter => Some("Use"),
                MetadataKind::Document => Some("RegisterRecords"),
                MetadataKind::DocumentJournal => Some("RegisteredDocuments"),
                MetadataKind::Column => Some("References"),
                MetadataKind::Sequence => Some("Documents"),
                _ => return,
            }
        };
        let list = name.and_then(|name| unique_index(fields, name));
        let rows = list
            .and_then(|i| plain_record(&fields[i].property))
            .unwrap_or_default();
        let scalar = if based_on {
            None
        } else {
            match self.owner {
                MetadataKind::FunctionalOption => unique_index(fields, "Location"),
                _ => None,
            }
        };
        let raw = scalar.and_then(|i| {
            let field = &fields[i].property;
            match &field.value {
                MetadataValue::Text(raw) if field.qualifiers.is_empty() => Some(raw.as_str()),
                _ => None,
            }
        });
        if let (Some(index), Some("")) = (scalar, raw) {
            values[index]["presentation"] =
                json!({"kind":"empty", "caption": self.caption("platform-presentation-unset")});
        }
        if rows.is_empty() && raw.is_none_or(str::is_empty) {
            return;
        }
        let labels = self.labels;
        let common_attribute = self.owner == MetadataKind::CommonAttribute;
        let unset = common_attribute.then(
            || json!({"kind":"empty", "caption":labels.caption("platform-presentation-unset")}),
        );
        let emit = |member: ListMember<'_>| {
            let field = match member.index {
                Some(index) => list.and_then(|i| values[i]["value"]["fields"].get_mut(index)),
                None => scalar.map(|i| &mut values[i]),
            };
            let Some(field) = field else { return };
            // The shared resolver admits only the exact Item/Metadata/Use/ConditionalSeparation
            // row, so index zero is the original Metadata field, not the entire record.
            let field = if common_attribute {
                let Some(fields) = field["value"]["fields"].as_array_mut() else {
                    return;
                };
                let [metadata, _, condition] = fields.as_mut_slice() else {
                    return;
                };
                // Keep the prior localized empty-condition label; do not calculate separation.
                if let Some(unset) = &unset {
                    condition["presentation"] = unset.clone();
                }
                metadata
            } else {
                field
            };
            let category = labels.caption(&format!("platform-kind-{}", member.kind.as_str()));
            if let Some(result) = member_reference(&member, category) {
                field["presentation"] = result;
            }
        };
        if based_on {
            self.project.based_on_members(id, rows, emit);
        } else {
            self.project.list_members(id, rows, raw, emit);
        }
    }

    fn reference_label(&self, kind: MetadataKind, name: &str) -> Value {
        json!({"kind":"reference", "metadataKind":kind.as_str(),
            "caption":{"ru-RU":name,"en-US":name},
            "category":self.caption(&format!("platform-kind-{}",kind.as_str()))})
    }

    /// Deduplicate repeated targets within one property response, including failed reads.
    pub(super) fn resolved_reference(
        &mut self,
        raw: &str,
        parts: &[(MetadataKind, &str)],
    ) -> Option<Value> {
        if let Some(reference) = self.references.get(raw) {
            return Some(reference.clone());
        }
        let &(kind, name) = parts.last()?;
        let mut result = self.reference_label(kind, name);
        let resolved = self.project.property_reference(parts);
        self.reference_result(&mut result, resolved);
        if parts.len() > 1 {
            let parents: Vec<_> = (1..parts.len())
                .filter_map(|length| self.project.property_reference(&parts[..length]).ok())
                .collect();
            if !parents.is_empty() {
                result["detail"] = self.localized(|locale| {
                    parents
                        .iter()
                        .map(|object| reference_name(object, locale.locale().as_str()))
                        .collect::<Vec<_>>()
                        .join(" › ")
                });
            }
        }
        self.references.insert(raw.to_owned(), result.clone());
        Some(result)
    }
}

/// Follow the selected language, then another nonempty synonym, then the exact object name.
pub(in crate::ide) fn reference_name(object: &ObjectSummary, language: &str) -> String {
    localized_name(&object.name, &object.synonyms, language).to_owned()
}

pub(super) fn member_reference(member: &ListMember<'_>, category: Value) -> Option<Value> {
    let mut result = json!({"kind":"reference", "metadataKind":member.kind.as_str()});
    result["category"] = category;
    match member.path {
        Ok([parents @ .., target]) => {
            result["target"] = json!(target.metadata.id());
            result["status"] = json!("resolved");
            result["caption"] = member_caption(&[target]);
            if !parents.is_empty() {
                result["detail"] = member_caption(parents);
            }
        }
        Err(issue) => {
            result["caption"] = json!({"ru-RU":member.name,"en-US":member.name});
            result["status"] = json!(match issue {
                MemberIssue::Missing => "missing",
                MemberIssue::Unavailable => "unavailable",
            });
        }
        Ok([]) => return None,
    }
    Some(result)
}

fn member_caption(path: &[&ParsedObject]) -> Value {
    let caption = |language| {
        let mut text = String::new();
        for object in path {
            let name = object.metadata.name();
            let label = localized_name(name, &object.synonyms, language);
            if !text.is_empty() {
                text.push_str(" › ");
            }
            // Do not amplify a large owner synonym across every field of a list.
            text.push_str(if label.len() <= 512 { label } else { name });
        }
        text
    };
    json!({"ru-RU":caption("ru-RU"), "en-US":caption("en-US")})
}

fn localized_name<'a>(name: &'a str, synonyms: &'a [LocalizedText], language: &str) -> &'a str {
    let base = language.split('-').next().unwrap_or(language);
    synonyms
        .iter()
        .find(|s| s.language.eq_ignore_ascii_case(language) && !s.content.trim().is_empty())
        .or_else(|| {
            synonyms
                .iter()
                .find(|s| s.language.eq_ignore_ascii_case(base) && !s.content.trim().is_empty())
        })
        .or_else(|| synonyms.iter().find(|s| !s.content.trim().is_empty()))
        .map_or(name, |s| s.content.trim())
}

fn apply_standard_link(labels: &super::Labels, property: &mut Value, link: &StandardFieldLink<'_>) {
    if link.link.standard.is_some() {
        apply_field_link(labels, property, link.list, &link.link);
    }
}

/// Indices of the unchanged original fields, shared by all semantic projections.
struct FieldPresentationIndices<'a> {
    link: Option<usize>,
    choice: Option<usize>,
    fill: Option<usize>,
    choice_values: Option<usize>,
    choice_form: Option<usize>,
    declared_reference: Option<DeclaredReferencePresentation<'a>>,
}

impl FieldPresentationIndices<'_> {
    fn apply(
        &mut self,
        labels: &super::Labels,
        values: &mut [Value],
        projection: FieldPropertyMember<'_>,
    ) {
        match projection {
            FieldPropertyMember::Link(list, member) => {
                let index = match list {
                    FieldLinkList::Type => self.link,
                    FieldLinkList::ChoiceParameters => self.choice,
                };
                if let Some(index) = index {
                    apply_field_link(labels, &mut values[index], list, &member);
                }
            }
            FieldPropertyMember::DeclaredReference(member) => {
                if let Some(declared) = &mut self.declared_reference {
                    declared.apply(labels, &member);
                }
            }
            FieldPropertyMember::ChoiceValue(location, member) => {
                if let Some(index) = self.choice_values
                    && let Some(value) = choice_value_at(&mut values[index], location)
                    && let Some(result) = saved_reference(labels, &member)
                {
                    value["presentation"] = result;
                }
            }
            FieldPropertyMember::ChoiceEmpty(location) => {
                if let Some(index) = self.choice_values
                    && let Some(value) = choice_value_at(&mut values[index], location)
                {
                    value["presentation"] = json!({"kind":"empty","caption":labels.caption("platform-presentation-empty-reference")});
                }
            }
            FieldPropertyMember::ChoiceForm(member) => {
                if let Some(index) = self.choice_form
                    && let Some(result) =
                        member_reference(&member, labels.caption("platform-kind-form"))
                {
                    values[index]["presentation"] = result;
                }
            }
            FieldPropertyMember::SavedFill(member) => {
                if let Some(index) = self.fill
                    && let Some(result) = saved_reference(labels, &member)
                {
                    values[index]["presentation"] = result;
                }
            }
        }
    }
}

/// Complete the presentation only after every original named type row was verified.
struct DeclaredReferencePresentation<'a> {
    index: usize,
    count: usize,
    items: Vec<Value>,
    field: &'a MetadataProperty,
}

impl DeclaredReferencePresentation<'_> {
    fn apply(&mut self, labels: &super::Labels, member: &ListMember<'_>) {
        let Some(index) = member.index else { return };
        if self.items.is_empty() {
            self.items.resize(self.count, Value::Null);
        }
        let Some(slot) = self.items.get_mut(index) else {
            return;
        };
        // The verified row retains the original family (Characteristic is not
        // ChartOfCharacteristicTypesRef). No second family inference/allocation.
        let MetadataValue::Record(rows) = &self.field.value else {
            return;
        };
        let Some(MetadataValue::QualifiedText { key, .. }) = rows.get(index).map(|row| &row.value)
        else {
            return;
        };
        let Some((family, _)) = key.name.split_once('.') else {
            return;
        };
        let category = |locale: &eska_presentation::localization::Localizer| {
            super::types::type_category(locale, family)
                .unwrap_or_else(|| locale.text(&format!("platform-kind-{}", member.kind.as_str())))
        };
        let category = json!({"ru-RU":category(&labels.ru),"en-US":category(&labels.en)});
        if let Some(item) = member_reference(member, category) {
            *slot = item;
        }
    }

    fn finish(self, values: &mut [Value]) {
        if self.items.len() == self.count && self.items.iter().all(|item| !item.is_null()) {
            values[self.index]["presentation"] = json!({"kind":"types","items":self.items});
        }
    }
}

fn apply_field_link(
    labels: &super::Labels,
    property: &mut Value,
    list: FieldLinkList,
    member: &FieldLinkMember<'_>,
) {
    let Some(index) = member.member.index else {
        return;
    };
    let Some(row) = property["value"]["fields"].get_mut(index) else {
        return;
    };
    let data = match list {
        FieldLinkList::Type => row,
        FieldLinkList::ChoiceParameters => {
            let Some(data) = row["value"]["fields"].get_mut(1) else {
                return;
            };
            data
        }
    };
    let category = labels.caption(&format!("platform-kind-{}", member.member.kind.as_str()));
    let Some(mut result) = member_reference(&member.member, category) else {
        return;
    };
    if let Some(name) = member.standard {
        let Some(caption) = super::reference_values::standard_attribute_caption(labels, name)
        else {
            return;
        };
        result = super::reference_values::standard_attribute_presentation(
            labels,
            result,
            member.member.name,
            caption,
        );
    }
    data["presentation"] = result;
}

fn choice_value_at(property: &mut Value, location: ChoiceValueLocation) -> Option<&mut Value> {
    let row = property["value"]["fields"].get_mut(location.row)?;
    let value = row["value"]["fields"].get_mut(0)?;
    if let Some(element) = location.element {
        value["value"]["fields"].get_mut(element)
    } else {
        Some(value)
    }
}

fn saved_reference(labels: &super::Labels, member: &ListMember<'_>) -> Option<Value> {
    let key = match member.kind {
        MetadataKind::EnumValue => "platform-kind-enum-value",
        MetadataKind::PredefinedItem => "platform-kind-predefined-item",
        _ => return None,
    };
    member_reference(member, labels.caption(key))
}

const fn standard_indices(member: &StandardFieldMember<'_>) -> (Option<usize>, usize) {
    match member {
        StandardFieldMember::Link(link) => (link.row, link.property),
        StandardFieldMember::Empty { row, property } => (*row, *property),
    }
}
fn apply_standard_member(
    labels: &super::Labels,
    property: &mut Value,
    member: &StandardFieldMember<'_>,
) {
    match member {
        StandardFieldMember::Link(link) => apply_standard_link(labels, property, link),
        StandardFieldMember::Empty { .. } => {
            property["presentation"] = json!({"kind":"empty","caption":labels.caption("platform-presentation-empty-reference")});
        }
    }
}
