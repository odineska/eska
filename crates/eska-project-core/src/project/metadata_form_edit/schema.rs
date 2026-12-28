//! Discovery and validation use the inspector's property and event catalog.

use std::{collections::HashMap, path::PathBuf};

use roxmltree::Node;
use serde::Serialize;

use super::{FormEditError, FormTarget, appearance, document, invalid, operations};
use crate::project::{
    forms::{
        AuthoringProperty, AuthoringSource, ElementKind, FORM_NAMESPACE, PaletteEditor,
        PlatformPropertyValue, authoring_properties,
    },
    metadata_edit::snapshot,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId, PropertyKey},
    metadata_parser,
    metadata_workspace::XmlVersion,
};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormEditProperty {
    pub property: MetadataProperty,
    /// A candidate for semantic editing. Only the planner checks a particular request.
    pub writable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormEditNode {
    pub target: FormTarget,
    pub parent: Option<FormTarget>,
    pub kind: String,
    pub name: Option<String>,
    pub properties: Vec<FormEditProperty>,
    pub qualifiers: Vec<(PropertyKey, String)>,
    pub layout_child: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ungroup: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rename_attribute: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub table_parts: Vec<ElementKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_part: Option<ElementKind>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormElementKindSchema {
    pub kind: ElementKind,
    pub catalog: Vec<AuthoringProperty>,
    pub child_kinds: Vec<ElementKind>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormDefinitionSchema {
    pub kind: &'static str,
    pub catalog: Vec<AuthoringProperty>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormEditSchema {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choice_links: Vec<super::EditableFormChoiceLink>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choice_link_adds: Vec<super::choice_link::ChoiceLinkAdd>,
    pub additional_columns: bool,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub use_always_paths: std::collections::BTreeMap<String, bool>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub list_use_always_paths: std::collections::BTreeMap<String, bool>,
    pub form: ObjectId,
    pub path: PathBuf,
    pub snapshot: String,
    pub writable: bool,
    pub nodes: Vec<FormEditNode>,
    pub element_kinds: Vec<FormElementKindSchema>,
    pub definition_kinds: Vec<FormDefinitionSchema>,
    pub conditional_appearance: Option<appearance::AppearanceSchema>,
    pub dynamic_list_appearance: Vec<appearance::ListAppearanceSchema>,
}

/// An exact kind from the existing element or definition palettes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormNodeKind {
    Element(ElementKind),
    Attribute,
    Column,
    Command,
    Parameter,
}

impl FormNodeKind {
    pub fn all() -> impl Iterator<Item = Self> {
        ElementKind::ALL.iter().copied().map(Self::Element).chain([
            Self::Attribute,
            Self::Column,
            Self::Command,
            Self::Parameter,
        ])
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Element(kind) => kind.xml_name(),
            Self::Attribute => "Attribute",
            Self::Column => "Column",
            Self::Command => "Command",
            Self::Parameter => "Parameter",
        }
    }

    fn catalog(self) -> Vec<AuthoringProperty> {
        match self {
            Self::Element(kind) => authoring_properties(kind),
            _ => definition_catalog(self.as_str()),
        }
    }
}

impl std::str::FromStr for FormNodeKind {
    type Err = FormEditError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::all()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| invalid("nodeKind", "unsupported_kind"))
    }
}

impl Serialize for FormNodeKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for FormNodeKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = <String as serde::Deserialize>::deserialize(deserializer)?;
        value
            .parse()
            .map_err(|_| serde::de::Error::custom("invalid nodeKind"))
    }
}

