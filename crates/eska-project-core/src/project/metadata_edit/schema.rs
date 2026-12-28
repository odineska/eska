//! Reviewed Designer writer mappings over the installed EDT property model.

use roxmltree::Node;
use serde::{Serialize, Serializer};

use super::{EditError, EditingProfile, catalog};
use crate::project::metadata_model::{ObjectId, PropertyKey};

pub(super) const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
pub(super) const CORE: &str = "http://v8.1c.ru/8.1/data/core";
pub(super) const XS: &str = "http://www.w3.org/2001/XMLSchema";
pub(super) const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
pub(super) const APP: &str = "http://v8.1c.ru/8.2/managed-application/core";
pub(super) const READABLE: &str = "http://v8.1c.ru/8.3/xcf/readable";

/// Text domains document context-specific validation without changing the scalar edit operation.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TextDomain {
    ChoiceParameterName,
    CommandGroup,
    ExternalDataPhysicalName,
    ExternalFunctionExpression,
    PaletteRgb,
    StyleRgb,
    StyleFontHeight,
}

/// Broad parameter values fetch project-specific reference types only when a selector is opened.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ValueDomain {
    ChoiceParameter,
}

/// An editor is emitted only when the property's source shape and domain are known.
#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ScalarSchema {
    Text {
        #[serde(skip_serializing_if = "Option::is_none")]
        domain: Option<TextDomain>,
    },
    Boolean,
    Integer {
        min: i64,
        max: i64,
    },
    UnsignedInteger {
        #[serde(serialize_with = "integer_string")]
        min: u64,
        #[serde(serialize_with = "integer_string")]
        max: u64,
    },
    Decimal {
        nullable: bool,
    },
    Enum {
        domain: String,
        values: Vec<String>,
    },
    DataType {
        key: PropertyKey,
        reference_only: bool,
    },
    Types {
        domain: super::type_sets::TypeDomain,
        keys: Vec<PropertyKey>,
    },
    Reference {
        domain: String,
        nullable: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        reference_type: Option<PropertyKey>,
    },
    References {
        domain: String,
        values: Vec<String>,
    },
    Value {
        #[serde(skip_serializing_if = "Option::is_none")]
        domain: Option<ValueDomain>,
        key: Option<PropertyKey>,
        types: Vec<super::EditableValueType>,
    },
}

impl ScalarSchema {
    /// Lexical forms accepted by the scalar writer, including in object creation requests.
    pub const BOOLEAN_VALUES: &[&str] = &["true", "false", "1", "0"];

    /// Validate a submitted scalar independently of the UI controls.
    pub(super) fn validate(&self, value: &str) -> Result<(), EditError> {
        if value.len() > 1_048_576 {
            return Err(EditError::InvalidValue);
        }
        let valid = match self {
            Self::Text { domain: None } => true,
            Self::Text {
                domain: Some(TextDomain::ChoiceParameterName),
            } => super::choice_links::valid_name(value),
            Self::Text {
                domain: Some(TextDomain::CommandGroup),
            } => super::references::command_group(value),
            Self::Text {
                domain: Some(TextDomain::ExternalDataPhysicalName),
            } => !value.trim().is_empty() && !value.chars().any(char::is_control),
            Self::Text {
                domain: Some(TextDomain::ExternalFunctionExpression),
            } => !value.trim().is_empty(),
            Self::Text {
                domain: Some(TextDomain::PaletteRgb | TextDomain::StyleRgb),
            } => valid_rgb(value),
            Self::Text {
                domain: Some(TextDomain::StyleFontHeight),
            } => super::style_font_height::canonical(value).is_some(),
            Self::Boolean => Self::BOOLEAN_VALUES.contains(&value),
            Self::Integer { min, max } => value
                .parse::<i64>()
                .is_ok_and(|number| (*min..=*max).contains(&number)),
            Self::UnsignedInteger { min, max } => value
                .parse::<u64>()
                .is_ok_and(|number| (*min..=*max).contains(&number)),
            Self::Decimal { nullable } => (*nullable && value.is_empty()) || decimal(value),
            Self::Enum { values, .. } => values.iter().any(|candidate| candidate == value),
            Self::DataType { .. }
            | Self::Types { .. }
            | Self::Value { .. }
            | Self::References { .. } => false,
            Self::Reference {
                domain, nullable, ..
            } => {
                (*nullable && value.is_empty())
                    || (matches!(
                        domain.as_str(),
                        super::choice_fields::DOMAIN | super::type_links::DOMAIN
                    ) && super::choice_fields::valid_path(value))
                    || super::references::parts(value)
                        .is_some_and(|parts| super::references::accepts(domain, &parts))
            }
        };
        valid.then_some(()).ok_or(EditError::InvalidValue)
    }
}

