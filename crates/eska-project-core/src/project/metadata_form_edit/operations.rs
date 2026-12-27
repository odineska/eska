//! Semantic dispatch is independent from file publication and frontend presentation.

mod definitions;
mod elements;
mod layout;
mod properties;
mod rename_attribute;
mod transfer;

pub(super) use elements::layout_kind;
pub(super) use elements::{missing_table_parts, table_part};
pub(super) use layout::can_ungroup;
pub(super) use properties::visible_batch;
pub use rename_attribute::identifier_parts;
pub(super) use rename_attribute::{can_rename_attribute, rename_reference_check};
pub use transfer::export_elements;

use std::collections::HashSet;

use roxmltree::Document;

use super::{
    AssignedFormId, FormEditError, FormOperation, FormTarget, RemovedFormTarget, document, invalid,
};
use crate::project::metadata_edit::Replacement;

pub(super) struct Assignments<'a> {
    operation: usize,
    values: &'a mut Vec<AssignedFormId>,
}

impl Assignments<'_> {
    fn push(&mut self, target: FormTarget, id: Option<i64>) {
        self.values.push(AssignedFormId {
            operation: self.operation,
            target,
            id,
        });
    }
}

pub(super) fn apply(
    input: &str,
    xml: &Document<'_>,
    operation: &FormOperation,
    index: usize,
    assigned: &mut Vec<AssignedFormId>,
    removed: &mut Vec<RemovedFormTarget>,
) -> Result<Vec<Replacement>, FormEditError> {
    let mut assignments = Assignments {
        operation: index,
        values: assigned,
    };
    match operation {
        FormOperation::SetConditionalAppearance { .. }
        | FormOperation::SetListConditionalAppearance { .. }
        | FormOperation::AddChoiceLink { .. }
        | FormOperation::RemoveChoiceLink { .. }
        | FormOperation::SetChoiceLinkSource { .. }
        | FormOperation::SetUseAlways { .. } => edit_control(input, xml, operation),
        FormOperation::SetProperty { target, property } => {
            properties::set(input, document::target(xml, target)?, property)
        }
        FormOperation::RemoveProperty { target, key } => {
            properties::remove(document::target(xml, target)?, key)
        }
        FormOperation::SetEvent {
            target,
            event,
            handler,
            require_existing,
        } => properties::event(
            input,
            xml,
            target,
            event,
            handler.as_deref(),
            *require_existing,
        ),
        FormOperation::AddElement {
            parent,
            before,
            element,
        } => elements::add(input, xml, parent, *before, element, &mut assignments),
        FormOperation::AddTablePart { table, part, name } => {
            elements::add_table_part(input, xml, table, part, name, &mut assignments)
        }
        FormOperation::CopyElement {
            target,
            parent,
            before,
            name,
        } => elements::copy(input, xml, target, parent, *before, name, &mut assignments),
        FormOperation::CopyElements {
            targets,
            parent,
            before,
        } => elements::copy_many(input, xml, targets, parent, *before, &mut assignments),
        FormOperation::PasteElements {
            fragment,
            bindings,
            parent,
            before,
        } => transfer::paste(
            input,
            xml,
            fragment,
            bindings,
            (parent, *before),
            &mut assignments,
        ),
        FormOperation::MoveElement {
            target,
            parent,
            before,
        } => elements::relocate(input, xml, target, parent, *before),
        FormOperation::MoveElements {
            targets,
            parent,
            before,
        } => layout::relocate(input, xml, targets, parent, *before),
        FormOperation::GroupElements {
            targets,
            name,
            group,
        } => layout::group(input, xml, targets, name, *group, &mut assignments),
        FormOperation::UngroupElements { targets } => layout::ungroup(input, xml, targets, removed),
        FormOperation::AddDefinition {
            section,
            table,
            parent,
            name,
            properties,
        } => definitions::add(
            input,
            xml,
            *section,
            (parent.as_ref(), table.as_deref()),
            name,
            properties,
            &mut assignments,
        ),
        FormOperation::RenameAttribute { target, name } => {
            let (changes, reference_check) = rename_attribute::rename(input, xml, target, name)?;
            removed.extend(reference_check);
            Ok(changes)
        }
        FormOperation::Remove { target, force } => remove(xml, target, *force, removed),
    }
}

fn edit_control(
    input: &str,
    xml: &Document<'_>,
    operation: &FormOperation,
) -> Result<Vec<Replacement>, FormEditError> {
    match operation {
        FormOperation::SetConditionalAppearance { rules } => {
            super::appearance::change(input, xml.root_element(), rules)
        }
        FormOperation::SetListConditionalAppearance { attribute, rules } => {
            super::appearance::change_list(input, xml, attribute, rules)
        }
        FormOperation::AddChoiceLink {
            target,
            parameter,
            source,
        } => super::choice_link::add(input, document::target(xml, target)?, parameter, source),
        FormOperation::RemoveChoiceLink { target, parameter } => {
            super::choice_link::remove(input, document::target(xml, target)?, parameter)
        }
        FormOperation::SetChoiceLinkSource {
            target,
            parameter,
            source,
        } => super::choice_link::set(input, document::target(xml, target)?, parameter, source),
        FormOperation::SetUseAlways { path, enabled } => {
            super::use_always::set(input, xml.root_element(), path, *enabled)
        }
        _ => Err(invalid("operation", "unsupported_control")),
    }
}

