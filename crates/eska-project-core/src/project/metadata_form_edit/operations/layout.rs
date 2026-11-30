use std::{collections::HashSet, iter, ops::Range};

use roxmltree::{Document, Node};

use super::{
    Assignments,
    elements::{Allocation, insert_child, layout_parent, movable, namespace_fragment},
    references_to,
};
use crate::project::{
    forms::{ElementKind, FORM_NAMESPACE},
    metadata_edit::{Replacement, escape_attribute},
    metadata_form_edit::{
        FormEditError, FormGroupDirection, FormTarget, RemovedFormTarget, document, invalid, render,
    },
};

pub(super) fn selection<'a, 'input>(
    xml: &'a Document<'input>,
    targets: &[FormTarget],
) -> Result<Vec<Node<'a, 'input>>, FormEditError> {
    if targets.is_empty() || targets.len() > 1024 {
        return Err(invalid("targets", "invalid_count"));
    }
    let mut pending = HashSet::with_capacity(targets.len());
    for target in targets {
        match *target {
            FormTarget::Element { id } if pending.insert(id) => (),
            FormTarget::Element { .. } => return Err(invalid("targets", "overlapping_selection")),
            _ => return Err(invalid("targets", "not_layout_element")),
        }
    }
    let mut nodes = Vec::with_capacity(targets.len());
    for node in xml.descendants().filter(Node::is_element) {
        let Some(id) = node
            .attribute("id")
            .and_then(|value| value.parse::<i64>().ok())
        else {
            continue;
        };
        if pending.contains(&id) && document::is_element(node) {
            movable(node)?;
            pending.remove(&id);
            nodes.push(node);
            if pending.is_empty() {
                break;
            }
        }
    }
    if let Some(id) = pending.into_iter().min() {
        return Err(FormEditError::MissingTarget(FormTarget::Element { id }));
    }
    if nodes
        .windows(2)
        .any(|pair| pair[0].range().end > pair[1].range().start)
    {
        return Err(invalid("targets", "overlapping_selection"));
    }
    Ok(nodes)
}

pub(super) fn relocate(
    input: &str,
    xml: &Document<'_>,
    targets: &[FormTarget],
    parent: &FormTarget,
    before: Option<i64>,
) -> Result<Vec<Replacement>, FormEditError> {
    let nodes = selection(xml, targets)?;
    let parent = document::target(xml, parent)?;
    let children = document::child(parent, "ChildItems");
    let scope = children.unwrap_or(parent);
    let anchor = before
        .map(|id| document::target(xml, &FormTarget::Element { id }))
        .transpose()?;
    if anchor.is_some_and(|anchor| nodes.contains(&anchor)) {
        return Err(invalid("before", "selected_anchor"));
    }
    for node in &nodes {
        layout_parent(parent, movable(*node)?)?;
        if node.range().contains(&parent.range().start) {
            return Err(invalid("parent", "cycle"));
        }
    }
    if contiguous(&nodes).is_some()
        && nodes[0].parent() == children
        && nodes.last().copied().and_then(next_element) == anchor
    {
        return Ok(Vec::new());
    }
    let mut fragment = String::new();
    let mut replacements = Vec::with_capacity(nodes.len() + 1);
    for node in nodes {
        let range = node.range();
        fragment.push_str(&namespace_fragment(&input[range.clone()], node, scope)?);
        replacements.push(Replacement {
            range,
            text: String::new(),
        });
    }
    replacements.push(insert_child(input, xml, parent, before, &fragment)?);
    Ok(replacements)
}

pub(super) fn group(
    input: &str,
    xml: &Document<'_>,
    targets: &[FormTarget],
    name: &str,
    direction: FormGroupDirection,
    assigned: &mut Assignments<'_>,
) -> Result<Vec<Replacement>, FormEditError> {
    if targets.len() < 2 {
        return Err(invalid("targets", "invalid_count"));
    }
    let nodes = selection(xml, targets)?;
    let range = contiguous(&nodes).ok_or(invalid("targets", "not_contiguous_siblings"))?;
    let scope = nodes[0]
        .parent()
        .ok_or(invalid("parent", "not_container"))?;
    let parent_kind = scope.parent().and_then(document::element);
    if !matches!(
        parent_kind,
        Some(ElementKind::Form | ElementKind::UsualGroup | ElementKind::Page)
    ) {
        return Err(invalid("parent", "incompatible_element"));
    }
    for node in &nodes {
        super::layout_kind(ElementKind::UsualGroup, movable(*node)?)?;
    }
    let mut allocation = Allocation::new(xml)?;
    allocation.name(name)?;
    let id = allocation.id()?;
    let group = render::tag(scope, "UsualGroup");
    let direction_tag = render::tag(scope, "Group");
    let children = render::tag(scope, "ChildItems");
    let direction = match direction {
        FormGroupDirection::Horizontal => "Horizontal",
        FormGroupDirection::Vertical => "Vertical",
    };
    assigned.push(FormTarget::Element { id }, Some(id));
    Ok(vec![Replacement {
        text: format!(
            "<{group} name=\"{}\" id=\"{id}\"><{direction_tag}>{direction}</{direction_tag}><{children}>{}</{children}></{group}>",
            escape_attribute(name)?,
            &input[range.clone()]
        ),
        range,
    }])
}

