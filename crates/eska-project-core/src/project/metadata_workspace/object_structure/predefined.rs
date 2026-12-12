//! A catalog's predefined data is a separate Designer payload, not a `ChildObjects` declaration.

use super::{ProjectSession, empty_plan};
use crate::project::{
    metadata_edit::{EditError, EditPlan, Replacement, escape_xml, predefined},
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
    ) -> Result<Vec<&'static str>, ObjectError> {
        let Some(owner) = predefined::catalog_owner(parent) else {
            return Ok(Vec::new());
        };
        let mut inputs = Inputs::default();
        let context = self.object_context(&owner, &mut inputs)?;
        let descriptor = xml::document(&context.input)?;
        let catalog = descriptor
            .root_element()
            .children()
            .find(|node| node.has_tag_name((xml::MD, "Catalog")))
            .ok_or(EditError::InvalidXml)?;
        let rules = predefined::CatalogFields::read(xml::properties(catalog)?)?;
        if parent != &owner {
            let path = context.path.with_extension("").join("Ext/Predefined.xml");
            let payload = inputs.required(self.project().source(), &path)?;
            let input = text(&payload)?;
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
            if !rules.folders || !is_folder(node) {
                return Ok(Vec::new());
            }
        }
        let mut fields = vec!["Description", "Code"];
        if rules.folders {
            fields.insert(0, "IsFolder");
        }
        Ok(fields)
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
        let owner =
            predefined::catalog_owner(parent).ok_or(ObjectError::Unsupported(PredefinedItem))?;
        validate_name(name).map_err(ObjectError::Name)?;
        let context = self.object_context(&owner, inputs)?;
        if context.kind != MetadataKind::Catalog {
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
            .find(|node| node.has_tag_name((xml::MD, "Catalog")))
            .ok_or(EditError::InvalidXml)?;
        let props = xml::properties(catalog)?;
        let dimensions = predefined::CatalogFields::read(props)?;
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
        let namespace = predefined::NS;
        let empty = format!(
            "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PredefinedData xmlns=\"{namespace}\" version=\"{version}\">\n</PredefinedData>\n"
        );
        let input = before.as_deref().map(text).transpose()?.unwrap_or(&empty);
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
        let item = record.xml(name, uuid)?;
        let after = append_item(
            input,
            &parsed,
            &owner,
            parent,
            dimensions.folders,
            &item,
            nl,
        )?;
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

fn is_folder(node: roxmltree::Node<'_, '_>) -> bool {
    let mut flags = node
        .children()
        .filter(|child| child.has_tag_name((predefined::NS, "IsFolder")));
    flags
        .next()
        .is_some_and(|flag| matches!(flag.text(), Some("true" | "1")))
        && flags.next().is_none()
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
    folders: bool,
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
        if !folders || !is_folder(node) {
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
}
impl<'a> PredefinedRecord<'a> {
    fn read(
        request: &'a ObjectRequest,
        dimensions: &predefined::CatalogFields,
    ) -> Result<Self, ObjectError> {
        let ObjectRequest::Create {
            property_values,
            property_references,
            property_types,
            ..
        } = request
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        if !property_references.is_empty()
            || !property_types.is_empty()
            || property_values
                .keys()
                .any(|key| !matches!(key.as_str(), "Code" | "Description" | "IsFolder"))
        {
            return Err(invalid("propertyValues", "unsupported_property"));
        }

        let code = property_values.get("Code").map_or("", String::as_str);
        let description = property_values
            .get("Description")
            .map_or("", String::as_str);
        let folder = match property_values.get("IsFolder").map(String::as_str) {
            Some("true") if dimensions.folders => true,
            None | Some("false") => false,
            _ => return Err(EditError::InvalidValue.into()),
        };
        dimensions.validate("Code", code)?;
        dimensions.validate("Description", description)?;

        Ok(Self {
            code,
            description,
            folder,
        })
    }

    fn xml(&self, name: &str, uuid: &str) -> Result<String, ObjectError> {
        let namespace = predefined::NS;
        let folder = self.folder;
        Ok(format!(
            "<Item xmlns=\"{namespace}\" id=\"{uuid}\"><Name>{}</Name><Code>{}</Code><Description>{}</Description><IsFolder>{folder}</IsFolder></Item>",
            escape_xml(name)?,
            escape_xml(self.code)?,
            escape_xml(self.description)?
        ))
    }
}
