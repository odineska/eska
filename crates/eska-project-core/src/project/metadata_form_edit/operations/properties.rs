use std::collections::HashSet;

use roxmltree::{Document, Node};

use super::super::{FormEditError, FormOperation, FormTarget, document, invalid, render, schema};
use crate::project::{
    forms::{AuthoringProperty, AuthoringSource, FORM_NAMESPACE, MAX_FORM_BYTES, PaletteEditor},
    metadata_edit::{
        EditError, EditPlan, Replacement, escape_attribute, text_plan, text_replacement,
    },
    metadata_model::{MetadataProperty, MetadataValue, PropertyKey},
    metadata_parser,
};

fn checked_property<'a, 'input>(
    node: Node<'a, 'input>,
    property: &MetadataProperty,
) -> Result<(Option<Node<'a, 'input>>, AuthoringProperty), FormEditError> {
    let current = unique_property(node, &property.key)?;
    let definition = schema::property_definition(node, &property.key, current.is_some())?
        .ok_or(invalid("property", "unknown_property"))?;
    schema::validate_value(&definition, &property.value)?;
    validate_command_dependencies(node, property)?;
    if schema::defines_data_type(node) {
        validate_type(property, node)?;
    }
    Ok((current, definition))
}

/// Only independent boolean text edits can share the validated source tree.
/// Any unproven operation leaves the entire request to the sequential planner.
pub(in crate::project::metadata_form_edit) fn visible_batch(
    xml: &Document<'_>,
    operations: &[FormOperation],
) -> Result<Option<EditPlan>, FormEditError> {
    let mut targets = HashSet::new();
    let mut fields = Vec::new();
    for operation in operations {
        let FormOperation::SetProperty { target, property } = operation else {
            return Ok(None);
        };
        let MetadataValue::Text(value) = &property.value else {
            return Ok(None);
        };
        if !matches!(target, FormTarget::Element { .. })
            || property.key.name != "Visible"
            || property.key.namespace.as_deref() != Some(FORM_NAMESPACE)
            || !property.qualifiers.is_empty()
            || !targets.insert(target)
        {
            return Ok(None);
        }
        fields.push((target, property, value));
    }

    let input = xml.input_text();
    let mut bytes = input.len();
    let mut replacements = Vec::new();
    for &(target, property, value) in &fields {
        let Ok(owner) = document::target(xml, target) else {
            return Ok(None);
        };
        if document::target_of(owner).as_ref() != Some(target)
            || owner
                .ancestors()
                .skip(1)
                .filter_map(document::target_of)
                .any(|ancestor| targets.contains(&ancestor))
        {
            return Ok(None);
        }
        let Ok((Some(current), definition)) = checked_property(owner, property) else {
            return Ok(None);
        };
        if definition.source != AuthoringSource::Property
            || !matches!(definition.editor, PaletteEditor::Boolean)
            || current.first_child() != current.last_child()
            || !current.first_child().is_some_and(|child| child.is_text())
        {
            return Ok(None);
        }
        let existing = metadata_parser::values::property(current, &mut Vec::new());
        if !existing.qualifiers.is_empty()
            || schema::validate_value(&definition, &existing.value).is_err()
        {
            return Ok(None);
        }
        if let Some(change) = text_replacement(input, current, value)? {
            // A later shrink must not hide an oversized intermediate form.
            bytes = bytes - change.range.len() + change.text.len();
            if bytes > MAX_FORM_BYTES {
                return Ok(None);
            }
            replacements.push(change);
        }
    }

    let edit = EditPlan::from_replacements(input, replacements)?;
    let updated = document::validate(edit.output())?;
    for (target, property, _) in fields {
        let owner = document::target(&updated, target)?;
        let current = unique_property(owner, &property.key)?.ok_or(EditError::InvalidXml)?;
        if metadata_parser::values::property(current, &mut Vec::new()) != *property {
            return Err(EditError::UnsupportedValue.into());
        }
    }
    Ok(Some(edit))
}

