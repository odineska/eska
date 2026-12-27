//! Bind logical field addresses to one freshly parsed descriptor snapshot.

use crate::project::metadata_edit::EditingProfile;
use roxmltree::Node;
use serde::{Deserialize, Serialize};

use super::{
    DocumentFailure, EditError, EditPlan, PropertyDiagnostic, ScalarSchema, patch, schema, snapshot,
};
use crate::project::{
    metadata_model::{ObjectId, PropertyKey},
    metadata_parser::{self, ParsedDescriptor, PropertiesMode},
};

/// Repeated keys are addressed by occurrence in their parent, never by client-supplied offsets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldStep {
    pub key: PropertyKey,
    pub occurrence: usize,
}

/// A typed request supplies semantic values, never serialized XML or filesystem coordinates.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PropertyChange {
    Text {
        value: String,
    },
    DataType {
        key: PropertyKey,
    },
    Value {
        key: Option<PropertyKey>,
        value: String,
    },
    References {
        values: Vec<String>,
    },
    Types {
        keys: Vec<PropertyKey>,
    },
    AddChoiceLink {
        name: String,
        source: String,
    },
    RemoveChoiceLink {
        name: String,
    },
}

/// An existing scalar and its backend-owned editing domain.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditableField {
    pub path: Vec<FieldStep>,
    pub value: String,
    pub schema: ScalarSchema,
    /// Localized strings retain their configuration language independently of UI locale.
    pub language: Option<String>,
}

/// Exact-file version and editable leaves; fields absent here remain read-only.
#[derive(Clone, Debug, Serialize)]
pub struct PropertyEditing {
    pub snapshot: String,
    pub profile: &'static str,
    pub read_only_properties: Vec<ReadOnlyProperty>,
    pub choice_link_list: Option<FieldStep>,
    pub fields: Vec<EditableField>,
}

/// A property without a verified writer remains explicitly outside the mutation contract.
#[derive(Clone, Debug, Serialize)]
pub struct ReadOnlyProperty {
    pub key: PropertyKey,
    pub reason: &'static str,
}

/// Descriptor context is supplied by the checked Designer resolver, not by the IDE client.
pub struct EditingDocument<'a> {
    pub input: &'a str,
    pub id: &'a ObjectId,
    pub parent: Option<ObjectId>,
    pub predefined: bool,
    /// Registration and extension ownership gate typed style scalars (RGB and font height).
    pub own_style_scalars: bool,
    pub profile: EditingProfile,
}

