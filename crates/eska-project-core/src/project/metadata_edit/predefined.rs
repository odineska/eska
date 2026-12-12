//! Typed constraints shared by creation and editing of Designer predefined items.

use roxmltree::Node;

use super::{
    EditError, ScalarSchema,
    schema::{MD, XS, XSI},
};
use crate::project::metadata_model::{MetadataKind, ObjectId};

pub const NS: &str = "http://v8.1c.ru/8.3/xcf/predef";
pub const ACCOUNT_TYPES: &[&str] = &["ActivePassive", "Active", "Passive"];
pub const SCALARS: &[&str] = &[
    "Code",
    "Description",
    "AccountType",
    "OffBalance",
    "Order",
    "ActionPeriodIsBase",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OwnerKind {
    Catalog,
    Accounts,
    CalculationTypes,
    Characteristics,
}

impl OwnerKind {
    pub fn from_id(id: &ObjectId) -> Option<(Self, ObjectId)> {
        let mut owner = id.clone();
        while owner
            .as_str()
            .rsplit('/')
            .next()?
            .starts_with("predefined-item:")
        {
            owner = owner.parent()?;
        }
        let kind = match owner.as_str().split_once(':')?.0 {
            "catalog" => Self::Catalog,
            "chart-of-accounts" => Self::Accounts,
            "chart-of-calculation-types" => Self::CalculationTypes,
            "chart-of-characteristic-types" => Self::Characteristics,
            _ => return None,
        };
        owner.parent().is_none().then_some((kind, owner))
    }

    pub const fn metadata_kind(self) -> MetadataKind {
        match self {
            Self::Catalog => MetadataKind::Catalog,
            Self::Accounts => MetadataKind::ChartOfAccounts,
            Self::CalculationTypes => MetadataKind::ChartOfCalculationTypes,
            Self::Characteristics => MetadataKind::ChartOfCharacteristicTypes,
        }
    }

    pub const fn payload_type(self) -> &'static str {
        match self {
            Self::Catalog => "CatalogPredefinedItems",
            Self::Accounts => "ChartOfAccountsPredefinedItems",
            Self::CalculationTypes => "CalculationTypePredefinedItems",
            Self::Characteristics => "PlanOfCharacteristicKindPredefinedItems",
        }
    }

    /// Legacy payloads may omit the annotation; an explicit type must belong to this owner.
    pub fn validate_payload_type(self, root: Node<'_, '_>) -> Result<(), EditError> {
        if let Some(annotation) = super::value_schema::annotation(root)
            && (annotation.namespace.as_deref() != Some(NS)
                || annotation.name != self.payload_type())
        {
            return Err(EditError::UnsupportedValue);
        }
        Ok(())
    }

    pub const fn includes_folder_field(self) -> bool {
        matches!(self, Self::Catalog | Self::Characteristics)
    }

    pub fn scalar(self, key: &str) -> Option<ScalarSchema> {
        match key {
            "Code" | "Description" => Some(ScalarSchema::Text { domain: None }),
            "Order" if self == Self::Accounts => Some(ScalarSchema::Text { domain: None }),
            "AccountType" if self == Self::Accounts => Some(ScalarSchema::Enum {
                domain: "AccountType".to_owned(),
                values: ACCOUNT_TYPES
                    .iter()
                    .map(|value| (*value).to_owned())
                    .collect(),
            }),
            "OffBalance" if self == Self::Accounts => Some(ScalarSchema::Boolean),
            "ActionPeriodIsBase" if self == Self::CalculationTypes => Some(ScalarSchema::Boolean),
            _ => None,
        }
    }
}

pub struct OwnerFields {
    pub kind: OwnerKind,
    width: usize,
    description_width: usize,
    order_width: usize,
    pub numeric: bool,
    pub folders: bool,
}

impl OwnerFields {
    pub fn read(kind: OwnerKind, properties: Node<'_, '_>) -> Result<Self, EditError> {
        let value = |key| {
            properties
                .children()
                .find(|child| child.has_tag_name((MD, key)))
                .and_then(|node| node.text())
        };
        let length = |key, default| {
            value(key).map_or(Ok(default), |raw| {
                raw.parse::<usize>()
                    .map_err(|_| EditError::UnsupportedValue)
            })
        };
        let numeric = match (kind, value("CodeType").unwrap_or("String")) {
            (_, "String") => false,
            (OwnerKind::Catalog | OwnerKind::CalculationTypes, "Number") => true,
            _ => return Err(EditError::UnsupportedValue),
        };
        Ok(Self {
            kind,
            width: length("CodeLength", 9)?,
            description_width: length("DescriptionLength", 25)?,
            order_width: length("OrderLength", 0)?,
            numeric,
            folders: kind.includes_folder_field()
                && matches!(value("Hierarchical"), Some("true" | "1"))
                && value("HierarchyType").is_none_or(|value| value == "HierarchyFoldersAndItems"),
        })
    }

    pub fn accepts_parent(&self, parent: Node<'_, '_>) -> bool {
        if self.kind == OwnerKind::Accounts {
            return true;
        }
        let mut flags = parent
            .children()
            .filter(|child| child.has_tag_name((NS, "IsFolder")));
        self.folders
            && flags
                .next()
                .is_some_and(|node| matches!(node.text(), Some("true" | "1")))
            && flags.next().is_none()
    }

