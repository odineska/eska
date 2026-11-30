use std::ops::Range;

use roxmltree::{Document, Node};

use super::document;
use crate::project::{
    forms::FORM_NAMESPACE,
    metadata_edit::{Replacement, escape_attribute},
    metadata_form_edit::{FormEditError, FormTarget, RemovedFormTarget, invalid},
    metadata_rename::{same_name, validate_name},
};

const MAX_REPORTED_REFERENCES: usize = 32;

pub(in crate::project::metadata_form_edit) fn can_rename_attribute(node: Node<'_, '_>) -> bool {
    node.has_tag_name((FORM_NAMESPACE, "Attribute"))
        && node.parent().is_some_and(|parent| {
            parent.has_tag_name((FORM_NAMESPACE, "Attributes"))
                && parent.parent() == Some(node.document().root_element())
        })
        && node
            .attribute("id")
            .is_some_and(|id| id.parse::<i64>().is_ok())
        && document::child(node, "MainAttribute")
            .is_none_or(|flag| matches!(flag.text().map(str::trim), Some("false" | "0")))
}

pub(super) fn rename(
    input: &str,
    xml: &Document<'_>,
    target: &FormTarget,
    name: &str,
) -> Result<(Vec<Replacement>, Option<RemovedFormTarget>), FormEditError> {
    let FormTarget::Attribute { name: old } = target else {
        return Err(invalid("target", "unsupported_attribute_rename"));
    };
    let definition = document::target(xml, target)?;
    if !can_rename_attribute(definition) {
        return Err(invalid("target", "unsupported_attribute_rename"));
    }
    validate_name(name).map_err(FormEditError::Name)?;
    if old == name {
        return Ok((Vec::new(), None));
    }
    let container = definition
        .parent()
        .ok_or_else(|| invalid("target", "unsupported_attribute_rename"))?;
    if container.children().any(|sibling| {
        sibling != definition
            && sibling
                .attribute("name")
                .is_some_and(|value| same_name(value, name))
    }) {
        return Err(FormEditError::Collision(name.to_owned()));
    }

    let attribute = definition
        .attribute_node("name")
        .ok_or_else(|| invalid("target", "unsupported_attribute_rename"))?;
    let mut changes = vec![Replacement {
        range: attribute.range_value(),
        text: escape_attribute(name)?,
    }];
    let mut blocked = Vec::new();
    for node in xml.descendants().filter(Node::is_element) {
        if let Some(range) = binding_prefix(input, node) {
            if same_name(&input[range.clone()], old) {
                changes.push(Replacement {
                    range,
                    text: name.to_owned(),
                });
            } else if same_name(&input[range], name) {
                blocked.push(format!("DataPath@{}", node.range().start));
            }
        } else if !localized_caption(node)
            && mentions_either(
                &node
                    .children()
                    .filter(Node::is_text)
                    .filter_map(|child| child.text())
                    .collect::<String>(),
                old,
                name,
            )
        {
            blocked.push(format!("{}@{}", node.tag_name().name(), node.range().start));
        }
        for field in node.attributes() {
            // The name of a declared element, command, parameter or column is its identity,
            // in a separate namespace from the attribute's data binding.
            if field.name() == "name"
                && field.namespace().is_none()
                && document::target_of(node).is_some()
            {
                continue;
            }
            if mentions_either(field.value(), old, name) {
                blocked.push(format!("{}@{}", field.name(), field.range_value().start));
            }
        }
        if blocked.len() >= MAX_REPORTED_REFERENCES {
            blocked.truncate(MAX_REPORTED_REFERENCES);
            break;
        }
    }
    if !blocked.is_empty() {
        return Err(FormEditError::References {
            target: target.clone(),
            paths: blocked,
        });
    }
    Ok((changes, Some(rename_reference_check(old, name))))
}

pub(in crate::project::metadata_form_edit) fn rename_reference_check(
    old: &str,
    new: &str,
) -> RemovedFormTarget {
    let mut names = vec![old.to_lowercase(), new.to_lowercase()];
    names.dedup();
    RemovedFormTarget {
        target: FormTarget::Attribute {
            name: old.to_owned(),
        },
        names,
        force: false,
        scan_qualified_strings: true,
    }
}

fn binding_prefix(input: &str, node: Node<'_, '_>) -> Option<Range<usize>> {
    if !node.has_tag_name((FORM_NAMESPACE, "DataPath"))
        || !node.parent().is_some_and(in_known_element)
        || node.attributes().next().is_some()
        || node.children().count() != 1
    {
        return None;
    }
    let text = node.first_child().filter(Node::is_text)?;
    let value = text.text()?;
    let raw = &input[text.range()];
    // Preserve the exact suffix and whitespace. Entity references and mixed XML require review.
    if raw != value {
        return None;
    }
    let mut parts = value.trim().split('.');
    let prefix = parts.next()?;
    if validate_name(prefix).is_err() || parts.any(|part| validate_name(part).is_err()) {
        return None;
    }
    let start = text.range().start + value.len() - value.trim_start().len();
    Some(start..start + prefix.len())
}

fn in_known_element(node: Node<'_, '_>) -> bool {
    document::element(node).is_some()
        && node
            .ancestors()
            .filter(|ancestor| document::is_element(*ancestor))
            .all(|ancestor| {
                ancestor == node.document().root_element() || document::element(ancestor).is_some()
            })
}

fn localized_caption(node: Node<'_, '_>) -> bool {
    use crate::project::metadata_form_edit::render::CORE;

    node.has_tag_name((CORE, "content"))
        && node.parent().is_some_and(|item| {
            item.has_tag_name((CORE, "item"))
                && item.parent().is_some_and(|caption| {
                    caption.tag_name().namespace() == Some(FORM_NAMESPACE)
                        && matches!(caption.tag_name().name(), "Title" | "ToolTip")
                        && caption
                            .parent()
                            .and_then(document::target_of)
                            .is_some_and(|owner| {
                                !matches!(owner, FormTarget::Element { .. })
                                    || caption.parent().is_some_and(in_known_element)
                            })
                })
        })
}

pub fn identifier_parts(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|ch: char| ch != '_' && !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
}

fn mentions_either(value: &str, old: &str, new: &str) -> bool {
    identifier_parts(value).any(|part| same_name(part, old) || same_name(part, new))
}
