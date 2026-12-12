//! Predefined data is a separate Designer payload, not a `ChildObjects` declaration.

use super::{ProjectSession, empty_plan};
use crate::project::{
    metadata_edit::{
        EditError, EditPlan, Replacement, escape_xml,
        predefined::{self, OwnerFields, OwnerKind},
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, ObjectPlan, ObjectRequest, invalid,
        inventory::{Inputs, target_directories, text},
        templates, xml,
    },
    metadata_parser::{self, PropertiesMode},
    metadata_rename::{same_name, validate_name},
    metadata_write::FileChange,
};
use std::collections::{BTreeMap, BTreeSet};

impl ProjectSession {
    pub(super) fn predefined_creation_fields(
        &mut self,
        parent: &ObjectId,
    ) -> Result<Option<Vec<String>>, ObjectError> {
        let Some((kind, owner)) = OwnerKind::from_id(parent) else {
            return Ok(None);
        };
        let mut inputs = Inputs::default();
        let context = self.object_context(&owner, &mut inputs)?;
        let descriptor = xml::document(&context.input)?;
        let catalog = descriptor
            .root_element()
            .children()
            .find(|node| node.has_tag_name((xml::MD, kind.metadata_kind().designer_tag())))
            .ok_or(EditError::InvalidXml)?;
        let properties = xml::properties(catalog)?;
        let rules = OwnerFields::read(kind, properties)?;
        if kind == OwnerKind::Characteristics
            && predefined::characteristic_type(&context.input, properties, false).is_err()
        {
            return Ok(None);
        }
        if parent != &owner {
            let path = context.path.with_extension("").join("Ext/Predefined.xml");
            let payload = inputs.required(self.project().source(), &path)?;
            let input = text(&payload)?;
            validate_payload_type(input, kind)?;
            let parsed = metadata_parser::parse_predefined(input, &owner, PropertiesMode::Summary)
                .map_err(|_| EditError::InvalidXml)?;
            let item = parsed
                .objects
                .iter()
                .find(|item| item.metadata.id() == parent)
                .ok_or(EditError::Conflict)?;
            let document = xml::document(input)?;
            let node = document
                .descendants()
                .find(|node| node.is_element() && node.range() == item.range)
                .ok_or(EditError::Conflict)?;
            if !rules.accepts_parent(node) {
                return Ok(None);
            }
        }
        let mut fields: Vec<_> = rules
            .creation_fields()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if kind == OwnerKind::Accounts {
            fields.extend(
                accounting_flags(catalog)?
                    .into_iter()
                    .map(|name| format!("AccountingFlag.{name}")),
            );
        }
        Ok(Some(fields))
    }