/// Exactly one selector; no instance is fabricated when choosing a kind.
#[derive(Clone, Debug)]
pub enum FormPropertiesSelector {
    Target(FormTarget),
    NodeKind(FormNodeKind),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormPropertiesSchema {
    pub form: ObjectId,
    pub path: PathBuf,
    pub snapshot: String,
    pub writable: bool,
    pub node_kind: FormNodeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<FormEditNode>,
    pub catalog: Vec<AuthoringProperty>,
}

/// Form identity and source state for a catalog scoped to one declared metadata owner.
#[derive(Debug)]
pub struct FormTypesSchema {
    pub form: ObjectId,
    pub path: PathBuf,
    pub snapshot: String,
    pub writable: bool,
    pub type_owner_id: ObjectId,
    pub choices: Vec<super::FormTypeOptionView<'static>>,
}

/// Validate the same payload invariants as full inspection without constructing its palettes.
pub fn inspect_type_context(input: &str) -> Result<XmlVersion, FormEditError> {
    let parsed = crate::project::forms::parse_payload(input)?;
    document::validate_document(&parsed)?;
    Ok(XmlVersion::observed(
        parsed.root_element().attribute("version"),
    ))
}

/// Read one palette and optionally one complete node from one checked payload.
///
/// # Errors
/// Preserves full inspection's structural guards and rejects missing targets.
pub fn inspect_properties_with_version(
    form: &ObjectId,
    path: PathBuf,
    input: &str,
    writable: bool,
    selector: &FormPropertiesSelector,
) -> Result<(FormPropertiesSchema, XmlVersion), FormEditError> {
    let document = crate::project::forms::parse_payload(input)?;
    document::validate_document(&document)?;
    let version = XmlVersion::observed(document.root_element().attribute("version"));
    let (node_kind, node, catalog) = match selector {
        FormPropertiesSelector::Target(target) => {
            let node = document::target(&document, target)?;
            let unsupported = || invalid("target", "unsupported_kind");
            if document::target_of(node).as_ref() != Some(target) {
                return Err(unsupported());
            }
            let kind = match target {
                FormTarget::Root {} => {
                    if document::element(node) != Some(ElementKind::Form) {
                        return Err(unsupported());
                    }
                    FormNodeKind::Element(ElementKind::Form)
                }
                FormTarget::Element { .. } => {
                    let kind = document::element(node)
                        .filter(|kind| *kind != ElementKind::Form)
                        .ok_or_else(unsupported)?;
                    FormNodeKind::Element(kind)
                }
                FormTarget::Attribute { .. }
                | FormTarget::Command { .. }
                | FormTarget::Parameter { .. } => {
                    if document::is_element(node)
                        || node.tag_name().namespace() != Some(FORM_NAMESPACE)
                    {
                        return Err(unsupported());
                    }
                    match (target, node.tag_name().name()) {
                        (FormTarget::Attribute { .. }, "Attribute") => FormNodeKind::Attribute,
                        (FormTarget::Attribute { .. }, "Column") => FormNodeKind::Column,
                        (FormTarget::Command { .. }, "Command") => FormNodeKind::Command,
                        (FormTarget::Parameter { .. }, "Parameter") => FormNodeKind::Parameter,
                        _ => return Err(unsupported()),
                    }
                }
            };
            let catalog = kind.catalog();
            let node = edit_node(node, target.clone(), &catalog, writable);
            (kind, Some(node), catalog)
        }
        FormPropertiesSelector::NodeKind(kind) => (*kind, None, kind.catalog()),
    };
    Ok((
        FormPropertiesSchema {
            form: form.clone(),
            path,
            snapshot: snapshot(input),
            writable,
            node_kind,
            node,
            catalog,
        },
        version,
    ))
}

/// Mutable parts of the schema derived from the exact bytes in a checked plan.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormDraftSchema {
    pub nodes: Vec<FormEditNode>,
    pub conditional_appearance: Option<appearance::AppearanceSchema>,
    pub dynamic_list_appearance: Vec<appearance::ListAppearanceSchema>,
}

/// Inspect exactly one managed-form payload, including existing properties unknown to the palette.
///
/// # Errors
/// Rejects ambiguous identities or borrowed forms that cannot be edited as a standalone tree.
pub fn inspect(
    form: &ObjectId,
    path: PathBuf,
    input: &str,
    writable: bool,
) -> Result<FormEditSchema, FormEditError> {
    inspect_with_version(form, path, input, writable).map(|(schema, _)| schema)
}