pub(super) fn ungroup(
    input: &str,
    xml: &Document<'_>,
    targets: &[FormTarget],
    removed: &mut Vec<RemovedFormTarget>,
) -> Result<Vec<Replacement>, FormEditError> {
    selection(xml, targets)?
        .into_iter()
        .map(|group| {
            if !can_ungroup(group) {
                return Err(invalid("target", "not_plain_group"));
            }
            let target = document::target_of(group).ok_or(invalid("target", "not_element"))?;
            let scope = group.parent().ok_or(invalid("parent", "not_container"))?;
            let parent = scope.parent().ok_or(invalid("parent", "not_container"))?;
            let children = document::child(group, "ChildItems");
            let removed_nodes = iter::once(group).chain(
                group
                    .children()
                    .filter(|child| child.has_tag_name((FORM_NAMESPACE, "ExtendedTooltip"))),
            );
            let references = references_to(xml, removed_nodes.clone(), |node| {
                group.range().contains(&node.range().start)
                    && !children
                        .is_some_and(|children| children.range().contains(&node.range().start))
            });
            if !references.is_empty() {
                return Err(FormEditError::References {
                    target,
                    paths: references,
                });
            }
            let mut text = String::new();
            if let Some(children) = children {
                for child in children.children() {
                    let fragment = &input[child.range()];
                    if child.is_element() {
                        layout_parent(parent, movable(child)?)?;
                        text.push_str(&namespace_fragment(fragment, child, scope)?);
                    } else {
                        text.push_str(fragment);
                    }
                }
            }
            removed.push(RemovedFormTarget {
                target,
                names: removed_nodes
                    .filter_map(|node| node.attribute("name").map(str::to_lowercase))
                    .collect(),
                force: false,
                scan_qualified_strings: false,
            });
            Ok(Replacement {
                range: group.range(),
                text,
            })
        })
        .collect()
}

pub(in super::super) fn can_ungroup(group: Node<'_, '_>) -> bool {
    movable(group).is_ok_and(|kind| kind == ElementKind::UsualGroup)
        && only_identity_attributes(group)
        && group.children().all(|child| {
            child
                .text()
                .is_some_and(|text| child.is_text() && text.trim().is_empty())
                || child.has_tag_name((FORM_NAMESPACE, "ChildItems"))
                    && child.attributes().len() == 0
                || child.has_tag_name((FORM_NAMESPACE, "Group"))
                    && child.attributes().len() == 0
                    && child.children().all(|part| part.is_text())
                    && matches!(
                        child.text(),
                        Some("Horizontal" | "HorizontalIfPossible" | "Vertical")
                    )
                // Designer round trips add an empty tooltip to a newly created group.
                || child.has_tag_name((FORM_NAMESPACE, "ExtendedTooltip"))
                    && only_identity_attributes(child)
                    && child.children().all(|part| {
                        part.is_text() && part.text().is_some_and(|text| text.trim().is_empty())
                    })
        })
}

fn only_identity_attributes(node: Node<'_, '_>) -> bool {
    node.attributes().all(|attribute| {
        attribute.namespace().is_none() && matches!(attribute.name(), "id" | "name")
    })
}

fn next_element<'a, 'input>(node: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    node.next_siblings().skip(1).find(Node::is_element)
}

fn contiguous(nodes: &[Node<'_, '_>]) -> Option<Range<usize>> {
    let first = nodes.first()?;
    let last = nodes.last()?;
    if !nodes
        .windows(2)
        .all(|pair| next_element(pair[0]) == Some(pair[1]))
    {
        return None;
    }
    Some(first.range().start..last.range().end)
}