impl EditingDocument<'_> {
    /// Creation inserts one missing scalar before inspecting it. Resolve each candidate
    /// against the original template so it cannot enable a sibling's conditional writer.
    pub(crate) fn insertable_scalars(
        &self,
        properties: Node<'_, '_>,
    ) -> Vec<(&'static str, ScalarSchema)> {
        let class = schema::object_class(self.id);
        let Some(end) = self.input[properties.range()].rfind("</") else {
            return Vec::new();
        };
        let at = properties.range().start + end;
        super::catalog::fields(&class)
            .iter()
            .filter(|field| {
                field.property
                    && field.namespace == schema::MD
                    && !schema::protected(field.name)
                    && !properties
                        .children()
                        .any(|node| node.has_tag_name((schema::MD, field.name)))
            })
            .filter_map(|field| {
                let mut input = self.input.to_owned();
                input.insert_str(at, &format!("<{}/>", field.name));
                let doc = roxmltree::Document::parse(&input).ok()?;
                let node = doc
                    .descendants()
                    .find(|node| node.is_element() && node.range().start == at)?;
                let model = schema::field_type(&class, node, true, self.profile)?;
                let scalar = schema::scalar(node, Some(model), self.profile)?;
                Some((field.name, scalar))
            })
            .collect()
    }

    /// Inspect known existing leaves without inventing missing XML fields or collection items.
    pub fn inspect(&self) -> Result<PropertyEditing, EditError> {
        let parsed = self.parsed(self.input)?;
        let document = roxmltree::Document::parse(self.input).map_err(|_| EditError::InvalidXml)?;
        let node = self.descriptor_node(&document, &parsed)?;
        if self.predefined {
            return Ok(self.inspect_predefined(node));
        }
        let properties = node
            .children()
            .find(|node| node.has_tag_name((schema::MD, "Properties")))
            .ok_or(EditError::UnsupportedValue)?;
        let class = schema::object_class(self.id);
        let type_rules: Vec<_> = super::type_sets::rules(self.id).collect();
        let mut fields = Vec::new();
        let mut read_only_properties = Vec::new();
        for (node, step) in children(properties) {
            let count = fields.len();
            if let Some(rule) = type_rules
                .iter()
                .copied()
                .find(|rule| rule.property == node.tag_name().name())
                .filter(|_| node.tag_name().namespace() == Some(schema::MD))
                && let Ok(schema) = super::type_sets::schema(rule, Some(node))
            {
                fields.push(EditableField {
                    path: vec![step.clone()],
                    value: String::new(),
                    schema,
                    language: None,
                });
            }
            if let Some(rule) =
                super::reference_lists::rule(&class, node.tag_name().name()).filter(|rule| {
                    node.tag_name().namespace() == Some(schema::MD) && rule.applicable(properties)
                })
                && let Ok(schema) = super::reference_lists::schema(rule, Some(node))
            {
                fields.push(EditableField {
                    path: vec![step],
                    value: String::new(),
                    schema,
                    language: None,
                });
                continue;
            }
            self.visit_property(&class, properties, node, &step, &mut fields);
            if fields.len() == count {
                read_only_properties.push(ReadOnlyProperty {
                    key: step.key,
                    reason: if schema::protected(node.tag_name().name()) {
                        "structural_operation"
                    } else if super::lengths::inherited_from_numerator(node) {
                        "numerator_inherited"
                    } else if let Some(reason) = super::hierarchy::read_only_reason(node) {
                        reason
                    } else if let Some(reason) = super::ext_dimensions::read_only_reason(node) {
                        reason
                    } else {
                        "unsupported_domain_or_shape"
                    },
                });
            }
        }
        for rule in super::reference_lists::rules(&class).filter(|rule| {
            rule.applicable(properties)
                && !properties
                    .children()
                    .any(|node| node.has_tag_name((schema::MD, rule.property)))
        }) {
            fields.push(container_field(
                rule.property,
                super::reference_lists::schema(rule, None)?,
            ));
        }
        append_external_table_fields(properties, &mut fields);
        append_optional_scalars(properties, &mut fields);
        append_external_root_field(properties, self.id, &mut fields, &mut read_only_properties);
        for rule in type_rules.into_iter().filter(|rule| {
            !properties
                .children()
                .any(|node| node.has_tag_name((schema::MD, rule.property)))
        }) {
            fields.push(container_field(
                rule.property,
                super::type_sets::schema(rule, None)?,
            ));
        }
        Ok(PropertyEditing {
            snapshot: snapshot(self.input),
            profile: self.profile.name(),
            choice_link_list: super::choice_links::list_address(properties, self.profile),
            read_only_properties,
            fields,
        })
    }

    fn inspect_predefined(&self, node: Node<'_, '_>) -> PropertyEditing {
        use super::predefined::{NS, OwnerKind, scalar_attributes};
        let owner = OwnerKind::from_id(self.id).map(|(kind, _)| kind);
        let mut fields = Vec::new();
        let mut read_only_properties = Vec::new();
        for (field, step) in children(node) {
            let name = step.key.name.as_str();
            let count_before = fields.len();
            if owner == Some(OwnerKind::Accounts) {
                match name {
                    "AccountingFlags" if field.has_tag_name((NS, name)) => {
                        predefined_account_flags(field, std::slice::from_ref(&step), &mut fields);
                    }
                    "ExtDimensionTypes" if field.has_tag_name((NS, name)) => {
                        predefined_dimensions(field, &step, &mut fields);
                    }
                    _ => {}
                }
            }
            if fields.len() != count_before {
                continue;
            }
            if field.has_tag_name((NS, name))
                && scalar_attributes(field)
                && field.children().all(|child| child.is_text())
                && node
                    .children()
                    .filter(|child| child.has_tag_name((NS, name)))
                    .count()
                    == 1
                && let Some(schema) = owner.and_then(|kind| kind.scalar(name))
            {
                fields.push(EditableField {
                    path: vec![step],
                    value: field.text().unwrap_or_default().to_owned(),
                    schema,
                    language: None,
                });
            } else {
                read_only_properties.push(ReadOnlyProperty {
                    key: step.key,
                    reason: "unsupported_domain_or_shape",
                });
            }
        }
        if owner == Some(OwnerKind::Characteristics)
            && let Ok(schema) = super::predefined_characteristic::schema(node)
        {
            let key = super::predefined_characteristic::key();
            read_only_properties.retain(|property| property.key != key);
            fields.push(EditableField {
                path: vec![FieldStep { key, occurrence: 0 }],
                value: String::new(),
                schema,
                language: None,
            });
        }
        if owner == Some(OwnerKind::Accounts)
            && let Ok(schema) = super::predefined_dimensions::schema(node)
        {
            let key = super::predefined_dimensions::key();
            read_only_properties.retain(|property| property.key != key);
            fields.push(EditableField {
                path: vec![FieldStep { key, occurrence: 0 }],
                value: String::new(),
                schema,
                language: None,
            });
        }
        if owner == Some(OwnerKind::CalculationTypes) {
            for list in super::predefined_calculation_links::List::ALL {
                if let Ok(schema) = super::predefined_calculation_links::schema(node, list) {
                    let key = list.key();
                    read_only_properties.retain(|property| property.key != key);
                    fields.push(EditableField {
                        path: vec![FieldStep { key, occurrence: 0 }],
                        value: String::new(),
                        schema,
                        language: None,
                    });
                }
            }
        }
        PropertyEditing {
            snapshot: snapshot(self.input),
            profile: self.profile.name(),
            choice_link_list: None,
            read_only_properties,
            fields,
        }
    }

    /// A stale source or unadvertised address is rejected before constructing any replacement.
    pub fn update(
        &self,
        expected: &str,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<EditPlan, EditError> {
        self.update_detailed(expected, path, change)
            .map_err(Into::into)
    }

    pub(crate) fn update_detailed(
        &self,
        expected: &str,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<EditPlan, DocumentFailure> {
        let actual = snapshot(self.input);
        if expected != actual {
            return Err(DocumentFailure::Diagnosed(
                PropertyDiagnostic::SourceSnapshotMismatch { actual },
            ));
        }
        if path.is_empty() || path.len() > 64 {
            return Err(EditError::UnsupportedValue.into());
        }
        let editing = self.inspect()?;
        let field = editing
            .fields
            .iter()
            .find(|field| field.path == path)
            .ok_or(EditError::UnsupportedValue)?;
        validate_change(field, change)?;
        let parsed = self.parsed(self.input)?;
        let document = roxmltree::Document::parse(self.input).map_err(|_| EditError::InvalidXml)?;
        let node = self.descriptor_node(&document, &parsed)?;
        let mut node = if self.predefined {
            node
        } else {
            let properties = node
                .children()
                .find(|node| node.has_tag_name((schema::MD, "Properties")))
                .ok_or(EditError::UnsupportedValue)?;
            if let Some(plan) = self.insert_missing(properties, path, change)? {
                return Ok(plan);
            }
            properties
        };
        for step in path {
            node = children(node)
                .into_iter()
                .find(|(_, candidate)| candidate == step)
                .map(|(node, _)| node)
                .ok_or(EditError::UnsupportedValue)?;
        }
        let plan = match change {
            PropertyChange::AddChoiceLink { .. } | PropertyChange::RemoveChoiceLink { .. } => {
                return Err(EditError::UnsupportedValue.into());
            }
            PropertyChange::Types { keys } => {
                let ScalarSchema::Types { domain, .. } = &field.schema else {
                    return Err(EditError::InvalidValue.into());
                };
                super::type_sets::replace(self.input, node, *domain, keys)?
            }
            PropertyChange::References { values } => {
                let ScalarSchema::References { domain, .. } = &field.schema else {
                    return Err(EditError::InvalidValue.into());
                };
                super::reference_lists::replace(self.input, node, domain, values)?
            }
            PropertyChange::Text { value }
                if matches!(
                    field.schema,
                    ScalarSchema::Text {
                        domain: Some(super::TextDomain::StyleFontHeight)
                    }
                ) =>
            {
                super::style_font_height::replace(self.input, node, value)?
            }
            PropertyChange::Text { value }
                if matches!(field.schema, ScalarSchema::Decimal { nullable: true }) =>
            {
                super::values::replace_bound(self.input, node, value)?
            }
            PropertyChange::Text { value } if super::type_links::is_link(node) => {
                super::type_links::replace(self.input, node, value)?
            }
            PropertyChange::Text { value } if super::choice_parameters::is_item(node) => {
                super::choice_parameters::rename(self.input, node, value)?
            }
            PropertyChange::Text { value } => patch::text_plan(self.input, node.range(), value)?,
            PropertyChange::DataType { key } => super::types::replace(self.input, node, key)?,
            PropertyChange::Value { key, value } => {
                super::values::replace_value(self.input, node, key.as_ref(), value)?
            }
        };
        super::external_hierarchy::validate_transition(
            self.id,
            &path[0].key.name,
            change,
            self.input,
            plan.output(),
        )?;
        self.finish_update(&parsed, node, &field.schema, plan)
            .map_err(Into::into)
    }

    fn finish_update(
        &self,
        parsed: &ParsedDescriptor,
        node: Node<'_, '_>,
        schema: &ScalarSchema,
        plan: EditPlan,
    ) -> Result<EditPlan, EditError> {
        let after = self.parsed(plan.output())?;
        // The function's only dependent field was already validated and placed in
        // the plan. It precedes Type, so the latter moves when the flag changes.
        if !plan.is_empty()
            && !matches!(
                schema,
                ScalarSchema::Types {
                    domain: super::TypeDomain::FunctionReturn,
                    ..
                }
            )
        {
            validate_dependencies(node, plan.output())?;
        }
        if parsed
            .objects
            .iter()
            .map(|object| &object.metadata)
            .ne(after.objects.iter().map(|object| &object.metadata))
        {
            return Err(EditError::UnsupportedValue);
        }
        Ok(plan)
    }

    fn insert_missing(
        &self,
        properties: Node<'_, '_>,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<Option<EditPlan>, EditError> {
        let Some(step) = path.first().filter(|_| path.len() == 1) else {
            return Ok(None);
        };
        if step.key.namespace.as_deref() == Some(schema::MD)
            && step.key.name == "ParentField"
            && let Some(ScalarSchema::Reference { domain, .. }) =
                schema::external_table_scalar("ParentField", properties)
            && domain == super::external_hierarchy::PARENT_DOMAIN
            && let PropertyChange::Text { value } = change
        {
            return super::external_hierarchy::write_parent(self.input, properties, self.id, value)
                .map(Some);
        }
        if properties
            .children()
            .any(|child| child.has_tag_name((schema::MD, step.key.name.as_str())))
        {
            return Ok(None);
        }
        let plan = match change {
            PropertyChange::References { values } => {
                let class = schema::object_class(self.id);
                let rule = super::reference_lists::rule(&class, &step.key.name)
                    .ok_or(EditError::UnsupportedValue)?;
                super::reference_lists::insert(self.input, properties, rule, values)?
            }
            PropertyChange::Text { value }
                if missing_registered_scalar(&step.key.name, properties).is_some()
                    || schema::external_table_scalar(&step.key.name, properties).is_some() =>
            {
                if value.is_empty() {
                    EditPlan::from_replacements(self.input, Vec::new())?
                } else {
                    super::reference_lists::insert_fragment(
                        self.input,
                        properties,
                        &step.key.name,
                        &super::escape_xml(value)?,
                    )?
                }
            }
            PropertyChange::Types { keys } => {
                let rule = super::type_sets::rule(self.id, &step.key.name)
                    .ok_or(EditError::UnsupportedValue)?;
                super::type_sets::insert(self.input, properties, rule, keys)?
            }
            _ => return Ok(None),
        };
        Ok(Some(plan))
    }

    pub(super) fn descriptor_node<'a, 'input>(
        &self,
        document: &'a roxmltree::Document<'input>,
        parsed: &ParsedDescriptor,
    ) -> Result<Node<'a, 'input>, EditError> {
        let object = parsed
            .objects
            .iter()
            .find(|object| object.metadata.id() == self.id)
            .ok_or(EditError::UnsupportedValue)?;
        document
            .descendants()
            .find(|node| node.is_element() && node.range() == object.range)
            .ok_or(EditError::UnsupportedValue)
    }

    /// Core parsing keeps object identity and inline descriptor handling identical to reading.
    pub(super) fn parsed(&self, input: &str) -> Result<ParsedDescriptor, EditError> {
        let result = if self.predefined {
            metadata_parser::parse_predefined(
                input,
                self.parent.as_ref().ok_or(EditError::UnsupportedValue)?,
                PropertiesMode::All,
            )
        } else {
            metadata_parser::parse(input, self.parent.clone(), PropertiesMode::All)
        };
        result.map_err(|_| EditError::InvalidXml)
    }

    fn visit_property(
        &self,
        class: &str,
        properties: Node<'_, '_>,
        node: Node<'_, '_>,
        step: &FieldStep,
        fields: &mut Vec<EditableField>,
    ) {
        // Changing a live register field type or its storage flags needs a migration.
        if matches!(
            class,
            "AccumulationRegisterResource" | "AccumulationRegisterDimension"
        ) && matches!(
            node.tag_name().name(),
            "Type" | "Indexing" | "FillChecking" | "DenyIncompleteValues" | "UseInTotals"
        ) {
            return;
        }
        if self.own_style_scalars && node.has_tag_name((schema::MD, "Value")) {
            let style_field = schema::style_rgb_schema(node)
                .map(|schema| (schema, node.text().unwrap_or_default()))
                .or_else(|| {
                    super::style_font_height::height(self.input, node).map(|height| {
                        (
                            ScalarSchema::Text {
                                domain: Some(super::TextDomain::StyleFontHeight),
                            },
                            height.value(),
                        )
                    })
                });
            if let Some((schema, value)) = style_field {
                fields.push(EditableField {
                    path: vec![step.clone()],
                    value: value.to_owned(),
                    schema,
                    language: None,
                });
            }
        } else if node.has_tag_name((schema::MD, "Type"))
            && queue_qualifier_profile(class).is_some()
        {
            self.visit_queue_type(class, properties, node, step, fields);
        } else {
            let kind = schema::field_type(class, node, true, self.profile);
            self.visit(node, kind, &mut vec![step.clone()], fields);
        }
    }

    fn visit_queue_type(
        &self,
        class: &str,
        properties: Node<'_, '_>,
        node: Node<'_, '_>,
        step: &FieldStep,
        fields: &mut Vec<EditableField>,
    ) {
        let Some((group, editable)) = queue_qualifiers(class, properties, node) else {
            return;
        };
        let Some((_, group_step)) = children(node)
            .into_iter()
            .find(|(candidate, _)| *candidate == group)
        else {
            return;
        };
        for (leaf, leaf_step) in children(group) {
            if leaf.tag_name().namespace() == Some(schema::CORE)
                && editable.contains(&leaf.tag_name().name())
            {
                self.visit(
                    leaf,
                    Some("EInt"),
                    &mut vec![step.clone(), group_step.clone(), leaf_step],
                    fields,
                );
            }
        }
    }

    /// Traverse only known writer contexts; an unknown record is not a generic XML editor.
    fn visit(
        &self,
        node: Node<'_, '_>,
        model_type: Option<&str>,
        path: &mut Vec<FieldStep>,
        fields: &mut Vec<EditableField>,
    ) {
        if path.len() > 64
            || (schema::protected(node.tag_name().name()) && !super::choice_links::is_name(node))
        {
            return;
        }
        if path.len() == 1
            && node.has_tag_name((schema::MD, "Type"))
            && let Some(rule) = super::type_sets::rule(self.id, "Type")
            && matches!(
                rule.domain,
                super::TypeDomain::ExternalTableColumn | super::TypeDomain::DimensionField
            )
            && super::type_sets::schema(rule, Some(node)).is_err()
        {
            return;
        }
        if model_type == Some("TypeLink") {
            fields.extend(super::type_links::fields(node, path));
            return;
        }
        if matches!(model_type, Some("TypeItem" | "ReferenceTypeItem"))
            && node.has_tag_name((schema::CORE, "Type"))
        {
            if super::type_sets::scoped_domain(self.id).is_none()
                && let Some(key) = super::types::key(node)
                    .filter(super::types::supported)
                    .filter(|_| {
                        node.parent()
                            .is_some_and(|parent| super::types::validate_shape(parent).is_ok())
                    })
            {
                fields.push(EditableField {
                    path: path.clone(),
                    value: node.text().unwrap_or_default().to_owned(),
                    schema: ScalarSchema::DataType {
                        key,
                        reference_only: model_type == Some("ReferenceTypeItem"),
                    },
                    language: None,
                });
            }
            return;
        }
        if model_type == Some("ChoiceParameter") && super::choice_parameters::is_item(node) {
            fields.push(EditableField {
                path: path.clone(),
                value: node.attribute("name").unwrap_or_default().to_owned(),
                schema: ScalarSchema::Text {
                    domain: Some(super::TextDomain::ChoiceParameterName),
                },
                language: None,
            });
        }
        if let Some(schema) = schema::scalar(node, model_type, self.profile) {
            let value: String = node
                .children()
                .filter(Node::is_text)
                .filter_map(|node| node.text())
                .collect();
            if matches!(schema, ScalarSchema::Value { .. })
                || (value.is_empty()
                    && matches!(
                        schema,
                        ScalarSchema::Text {
                            domain: Some(super::TextDomain::ExternalFunctionExpression)
                        }
                    ))
                || super::choice_fields::is_path(node)
                || schema.validate(&value).is_ok()
            {
                let language = node
                    .parent()
                    .filter(|parent| parent.has_tag_name((schema::CORE, "item")))
                    .and_then(|parent| {
                        parent
                            .children()
                            .find(|child| child.has_tag_name((schema::CORE, "lang")))
                    })
                    .and_then(|language| language.text())
                    .map(str::to_owned);
                fields.push(EditableField {
                    path: path.clone(),
                    value,
                    schema,
                    language,
                });
            }
            return;
        }
        let Some(class) = model_type else {
            return;
        };
        for (child, step) in children(node) {
            let kind = child_type(class, node, child, &path[0].key.name, self.profile);
            path.push(step);
            self.visit(child, kind, path, fields);
            path.pop();
        }
    }
}

/// The native queue export only establishes these two type/qualifier shapes.
type QueueQualifierProfile = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

fn queue_qualifier_profile(class: &str) -> Option<QueueQualifierProfile> {
    match class {
        "QueueDimension" => Some((
            "string",
            "StringQualifiers",
            "AllowedLength",
            "Variable",
            &["Length"],
        )),
        "QueueAttribute" => Some((
            "decimal",
            "NumberQualifiers",
            "AllowedSign",
            "Any",
            &["Digits", "FractionDigits"],
        )),
        _ => None,
    }
}

fn queue_qualifiers<'a, 'i>(
    class: &str,
    properties: Node<'a, 'i>,
    node: Node<'a, 'i>,
) -> Option<(Node<'a, 'i>, &'static [&'static str])> {
    let (type_name, qualifier, mode, value, editable) = queue_qualifier_profile(class)?;
    let elements = |node: Node<'a, 'i>| node.children().filter(Node::is_element);
    let mut type_nodes =
        elements(properties).filter(|child| child.has_tag_name((schema::MD, "Type")));
    if node.document().root_element().attribute("version") != Some("2.22")
        || type_nodes.next() != Some(node)
        || type_nodes.next().is_some()
        || node.attributes().len() != 0
        || node
            .descendants()
            .any(|child| child.is_comment() || child.is_pi())
        || node.children().any(|child| {
            child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty())
        })
        || elements(node).count() != 2
    {
        return None;
    }
    super::types::validate_members(node, |key, set| {
        !set && key.namespace.as_deref() == Some(schema::XS) && key.name == type_name
    })
    .ok()?;
    elements(node).find(|child| child.has_tag_name((schema::CORE, "Type")))?;
    let group = elements(node).find(|child| child.has_tag_name((schema::CORE, qualifier)))?;
    elements(group)
        .any(|child| child.has_tag_name((schema::CORE, mode)) && child.text() == Some(value))
        .then_some((group, editable))
}