pub(super) fn set(
    input: &str,
    node: Node<'_, '_>,
    property: &MetadataProperty,
) -> Result<Vec<Replacement>, FormEditError> {
    let (current, definition) = checked_property(node, property)?;
    if definition.source == AuthoringSource::Qualifier {
        let MetadataValue::Text(text) = &property.value else {
            return Err(invalid("property", "invalid_qualifier"));
        };
        if !property.qualifiers.is_empty() {
            return Err(invalid("property", "invalid_qualifier"));
        }
        return qualifier(input, node, &property.key.name, text);
    }
    let reference = render::reference_namespace(property, definition.editor, current);
    let render_property = || render::property_with_reference(property, node, reference);
    if let Some(current) = current {
        let namespace_ready = reference
            .is_none_or(|(prefix, uri)| current.lookup_namespace_uri(Some(prefix)) == Some(uri));
        let existing = metadata_parser::values::property(current, &mut Vec::new());
        if existing == *property && namespace_ready {
            return Ok(Vec::new());
        }
        if current.has_tag_name((FORM_NAMESPACE, "Type")) && schema::defines_data_type(node) {
            super::super::types::validate(current)?;
        }
        if namespace_ready
            && existing.qualifiers == property.qualifiers
            && let MetadataValue::Text(text) = &property.value
            && matches!(existing.value, MetadataValue::Text(_))
        {
            return Ok(text_plan(input, current.range(), text)?
                .replacements()
                .to_vec());
        }
        if current
            .descendants()
            .any(|node| node.is_comment() || node.is_pi())
        {
            return Err(invalid("property", "unsupported_value"));
        }
        return Ok(vec![Replacement {
            range: current.range(),
            text: render_property()?,
        }]);
    }
    let before = node.children().filter(Node::is_element).find(|child| {
        schema::structural(child.tag_name().name()) || document::element(*child).is_some()
    });
    Ok(vec![document::insert(
        input,
        node,
        &render_property()?,
        before,
    )?])
}

fn validate_command_dependencies(
    node: Node<'_, '_>,
    property: &MetadataProperty,
) -> Result<(), FormEditError> {
    if !matches!(&property.value, MetadataValue::Text(value) if matches!(value.as_str(), "false" | "0"))
    {
        return Ok(());
    }
    let commands = || {
        node.document()
            .root_element()
            .descendants()
            .filter(|child| child.has_tag_name((FORM_NAMESPACE, "CommandName")))
    };
    let in_use = match (node.tag_name().name(), property.key.name.as_str()) {
        ("Form", "Customizable") => commands().any(|command| {
            command.text().map(str::trim) == Some("Form.StandardCommand.CustomizeForm")
        }),
        ("Table", "ChangeRowSet") => {
            let name = node.attribute("name").unwrap_or_default();
            let prefix = format!("Form.Item.{name}.StandardCommand.");
            commands().any(|command| {
                let Some(value) = command.text().map(str::trim) else {
                    return false;
                };
                let local = command
                    .ancestors()
                    .find(|parent| parent.has_tag_name((FORM_NAMESPACE, "Table")))
                    == Some(node);
                let action = value
                    .strip_prefix(&prefix)
                    .or_else(|| local.then_some(value));
                matches!(
                    action,
                    Some("Add" | "Copy" | "Create" | "Delete" | "MoveItem" | "SetDeletionMark")
                )
            })
        }
        _ => false,
    };
    // Designer rejects imports if a form disables commands still assigned to its buttons.
    if in_use {
        return Err(invalid("property", "used_standard_commands"));
    }
    Ok(())
}

pub(super) fn validate_type(
    property: &MetadataProperty,
    context: Node<'_, '_>,
) -> Result<(), FormEditError> {
    if property.key.namespace.as_deref() == Some(FORM_NAMESPACE) && property.key.name == "Type" {
        let fragment = render::property(property, context)?;
        let wrapper = format!(
            "<root{}>{fragment}</root>",
            context
                .namespaces()
                .map(|namespace| {
                    let suffix = namespace
                        .name()
                        .map_or_else(String::new, |prefix| format!(":{prefix}"));
                    Ok(format!(
                        " xmlns{suffix}=\"{}\"",
                        escape_attribute(namespace.uri())?
                    ))
                })
                .collect::<Result<String, FormEditError>>()?
        );
        let xml = document::xml(&wrapper)?;
        let node = xml
            .root_element()
            .first_element_child()
            .ok_or(invalid("type", "invalid_shape"))?;
        super::super::types::validate(node)?;
    }
    Ok(())
}

pub(super) fn qualifier(
    input: &str,
    node: Node<'_, '_>,
    name: &str,
    value: &str,
) -> Result<Vec<Replacement>, FormEditError> {
    if let Some(attribute) = node.attribute_node(name) {
        return Ok(vec![Replacement {
            range: attribute.range_value(),
            text: escape_attribute(value)?,
        }]);
    }
    let end = document::opening_end(input, node)?;
    let offset = if input.as_bytes()[end - 2] == b'/' {
        end - 2
    } else {
        end - 1
    };
    Ok(vec![Replacement {
        range: offset..offset,
        text: format!(" {name}=\"{}\"", escape_attribute(value)?),
    }])
}