    pub fn validate(&self, key: &str, value: &str) -> Result<(), EditError> {
        self.kind
            .scalar(key)
            .ok_or(EditError::UnsupportedValue)?
            .validate(value)?;
        let width = match key {
            "Code" if !self.numeric || value.bytes().all(|byte| byte.is_ascii_digit()) => {
                self.width
            }
            "Code" => return Err(EditError::InvalidValue),
            "Description" => self.description_width,
            "Order" => self.order_width,
            _ => return Ok(()),
        };
        (value.encode_utf16().count() <= width)
            .then_some(())
            .ok_or(EditError::InvalidValue)
    }

    pub fn creation_fields(&self) -> Vec<&'static str> {
        let mut fields = Vec::new();
        if self.folders {
            fields.push("IsFolder");
        }
        if self.description_width > 0 {
            fields.push("Description");
        }
        if self.width > 0 {
            fields.push("Code");
        }
        if self.kind == OwnerKind::Accounts {
            fields.extend(["AccountType", "OffBalance"]);
            if self.order_width > 0 {
                fields.push("Order");
            }
        }
        if self.kind == OwnerKind::CalculationTypes {
            fields.push("ActionPeriodIsBase");
        }
        fields
    }
}

/// Keep an existing number's native `QName` while replacing only its text.
pub(super) fn scalar_attributes(field: Node<'_, '_>) -> bool {
    if field.attributes().len() == 0 {
        return true;
    }
    field.has_tag_name((NS, "Code"))
        && field.attributes().len() == 1
        && field
            .attribute((XSI, "type"))
            .and_then(|qname| qname.split_once(':'))
            .is_some_and(|(prefix, name)| {
                name == "decimal" && field.lookup_namespace_uri(Some(prefix)) == Some(XS)
            })
}

/// Use the owner's declared value domain as the default characteristic type; never guess a type.
pub fn characteristic_type(
    input: &str,
    properties: Node<'_, '_>,
    folder: bool,
) -> Result<String, EditError> {
    use std::fmt::Write as _;
    if folder {
        return Ok("<Type/>".to_owned());
    }
    let mut types = properties
        .children()
        .filter(|node| node.has_tag_name((MD, "Type")));
    let rule = types
        .next()
        .filter(|_| types.next().is_none())
        .ok_or(EditError::UnsupportedValue)?;
    super::types::validate_shape(rule)?;
    if !rule
        .children()
        .any(|node| node.has_tag_name((super::schema::CORE, "Type")))
    {
        return Err(EditError::UnsupportedValue);
    }
    let mut result = String::from("<Type");
    for ns in rule
        .namespaces()
        .filter(|ns| ns.name().is_some_and(|name| name != "xml"))
    {
        let prefix = ns.name().ok_or(EditError::InvalidXml)?;
        let _ = write!(
            result,
            " xmlns:{prefix}=\"{}\"",
            super::escape_attribute(ns.uri())?
        );
    }
    result.push('>');
    for node in rule.children().filter(Node::is_element) {
        result.push_str(input.get(node.range()).ok_or(EditError::InvalidXml)?);
    }
    result.push_str("</Type>");
    Ok(result)
}

fn item_code<'a, 'input: 'a>(
    document: &'a roxmltree::Document<'input>,
    id: &ObjectId,
    owner: &ObjectId,
) -> Result<Node<'a, 'input>, EditError> {
    use crate::project::metadata_parser::{self, PropertiesMode};
    let parsed =
        metadata_parser::parse_predefined(document.input_text(), owner, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
    let item = parsed
        .objects
        .iter()
        .find(|object| object.metadata.id() == id)
        .ok_or(EditError::Conflict)?;
    document
        .descendants()
        .find(|node| node.is_element() && node.range() == item.range)
        .and_then(|node| {
            node.children()
                .find(|child| child.has_tag_name((NS, "Code")))
        })
        .ok_or(EditError::Conflict)
}

/// Crossing the empty/numeric boundary updates the type marker together with the value.
pub fn code_type_plan(
    plan: super::EditPlan,
    id: &ObjectId,
    owner: &ObjectId,
    numeric: bool,
) -> Result<super::EditPlan, EditError> {
    if plan.is_empty() {
        return Ok(plan);
    }
    let output = roxmltree::Document::parse(plan.output()).map_err(|_| EditError::InvalidXml)?;
    let after = item_code(&output, id, owner)?;
    let value = after.text().unwrap_or_default();
    let typed = numeric && !value.is_empty();
    if after.attribute((XSI, "type")).is_some() == typed {
        return Ok(plan);
    }
    let input = plan.original();
    let before = roxmltree::Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    let node = item_code(&before, id, owner)?;
    let range = node.range();
    let tag = input
        .get(range.clone())
        .ok_or(EditError::InvalidXml)?
        .strip_prefix('<')
        .ok_or(EditError::InvalidXml)?
        .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .next()
        .ok_or(EditError::InvalidXml)?;
    let value = super::escape_xml(value)?;
    let text = if typed {
        format!(
            "<{tag} xmlns:xsi=\"{XSI}\" xmlns:xs=\"{XS}\" xsi:type=\"xs:decimal\">{value}</{tag}>"
        )
    } else {
        format!("<{tag}>{value}</{tag}>")
    };
    super::EditPlan::from_replacements(input, vec![super::Replacement { range, text }])
}