fn append_optional_scalars(properties: Node<'_, '_>, fields: &mut Vec<EditableField>) {
    for name in OPTIONAL_REGISTERED_SCALARS {
        if let Some(schema) = missing_registered_scalar(name, properties) {
            fields.push(container_field(name, schema));
        }
    }
}

fn append_external_root_field(
    properties: Node<'_, '_>,
    id: &ObjectId,
    fields: &mut Vec<EditableField>,
    read_only_properties: &mut Vec<ReadOnlyProperty>,
) {
    if let Some((schema, value)) = super::external_hierarchy::root_schema(properties, id) {
        let mut field = container_field(super::external_hierarchy::ROOT_MARKER, schema);
        field.value = value;
        read_only_properties.retain(|property| property.key != field.path[0].key);
        fields.push(field);
    }
}

fn append_external_table_fields(properties: Node<'_, '_>, fields: &mut Vec<EditableField>) {
    for property in schema::EXTERNAL_TABLE_SCALARS {
        if let Some(schema) = schema::external_table_scalar(property, properties)
            && !properties
                .children()
                .any(|node| node.has_tag_name((schema::MD, *property)))
        {
            fields.push(container_field(property, schema));
        }
    }
}

const OPTIONAL_REGISTERED_SCALARS: [&str; 3] = [
    "DefaultObjectForm",
    "DefaultListForm",
    "IncludeInCommandInterface",
];

