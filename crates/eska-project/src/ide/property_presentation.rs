//! Optional semantic presentation; every original field and annotation stays on the wire.

mod reference_context;
mod reference_values;
mod references;
mod types;

pub(super) use references::reference_name;
pub(super) use types::{qualified_type_caption, type_category};

use super::dto::{Labels, PropertyView};
use eska_presentation::localization::Localizer;
use eska_project_core::project::{
    metadata_model::{MetadataKind, MetadataProperty, MetadataValue, PropertyKey},
    metadata_parser::LocatedProperty,
    metadata_workspace::{
        FieldLinkList, OwnFieldList, ProjectSession, configuration_scalar_properties,
        is_characteristic_field, is_choice_array_candidate, is_choice_array_value_candidate,
        is_choice_value_candidate, is_empty_fill_candidate, is_enum_fill_candidate,
        is_predefined_fill_candidate, is_standard_empty_candidate, root_scalar_target,
        standard_empty_profile, standard_link_list, supports_characteristic_fields,
        supports_command_group, supports_field_links, supports_picture_reference,
    },
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const CORE: &str = "http://v8.1c.ru/8.1/data/core";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XS: &str = "http://www.w3.org/2001/XMLSchema";
const CFG: &str = "http://v8.1c.ru/8.1/data/enterprise/current-config";
const READABLE: &str = "http://v8.1c.ru/8.3/xcf/readable";

fn unique_index(properties: &[LocatedProperty], name: &str) -> Option<usize> {
    let mut matches = properties
        .iter()
        .enumerate()
        .filter(|(_, field)| key_is(&field.property.key, MD, name));
    let (index, _) = matches.next()?;
    matches.next().is_none().then_some(index)
}

/// Only a single direct declaration can bind primitive qualifiers to this object's type.
pub(super) fn declared_type_index(
    owner: MetadataKind,
    properties: &[LocatedProperty],
) -> Option<usize> {
    use MetadataKind as K;
    match owner {
        K::Attribute
        | K::Dimension
        | K::Resource
        | K::Constant
        | K::DefinedType
        | K::SessionParameter
        | K::ChartOfCharacteristicTypes
        | K::CommonAttribute => unique_index(properties, "Type"),
        _ => None,
    }
}

/// A typed empty date is distinct from nil, midnight in a time-only field and user text.
pub(super) fn empty_date_fill_index(
    owner: MetadataKind,
    properties: &[LocatedProperty],
    declared: Option<usize>,
) -> Option<usize> {
    if !matches!(
        owner,
        MetadataKind::Attribute | MetadataKind::Dimension | MetadataKind::Resource
    ) {
        return None;
    }
    let description = &properties[declared?].property;
    let index = unique_index(properties, "FillValue")?;
    let fill = &properties[index].property;
    let MetadataValue::TypedText { text, key } = &fill.value else {
        return None;
    };
    if text != "0001-01-01T00:00:00"
        || !key_is(key, XS, "dateTime")
        || !matches!(fill.qualifiers.as_slice(), [(attr, _)] if key_is(attr, XSI, "type"))
    {
        return None;
    }
    let [primitive, qualifiers] = plain_record(description)? else {
        return None;
    };
    let [fractions] = plain_record(qualifiers)? else {
        return None;
    };
    let MetadataValue::Text(part) = &fractions.value else {
        return None;
    };
    (key_is(&primitive.key, CORE, "Type")
        && primitive.qualifiers.is_empty()
        && matches!(&primitive.value, MetadataValue::QualifiedText { key: declared, .. } if declared == key)
        && key_is(&qualifiers.key, CORE, "DateQualifiers")
        && key_is(&fractions.key, CORE, "DateFractions")
        && fractions.qualifiers.is_empty()
        && matches!(part.as_str(), "Date" | "DateTime"))
        .then_some(index)
}

fn plain_record(field: &MetadataProperty) -> Option<&[MetadataProperty]> {
    match &field.value {
        MetadataValue::Record(fields) if field.qualifiers.is_empty() => Some(fields),
        _ => None,
    }
}

pub(super) struct Presenter<'a> {
    labels: &'a Labels,
    project: &'a mut ProjectSession,
    owner: MetadataKind,
    references: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Default)]
struct StandardBlock {
    link: Option<FieldLinkList>,
    empty: bool,
}

impl<'a> Presenter<'a> {
    /// Memoize only references in this response; project cache still owns source invalidation.
    pub(super) const fn new(
        labels: &'a Labels,
        project: &'a mut ProjectSession,
        owner: MetadataKind,
    ) -> Self {
        Self {
            labels,
            project,
            owner,
            references: BTreeMap::new(),
        }
    }

    /// Attach presentation at any depth without replacing raw values or unknown structures.
    pub(super) fn annotate(
        &mut self,
        field: &MetadataProperty,
        wire: &mut Value,
        declaration: Option<PropertyView>,
    ) {
        self.annotate_at(
            field,
            wire,
            &mut Vec::new(),
            declaration,
            StandardBlock::default(),
            false,
        );
    }