fn palette_rgb_schema(node: Node<'_, '_>) -> Option<ScalarSchema> {
    let properties = node.parent_element()?;
    let owner = properties.parent_element()?;
    let root = owner.parent_element()?;
    (node.has_tag_name((MD, "Color"))
        && properties.has_tag_name((MD, "Properties"))
        && owner.has_tag_name((MD, "PaletteColor"))
        && root.has_tag_name((MD, "MetaDataObject"))
        && matches!(root.attribute("version"), Some("2.21" | "2.22"))
        && node.attributes().len() == 0
        && node.text().is_some_and(valid_rgb)
        && !node.children().any(|child| child.is_pi()))
    .then_some(ScalarSchema::Text {
        domain: Some(TextDomain::PaletteRgb),
    })
}

/// A native XML 2.20 style value is a typed color, not a generic Value or a palette reference.
pub(in crate::project) fn style_rgb_schema(node: Node<'_, '_>) -> Option<ScalarSchema> {
    let properties = node.parent_element()?;
    let owner = properties.parent_element()?;
    let root = owner.parent_element()?;
    let single = |name| {
        let mut fields = properties
            .children()
            .filter(|child| child.has_tag_name((MD, name)));
        fields.next().filter(|_| fields.next().is_none())
    };
    let kind = single("Type")?;
    let (prefix, local) = node.attribute((XSI, "type"))?.split_once(':')?;
    (node == single("Value")?
        && properties.has_tag_name((MD, "Properties"))
        && owner.has_tag_name((MD, "StyleItem"))
        && root.has_tag_name((MD, "MetaDataObject"))
        && root.attribute("version") == Some("2.20")
        && kind.attributes().len() == 0
        && kind.text() == Some("Color")
        && kind.children().all(|child| child.is_text())
        && node.attributes().len() == 1
        && local == "Color"
        && node.lookup_namespace_uri(Some(prefix)) == Some("http://v8.1c.ru/8.1/data/ui")
        && node.children().count() == 1
        && node.text().is_some_and(valid_rgb))
    .then_some(ScalarSchema::Text {
        domain: Some(TextDomain::StyleRgb),
    })
}