/// Native optional scalar properties omitted in the clean object templates.
fn missing_registered_scalar(name: &str, properties: Node<'_, '_>) -> Option<ScalarSchema> {
    let owner = properties.parent_element()?;
    let root = owner.parent_element()?;
    if !properties.has_tag_name((schema::MD, "Properties"))
        || !root.has_tag_name((schema::MD, "MetaDataObject"))
        || !matches!(root.attribute("version"), Some("2.20" | "2.21" | "2.22"))
        || properties
            .children()
            .any(|node| node.has_tag_name((schema::MD, name)))
    {
        return None;
    }
    match name {
        "DefaultObjectForm" | "DefaultListForm" if owner.has_tag_name((schema::MD, "Document")) => {
            Some(ScalarSchema::Reference {
                domain: "DocumentForm".to_owned(),
                nullable: true,
                reference_type: None,
            })
        }
        "IncludeInCommandInterface" if owner.has_tag_name((schema::MD, "Subsystem")) => {
            Some(ScalarSchema::Boolean)
        }
        _ => None,
    }
}

fn container_field(name: &str, schema: ScalarSchema) -> EditableField {
    EditableField {
        path: vec![FieldStep {
            key: PropertyKey {
                namespace: Some(schema::MD.to_owned()),
                name: name.to_owned(),
            },
            occurrence: 0,
        }],
        value: String::new(),
        schema,
        language: None,
    }
}