    pub(in crate::ide) fn annotate_virtual_standard(
        &mut self,
        field: &MetadataProperty,
        wire: &mut Value,
        name: &str,
    ) {
        self.annotate_at(
            field,
            wire,
            &mut Vec::new(),
            None,
            StandardBlock {
                link: standard_link_list(self.owner, name),
                empty: standard_empty_profile(self.owner, name)
                    && self.project.project().configuration().project_type()
                        == eska_project_core::project::ProjectType::Configuration,
            },
            false,
        );
    }

    fn standard_block_for(
        &self,
        field: &MetadataProperty,
        path: &[&PropertyKey],
        mut blocked: StandardBlock,
    ) -> StandardBlock {
        if field.key.name == "StandardAttribute"
            && path.iter().any(|key| key.name == "StandardAttributes")
        {
            for (_, name) in field
                .qualifiers
                .iter()
                .filter(|(key, _)| key.namespace.is_none() && key.name == "name")
            {
                blocked.link = blocked
                    .link
                    .or_else(|| standard_link_list(self.owner, name));
                if path.len() == 1
                    && self.project.project().configuration().project_type()
                        == eska_project_core::project::ProjectType::Configuration
                {
                    blocked.empty |= standard_empty_profile(self.owner, name);
                }
            }
        }
        blocked
    }

    fn choice_array_block_for(
        &self,
        field: &MetadataProperty,
        path: &[&PropertyKey],
        blocked_choice_array: bool,
    ) -> bool {
        blocked_choice_array
            || (supports_field_links(self.owner)
                && path.len() == 2
                && path[0].name == "ChoiceParameters"
                && path[1].name == "item"
                && is_choice_array_candidate(field)
                && self.project.project().configuration().project_type()
                    == eska_project_core::project::ProjectType::Configuration)
    }

    fn blocked_saved_selector(
        &self,
        field: &MetadataProperty,
        path: &[&PropertyKey],
        blocked: StandardBlock,
    ) -> bool {
        blocked.link.is_some_and(|list| {
            field.key.name == "DataPath" && path.iter().any(|key| key.name == list.property())
        }) || (blocked.empty
            && (path.is_empty() || path.len() == 2)
            && is_standard_empty_candidate(field))
            || (path.is_empty()
                && self.owner == MetadataKind::Attribute
                && field.key.name == "ChoiceForm"
                && text(&field.value).is_some_and(|raw| !raw.is_empty())
                && self.project.project().configuration().project_type()
                    == eska_project_core::project::ProjectType::Configuration)
            || (path.is_empty()
                && matches!(self.owner, MetadataKind::Dimension | MetadataKind::Resource)
                && matches!(
                    field.key.name.as_str(),
                    "AccountingFlag" | "ExtDimensionAccountingFlag"
                ))
            || (path.is_empty()
                && self.owner == MetadataKind::Configuration
                && (field.key.name == "DefaultRoles"
                    || configuration_scalar_properties()
                        .iter()
                        .any(|(name, _)| *name == field.key.name)))
            || (path.is_empty()
                && matches!(
                    (self.owner, field.key.name.as_str()),
                    (MetadataKind::EventSubscription, "Handler")
                        | (MetadataKind::ScheduledJob, "MethodName")
                )
                && self.project.project().configuration().project_type()
                    == eska_project_core::project::ProjectType::Configuration)
            || (supports_picture_reference(self.owner)
                && path.len() == 1
                && path[0].name == "Picture"
                && field.key.name == "Ref"
                && self.project.project().configuration().project_type()
                    == eska_project_core::project::ProjectType::Configuration)
    }