fn valid_rgb(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// Bounds exceed JavaScript's exact number range and must cross JSON as decimal strings.
fn integer_string<S: Serializer>(
    value: impl std::fmt::Display,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_str(&value)
}

/// XML Schema decimal has neither exponent notation nor non-finite floating point values.
pub(super) fn decimal(value: &str) -> bool {
    let unsigned = value.strip_prefix(['+', '-']).unwrap_or(value);
    let mut digits = 0;
    let mut dots = 0;
    for byte in unsigned.bytes() {
        match byte {
            b'0'..=b'9' => digits += 1,
            b'.' => dots += 1,
            _ => return false,
        }
    }
    digits > 0 && dots <= 1
}

/// Type migration is unverified. Both the type-set editor and scalar traversal must skip it.
pub(super) fn read_only_accumulation_property(class: &str, property: &str) -> bool {
    match class {
        "AccumulationRegisterAttribute" => property == "Type",
        "AccumulationRegisterResource" | "AccumulationRegisterDimension" => matches!(
            property,
            "Type" | "Indexing" | "FillChecking" | "DenyIncompleteValues" | "UseInTotals"
        ),
        _ => false,
    }
}

/// The XML tag of inline objects is less specific than their metadata class.
pub(super) fn object_class(id: &ObjectId) -> String {
    let kinds: Vec<_> = id
        .as_str()
        .split('/')
        .filter_map(|part| part.split_once(':').map(|pair| pair.0))
        .collect();
    let current = kinds.last().copied().unwrap_or_default();
    let parent = kinds.iter().rev().nth(1).copied().unwrap_or_default();
    let prefix = if parent == "external-data-cube" && matches!(current, "dimension" | "resource") {
        ""
    } else if parent == "tabular-section" && current == "attribute" {
        "tabular-section"
    } else if matches!(
        current,
        "attribute" | "dimension" | "resource" | "form" | "command" | "tabular-section"
    ) {
        parent
    } else {
        ""
    };
    if prefix.is_empty()
        && let Some(kind) = crate::project::metadata_model::MetadataKind::ALL
            .iter()
            .find(|kind| kind.as_str() == current)
    {
        return kind.designer_tag().to_owned();
    }
    [prefix, current]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(class_part)
        .collect()
}

/// Match acronym spellings used by the installed model instead of lowercasing XML names.
fn class_part(kind: &str) -> String {
    kind.split('-')
        .map(|part| match part {
            "http" => "HTTP".to_owned(),
            "ws" => "WS".to_owned(),
            "xdto" => "XDTO".to_owned(),
            other => {
                let mut chars = other.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(chars).collect()
                })
            }
        })
        .collect()
}

/// Return the model's declared type only in a matching writer namespace and property position.
pub(super) fn field_type(
    class: &str,
    node: Node<'_, '_>,
    top: bool,
    profile: EditingProfile,
) -> Option<&'static str> {
    let tag = node.tag_name();
    if top && class == "Table" && node.has_tag_name((MD, super::external_hierarchy::ROOT_MARKER)) {
        return None; // The table editor derives the marker type from its bound key.
    }
    if top
        && class == "Table"
        && tag.namespace() == Some(MD)
        && EXTERNAL_TABLE_SCALARS.contains(&tag.name())
    {
        let properties = node.parent_element()?;
        return external_table_scalar(tag.name(), properties)
            .filter(|_| unique_table_property(properties, tag.name()) == Some(node))
            .map(|_| {
                if tag.name() == "ParentField" {
                    super::external_hierarchy::PARENT_DOMAIN
                } else {
                    super::references::EXTERNAL_TABLE_FIELD
                }
            });
    }
    let field = catalog::field(class, tag.namespace().unwrap_or_default(), tag.name())?;
    ((!top || field.property)
        && (profile.modern() || field.since == "8.3.27" || class.starts_with("Queue")))
    .then_some(field.model_type)
}

pub(super) const EXTERNAL_TABLE_SCALARS: &[&str] =
    &["PresentationField", "DataVersionField", "ParentField"];

fn unique_table_property<'a, 'input>(
    properties: Node<'a, 'input>,
    property: &str,
) -> Option<Node<'a, 'input>> {
    let mut fields = properties
        .children()
        .filter(|n| n.has_tag_name((MD, property)));
    let field = fields.next()?;
    (fields.next().is_none()
        && field.attributes().len() == 0
        && field.children().all(|n| n.is_text()))
    .then_some(field)
}

fn table_property<'a>(properties: Node<'a, '_>, property: &str) -> Option<&'a str> {
    unique_table_property(properties, property)?.text()
}

pub(super) fn object_data_table(properties: Node<'_, '_>) -> bool {
    properties.has_tag_name((MD, "Properties"))
        && properties
            .parent_element()
            .is_some_and(|owner| owner.has_tag_name((MD, "Table")))
        && table_property(properties, "TableDataType") == Some("ObjectData")
}