/// Resolve a child only in the reviewed writer context of its parent record.
fn child_type<'a>(
    class: &'a str,
    parent: Node<'_, '_>,
    child: Node<'_, '_>,
    root: &str,
    profile: EditingProfile,
) -> Option<&'a str> {
    if (super::references::target(class).is_some()
        && child.has_tag_name((schema::READABLE, "Item")))
        || (class == "LocalStringMapEntry" && child.has_tag_name((schema::CORE, "item")))
        || (class == "ChoiceParameterLink" && super::choice_links::is_link(child))
        || (class == "ChoiceParameter" && super::choice_parameters::is_item(child))
    {
        Some(class)
    } else if matches!(class, "ChoiceParameter" | "Value")
        && super::choice_parameters::is_value(child)
    {
        Some("Value")
    } else if class == "ChoiceParameterLink" {
        if super::choice_fields::is_path(child) {
            return Some(super::choice_fields::DOMAIN);
        }
        super::choice_links::is_link(parent)
            .then(|| schema::field_type(class, child, false, profile))
            .flatten()
    } else if class == "LocalStringMapEntry" && child.has_tag_name((schema::CORE, "content")) {
        Some("EString")
    } else if matches!(
        class,
        "TypeDescription" | "SourceReferenceTypeDescription" | "MdObjectReferenceTypeDescription"
    ) && child.tag_name().namespace() == Some(schema::CORE)
    {
        match child.tag_name().name() {
            "StringQualifiers" | "NumberQualifiers" | "DateQualifiers" | "BinaryDataQualifiers" => {
                Some(class)
            }
            "Type" => Some(if class == "TypeDescription" {
                "TypeItem"
            } else {
                "ReferenceTypeItem"
            }),
            _ => schema::nested_type(root, parent, child),
        }
    } else if (matches!(class, "UsedFunctionality" | "RequiredPermission")
        && child.tag_name().namespace() == Some(schema::APP)
        && matches!(child.tag_name().name(), "functionality" | "permission")
        && child.children().any(|node| node.is_element()))
        || (child.has_tag_name(("http://v8.1c.ru/8.3/xcf/readable", "StandardAttribute"))
            && class == "StandardAttribute")
    {
        Some(class)
    } else {
        schema::field_type(class, child, false, profile)
            .or_else(|| schema::nested_type(root, parent, child))
    }
}

