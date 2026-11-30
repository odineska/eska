use std::collections::{BTreeMap, BTreeSet, HashSet};

use roxmltree::{Document, Node};

use super::{
    Assignments, element_name_reference,
    elements::{
        Allocation, copy_fragments, insert_child, layout_parent, movable, namespace_fragment,
    },
    layout, referenced_element_id,
};
use crate::project::{
    forms::FORM_NAMESPACE,
    metadata_edit::{EditError, Replacement},
    metadata_form_edit::{
        FormClipboardFragment, FormEditError, FormPasteBindings, FormTarget, document, invalid,
    },
    metadata_rename::validate_name,
};

const ROOT: &str = "<Form xmlns=\"http://v8.1c.ru/8.3/xcf/logform\"><ChildItems>";
const END: &str = "</ChildItems></Form>";
const MAX_FRAGMENT_BYTES: usize = 384 * 1024;

pub fn export_elements(
    input: &str,
    expected: &str,
    targets: &[FormTarget],
) -> Result<FormClipboardFragment, FormEditError> {
    if crate::project::metadata_edit::snapshot(input) != expected {
        return Err(EditError::Conflict.into());
    }
    document::validate(input)?;
    let xml = document::xml(input)?;
    let nodes = layout::selection(&xml, targets)?;
    let wrapper_text = format!("{ROOT}{END}");
    let wrapper = document::xml(&wrapper_text)?;
    let mut fragment = String::from(ROOT);
    for node in &nodes {
        fragment.push_str(&namespace_fragment(
            &input[node.range()],
            *node,
            wrapper.root_element(),
        )?);
        if fragment.len() > MAX_FRAGMENT_BYTES - END.len() {
            return Err(invalid("fragment", "too_large"));
        }
    }
    fragment.push_str(END);
    let requirements = requirements(&nodes);
    Ok(FormClipboardFragment {
        xml: fragment,
        data: requirements.data.into_iter().collect(),
        commands: requirements.commands.into_iter().collect(),
        handlers: requirements.handlers.into_iter().collect(),
        external_elements: requirements.external_elements.into_iter().collect(),
    })
}

pub(super) fn paste(
    input: &str,
    xml: &Document<'_>,
    fragment: &str,
    bindings: &FormPasteBindings,
    (parent, before): (&FormTarget, Option<i64>),
    assigned: &mut Assignments<'_>,
) -> Result<Vec<Replacement>, FormEditError> {
    if fragment.len() > MAX_FRAGMENT_BYTES {
        return Err(invalid("fragment", "too_large"));
    }
    document::validate(fragment)?;
    let source = document::xml(fragment)?;
    let children = document::child(source.root_element(), "ChildItems")
        .ok_or(invalid("fragment", "missing_child_items"))?;
    let nodes = children
        .children()
        .filter(Node::is_element)
        .collect::<Vec<_>>();
    if nodes.is_empty() || nodes.len() > 1024 {
        return Err(invalid("fragment", "invalid_count"));
    }
    let parent = document::target(xml, parent)?;
    for node in &nodes {
        layout_parent(parent, movable(*node)?)?;
    }
    let requirements = requirements(&nodes);
    if !requirements.external_elements.is_empty() {
        return Err(invalid("fragment", "external_elements"));
    }
    check_mapping(&requirements.data, &bindings.data, true)?;
    check_mapping(&requirements.commands, &bindings.commands, false)?;
    check_mapping(&requirements.handlers, &bindings.handlers, false)?;
    for target in bindings.commands.values() {
        document::target(
            xml,
            &FormTarget::Command {
                name: target.clone(),
            },
        )?;
    }
    for target in bindings.data.values() {
        let root = target.split('.').next().unwrap_or_default();
        document::target(
            xml,
            &FormTarget::Attribute {
                name: root.to_owned(),
            },
        )?;
    }
    let nodes = nodes
        .into_iter()
        .map(|node| (node, None))
        .collect::<Vec<_>>();
    let mut allocation = Allocation::new(xml)?;
    let scope = document::child(parent, "ChildItems").unwrap_or(parent);
    let copied = copy_fragments(
        fragment,
        &nodes,
        scope,
        &mut allocation,
        assigned,
        |node, value| {
            let (kind, name) = binding(node, value)?;
            match kind {
                Binding::Data => bindings.data.get(name).cloned(),
                Binding::Command => bindings
                    .commands
                    .get(name)
                    .map(|name| format!("Form.Command.{name}")),
                Binding::Handler => bindings.handlers.get(name).cloned(),
            }
        },
    )?;
    Ok(vec![insert_child(input, xml, parent, before, &copied)?])
}

fn check_mapping(
    required: &BTreeSet<String>,
    actual: &BTreeMap<String, String>,
    path: bool,
) -> Result<(), FormEditError> {
    if !actual.keys().eq(required) {
        return Err(invalid("bindings", "incomplete_mapping"));
    }
    for value in actual.values() {
        if path {
            for part in value.split('.') {
                validate_name(part).map_err(FormEditError::Name)?;
            }
        } else {
            validate_name(value).map_err(FormEditError::Name)?;
        }
    }
    Ok(())
}

enum Binding {
    Data,
    Command,
    Handler,
}

fn binding<'a>(node: Node<'_, '_>, value: &'a str) -> Option<(Binding, &'a str)> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let name = node.tag_name().name();
    if name.ends_with("DataPath") || name == "DataSource" {
        return Some((Binding::Data, value));
    }
    if name == "CommandName"
        && !value.starts_with("Form.StandardCommand.")
        && !value.starts_with("Form.Item.")
    {
        return Some((
            Binding::Command,
            value.strip_prefix("Form.Command.").unwrap_or(value),
        ));
    }
    if name == "Event"
        && node
            .parent()
            .is_some_and(|node| node.has_tag_name((FORM_NAMESPACE, "Events")))
    {
        return Some((Binding::Handler, value));
    }
    None
}

#[derive(Default)]
struct Requirements {
    data: BTreeSet<String>,
    commands: BTreeSet<String>,
    handlers: BTreeSet<String>,
    external_elements: BTreeSet<String>,
}

fn requirements(nodes: &[Node<'_, '_>]) -> Requirements {
    let elements = nodes
        .iter()
        .flat_map(Node::descendants)
        .filter(|node| document::is_element(*node));
    let ids: HashSet<i64> = elements
        .clone()
        .filter_map(|node| node.attribute("id")?.parse().ok())
        .collect();
    let names: HashSet<_> = elements
        .filter_map(|node| node.attribute("name").map(str::to_lowercase))
        .collect();
    let mut result = Requirements::default();
    for node in nodes
        .iter()
        .flat_map(Node::descendants)
        .filter(Node::is_element)
    {
        if node.tag_name().namespace() != Some(FORM_NAMESPACE)
            || node.children().any(|child| child.is_element())
        {
            continue;
        }
        let Some(value) = node.text() else { continue };
        if let Some((kind, name)) = binding(node, value) {
            match kind {
                Binding::Data => &mut result.data,
                Binding::Command => &mut result.commands,
                Binding::Handler => &mut result.handlers,
            }
            .insert(name.to_owned());
        }
        let property = node.tag_name().name();
        if referenced_element_id(property, value).is_some_and(|id| !ids.contains(&id))
            || element_name_reference(property, value.trim())
                .is_some_and(|(_, name, _)| !names.contains(&name.to_lowercase()))
        {
            result
                .external_elements
                .insert(format!("{property} = {}", value.trim()));
        }
    }
    result
}