pub(super) fn external_table_scalar(
    property: &str,
    properties: Node<'_, '_>,
) -> Option<ScalarSchema> {
    let active = object_data_table(properties)
        && match property {
            "PresentationField" | "ParentField" => true,
            "DataVersionField" => {
                matches!(table_property(properties, "ReadOnly"), Some("false" | "0"))
            }
            _ => false,
        };
    active.then(|| ScalarSchema::Reference {
        domain: (if property == "ParentField" {
            super::external_hierarchy::PARENT_DOMAIN
        } else {
            super::references::EXTERNAL_TABLE_FIELD
        })
        .to_owned(),
        nullable: true,
        reference_type: None,
    })
}

/// Creation selectors consult the exact same catalog and special domain rules as existing fields.
pub fn initial_field(
    kind: crate::project::metadata_model::MetadataKind,
    property: &str,
) -> Option<ScalarSchema> {
    let owner = kind.designer_tag();
    let input = format!(
        "<MetaDataObject xmlns='{MD}'><{owner}><Properties><{property}/></Properties></{owner}></MetaDataObject>"
    );
    let document = roxmltree::Document::parse(&input).ok()?;
    let node = document
        .descendants()
        .find(|node| node.has_tag_name((MD, property)))?;
    scalar(
        node,
        Some(field_type(owner, node, true, EditingProfile::Base)?),
        EditingProfile::Base,
    )
}

/// Read-only identities and payload format switches cannot be changed as scalar properties.
pub(super) fn protected(name: &str) -> bool {
    matches!(
        name,
        "Name"
            | "Id"
            | "LastId"
            | "TypeCode"
            | "LinkItem"
            | "Uuid"
            | "ObjectBelonging"
            | "ExtendedConfigurationObject"
            | "ConfigurationExtensionPurpose"
            | "TemplateType"
            | "FormType"
            | "TableType"
            | "TableDataType"
            | "ReturnValue"
            | "LanguageCode"
    )
}

/// Use semantic annotations only from their actual namespace binding.
fn text_domain(node: Node<'_, '_>, model_type: &str) -> Option<TextDomain> {
    if model_type == "CommandGroup" && node.has_tag_name((MD, "Group")) {
        return Some(TextDomain::CommandGroup);
    }
    (model_type == "EString"
        && node.has_tag_name((MD, "NameInDataSource"))
        && node
            .parent_element()
            .and_then(|properties| properties.parent_element())
            .is_some_and(|owner| {
                owner.tag_name().namespace() == Some(MD)
                    && (matches!(
                        owner.tag_name().name(),
                        "Table" | "Field" | "Cube" | "DimensionTable"
                    ) || owner.has_tag_name((MD, "Resource"))
                        && owner.parent_element().is_some_and(|children| {
                            children.has_tag_name((MD, "ChildObjects"))
                                && children
                                    .parent_element()
                                    .is_some_and(|cube| cube.has_tag_name((MD, "Cube")))
                        }))
            }))
    .then_some(TextDomain::ExternalDataPhysicalName)
}

fn external_expression(node: Node<'_, '_>) -> Option<ScalarSchema> {
    let properties = node.parent_element()?;
    (properties.has_tag_name((MD, "Properties"))
        && properties.parent_element().is_some_and(|owner| {
            owner.has_tag_name((MD, "Function"))
                || owner.has_tag_name((MD, "Table"))
                    && super::super::metadata_objects::external_table_binding(properties)
                        == Some("ExpressionInDataSource")
        }))
    .then_some(ScalarSchema::Text {
        domain: Some(TextDomain::ExternalFunctionExpression),
    })
}

fn inactive_table_name(node: Node<'_, '_>) -> bool {
    node.has_tag_name((MD, "NameInDataSource"))
        && node.parent_element().is_some_and(|properties| {
            properties
                .parent_element()
                .is_some_and(|owner| owner.has_tag_name((MD, "Table")))
                && super::super::metadata_objects::external_table_binding(properties)
                    != Some("NameInDataSource")
        })
}