#[cfg(test)]
thread_local! {
    pub(crate) static FULL_FORM_SCHEMAS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn inspect_with_version(
    form: &ObjectId,
    path: PathBuf,
    input: &str,
    writable: bool,
) -> Result<(FormEditSchema, XmlVersion), FormEditError> {
    #[cfg(test)]
    FULL_FORM_SCHEMAS.set(FULL_FORM_SCHEMAS.get() + 1);
    let (draft, version) = {
        let document = crate::project::forms::parse_payload(input)?;
        document::validate_document(&document)?;
        let version = XmlVersion::observed(document.root_element().attribute("version"));
        (draft_schema(&document, writable), version)
    };
    let FormDraftSchema {
        nodes,
        conditional_appearance,
        dynamic_list_appearance,
    } = draft;
    let schema = FormEditSchema {
        choice_links: Vec::new(),
        choice_link_adds: Vec::new(),
        additional_columns: true,
        use_always_paths: std::collections::BTreeMap::new(),
        list_use_always_paths: std::collections::BTreeMap::new(),
        form: form.clone(),
        path,
        snapshot: snapshot(input),
        writable,
        nodes,
        element_kinds: ElementKind::ALL
            .iter()
            .copied()
            .map(|kind| FormElementKindSchema {
                kind,
                catalog: authoring_properties(kind),
                child_kinds: child_kinds(kind),
            })
            .collect(),
        conditional_appearance,
        dynamic_list_appearance,
        definition_kinds: ["Attribute", "Column", "Command", "Parameter"]
            .into_iter()
            .map(|kind| FormDefinitionSchema {
                kind,
                catalog: definition_catalog(kind),
            })
            .collect(),
    };
    Ok((schema, version))
}

/// Inspect the result of a validated form-edit plan.
///
/// # Errors
/// Returns a malformed XML error if its input is not parseable.
pub fn inspect_draft(input: &str, writable: bool) -> Result<FormDraftSchema, FormEditError> {
    let document = document::xml(input)?;
    Ok(draft_schema(&document, writable))
}

fn draft_schema(document: &roxmltree::Document<'_>, writable: bool) -> FormDraftSchema {
    // Resolve the palette once per kind, even for tables with many identical columns.
    let mut catalogs = HashMap::new();
    let nodes = document
        .root_element()
        .descendants()
        .filter_map(|node| {
            let target = document::target_of(node)?;
            let tag = node.tag_name();
            let fields = catalogs
                .entry((tag.namespace(), tag.name(), document::is_element(node)))
                .or_insert_with(|| catalog(node));
            Some(edit_node(node, target, fields, writable))
        })
        .collect();
    FormDraftSchema {
        nodes,
        conditional_appearance: appearance::inspect(document.root_element()),
        dynamic_list_appearance: appearance::inspect_lists(document.root_element()),
    }
}

fn edit_node(
    node: Node<'_, '_>,
    target: FormTarget,
    fields: &[AuthoringProperty],
    writable: bool,
) -> FormEditNode {
    let properties = existing_properties(node, fields, writable);
    FormEditNode {
        rename_attribute: writable && operations::can_rename_attribute(node),
        ungroup: writable && operations::can_ungroup(node),
        table_parts: if writable {
            operations::missing_table_parts(node)
        } else {
            Vec::new()
        },
        table_part: writable.then(|| operations::table_part(node)).flatten(),
        layout_child: node.parent().is_some_and(|parent| {
            parent.has_tag_name((FORM_NAMESPACE, "ChildItems")) && document::element(node).is_some()
        }),
        qualifiers: node
            .attributes()
            .filter(|attr| attr.namespace().is_none() && !matches!(attr.name(), "id" | "name"))
            .map(|attr| {
                (
                    PropertyKey {
                        namespace: None,
                        name: attr.name().to_owned(),
                    },
                    attr.value().to_owned(),
                )
            })
            .collect(),
        target,
        parent: node.ancestors().skip(1).find_map(document::target_of),
        kind: node.tag_name().name().to_owned(),
        name: node.attribute("name").map(str::to_owned),
        properties,
    }
}

fn existing_properties(
    owner: Node<'_, '_>,
    fields: &[AuthoringProperty],
    writable: bool,
) -> Vec<FormEditProperty> {
    let mut properties: Vec<FormEditProperty> = Vec::new();
    let mut seen = HashMap::new();
    for node in owner.children().filter(Node::is_element) {
        let tag = node.tag_name();
        if document::is_element(node)
            || tag.namespace() == Some(FORM_NAMESPACE)
                && structural(tag.name())
                && tag.name() != "Events"
        {
            continue;
        }
        let property = metadata_parser::values::property(node, &mut Vec::new());
        let reason =
            if let Some(index) = seen.insert((tag.namespace(), tag.name()), properties.len()) {
                properties[index].writable = false;
                properties[index].reason = Some("duplicate_property");
                Some("duplicate_property")
            } else if structural_property(owner, &property.key) {
                Some("structural_property")
            } else if !fields
                .iter()
                .any(|field| matches_property(field, &property.key, true))
            {
                Some("unverified_property")
            } else if !supported_value(&property.value)
                || node.has_tag_name((FORM_NAMESPACE, "Type"))
                    && defines_data_type(owner)
                    && super::types::validate(node).is_err()
            {
                Some("unsupported_value")
            } else {
                None
            };
        properties.push(FormEditProperty {
            property,
            writable: writable && reason.is_none(),
            reason,
        });
    }
    properties
}

/// Both drag targets and the semantic move planner follow the same parent/child rules.
#[must_use]
pub fn child_kinds(kind: ElementKind) -> Vec<ElementKind> {
    ElementKind::ALL
        .iter()
        .copied()
        .filter(|child| {
            *child != ElementKind::Form && operations::layout_kind(kind, *child).is_ok()
        })
        .collect()
}

pub(super) fn catalog(node: Node<'_, '_>) -> Vec<AuthoringProperty> {
    if document::is_element(node) {
        document::element(node).map_or_else(Vec::new, authoring_properties)
    } else {
        definition_catalog(node.tag_name().name())
    }
}

pub(super) fn defines_data_type(node: Node<'_, '_>) -> bool {
    node.tag_name().namespace() == Some(FORM_NAMESPACE)
        && matches!(node.tag_name().name(), "Attribute" | "Column" | "Parameter")
}

pub(super) fn definition_catalog(kind: &str) -> Vec<AuthoringProperty> {
    use PaletteEditor::{Boolean, Dialog, Event, Localized, Number, Picture, Shortcut, Text};
    let settings: &[(&str, PaletteEditor)] = match kind {
        "Attribute" | "Column" => &[
            ("Type", Dialog),
            ("Title", Localized),
            ("MainAttribute", Boolean),
            ("SavedData", Boolean),
            ("Save", Dialog),
            ("UseAlways", Dialog),
            ("FillCheck", Boolean),
            ("Settings", Dialog),
            ("FunctionalOptions", Dialog),
        ],
        "Command" => &[
            ("Title", Localized),
            ("Action", Event),
            ("ToolTip", Localized),
            ("CurrentRowUse", Text),
            ("Picture", Picture),
            ("Representation", Text),
            ("ModifiesSavedData", Boolean),
            ("Shortcut", Shortcut),
            ("AssociatedTableElementId", Number),
            ("FunctionalOptions", Dialog),
        ],
        "Parameter" => &[("Type", Dialog), ("KeyParameter", Boolean)],
        _ => &[],
    };
    settings
        .iter()
        .map(|(name, editor)| AuthoringProperty {
            id: name,
            name,
            source: AuthoringSource::Property,
            editor: *editor,
            default: PlatformPropertyValue::Unknown,
            values: Vec::new(),
            category: if matches!(editor, PaletteEditor::Event) {
                crate::project::forms::PaletteCategory::Events
            } else {
                crate::project::forms::PaletteCategory::Main
            },
            enum_captions: &[],
        })
        .collect()
}

pub(super) fn structural(name: &str) -> bool {
    matches!(
        name,
        "ChildItems"
            | "Attributes"
            | "Commands"
            | "Parameters"
            | "BaseForm"
            | "Columns"
            | "Events"
            | "ConditionalAppearance"
    )
}

fn matches_property(field: &AuthoringProperty, key: &PropertyKey, existing_child: bool) -> bool {
    // A qualifier edits an attribute. It cannot authorize a same-named XML child.
    key.namespace.as_deref() == Some(FORM_NAMESPACE)
        && field.name == key.name
        && (field.source == AuthoringSource::Property
            || !existing_child && field.source == AuthoringSource::Qualifier)
}

/// Only an absent, undeclared key yields `None`. Resetting it remains a no-op.
pub(super) fn property_definition(
    node: Node<'_, '_>,
    key: &PropertyKey,
    existing_child: bool,
) -> Result<Option<AuthoringProperty>, FormEditError> {
    if structural_property(node, key) {
        return Err(invalid("property", "structural_property"));
    }
    let definition = catalog(node)
        .into_iter()
        .find(|field| matches_property(field, key, existing_child));
    if definition.is_none() && existing_child {
        return Err(invalid("property", "unverified_property"));
    }
    Ok(definition)
}

/// Element subtrees have identities and incoming references; only structural operations may remove them.
fn structural_property(node: Node<'_, '_>, key: &PropertyKey) -> bool {
    key.namespace.as_deref() == Some(FORM_NAMESPACE)
        && (structural(&key.name)
            || key.name != "Type"
                && ElementKind::from_xml_name(&key.name).is_some()
                && document::element(node).is_some())
}

pub(super) fn validate_value(
    definition: &AuthoringProperty,
    value: &MetadataValue,
) -> Result<(), FormEditError> {
    if !supported_value(value) {
        return Err(invalid("property", "unsupported_value"));
    }
    if definition.name == "CommandSet" {
        let valid = match value {
            MetadataValue::Text(text) => text.is_empty(),
            MetadataValue::Record(fields) => {
                let mut commands = std::collections::HashSet::new();
                fields.iter().all(|field| {
                    field.key.namespace.as_deref() == Some(FORM_NAMESPACE)
                        && matches!(field.key.name.as_str(), "IncludedCommand" | "ExcludedCommand")
                        && field.qualifiers.is_empty()
                        && matches!(&field.value, MetadataValue::Text(text) if crate::project::metadata_rename::validate_name(text).is_ok() && commands.insert(text.as_str()))
                })
            }
            _ => false,
        };
        if !valid {
            return Err(invalid("property", "invalid_command_set"));
        }
    }
    match definition.editor {
        PaletteEditor::Boolean if !matches!(value, MetadataValue::Text(text) if matches!(text.as_str(), "true" | "false" | "1" | "0")) => {
            Err(invalid("property", "invalid_boolean"))
        }
        PaletteEditor::Number if !matches!(value, MetadataValue::Text(text) if text.parse::<f64>().is_ok_and(f64::is_finite)) => {
            Err(invalid("property", "invalid_number"))
        }
        PaletteEditor::Enum
            if !definition.values.is_empty()
                && !matches!(value, MetadataValue::Text(text) if definition.values.contains(&text.as_str())) =>
        {
            Err(invalid("property", "invalid_enum"))
        }
        PaletteEditor::Event if !matches!(value, MetadataValue::Text(text) if text.is_empty() || crate::project::metadata_rename::validate_name(text).is_ok()) => {
            Err(invalid("property", "invalid_handler"))
        }
        _ => Ok(()),
    }
}

fn supported_value(value: &MetadataValue) -> bool {
    match value {
        MetadataValue::Unsupported(_) => false,
        MetadataValue::Record(properties) => properties
            .iter()
            .all(|property| supported_value(&property.value)),
        _ => true,
    }
}
