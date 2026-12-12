//! Designer hierarchy stores a same-table parent field and a nullable, optionally typed root marker.

use super::{
    EditError, EditPlan, PropertyChange, ScalarSchema, patch, reference_lists,
    schema::{CORE, MD, READABLE, XSI, object_data_table},
    type_sets, types, value_schema,
};
use crate::project::metadata_model::{ObjectId, PropertyKey};
use roxmltree::{Document, Node};

pub const PARENT_DOMAIN: &str = "ExternalTableParentField";
pub const ROOT_MARKER: &str = "UnfilledParentValue";

fn unique<'a, 'input>(
    scope: Node<'a, 'input>,
    namespace: &str,
    tag: &str,
) -> Option<Node<'a, 'input>> {
    let mut nodes = scope
        .children()
        .filter(|n| n.has_tag_name((namespace, tag)));
    let found = nodes.next()?;
    nodes.next().is_none().then_some(found)
}

fn table_properties<'a, 'input>(document: &'a Document<'input>) -> Option<Node<'a, 'input>> {
    let table = unique(document.root_element(), MD, "Table")?;
    let properties = unique(table, MD, "Properties")?;
    object_data_table(properties).then_some(properties)
}

fn table_prefix(id: &ObjectId) -> Option<String> {
    let key = type_sets::external_table_key(id)?;
    let mut parts = key.name.split('.');
    parts.next()?;
    Some(format!(
        "ExternalDataSource.{}.Table.{}",
        parts.next()?,
        parts.next()?
    ))
}

fn fields<'a, 'input>(properties: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    properties
        .parent_element()
        .and_then(|table| unique(table, MD, "ChildObjects"))
        .into_iter()
        .flat_map(|children| children.children())
        .filter(|field| field.has_tag_name((MD, "Field")))
        .filter_map(|field| unique(field, MD, "Properties"))
}

fn field_types<'a, 'input>(
    properties: Node<'a, 'input>,
) -> impl Iterator<Item = (&'a str, Node<'a, 'input>)> {
    fields(properties).filter_map(|field| {
        let name = unique(field, MD, "Name")?.text()?;
        let description = unique(field, MD, "Type")?;
        let item = unique(description, CORE, "Type")?;
        (!description
            .children()
            .any(|child| child.has_tag_name((CORE, "TypeSet"))))
        .then_some((name, item))
    })
}

fn eligible(properties: Node<'_, '_>, id: &ObjectId) -> Vec<String> {
    let Some(prefix) = table_prefix(id) else {
        return Vec::new();
    };
    let Some(key) = type_sets::external_table_key(id) else {
        return Vec::new();
    };
    field_types(properties)
        .filter(|(_, item)| types::key(*item).as_ref() == Some(&key))
        .map(|(name, _)| format!("{prefix}.Field.{name}"))
        .collect()
}

pub fn parent_choices(input: &str, id: &ObjectId) -> Result<Vec<String>, EditError> {
    let document = Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    Ok(table_properties(&document).map_or_default(|p| eligible(p, id)))
}

fn active_parent<'a>(properties: Node<'a, '_>) -> Option<&'a str> {
    unique(properties, MD, "ParentField")?
        .text()
        .filter(|value| !value.is_empty())
}

fn marker_is_nil(marker: Node<'_, '_>) -> bool {
    marker
        .attribute((XSI, "nil"))
        .is_some_and(|value| matches!(value, "true" | "1"))
}

fn marker_recognized(marker: Node<'_, '_>) -> bool {
    marker.children().all(|n| n.is_text())
        && marker.attributes().len() == 1
        && ((marker_is_nil(marker) && marker.text().unwrap_or_default().trim().is_empty())
            || value_schema::annotation(marker).is_some_and(|key| {
                key.namespace.as_deref() == Some(super::schema::XS)
                    && matches!(
                        key.name.as_str(),
                        "string" | "decimal" | "boolean" | "dateTime"
                    )
            }))
}

fn key_field_type<'a, 'input>(
    properties: Node<'a, 'input>,
    id: &ObjectId,
) -> Option<Node<'a, 'input>> {
    let list = unique(properties, MD, "KeyFields")?;
    let key = unique(list, READABLE, "Field")?;
    if list.children().any(|node| node.is_element() && node != key) {
        return None;
    }
    let relative = key
        .text()?
        .strip_prefix(&format!("{}.Field.", table_prefix(id)?))?;
    field_types(properties).find_map(|(name, item)| (name == relative).then_some(item))
}

fn marker_type(properties: Node<'_, '_>, id: &ObjectId) -> Option<value_schema::EditableValueType> {
    let item = key_field_type(properties, id)?;
    let key = types::key(item)?;
    (key.namespace.as_deref() == Some(super::schema::XS))
        .then(|| value_schema::value_type(key, item.parent_element()?))
        .flatten()
}