/// Revalidate sibling constraints in the candidate, keeping byte positions relative to unchanged ancestors.
pub(super) fn validate_dependencies(node: Node<'_, '_>, output: &str) -> Result<(), EditError> {
    let candidate = roxmltree::Document::parse(output).map_err(|_| EditError::InvalidXml)?;
    super::standard::validate_dependents(node, &candidate)?;
    super::lengths::validate_dependents(node, &candidate)?;
    super::hierarchy::validate_dependents(node, &candidate)?;
    super::ext_dimensions::validate_dependents(node, &candidate)?;
    super::choice_links::validate_dependents(node, &candidate)?;
    super::choice_parameters::validate_dependents(node, &candidate)?;
    super::choice_fields::validate_dependents(node, &candidate)?;
    validate_common_module_global(node, &candidate)?;
    if let Some(description) = node
        .ancestors()
        .find(|ancestor| ancestor.has_tag_name((schema::MD, "Type")))
    {
        let description = candidate
            .descendants()
            .find(|candidate| {
                candidate.has_tag_name((schema::MD, "Type"))
                    && candidate.range().start == description.range().start
            })
            .ok_or(EditError::InvalidXml)?;
        super::value_schema::validate_dependents(description)?;
    }
    if let Some(parent) = node
        .parent()
        .filter(|parent| parent.has_tag_name((schema::CORE, "NumberQualifiers")))
    {
        let group = candidate
            .descendants()
            .find(|node| node.is_element() && node.range().start == parent.range().start)
            .ok_or(EditError::InvalidXml)?;
        super::types::validate_numbers(group)?;
    }
    Ok(())
}