    pub(super) fn create_predefined(
        &mut self,
        name: &str,
        parent: Option<&ObjectId>,
        request: &ObjectRequest,
        saved: Option<&BTreeMap<String, String>>,
        inputs: &mut Inputs,
    ) -> Result<ObjectPlan, ObjectError> {
        use MetadataKind::PredefinedItem;
        let parent = parent.ok_or(ObjectError::Unsupported(PredefinedItem))?;
        let (kind, owner) =
            OwnerKind::from_id(parent).ok_or(ObjectError::Unsupported(PredefinedItem))?;
        validate_name(name).map_err(ObjectError::Name)?;
        let context = self.object_context(&owner, inputs)?;
        if context.kind != kind.metadata_kind() {
            return Err(ObjectError::Unsupported(PredefinedItem));
        }
        let support = self.support_files(std::slice::from_ref(&context.path))?;
        if !support.diagnostics.is_empty()
            || support
                .files
                .iter()
                .any(|file| file.read_only || file.unknown)
        {
            return Err(EditError::ReadOnly.into());
        }
        let descriptor = xml::document(&context.input)?;
        let catalog = descriptor
            .root_element()
            .children()
            .find(|node| node.has_tag_name((xml::MD, kind.metadata_kind().designer_tag())))
            .ok_or(EditError::InvalidXml)?;
        let props = xml::properties(catalog)?;
        let dimensions = OwnerFields::read(kind, props)?;
        let record = PredefinedRecord::read(request, &dimensions)?;
        let path = context.path.with_extension("").join("Ext/Predefined.xml");
        let root = self.project().source().to_owned();
        let before = inputs.read(&root, &path)?;
        let version = match descriptor.root_element().attribute("version") {
            Some("2.22") => "2.22",
            Some("2.20") => "2.20",
            _ if before.is_some() => "2.20", // The existing payload retains its own version.
            _ => return Err(invalid("parent", "unsupported_descriptor_version")),
        };
        let empty = empty_payload(kind, version);
        let input = before.as_deref().map(text).transpose()?.unwrap_or(&empty);
        validate_payload_type(input, kind)?;
        let parsed = metadata_parser::parse_predefined(input, &owner, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        let id = ObjectId::from_parts(Some(parent), PredefinedItem.as_str(), name);
        if parsed
            .objects
            .iter()
            .any(|item| same_name(item.metadata.name(), name))
        {
            return Err(ObjectError::Collision(id));
        }
        let identities = templates::allocate(PredefinedItem, saved)?;
        let uuid = &identities["object"];
        validate_identities(&parsed, uuid)?;
        let nl = if input.contains("\r\n") { "\r\n" } else { "\n" };
        let item = record.xml(name, uuid, &dimensions, &context.input, props)?;
        let after = append_item(input, &parsed, &owner, parent, &dimensions, &item, nl)?;
        let reparsed = metadata_parser::parse_predefined(&after, &owner, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        if !reparsed
            .objects
            .iter()
            .any(|item| item.metadata.id() == &id && item.metadata.uuid() == uuid)
        {
            return Err(EditError::Conflict.into());
        }
        let mut plan = empty_plan(request, Some(id), identities);
        plan.files.push(FileChange {
            path,
            before,
            after: Some(after.into_bytes()),
        });
        plan.directories = target_directories(&root, inputs, &plan.files, [])?;
        Ok(plan)
    }
}

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XS: &str = "http://www.w3.org/2001/XMLSchema";

fn empty_payload(kind: OwnerKind, version: &str) -> String {
    let namespace = predefined::NS;
    let payload_type = kind.payload_type();
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PredefinedData xmlns=\"{namespace}\" xmlns:xsi=\"{XSI}\" xsi:type=\"{payload_type}\" version=\"{version}\">\n</PredefinedData>\n"
    )
}

fn validate_payload_type(input: &str, kind: OwnerKind) -> Result<(), ObjectError> {
    let document = xml::document(input)?;
    let root = document.root_element();
    if let Some(value) = root.attribute((XSI, "type")) {
        let (namespace, label) = value.split_once(':').map_or_else(
            || (root.default_namespace(), value),
            |(prefix, label)| (root.lookup_namespace_uri(Some(prefix)), label),
        );
        if namespace != Some(predefined::NS) || label != kind.payload_type() {
            return Err(EditError::UnsupportedValue.into());
        }
    }
    Ok(())
}

fn validate_identities(
    parsed: &metadata_parser::ParsedDescriptor,
    new_uuid: &str,
) -> Result<(), ObjectError> {
    let mut existing_ids = BTreeSet::new();
    for object in &parsed.objects {
        let current = object.metadata.uuid();
        if !xml::valid_uuid(current)
            || !existing_ids.insert(current.to_ascii_lowercase())
            || current.eq_ignore_ascii_case(new_uuid)
        {
            return Err(invalid("identity", "invalid_source_uuid"));
        }
    }
    Ok(())
}

fn append_item(
    input: &str,
    parsed: &metadata_parser::ParsedDescriptor,
    owner: &ObjectId,
    parent: &ObjectId,
    dimensions: &OwnerFields,
    item: &str,
    nl: &str,
) -> Result<String, ObjectError> {
    let namespace = predefined::NS;
    let document = xml::document(input)?;
    let (container, new_children) = if parent == owner {
        (document.root_element(), false)
    } else {
        let item = parsed
            .objects
            .iter()
            .find(|item| item.metadata.id() == parent)
            .ok_or(EditError::Conflict)?;
        let node = document
            .descendants()
            .find(|node| node.is_element() && node.range() == item.range)
            .ok_or(EditError::Conflict)?;
        if !dimensions.accepts_parent(node) {
            return Err(EditError::InvalidValue.into());
        }
        let mut children = node
            .children()
            .filter(|child| child.has_tag_name((namespace, "ChildItems")));
        let existing = children.next();
        if children.next().is_some() {
            return Err(EditError::InvalidXml.into());
        }
        (existing.unwrap_or(node), existing.is_none())
    };
    let fragment = if new_children {
        format!("<ChildItems xmlns=\"{namespace}\">{nl}{item}{nl}</ChildItems>")
    } else {
        item.to_owned()
    };
    let range = container.range();
    let original = &input[range.clone()];
    let at = original.rfind("</");
    let (range, value) = if let Some(at) = at {
        let end = range.start + at;
        (end..end, format!("{fragment}{nl}"))
    } else {
        let end = range.end.checked_sub(2).ok_or(EditError::InvalidXml)?;
        if !original.ends_with("/>") || container.children().any(|node| node.is_element()) {
            return Err(EditError::InvalidXml.into());
        }
        // Recover the lexical qualified name from the original opening tag.
        let name = original[1..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .ok_or(EditError::InvalidXml)?;
        (end..range.end, format!(">{nl}{fragment}{nl}</{name}>"))
    };
    let edit = EditPlan::from_replacements(input, vec![Replacement { range, text: value }])?;
    Ok(edit.output().to_owned())
}

struct PredefinedRecord<'a> {
    code: &'a str,
    description: &'a str,
    folder: bool,
    values: &'a BTreeMap<String, String>,
}

impl<'a> PredefinedRecord<'a> {
    fn read(request: &'a ObjectRequest, dimensions: &OwnerFields) -> Result<Self, ObjectError> {
        let ObjectRequest::Create {
            property_values,
            property_references,
            property_types,
            ..
        } = request
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        if !property_references.is_empty() || !property_types.is_empty() {
            return Err(invalid("propertyValues", "unsupported_property"));
        }
        for (key, value) in property_values {
            if dimensions.kind == OwnerKind::Accounts && key.starts_with("AccountingFlag.") {
                if !matches!(value.as_str(), "true" | "1" | "false" | "0") {
                    return Err(EditError::InvalidValue.into());
                }
            } else if key != "IsFolder" {
                dimensions.validate(key, value)?;
            }
        }
        let folder = match property_values.get("IsFolder").map(String::as_str) {
            Some("true") if dimensions.folders => true,
            Some("false") if dimensions.kind.includes_folder_field() => false,
            None => false,
            _ => return Err(EditError::InvalidValue.into()),
        };
        Ok(Self {
            code: property_values.get("Code").map_or("", String::as_str),
            description: property_values
                .get("Description")
                .map_or("", String::as_str),
            folder,
            values: property_values,
        })
    }