pub(super) fn remove(
    node: Node<'_, '_>,
    key: &PropertyKey,
) -> Result<Vec<Replacement>, FormEditError> {
    let current = unique_property(node, key)?;
    let Some(definition) = schema::property_definition(node, key, current.is_some())? else {
        return Ok(Vec::new());
    };
    if definition.source == AuthoringSource::Qualifier {
        return Ok(node
            .attribute_node(key.name.as_str())
            .map(|attribute| Replacement {
                range: attribute.range(),
                text: String::new(),
            })
            .into_iter()
            .collect());
    }
    Ok(current
        .map(|node| Replacement {
            range: node.range(),
            text: String::new(),
        })
        .into_iter()
        .collect())
}

fn unique_property<'a, 'input>(
    node: Node<'a, 'input>,
    key: &PropertyKey,
) -> Result<Option<Node<'a, 'input>>, FormEditError> {
    let mut matches = node.children().filter(|child| {
        child.is_element()
            && child.tag_name().namespace() == key.namespace.as_deref()
            && child.tag_name().name() == key.name
    });
    let current = matches.next();
    if matches.next().is_some() {
        return Err(invalid("property", "duplicate_property"));
    }
    Ok(current)
}

pub(super) fn event(
    input: &str,
    xml: &Document<'_>,
    target: &FormTarget,
    name: &str,
    handler: Option<&str>,
    require_existing: bool,
) -> Result<Vec<Replacement>, FormEditError> {
    if require_existing && !matches!(target, FormTarget::Root {}) {
        return Err(invalid("target", "unsupported_event_target"));
    }
    let node = document::target(xml, target)?;
    if let Some(handler) = handler {
        crate::project::metadata_rename::validate_name(handler).map_err(FormEditError::Name)?;
    } else if require_existing {
        return Err(invalid("handler", "handler_required"));
    }
    if node.has_tag_name((FORM_NAMESPACE, "Command")) && name == "Action" {
        let key = render::key(FORM_NAMESPACE, "Action");
        return handler.map_or_else(
            || remove(node, &key),
            |handler| {
                set(
                    input,
                    node,
                    &MetadataProperty {
                        key: key.clone(),
                        qualifiers: Vec::new(),
                        value: MetadataValue::Text(handler.to_owned()),
                    },
                )
            },
        );
    }
    let events = if require_existing {
        unique_property(node, &render::key(FORM_NAMESPACE, "Events"))?
    } else {
        document::child(node, "Events")
    };
    let existing: Vec<_> = events
        .into_iter()
        .flat_map(|events| events.children())
        .filter(|event| {
            event.has_tag_name((FORM_NAMESPACE, "Event")) && event.attribute("name") == Some(name)
        })
        .collect();
    if existing.len() > 1 {
        return Err(invalid("event", "duplicate_event"));
    }
    if !schema::catalog(node)
        .iter()
        .any(|definition| definition.source == AuthoringSource::Event && definition.name == name)
        && (require_existing || existing.is_empty())
    {
        return Err(invalid("event", "unknown_event"));
    }
    if require_existing
        && (!matches!(name, "OnOpen" | "OnCreateAtServer")
            || existing.iter().any(|event| event.attributes().len() != 1))
    {
        return Err(invalid("event", "unsupported_event_binding"));
    }
    match (existing.first(), handler) {
        (Some(event), Some(handler)) => Ok(text_plan(input, event.range(), handler)?
            .replacements()
            .to_vec()),
        (Some(event), None) => Ok(vec![Replacement {
            range: event.range(),
            text: String::new(),
        }]),
        (None, None) => Ok(Vec::new()),
        (None, Some(handler)) => {
            let event = MetadataProperty {
                key: render::key(FORM_NAMESPACE, "Event"),
                qualifiers: vec![(
                    PropertyKey {
                        namespace: None,
                        name: "name".to_owned(),
                    },
                    name.to_owned(),
                )],
                value: MetadataValue::Text(handler.to_owned()),
            };
            let fragment = render::property(&event, events.unwrap_or(node))?;
            if let Some(events) = events {
                return Ok(vec![document::insert(input, events, &fragment, None)?]);
            }
            let tag = render::tag(node, "Events");
            Ok(vec![document::insert(
                input,
                node,
                &format!("<{tag}>{fragment}</{tag}>"),
                None,
            )?])
        }
    }
}