/// A global module may use a reserved property name until its Global flag is disabled.
fn validate_common_module_global(
    node: Node<'_, '_>,
    candidate: &roxmltree::Document<'_>,
) -> Result<(), EditError> {
    if !node.has_tag_name((schema::MD, "Global"))
        || !node
            .parent()
            .and_then(|properties| properties.parent())
            .is_some_and(|owner| owner.has_tag_name((schema::MD, "CommonModule")))
    {
        return Ok(());
    }
    let global = candidate
        .descendants()
        .find(|current| {
            current.has_tag_name((schema::MD, "Global"))
                && current.range().start == node.range().start
        })
        .ok_or(EditError::InvalidXml)?;
    if !matches!(global.text(), Some("false" | "0")) {
        return Ok(());
    }
    let name = global
        .parent()
        .and_then(|properties| {
            properties
                .children()
                .find(|property| property.has_tag_name((schema::MD, "Name")))
        })
        .and_then(|name| name.text())
        .ok_or(EditError::UnsupportedValue)?;
    if crate::project::metadata_rename::validate_common_module_name(name).is_err() {
        return Err(EditError::IncompatibleProperty(PropertyKey {
            namespace: None,
            name: "Name".into(),
        }));
    }
    Ok(())
}

fn predefined_account_flags(
    node: Node<'_, '_>,
    prefix: &[FieldStep],
    fields: &mut Vec<EditableField>,
) {
    use super::predefined::NS;
    let mut references = std::collections::BTreeSet::new();
    let mut pending = Vec::new();
    for (flag, step) in children(node) {
        if !flag.has_tag_name((NS, "Flag")) || flag.attributes().len() != 1 {
            continue;
        }
        let Some(reference) = flag.attribute("ref") else {
            continue;
        };
        if !references.insert(reference)
            || !reference.starts_with("ChartOfAccounts.")
            || (!reference.contains(".AccountingFlag.")
                && !reference.contains(".ExtDimensionAccountingFlag."))
        {
            return;
        }
        let mut path = prefix.to_vec();
        path.push(step);
        if let Some(field) = predefined_boolean(flag, path) {
            pending.push(field);
        }
    }
    fields.extend(pending);
}

fn predefined_dimensions(node: Node<'_, '_>, prefix: &FieldStep, fields: &mut Vec<EditableField>) {
    use super::predefined::NS;
    for (dimension, step) in children(node) {
        if !dimension.has_tag_name((NS, "ExtDimensionType"))
            || !dimension
                .attribute("name")
                .is_some_and(|name| name.starts_with("ChartOfCharacteristicTypes."))
        {
            continue;
        }
        for (child, leaf) in children(dimension) {
            let path = vec![prefix.clone(), step.clone(), leaf];
            if child.has_tag_name((NS, "Turnover"))
                && child.attributes().len() == 0
                && let Some(field) = predefined_boolean(child, path.clone())
            {
                fields.push(field);
            } else if child.has_tag_name((NS, "AccountingFlags")) {
                predefined_account_flags(child, &path, fields);
            }
        }
    }
}

