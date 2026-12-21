//! XML identity discovery is namespace-aware; only IDs owned by a copied subtree are allocated.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use roxmltree::{Document, Node};

use super::{ObjectError, invalid};
use crate::project::{
    metadata_edit::{
        EditError, EditPlan, Replacement, escape_xml,
        types::{indentation, newline},
    },
    metadata_rename::{ReferenceRename, XmlAnalysis},
};

pub const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
pub const XR: &str = "http://v8.1c.ru/8.3/xcf/readable";
const PREDEFINED: &str = "http://v8.1c.ru/8.3/xcf/predef";
const SCHEME: &str = "http://v8.1c.ru/8.3/xcf/scheme";

pub fn document(input: &str) -> Result<Document<'_>, ObjectError> {
    Document::parse(input).map_err(|_| EditError::InvalidXml.into())
}

pub fn properties<'a>(node: Node<'a, 'a>) -> Result<Node<'a, 'a>, ObjectError> {
    node.children()
        .find(|child| child.has_tag_name((MD, "Properties")))
        .ok_or_else(|| EditError::InvalidXml.into())
}

pub fn name<'a>(node: Node<'a, 'a>) -> Result<Node<'a, 'a>, ObjectError> {
    properties(node)?
        .children()
        .find(|child| child.has_tag_name((MD, "Name")))
        .ok_or_else(|| EditError::InvalidXml.into())
}

pub fn ignorable_profile_node(node: Node<'_, '_>) -> bool {
    node.is_comment() || (node.is_text() && node.text().is_some_and(|text| text.trim().is_empty()))
}

pub fn profile_scalar<'a>(node: Node<'a, '_>, tag: (&str, &str)) -> Option<&'a str> {
    if !node.has_tag_name(tag) || node.attributes().len() != 0 {
        return None;
    }
    let mut text = node.children().filter(|child| !child.is_comment());
    let value = text.next().filter(Node::is_text)?.text()?.trim();
    text.next().is_none().then_some(value)
}
pub fn variable_string_type(node: Node<'_, '_>) -> bool {
    const V8: &str = "http://v8.1c.ru/8.1/data/core";
    const XS: &str = "http://www.w3.org/2001/XMLSchema";
    let mut children = node
        .children()
        .filter(|child| !ignorable_profile_node(*child));
    let (Some(kind), Some(qualifiers), None) = (children.next(), children.next(), children.next())
    else {
        return false;
    };
    let Some((prefix, local)) =
        profile_scalar(kind, (V8, "Type")).and_then(|text| text.split_once(':'))
    else {
        return false;
    };
    if local != "string"
        || kind.lookup_namespace_uri(Some(prefix)) != Some(XS)
        || !qualifiers.has_tag_name((V8, "StringQualifiers"))
        || qualifiers.attributes().len() != 0
    {
        return false;
    }
    let mut fields = qualifiers
        .children()
        .filter(|child| !ignorable_profile_node(*child));
    fields
        .next()
        .and_then(|field| profile_scalar(field, (V8, "Length")))
        == Some("0")
        && fields
            .next()
            .and_then(|field| profile_scalar(field, (V8, "AllowedLength")))
            == Some("Variable")
        && fields.next().is_none()
}

/// The exact native exchange payloads currently shared by module and rights validation.
pub enum SimpleExchangeContent<'a> {
    Empty,
    Document(&'a str),
}