pub(super) fn scalar(
    node: Node<'_, '_>,
    model_type: Option<&str>,
    profile: EditingProfile,
) -> Option<ScalarSchema> {
    let model_type = model_type?;
    if super::lengths::inherited_from_numerator(node)
        || super::hierarchy::read_only_reason(node).is_some()
        || super::ext_dimensions::read_only_reason(node).is_some()
    {
        return None;
    }
    if model_type == "Value" && super::choice_parameters::is_value(node) {
        return super::choice_parameters::schema(node);
    }
    if model_type == "Value" && super::values::number_bound(node) {
        return Some(ScalarSchema::Decimal { nullable: true });
    }
    if model_type == "Value" && node.tag_name().name() == "FillValue" {
        return super::value_schema::schema(node);
    }
    if node.children().any(|child| child.is_element())
        || node
            .attribute((XSI, "nil"))
            .is_some_and(|value| matches!(value, "true" | "1"))
    {
        return None;
    }
    if super::choice_links::is_name(node) {
        return (node.attributes().len() == 0).then_some(ScalarSchema::Text {
            domain: Some(TextDomain::ChoiceParameterName),
        });
    }
    if node.has_tag_name((MD, "ExpressionInDataSource")) {
        return external_expression(node);
    }
    if inactive_table_name(node) {
        return None;
    }
    if let Some(domain) = text_domain(node, model_type) {
        return Some(ScalarSchema::Text {
            domain: Some(domain),
        });
    }
    if model_type == "MdObject"
        && node.has_tag_name((MD, "Location"))
        && node
            .parent_element()
            .and_then(|parent| parent.parent_element())
            .is_some_and(|owner| owner.has_tag_name((MD, "FunctionalOption")))
    {
        return Some(ScalarSchema::Reference {
            domain: "FunctionalOptionLocation".to_owned(),
            nullable: false,
            reference_type: None,
        });
    }
    if model_type == super::choice_fields::DOMAIN && super::choice_fields::is_path(node) {
        return Some(ScalarSchema::Reference {
            domain: model_type.to_owned(),
            nullable: false,
            reference_type: None,
        });
    }
    // These Role-valued fields serialize a list wrapper even when it is empty.
    if model_type == "Role"
        && node.tag_name().namespace() == Some(MD)
        && matches!(
            node.tag_name().name(),
            "DefaultRoles" | "StandaloneConfigurationRestrictionRoles"
        )
    {
        return None;
    }
    if super::references::target(model_type).is_some() {
        if node.attribute((XSI, "type")).is_some_and(|annotation| {
            let (prefix, name) = annotation
                .split_once(':')
                .map_or((None, annotation), |(prefix, name)| (Some(prefix), name));
            name != "MDObjectRef" || node.lookup_namespace_uri(prefix) != Some(READABLE)
        }) {
            return None;
        }
        return Some(ScalarSchema::Reference {
            domain: model_type.to_owned(),
            nullable: !node.has_tag_name((READABLE, "Item")),
            reference_type: if model_type == "BasicForm" && node.tag_name().name() == "ChoiceForm" {
                choice_form_type(node)
            } else {
                None
            },
        });
    }
    if node.attribute((XSI, "type")).is_some() {
        return annotated_scalar(node, model_type);
    }
    match model_type {
        "Color" => return palette_rgb_schema(node),
        "ELong" => return session_age(node),
        _ => {}
    }
    let mut result = schema(model_type, profile)?;
    if let ScalarSchema::Integer { min, max } = &mut result {
        (*min, *max) = integer_bounds(node)?;
    }
    Some(result)
}