fn marker_compatible(properties: Node<'_, '_>, id: &ObjectId) -> bool {
    let Some(marker) = unique(properties, MD, ROOT_MARKER) else {
        return !properties
            .children()
            .any(|node| node.has_tag_name((MD, ROOT_MARKER)));
    };
    marker_recognized(marker)
        && (marker_is_nil(marker)
            || marker_type(properties, id).is_some_and(|choice| {
                value_schema::annotation(marker).as_ref() == Some(&choice.key)
                    && choice.validate(marker.text().unwrap_or_default()).is_ok()
            }))
}

pub(super) fn root_schema(
    properties: Node<'_, '_>,
    id: &ObjectId,
) -> Option<(ScalarSchema, String)> {
    let parent = active_parent(properties)?;
    if !object_data_table(properties) || !eligible(properties, id).iter().any(|path| path == parent)
    {
        return None;
    }
    let marker = unique(properties, MD, ROOT_MARKER)?;
    if !marker_recognized(marker) {
        return None;
    }
    let choice = marker_type(properties, id)?;
    let key = value_schema::annotation(marker);
    let value = marker.text().unwrap_or_default().to_owned();
    Some((
        ScalarSchema::Value {
            domain: None,
            key,
            types: vec![choice],
        },
        value,
    ))
}

pub(super) fn write_parent(
    input: &str,
    properties: Node<'_, '_>,
    id: &ObjectId,
    value: &str,
) -> Result<EditPlan, EditError> {
    let parent = unique(properties, MD, "ParentField");
    if !object_data_table(properties)
        || (!value.is_empty()
            && (key_field_type(properties, id).is_none()
                || !eligible(properties, id)
                    .iter()
                    .any(|candidate| candidate == value)
                || (active_parent(properties).is_none() && !marker_compatible(properties, id))))
    {
        return Err(EditError::InvalidValue);
    }
    let mut replacements = match parent {
        Some(node) => patch::text_plan(input, node.range(), value)?
            .replacements()
            .to_vec(),
        None if value.is_empty() => Vec::new(),
        None => reference_lists::insert_fragment(
            input,
            properties,
            "ParentField",
            &patch::escape(value)?,
        )?
        .replacements()
        .to_vec(),
    };
    if !value.is_empty()
        && !properties
            .children()
            .any(|node| node.has_tag_name((MD, ROOT_MARKER)))
    {
        let fragment = format!(
            "<md:UnfilledParentValue xmlns:md=\"{MD}\" xmlns:xsi=\"{XSI}\" xsi:nil=\"true\"/>"
        );
        let extra = reference_lists::insert_xml_fragment(input, properties, &fragment)?;
        for replacement in extra.replacements() {
            if let Some(last) = replacements
                .last_mut()
                .filter(|last| last.range == replacement.range)
            {
                last.text.push_str(&replacement.text);
            } else {
                replacements.push(replacement.clone());
            }
        }
    }
    patch::replacements_plan(input, replacements)
}

pub(super) fn validate_transition(
    id: &ObjectId,
    property: &str,
    change: &PropertyChange,
    input: &str,
    candidate: &str,
) -> Result<(), EditError> {
    let table = if property == "KeyFields" && type_sets::external_table_key(id).is_some() {
        id.clone()
    } else if property == "Type"
        && type_sets::scoped_domain(id) == Some(type_sets::TypeDomain::ExternalTableColumn)
    {
        id.parent().ok_or(EditError::InvalidValue)?
    } else {
        return Ok(());
    };
    let before = Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    let Some(properties) = table_properties(&before) else {
        return Ok(());
    };
    let Some(parent) = active_parent(properties) else {
        return Ok(());
    };
    let after = Document::parse(candidate).map_err(|_| EditError::InvalidXml)?;
    let target = table_properties(&after).ok_or(EditError::InvalidXml)?;
    if matches!(change, PropertyChange::Types { .. })
        && id.as_str().rsplit(':').next().is_some_and(|name| {
            table_prefix(&table).is_some_and(|prefix| parent == format!("{prefix}.Field.{name}"))
        })
        && !eligible(target, &table).contains(&parent.to_owned())
    {
        return Err(EditError::IncompatibleProperty(PropertyKey {
            namespace: Some(MD.to_owned()),
            name: "ParentField".to_owned(),
        }));
    }
    if key_field_type(properties, &table).is_some() && key_field_type(target, &table).is_none() {
        return Err(EditError::IncompatibleProperty(PropertyKey {
            namespace: Some(MD.to_owned()),
            name: "KeyFields".to_owned(),
        }));
    }
    if marker_compatible(properties, &table) && !marker_compatible(target, &table) {
        return Err(EditError::IncompatibleProperty(PropertyKey {
            namespace: Some(MD.to_owned()),
            name: ROOT_MARKER.to_owned(),
        }));
    }
    Ok(())
}