pub fn simple_exchange_content<'a>(
    content: Node<'a, '_>,
    version: &str,
) -> Option<SimpleExchangeContent<'a>> {
    const EXT: &str = "http://v8.1c.ru/8.3/xcf/extrnprops";
    if !content.has_tag_name((EXT, "ExchangePlanContent"))
        || content.attributes().len() != 1
        || content.attribute("version") != Some(version)
    {
        return None;
    }
    let mut items = content
        .children()
        .filter(|child| !ignorable_profile_node(*child));
    let Some(item) = items.next() else {
        return Some(SimpleExchangeContent::Empty);
    };
    if items.next().is_some() || !item.has_tag_name((EXT, "Item")) || item.attributes().len() != 0 {
        return None;
    }
    let mut fields = item
        .children()
        .filter(|child| !ignorable_profile_node(*child));
    let member = profile_scalar(fields.next()?, (EXT, "Metadata"))?.strip_prefix("Document.")?;
    if member.is_empty()
        || member.contains('.')
        || profile_scalar(fields.next()?, (EXT, "AutoRecord"))? != "Deny"
        || fields.next().is_some()
    {
        return None;
    }
    Some(SimpleExchangeContent::Document(member))
}

pub fn generated(input: &str) -> Result<Vec<String>, ObjectError> {
    Ok(document(input)?
        .descendants()
        .filter(|node| node.has_tag_name((XR, "GeneratedType")))
        .filter_map(|node| node.attribute("name").map(str::to_owned))
        .collect())
}

pub fn owned_ids(
    input: &str,
    selection: Option<&Range<usize>>,
) -> Result<BTreeSet<String>, ObjectError> {
    let parsed = document(input)?;
    let mut result = BTreeSet::new();
    for node in parsed
        .descendants()
        .filter(Node::is_element)
        .filter(|node| {
            selection.is_none_or(|range| {
                range.start <= node.range().start && node.range().end <= range.end
            })
        })
    {
        let value = if node.tag_name().namespace() == Some(MD) {
            node.attribute("uuid")
        } else if node.has_tag_name((PREDEFINED, "Item")) {
            node.attribute("id")
        } else if node.tag_name().namespace() == Some(SCHEME) {
            node.attribute("uuid")
        } else if node.has_tag_name((XR, "ThisNode"))
            || (node.tag_name().namespace() == Some(XR)
                && matches!(node.tag_name().name(), "TypeId" | "ValueId")
                && node
                    .parent_element()
                    .is_some_and(|parent| parent.has_tag_name((XR, "GeneratedType"))))
        {
            node.text()
        } else {
            None
        };
        if let Some(value) = value {
            if !valid_uuid(value) {
                return Err(invalid("identity", "invalid_source_uuid"));
            }
            if value != "00000000-0000-0000-0000-000000000000" {
                result.insert(value.to_ascii_lowercase());
            }
        }
    }
    Ok(result)
}

pub fn identities(
    owned: &BTreeSet<String>,
    saved: Option<&BTreeMap<String, String>>,
) -> Result<BTreeMap<String, String>, ObjectError> {
    if let Some(saved) = saved {
        let keys: BTreeSet<_> = saved.keys().cloned().collect();
        let values: BTreeSet<_> = saved
            .values()
            .map(|value| value.to_ascii_lowercase())
            .collect();
        if keys != *owned
            || values.len() != saved.len()
            || values
                .iter()
                .any(|value| !valid_new_uuid(value) || owned.contains(value))
        {
            return Err(invalid("identities", "invalid_mapping"));
        }
        return Ok(saved.clone());
    }
    owned
        .iter()
        .map(|old| {
            Ok((
                old.clone(),
                crate::project::metadata_create::allocate_uuid().map_err(ObjectError::Identity)?,
            ))
        })
        .collect()
}

pub fn valid_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