fn integer_bounds(node: Node<'_, '_>) -> Option<(i64, i64)> {
    match (
        node.tag_name().namespace(),
        node.parent().map(|parent| parent.tag_name().name()),
        node.tag_name().name(),
    ) {
        (Some(CORE), Some("NumberQualifiers"), "Digits") => Some((
            sibling_number(node, "FractionDigits").unwrap_or(0).max(1),
            38,
        )),
        (Some(CORE), Some("NumberQualifiers"), "FractionDigits") => {
            Some((0, sibling_number(node, "Digits")?))
        }
        (Some(CORE), Some("StringQualifiers"), "Length") => Some((0, i64::from(i32::MAX))),
        (Some(CORE), Some("BinaryDataQualifiers"), "Length") => Some((0, 4_294_967_292)),
        (Some(MD), Some("Properties"), name) => metadata_integer(node, name),
        _ => None,
    }
}

/// Value annotations select only supported XML Schema primitives in their bound namespace.
fn annotated_scalar(node: Node<'_, '_>, model_type: &str) -> Option<ScalarSchema> {
    let annotation = node.attribute((XSI, "type"))?;
    if model_type != "Value" {
        return None;
    }
    let (prefix, name) = annotation
        .split_once(':')
        .map_or((None, annotation), |(prefix, name)| (Some(prefix), name));
    if node.lookup_namespace_uri(prefix) != Some(XS) {
        return None;
    }
    match name {
        "string" => Some(ScalarSchema::Text { domain: None }),
        "boolean" => Some(ScalarSchema::Boolean),
        "int" => Some(ScalarSchema::Integer {
            min: i64::from(i32::MIN),
            max: i64::from(i32::MAX),
        }),
        "decimal" => Some(ScalarSchema::Decimal { nullable: false }),
        _ => None,
    }
}

/// Designer uses unsigned 64-bit seconds for these two properties, unlike EDT's signed `ELong`.
fn session_age(node: Node<'_, '_>) -> Option<ScalarSchema> {
    let properties = node.parent()?;
    let owner = properties.parent()?;
    (node.has_tag_name((MD, "SessionMaxAge"))
        && properties.has_tag_name((MD, "Properties"))
        && (owner.has_tag_name((MD, "HTTPService")) || owner.has_tag_name((MD, "WebService"))))
    .then_some(ScalarSchema::UnsignedInteger {
        min: 0,
        max: u64::MAX,
    })
}

/// Installed EDT editors constrain these fields independently of other metadata properties.
fn metadata_integer(node: Node<'_, '_>, name: &str) -> Option<(i64, i64)> {
    let owner = node.parent()?.parent()?;
    match (owner.tag_name().namespace(), owner.tag_name().name(), name) {
        (Some(MD), "TabularSection", "LineNumberLength") => Some((5, 9)),
        (Some(MD), "Catalog", "LevelCount") => Some((2, 10)),
        (Some(MD), "ChartOfAccounts", "MaxExtDimensionCount") => {
            Some((0, i64::from(super::ext_dimensions::MAX_COUNT)))
        }
        (Some(MD), "AccountingRegister", "PeriodAdjustmentLength") => Some((0, 3)),
        (Some(MD), "ScheduledJob", "RestartCountOnFailure" | "RestartIntervalOnFailure") => {
            Some((0, 1_000_000))
        }
        _ => super::lengths::range(node),
    }
}

/// EDT's `ReferenceMdFormContentProvider` offers forms only for one concrete metadata reference type.
pub(super) fn choice_form_type(node: Node<'_, '_>) -> Option<PropertyKey> {
    if node.parent()?.has_tag_name((READABLE, "StandardAttribute")) {
        return super::standard::reference_type(node);
    }
    let description = node
        .parent()?
        .children()
        .find(|child| child.has_tag_name((MD, "Type")))?;
    if description
        .children()
        .any(|child| child.has_tag_name((CORE, "TypeSet")))
    {
        return None;
    }
    let mut types = description
        .children()
        .filter(|child| child.has_tag_name((CORE, "Type")));
    let key = super::types::key(types.next()?)?;
    (types.next().is_none()
        && key.namespace.as_deref() == Some(super::types::CFG)
        && super::types::supported(&key))
    .then_some(key)
}