    fn xml(
        &self,
        name: &str,
        uuid: &str,
        dimensions: &OwnerFields,
        input: &str,
        properties: roxmltree::Node<'_, '_>,
    ) -> Result<String, ObjectError> {
        let namespace = predefined::NS;
        let code = escape_xml(self.code)?;
        let code = if dimensions.numeric && !code.is_empty() {
            format!(
                "<Code xmlns:xsi=\"{XSI}\" xmlns:xs=\"{XS}\" xsi:type=\"xs:decimal\">{code}</Code>"
            )
        } else {
            format!("<Code>{code}</Code>")
        };
        let details = self.details(dimensions.kind, input, properties)?;
        Ok(format!(
            "<Item xmlns=\"{namespace}\" id=\"{uuid}\"><Name>{}</Name>{code}<Description>{}</Description>{details}</Item>",
            escape_xml(name)?,
            escape_xml(self.description)?
        ))
    }

    fn details(
        &self,
        kind: OwnerKind,
        input: &str,
        properties: roxmltree::Node<'_, '_>,
    ) -> Result<String, ObjectError> {
        let folder = self.folder;
        let value = |key, default| self.values.get(key).map_or(default, String::as_str);
        let yes = |key| matches!(value(key, "false"), "true" | "1");
        Ok(match kind {
            OwnerKind::Catalog => format!("<IsFolder>{folder}</IsFolder>"),
            OwnerKind::Characteristics => format!(
                "{}<IsFolder>{folder}</IsFolder>",
                predefined::characteristic_type(input, properties, folder)?
            ),
            OwnerKind::Accounts => {
                let account = value("AccountType", "ActivePassive");
                let off_balance = yes("OffBalance");
                let order = escape_xml(value("Order", ""))?;
                let flags = self.accounting_flags_xml(properties)?;
                format!(
                    "<AccountType>{account}</AccountType><OffBalance>{off_balance}</OffBalance><Order>{order}</Order>{flags}<ExtDimensionTypes/>"
                )
            }
            OwnerKind::CalculationTypes => {
                let base = yes("ActionPeriodIsBase");
                format!("<ActionPeriodIsBase>{base}</ActionPeriodIsBase>")
            }
        })
    }
    fn accounting_flags_xml(
        &self,
        properties: roxmltree::Node<'_, '_>,
    ) -> Result<String, ObjectError> {
        use std::fmt::Write as _;
        let owner = properties.parent_element().ok_or(EditError::InvalidXml)?;
        let name = xml::name(owner)?.text().ok_or(EditError::InvalidXml)?;
        let flags = accounting_flags(owner)?;
        if self
            .values
            .keys()
            .filter_map(|key| key.strip_prefix("AccountingFlag."))
            .any(|flag| !flags.contains(&flag))
        {
            return Err(invalid("propertyValues", "undeclared_accounting_flag"));
        }
        let mut result = String::from("<AccountingFlags>");
        for flag in flags {
            let key = format!("AccountingFlag.{flag}");
            let enabled = self
                .values
                .get(&key)
                .is_some_and(|value| matches!(value.as_str(), "true" | "1"));
            let reference = crate::project::metadata_edit::escape_attribute(&format!(
                "ChartOfAccounts.{name}.{key}"
            ))?;
            let _ = write!(result, "<Flag ref=\"{reference}\">{enabled}</Flag>");
        }
        result.push_str("</AccountingFlags>");
        Ok(result)
    }
}

fn accounting_flags<'a>(owner: roxmltree::Node<'a, 'a>) -> Result<Vec<&'a str>, ObjectError> {
    let Some(children) = owner
        .children()
        .find(|node| node.has_tag_name((xml::MD, "ChildObjects")))
    else {
        return Ok(Vec::new());
    };
    children
        .children()
        .filter(|node| node.has_tag_name((xml::MD, "AccountingFlag")))
        .map(|node| {
            xml::name(node)?
                .text()
                .ok_or_else(|| EditError::InvalidXml.into())
        })
        .collect()
}