pub fn valid_new_uuid(value: &str) -> bool {
    valid_uuid(value)
        && value.as_bytes()[14] == b'4'
        && matches!(value.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
}

/// Metadata paths/types are resolved by the same engine used by rename; free strings remain untouched.
pub fn copy_xml(
    input: &str,
    rename: &ReferenceRename,
    declarations: &[Range<usize>],
    identities: &BTreeMap<String, String>,
) -> Result<(String, XmlAnalysis), ObjectError> {
    let analysis = rename.analyze_xml(input, declarations)?;
    let mut changes: Vec<_> = analysis
        .replacements
        .iter()
        .map(|change| Replacement {
            range: change.range.clone(),
            text: change.after.clone(),
        })
        .collect();
    let parsed = document(input)?;
    for node in parsed.descendants().filter(Node::is_element) {
        for attribute in node.attributes() {
            if let Some(value) = identities.get(&attribute.value().to_ascii_lowercase()) {
                changes.push(Replacement {
                    range: attribute.range_value(),
                    text: value.clone(),
                });
            }
        }
        if node.children().any(|child| child.is_element())
            || matches!(
                node.tag_name().name(),
                "Comment" | "content" | "Title" | "ToolTip"
            )
        {
            continue;
        }
        for text in node.children().filter(Node::is_text) {
            if let Some(value) = text
                .text()
                .and_then(|value| identities.get(&value.to_ascii_lowercase()))
            {
                changes.push(Replacement {
                    range: text.range(),
                    text: value.clone(),
                });
            }
        }
    }
    let result = EditPlan::from_replacements(input, changes)?
        .output()
        .to_owned();
    document(&result)?;
    Ok((result, analysis))
}

/// Parent declarations are small semantic references; copying does not rewrite unrelated root settings.
pub fn add_reference(
    input: &str,
    parent_range: Range<usize>,
    tag: &str,
    name: &str,
) -> Result<String, ObjectError> {
    let parsed = document(input)?;
    let parent = parsed
        .descendants()
        .find(|node| node.is_element() && node.range() == parent_range)
        .ok_or(EditError::Conflict)?;
    let children = parent
        .children()
        .find(|node| node.has_tag_name((MD, "ChildObjects")));
    let scope = children.unwrap_or(parent);
    let prefix = if scope.default_namespace() == Some(MD) {
        String::new()
    } else {
        scope
            .lookup_prefix(MD)
            .map(|prefix| format!("{prefix}:"))
            .ok_or(EditError::InvalidXml)?
    };
    let fragment = format!("<{prefix}{tag}>{}</{prefix}{tag}>", escape_xml(name)?);
    insert_child(input, parent_range, Fragment::Verbatim(&fragment))
}

#[derive(Clone, Copy)]
pub enum Fragment<'a, 'input> {
    Generated(Node<'a, 'input>),
    Verbatim(&'a str),
}

/// Keep scalar text and the lexical spelling of generated tags intact.
fn render_generated(
    input: &str,
    node: Node<'_, '_>,
    separator: &str,
    unit: &str,
    out: &mut String,
) {
    let range = node.range();
    if !node.has_children() || !node.children().all(|child| child.is_element()) {
        out.push_str(&input[range]);
        return;
    }
    let child_separator = format!("{separator}{unit}");
    let mut cursor = range.start;
    for child in node.children() {
        let bounds = child.range();
        out.push_str(&input[cursor..bounds.start]);
        out.push_str(&child_separator);
        render_generated(input, child, &child_separator, unit, out);
        cursor = bounds.end;
    }
    out.push_str(separator);
    out.push_str(&input[cursor..range.end]);
}

struct ChildLayout<'a> {
    base: String,
    child_indent: String,
    unit: &'a str,
    eol: &'a str,
}

fn child_layout<'a>(
    input: &'a str,
    container: Node<'_, '_>,
    tag: Option<roxmltree::ExpandedName<'_, '_>>,
) -> ChildLayout<'a> {
    let indent = |node: Node<'_, '_>| indentation(input, node.range().start);
    let peers = container
        .children()
        .rev()
        .filter(Node::is_element)
        .filter(|node| indent(*node).is_some());
    let peer = peers
        .clone()
        .find(|node| Some(node.tag_name()) == tag)
        .or_else(|| peers.into_iter().next());
    let step = |node: Node<'_, '_>| {
        let parent_indent = indent(node.parent_element()?)?;
        indent(node)?
            .strip_prefix(parent_indent)
            .filter(|s| !s.is_empty())
    };
    let unit = peer
        .and_then(|node| node.children().filter(Node::is_element).find_map(step))
        .or_else(|| peer.and_then(step))
        .or_else(|| container.ancestors().find_map(step))
        .unwrap_or("\t");
    let base = container
        .ancestors()
        .filter(Node::is_element)
        .enumerate()
        .find_map(|(depth, node)| indent(node).map(|s| format!("{s}{}", unit.repeat(depth))))
        .unwrap_or_default();
    let anchor = peer.unwrap_or(container).range().start;
    let eol = input[..anchor].rfind(['\r', '\n']).map_or_else(
        || newline(input),
        |pos| {
            if input[..=pos].ends_with("\r\n") {
                "\r\n"
            } else {
                &input[pos..=pos]
            }
        },
    );
    let child_indent = peer
        .and_then(indent)
        .map_or_else(|| format!("{base}{unit}"), str::to_owned);
    ChildLayout {
        base,
        child_indent,
        unit,
        eol,
    }
}