/// Sibling constraints are reflected in the advertised schema as well as checked after patching.
fn sibling_number(node: Node<'_, '_>, name: &str) -> Option<i64> {
    node.parent()?
        .children()
        .find(|child| child.has_tag_name((CORE, name)))?
        .text()?
        .parse()
        .ok()
}

/// Domain tokens remain machine-readable; translations are added by the IDE adapter.
pub(super) fn schema(model_type: &str, profile: EditingProfile) -> Option<ScalarSchema> {
    match model_type {
        "EString" => Some(ScalarSchema::Text { domain: None }),
        "EBoolean" => Some(ScalarSchema::Boolean),
        "EInt" => Some(ScalarSchema::Integer {
            min: i64::from(i32::MIN),
            max: i64::from(i32::MAX),
        }),
        "EBigDecimal" => Some(ScalarSchema::Decimal { nullable: false }),
        domain => {
            let values: Vec<_> = catalog::enum_values(domain)
                .iter()
                .copied()
                .filter(|value| {
                    (*value != "Version8_5_4" || profile == EditingProfile::V854)
                        && (profile.modern()
                            || !matches!(
                                *value,
                                "Version8_5_1"
                                    | "Version8_5EnableTaxi"
                                    | "Version8_5"
                                    | "TaxiEnableVersion8_5"
                            ))
                })
                .map(str::to_owned)
                .collect();
            (!values.is_empty()).then(|| ScalarSchema::Enum {
                domain: domain.to_owned(),
                values,
            })
        }
    }
}

/// Hand-written writers rename nested fields; these bindings are verified against Designer XML.
pub(super) fn nested_type(
    root: &str,
    parent: Node<'_, '_>,
    node: Node<'_, '_>,
) -> Option<&'static str> {
    let namespace = node.tag_name().namespace()?;
    let name = node.tag_name().name();
    match (namespace, parent.tag_name().name(), name) {
        (CORE, "item", "content") if parent.has_tag_name((CORE, "item")) => Some("EString"),
        (CORE, "StringQualifiers" | "BinaryDataQualifiers", "Length")
        | (CORE, "NumberQualifiers", "Digits" | "FractionDigits") => Some("EInt"),
        (CORE, "StringQualifiers" | "BinaryDataQualifiers", "AllowedLength") => {
            Some("AllowedLength")
        }
        (CORE, "NumberQualifiers", "AllowedSign") => Some("AllowedSign"),
        (CORE, "DateQualifiers", "DateFractions") => Some("DateFractions"),
        (APP, _, "use")
            if matches!(
                root,
                "UsedMobileApplicationFunctionalities"
                    | "RequiredMobileApplicationPermissions"
                    | "RequiredMobileApplicationPermissions8315"
            ) =>
        {
            Some("EBoolean")
        }
        _ => None,
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    use crate::project::build::PlatformVersion;
    #[test]
    fn compatibility_values_follow_platform_series_not_build_number() {
        for (version, expected, latest) in [
            ("8.3.27.1859", "8.3.27", false),
            ("8.5.1.1150", "8.5.1", false),
            ("8.5.4", "8.5.4", true),
            ("8.5.4.2072", "8.5.4", true),
            ("8.5.4.2073", "8.5.4", true),
        ] {
            let version = PlatformVersion::parse(version).unwrap();
            let profile = EditingProfile::for_platform(Some(&version));
            assert_eq!(profile.name(), expected);
            let ScalarSchema::Enum { values, .. } = schema("CompatibilityMode", profile).unwrap()
            else {
                panic!()
            };
            assert_eq!(values.iter().any(|value| value == "Version8_5_4"), latest);
            assert_eq!(
                values.iter().any(|value| value == "Version8_5_1"),
                profile.modern()
            );
        }
    }
}