    /// Keep the original property path to distinguish reused XML names.
    fn annotate_at<'f>(
        &mut self,
        field: &'f MetadataProperty,
        wire: &mut Value,
        path: &mut Vec<&'f PropertyKey>,
        declaration: Option<PropertyView>,
        blocked_standard: StandardBlock,
        blocked_choice_array: bool,
    ) {
        let blocked_standard = self.standard_block_for(field, path, blocked_standard);
        if self.blocked_saved_selector(field, path, blocked_standard) {
            return;
        }
        let blocked_choice_array = self.choice_array_block_for(field, path, blocked_choice_array);
        if blocked_choice_array && path.len() == 3 && is_choice_array_value_candidate(field) {
            return;
        }
        // A typed child must not bypass selector validation, even under a malformed
        // wrapper. Sequences have their own RegisterRecords selector.
        if (path.is_empty()
            && supports_field_links(self.owner)
            && (is_enum_fill_candidate(field)
                || is_empty_fill_candidate(field)
                || is_predefined_fill_candidate(field))
            && self.project.project().configuration().project_type()
                == eska_project_core::project::ProjectType::Configuration)
            || (supports_field_links(self.owner)
                && path.len() == 2
                && path[0].name == "ChoiceParameters"
                && path[1].name == "item"
                && is_choice_value_candidate(field)
                && self.project.project().configuration().project_type()
                    == eska_project_core::project::ProjectType::Configuration)
            || (path.is_empty() && root_scalar_target(self.owner, &field.key.name).is_some())
            || (path.is_empty()
                && self.owner == MetadataKind::AddressingAttribute
                && field.key.name == "AddressingDimension")
            || (field.key.name == "Location"
                && (path.is_empty() || self.owner == MetadataKind::FunctionalOption))
            || (field.key.name == "RegisterRecords" && self.owner != MetadataKind::Sequence)
            || matches!(field.key.name.as_str(), "RegisteredDocuments" | "Documents")
            || (field.key.name == "Content"
                && matches!(
                    self.owner,
                    MetadataKind::FunctionalOption
                        | MetadataKind::FilterCriterion
                        | MetadataKind::CommonAttribute
                        | MetadataKind::Subsystem
                ))
            || (field.key.name == "Use" && self.owner == MetadataKind::FunctionalOptionsParameter)
            || (supports_field_links(self.owner)
                && field.key.name == "DataPath"
                && path
                    .iter()
                    .any(|key| matches!(key.name.as_str(), "LinkByType" | "ChoiceParameterLinks")))
            || (supports_characteristic_fields(self.owner)
                && ((field.key.name == "Characteristics"
                    && !matches!(field.value, MetadataValue::Record(_)))
                    || (is_characteristic_field(&field.key.name)
                        && path.iter().any(|key| key.name == "Characteristics"))))
            || (self.owner == MetadataKind::Catalog && field.key.name == "Owners")
            || OwnFieldList::InputByString.matches_property(self.owner, &field.key.name)
            || OwnFieldList::DataLockFields.matches_property(self.owner, &field.key.name)
            || (field.key.name == "BasedOn"
                && matches!(
                    self.owner,
                    MetadataKind::Document | MetadataKind::Catalog | MetadataKind::BusinessProcess
                ))
            || (field.key.name == "Source" && self.owner == MetadataKind::EventSubscription)
            || (field.key.name == "Group" && self.owner == MetadataKind::CommonCommand)
            || (field.key.name == "Group"
                && path.is_empty()
                && supports_command_group(self.owner)
                && self.project.project().configuration().project_type()
                    == eska_project_core::project::ProjectType::Configuration)
            || (field.key.name == "References" && self.owner == MetadataKind::Column)
            || (field.key.name == "XDTOPackages" && self.owner == MetadataKind::WebService)
            || (field.key.name == "ProcedureName" && self.owner == MetadataKind::Operation)
            || (field.key.name == "Handler" && self.owner == MetadataKind::Method)
        {
            return;
        }
        if matches!(declaration, Some(PropertyView::Inspect)) {
            if let Some(types) = self.types(field, declaration) {
                wire["presentation"] = types;
            }
            return;
        }
        if let Some(presentation) = self
            .empty(field)
            .or_else(|| self.reference(field, path))
            .or_else(|| self.types(field, declaration))
        {
            wire["presentation"] = presentation;
        }
        if let MetadataValue::Record(fields) = &field.value
            && let Some(children) = wire["value"]["fields"].as_array_mut()
        {
            path.push(&field.key);
            for (field, child) in fields.iter().zip(children) {
                self.annotate_at(
                    field,
                    child,
                    path,
                    None,
                    blocked_standard,
                    blocked_choice_array,
                );
            }
            path.pop();
        }
    }

    /// XML nil and an explicitly typed empty string have different visible meanings.
    fn empty(&self, field: &MetadataProperty) -> Option<Value> {
        if !text(&field.value)?.trim().is_empty() {
            return None;
        }
        let nil = field
            .qualifiers
            .iter()
            .any(|(key, value)| key_is(key, XSI, "nil") && matches!(value.trim(), "true" | "1"));
        let key = if nil {
            "platform-presentation-unset"
        } else if matches!(&field.value, MetadataValue::TypedText { key, .. } if key_is(key, XS, "string"))
        {
            "platform-presentation-empty-string"
        } else if let MetadataValue::TypedText { key, .. } = &field.value {
            if key_is(key, CORE, "Undefined") || key_is(key, CORE, "Null") {
                return Some(json!({"kind":"empty", "caption": self.localized(|locale|
                    locale.type_caption(key).unwrap_or_else(|| key.name.clone()))}));
            }
            return None;
        } else {
            return None;
        };
        Some(json!({"kind":"empty", "caption": self.caption(key)}))
    }

    /// Both captions are returned regardless of the transport locale.
    fn localized(&self, format: impl Fn(&Localizer) -> String) -> Value {
        json!({"ru-RU":format(&self.labels.ru),"en-US":format(&self.labels.en)})
    }

    /// Fixed platform vocabulary comes from the dedicated Fluent resource.
    fn caption(&self, key: &str) -> Value {
        self.localized(|locale| locale.text(key))
    }
}

/// Namespace identities, rather than arbitrary prefixes, select a known vocabulary.
fn key_is(key: &PropertyKey, namespace: &str, name: &str) -> bool {
    key.namespace.as_deref() == Some(namespace) && key.name == name
}

/// Preserve the distinction between scalar content and records, including empty records.
fn text(value: &MetadataValue) -> Option<&str> {
    match value {
        MetadataValue::Text(text)
        | MetadataValue::QualifiedText { text, .. }
        | MetadataValue::TypedText { text, .. } => Some(text),
        _ => None,
    }
}