pub fn insert_child(
    input: &str,
    parent_range: Range<usize>,
    fragment: Fragment<'_, '_>,
) -> Result<String, ObjectError> {
    let parsed = document(input)?;
    let parent = parsed
        .descendants()
        .find(|node| node.is_element() && node.range() == parent_range)
        .ok_or(EditError::Conflict)?;
    let children = parent
        .children()
        .find(|node| node.has_tag_name((MD, "ChildObjects")));
    let prefix = if parent.default_namespace() == Some(MD) {
        String::new()
    } else {
        parent
            .lookup_prefix(MD)
            .map(|prefix| format!("{prefix}:"))
            .ok_or(EditError::InvalidXml)?
    };
    let container = children.unwrap_or(parent);
    let tag = match fragment {
        Fragment::Generated(root) => Some(root.tag_name()),
        Fragment::Verbatim(_) => None,
    };
    let ChildLayout {
        base,
        child_indent,
        unit,
        eol,
    } = child_layout(input, container, tag);
    let separator = format!("{eol}{child_indent}");
    let inner_separator = if children.is_none() {
        format!("{separator}{unit}")
    } else {
        separator.clone()
    };
    let mut text = match fragment {
        Fragment::Generated(root) => {
            let mut text = String::new();
            render_generated(
                root.document().input_text(),
                root,
                &inner_separator,
                unit,
                &mut text,
            );
            text
        }
        Fragment::Verbatim(raw) => raw.to_owned(),
    };
    if children.is_none() {
        text = format!(
            "<{prefix}ChildObjects>{inner_separator}{text}{separator}</{prefix}ChildObjects>"
        );
    }
    let bounds = container.range();
    let source = &input[bounds.clone()];
    let (range, text) = if let Some(open) = source.strip_suffix("/>") {
        let qualified = open[1..]
            .split_ascii_whitespace()
            .next()
            .ok_or(EditError::InvalidXml)?;
        (
            bounds.end - 2..bounds.end,
            format!(">{separator}{text}{eol}{base}</{qualified}>"),
        )
    } else {
        let close = bounds.start + source.rfind("</").ok_or(EditError::InvalidXml)?;
        indentation(input, close).map_or_else(
            || (close..close, format!("{separator}{text}{eol}{base}")),
            |trailing| {
                // Keep the closing tag's original EOL and indent together, even in a mixed-EOL file.
                let line_start = close - trailing.len();
                let before = &input[..line_start];
                let at = before
                    .strip_suffix("\r\n")
                    .or_else(|| before.strip_suffix(['\r', '\n']))
                    .map_or(line_start, str::len);
                (at..at, format!("{separator}{text}"))
            },
        )
    };
    let output = EditPlan::from_replacements(input, vec![Replacement { range, text }])?
        .output()
        .to_owned();
    document(&output)?;
    Ok(output)
}

pub fn remove(input: &str, range: Range<usize>) -> Result<String, ObjectError> {
    Ok(EditPlan::from_replacements(
        input,
        vec![Replacement {
            range,
            text: String::new(),
        }],
    )?
    .output()
    .to_owned())
}