fn remove(
    xml: &Document<'_>,
    target: &FormTarget,
    force: bool,
    removed: &mut Vec<RemovedFormTarget>,
) -> Result<Vec<Replacement>, FormEditError> {
    if matches!(target, FormTarget::Root {}) {
        return Err(invalid("target", "cannot_remove_root"));
    }
    let node = document::target(xml, target)?;
    if !force {
        let paths = references(xml, node);
        if !paths.is_empty() {
            return Err(FormEditError::References {
                target: target.clone(),
                paths,
            });
        }
    }
    // Resolve descendants at this step: prior moves/additions may change the removed tree.
    removed.push(RemovedFormTarget {
        target: target.clone(),
        names: node
            .descendants()
            .filter(|node| document::target_of(*node).is_some())
            .filter_map(|node| node.attribute("name").map(str::to_lowercase))
            .collect(),
        force,
        scan_qualified_strings: false,
    });
    Ok(vec![Replacement {
        range: node.range(),
        text: String::new(),
    }])
}

fn references(xml: &Document<'_>, removed: roxmltree::Node<'_, '_>) -> Vec<String> {
    references_to(xml, removed.descendants(), |node| {
        removed.range().contains(&node.range().start)
    })
}

fn references_to<'a, 'input: 'a>(
    xml: &Document<'input>,
    nodes: impl Iterator<Item = roxmltree::Node<'a, 'input>> + Clone,
    ignored: impl Fn(roxmltree::Node<'_, '_>) -> bool,
) -> Vec<String> {
    let ids: HashSet<i64> = nodes
        .clone()
        .filter(|node| document::element(*node).is_some())
        .filter_map(|node| node.attribute("id")?.parse().ok())
        .collect();
    let targets: Vec<_> = nodes
        .filter_map(|node| {
            document::target_of(node)
                .map(|target| (target, node.attribute("name").unwrap_or_default()))
        })
        .collect();
    let mut paths = Vec::new();
    for node in xml.descendants().filter(roxmltree::Node::is_element) {
        if ignored(node) || node.children().any(|child| child.is_element()) {
            continue;
        }
        if targets
            .iter()
            .any(|(target, name)| super::appearance::references(node, target, name))
        {
            paths.push(format!("ConditionalAppearance@{}", node.range().start));
        }
        if node.tag_name().namespace() != Some(crate::project::forms::FORM_NAMESPACE) {
            continue;
        }
        let Some(text) = node.text() else {
            continue;
        };
        let text = text.trim();
        let local = node.tag_name().name();
        let by_id = referenced_element_id(local, text).is_some_and(|id| ids.contains(&id));
        let by_name = targets
            .iter()
            .any(|(target, name)| named_reference(local, text, target, name));
        if by_id || by_name {
            paths.push(format!("{}@{}", local, node.range().start));
        }
    }
    paths
}

fn referenced_element_id(name: &str, value: &str) -> Option<i64> {
    let is_reference = matches!(
        name,
        "AssociatedTableElementId" | "CommandBar" | "ContextMenu" | "ElementId" | "ItemId"
    ) || name.ends_with("ElementId");
    if is_reference {
        value.trim().parse().ok()
    } else {
        None
    }
}

/// Named element links include an optional command/source prefix and a command suffix.
/// Their namespace is distinct from form commands, attributes and BSL method names.
pub(super) fn element_name_reference<'a>(
    property: &str,
    value: &'a str,
) -> Option<(&'a str, &'a str, &'a str)> {
    let reference = match property {
        "Element" | "Item" => value,
        "CommandSource" => value.strip_prefix("Item.")?,
        "CommandName" => value.strip_prefix("Form.Item.")?,
        _ => return None,
    };
    let offset = value.len() - reference.len();
    let end = reference.find('.').unwrap_or(reference.len());
    (end != 0).then_some((&value[..offset], &reference[..end], &reference[end..]))
}

/// Designer keeps element, attribute and command names in independent namespaces.
fn named_reference(property: &str, value: &str, target: &FormTarget, element_name: &str) -> bool {
    let (name, reference, descendants) = match target {
        FormTarget::Element { .. } => (
            element_name,
            element_name_reference(property, value).map(|(_, name, _)| name),
            false,
        ),
        FormTarget::Attribute { name } => (
            name.as_str(),
            (property.ends_with("DataPath") || matches!(property, "DataSource" | "Path"))
                .then_some(value),
            true,
        ),
        FormTarget::Command { name } => (
            name.as_str(),
            (property == "CommandName")
                .then(|| value.strip_prefix("Form.Command.").unwrap_or(value)),
            false,
        ),
        FormTarget::Root {} | FormTarget::Parameter { .. } => return false,
    };
    reference.is_some_and(|reference| {
        let name = name.to_lowercase();
        let reference = reference.to_lowercase();
        reference == name
            || descendants
                && reference
                    .strip_prefix(&name)
                    .is_some_and(|rest| rest.starts_with('.'))
    })
}