fn predefined_boolean(node: Node<'_, '_>, path: Vec<FieldStep>) -> Option<EditableField> {
    let value = node.text()?;
    (matches!(value, "0" | "1" | "true" | "false") && node.children().all(|node| node.is_text()))
        .then(|| EditableField {
            path,
            value: value.to_owned(),
            schema: ScalarSchema::Boolean,
            language: None,
        })
}

/// Each step includes the expanded XML name, including repeated siblings in collection values.
fn children<'a, 'input>(node: Node<'a, 'input>) -> Vec<(Node<'a, 'input>, FieldStep)> {
    let mut result: Vec<(Node<'_, '_>, FieldStep)> = Vec::new();
    for child in node.children().filter(Node::is_element) {
        let key = PropertyKey {
            namespace: child.tag_name().namespace().map(str::to_owned),
            name: child.tag_name().name().to_owned(),
        };
        let occurrence = result.iter().filter(|(_, step)| step.key == key).count();
        result.push((child, FieldStep { key, occurrence }));
    }
    result
}

fn validate_change(field: &EditableField, change: &PropertyChange) -> Result<(), EditError> {
    match (&field.schema, change) {
        (ScalarSchema::Types { domain, .. }, PropertyChange::Types { keys }) => {
            super::type_sets::validate(*domain, keys)?;
        }
        (ScalarSchema::References { domain, .. }, PropertyChange::References { values }) => {
            super::reference_lists::validate(domain, values)?;
        }
        (ScalarSchema::Value { domain, types, .. }, PropertyChange::Value { key, value }) => {
            super::value_schema::validate_change(*domain, types, key.as_ref(), value)?;
        }
        (
            ScalarSchema::Value { .. }
            | ScalarSchema::References { .. }
            | ScalarSchema::Types { .. },
            _,
        )
        | (
            _,
            PropertyChange::Value { .. }
            | PropertyChange::References { .. }
            | PropertyChange::Types { .. }
            | PropertyChange::AddChoiceLink { .. }
            | PropertyChange::RemoveChoiceLink { .. },
        ) => {
            return Err(EditError::InvalidValue);
        }
        (ScalarSchema::DataType { reference_only, .. }, PropertyChange::DataType { key }) => {
            if *reference_only && key.namespace.as_deref() != Some(super::types::CFG) {
                return Err(EditError::InvalidValue);
            }
        }
        (ScalarSchema::DataType { .. }, PropertyChange::Text { .. })
        | (_, PropertyChange::DataType { .. }) => return Err(EditError::InvalidValue),
        (schema, PropertyChange::Text { value }) => schema.validate(value)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismatch_preserves_the_compared_bytes_before_any_field_lookup() {
        let id = ObjectId::from_parts(None, "document", "Sale");
        let change = PropertyChange::Text {
            value: "private".into(),
        };
        for (input, digest) in [
            (
                "\u{feff}<a/>\r\n",
                "2f2e20fd9da88d93c748db85f605e52f73ecf5320639d496d5831e76591e8963",
            ),
            (
                "\u{feff}<a/>\n",
                "e41885dd7574ce55f70ed8bea61ba1ced33b0fd86f654c199d4c01f82cda5fcc",
            ),
            (
                "\u{feff}<b/>\r\n",
                "c85690f94733b84af119e6d7577d1aa7b762cfb9ec6df576a4eff168102fc635",
            ),
            (
                "<a/>\r\n",
                "a3ec3006fc6d55b53ad8440291b642bf29e5f173b1f79e6f11ab3b89d45103d5",
            ),
        ] {
            let document = EditingDocument {
                input,
                id: &id,
                parent: None,
                predefined: false,
                own_style_scalars: false,
                profile: EditingProfile::Base,
            };
            let error = document.update_detailed("stale", &[], &change).unwrap_err();
            assert!(matches!(&error, DocumentFailure::Diagnosed(
                PropertyDiagnostic::SourceSnapshotMismatch { actual }
            ) if actual == digest));
            assert!(matches!(EditError::from(error), EditError::Conflict));
            assert!(matches!(
                document.update_detailed(digest, &[], &change),
                Err(DocumentFailure::Other(EditError::UnsupportedValue))
            ));
        }
    }

    #[test]
    fn reference_only_rejection_does_not_claim_that_the_key_is_unknown() {
        let field = EditableField {
            path: vec![],
            value: String::new(),
            language: None,
            schema: ScalarSchema::DataType {
                key: PropertyKey {
                    namespace: Some(super::super::types::CFG.into()),
                    name: "DocumentRef.Sale".into(),
                },
                reference_only: true,
            },
        };
        let change = PropertyChange::DataType {
            key: PropertyKey {
                namespace: Some(schema::XS.into()),
                name: "boolean".into(),
            },
        };
        assert!(matches!(
            validate_change(&field, &change),
            Err(EditError::InvalidValue)
        ));
    }
}
