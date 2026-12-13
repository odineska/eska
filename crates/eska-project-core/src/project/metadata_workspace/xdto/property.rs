//! Direct XDTO properties retain their XML identity and unedited definition bytes.

use std::{fmt::Write, ops::Range};

use roxmltree::Node;
use serde::{Deserialize, Serialize};

use super::{BASES, XDTO, XS, append_type};
use crate::project::metadata_edit::{EditError, Replacement, escape_attribute};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct XdtoElementEdit {
    pub owner: String,
    pub name: String,
    pub primitive: String,
    pub lower_bound: u32,
    pub upper_bound: i32,
    pub nillable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XdtoProperty {
    pub name: Option<String>,
    pub reference: Option<String>,
    pub form: Option<String>,
    pub local_name: Option<String>,
    pub qualified: Option<bool>,
    pub type_name: Option<String>,
    pub type_namespace: Option<String>,
    pub lower_bound: Option<u32>,
    pub upper_bound: Option<i32>,
    pub nillable: Option<bool>,
    pub editable: bool,
}

pub(super) fn summaries(owner: Node<'_, '_>) -> Vec<XdtoProperty> {
    children(owner)
        .map(|node| {
            let raw = node.attribute("type");
            let resolved = raw.and_then(|value| qname(node, value));
            XdtoProperty {
                name: node.attribute("name").map(str::to_owned),
                reference: node.attribute("ref").map(str::to_owned),
                form: node
                    .attribute("ref")
                    .is_none()
                    .then(|| form(node).to_owned()),
                local_name: node
                    .attribute("localName")
                    .or_else(|| node.attribute("name"))
                    .map(str::to_owned),
                qualified: node.attribute("qualified").and_then(boolean),
                type_name: resolved.map(|(_, name)| name).or(raw).map(str::to_owned),
                type_namespace: resolved.map(|(ns, _)| ns.to_owned()),
                lower_bound: number(node, "lowerBound", 1),
                upper_bound: number(node, "upperBound", 1),
                nillable: flag(node, "nillable", false),
                editable: writable(node),
            }
        })
        .collect()
}

pub(super) fn plan(
    input: &str,
    root: Node<'_, '_>,
    edit: &XdtoElementEdit,
    insert: bool,
) -> Result<Vec<Replacement>, EditError> {
    if !BASES.contains(&edit.primitive.as_str())
        || edit.upper_bound < -1
        || edit.upper_bound >= 0
            && u32::try_from(edit.upper_bound).is_ok_and(|upper| upper < edit.lower_bound)
    {
        return Err(EditError::InvalidValue);
    }
    let mut owners =
        super::type_nodes(root).filter(|node| node.attribute("name") == Some(&edit.owner));
    let owner = owners
        .next()
        .filter(|node| node.has_tag_name((XDTO, "objectType")))
        .ok_or(EditError::UnsupportedValue)?;
    if owners.next().is_some() {
        return Err(EditError::InvalidValue);
    }
    if insert {
        if crate::project::metadata_rename::validate_name(&edit.name).is_err() {
            return Err(EditError::InvalidValue);
        }
        check_addition(root, owner, Some(&edit.name))?;
        let name = escape_attribute(&edit.name)?;
        let primitive = &edit.primitive;
        let mut element = format!(
            "<property xmlns=\"{XDTO}\" xmlns:xs=\"{XS}\" name=\"{name}\" type=\"xs:{primitive}\""
        );
        properties(edit, 1, 1, false, |key, value| {
            let _ = write!(element, " {key}=\"{value}\"");
        });
        element.push_str("/>");
        return Ok(vec![append_type(input, owner, &element)?]);
    }
    let mut candidates = children(owner).filter(|node| node.attribute("name") == Some(&edit.name));
    let node = candidates
        .next()
        .filter(|node| writable(*node))
        .ok_or(EditError::UnsupportedValue)?;
    if candidates.next().is_some() {
        return Err(EditError::InvalidValue);
    }
    update(input, node, edit)
}

pub(super) fn can_add(root: Node<'_, '_>, owner: Node<'_, '_>) -> bool {
    owner.has_tag_name((XDTO, "objectType")) && check_addition(root, owner, None).is_ok()
}

fn check_addition(
    root: Node<'_, '_>,
    owner: Node<'_, '_>,
    name: Option<&str>,
) -> Result<(), EditError> {
    if owner.attribute("base").is_some()
        || flag(owner, "mixed", false) != Some(false)
        || flag(owner, "open", false) != Some(false)
        || owner
            .children()
            .any(|node| node.is_element() && !node.has_tag_name((XDTO, "property")))
    {
        return Err(EditError::UnsupportedValue);
    }
    for property in children(owner) {
        let local = if let Some(reference) = property.attribute("ref") {
            let (namespace, local) =
                qname(property, reference).ok_or(EditError::UnsupportedValue)?;
            if root.attribute("targetNamespace") != Some(namespace) {
                return Err(EditError::UnsupportedValue);
            }
            let mut candidates =
                children(root).filter(|node| node.attribute("name") == Some(local));
            let target = candidates.next().ok_or(EditError::UnsupportedValue)?;
            if candidates.next().is_some()
                || target.attribute("ref").is_some()
                || form(target) == "Text"
            {
                return Err(EditError::UnsupportedValue);
            }
            if name.is_some_and(|name| crate::project::metadata_rename::same_name(local, name)) {
                return Err(EditError::InvalidValue);
            }
            target.attribute("localName").unwrap_or(local)
        } else {
            if !matches!(form(property), "Element" | "Attribute") {
                return Err(EditError::UnsupportedValue);
            }
            property
                .attribute("localName")
                .or_else(|| property.attribute("name"))
                .ok_or(EditError::UnsupportedValue)?
        };
        // Conservatively reject reused local names even if qualification may distinguish them.
        if name.is_some_and(|name| {
            local == name
                || property.attribute("name").is_some_and(|existing| {
                    crate::project::metadata_rename::same_name(existing, name)
                })
        }) {
            return Err(EditError::InvalidValue);
        }
    }
    Ok(())
}

fn update(
    input: &str,
    node: Node<'_, '_>,
    edit: &XdtoElementEdit,
) -> Result<Vec<Replacement>, EditError> {
    let mut changes = Vec::new();
    let mut added = String::new();
    let ty = node.attribute_node("type").ok_or(EditError::InvalidXml)?;
    if let Some((prefix, before)) = ty.value().split_once(':') {
        if before != edit.primitive {
            changes.push(Replacement {
                range: ty.range_value(),
                text: format!("{prefix}:{}", edit.primitive),
            });
        }
    } else {
        return Err(EditError::UnsupportedValue);
    }
    properties(
        edit,
        number(node, "lowerBound", 1).ok_or(EditError::InvalidXml)?,
        number(node, "upperBound", 1).ok_or(EditError::InvalidXml)?,
        flag(node, "nillable", false).ok_or(EditError::InvalidXml)?,
        |key, value| {
            if let Some(attr) = node.attribute_node(key) {
                changes.push(Replacement {
                    range: attr.range_value(),
                    text: value,
                });
            } else {
                let _ = write!(added, " {key}=\"{value}\"");
            }
        },
    );
    if !added.is_empty() {
        changes.push(Replacement {
            range: attribute_position(input, node)?,
            text: added,
        });
    }
    Ok(changes)
}

fn properties(
    edit: &XdtoElementEdit,
    lower: u32,
    upper: i32,
    nil: bool,
    mut record: impl FnMut(&str, String),
) {
    if edit.lower_bound != lower {
        record("lowerBound", edit.lower_bound.to_string());
    }
    if edit.upper_bound != upper {
        record("upperBound", edit.upper_bound.to_string());
    }
    if edit.nillable != nil {
        record("nillable", edit.nillable.to_string());
    }
}

fn attribute_position(input: &str, node: Node<'_, '_>) -> Result<Range<usize>, EditError> {
    let start = node.range().start;
    let mut quote = None;
    for (offset, ch) in input[node.range()].char_indices() {
        match (quote, ch) {
            (Some(mark), ch) if mark == ch => quote = None,
            (None, '\'' | '"') => quote = Some(ch),
            (None, '>') => {
                let end = start + offset;
                let end = end - usize::from(input.as_bytes().get(end - 1) == Some(&b'/'));
                return Ok(end..end);
            }
            _ => {}
        }
    }
    Err(EditError::InvalidXml)
}

fn writable(node: Node<'_, '_>) -> bool {
    node.attribute("name").is_some()
        && form(node) == "Element"
        && node.attributes().all(|attr| {
            attr.namespace().is_none()
                && matches!(
                    attr.name(),
                    "name"
                        | "type"
                        | "form"
                        | "localName"
                        | "qualified"
                        | "lowerBound"
                        | "upperBound"
                        | "nillable"
                )
        })
        && node.children().all(|child| {
            child.is_comment()
                || child.is_text() && child.text().is_none_or(|text| text.trim().is_empty())
        })
        && node
            .attribute("qualified")
            .is_none_or(|value| boolean(value).is_some())
        && flag(node, "nillable", false).is_some()
        && matches!((number::<u32>(node,"lowerBound",1),number::<i32>(node,"upperBound",1)),
            (Some(lower),Some(upper)) if upper == -1 || u32::try_from(upper).is_ok_and(|upper| lower <= upper))
        && node
            .attribute("type")
            .and_then(|value| qname(node, value))
            .is_some_and(|(namespace, name)| {
                namespace == XS
                    && BASES.contains(&name)
                    && node.attribute("type").is_some_and(|ty| ty.contains(':'))
            })
}

fn children<'a, 'input>(owner: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    owner
        .children()
        .filter(|node| node.has_tag_name((XDTO, "property")))
}

fn form<'a>(node: Node<'a, '_>) -> &'a str {
    node.attribute("form").unwrap_or("Element")
}

fn qname<'a>(node: Node<'a, '_>, value: &'a str) -> Option<(&'a str, &'a str)> {
    if let Some((prefix, local)) = value.split_once(':') {
        if prefix.is_empty() || local.is_empty() || local.contains(':') {
            return None;
        }
        Some((node.lookup_namespace_uri(Some(prefix))?, local))
    } else {
        Some((node.default_namespace().unwrap_or_default(), value))
    }
}

fn number<T: std::str::FromStr>(node: Node<'_, '_>, attr: &str, default: T) -> Option<T> {
    node.attribute(attr)
        .map_or(Some(default), |value| value.parse().ok())
}

fn flag(node: Node<'_, '_>, attr: &str, default: bool) -> Option<bool> {
    node.attribute(attr).map_or(Some(default), boolean)
}

fn boolean(value: &str) -> Option<bool> {
    match value {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::metadata_workspace::xdto::{XdtoTypeOperation, parse, type_plan};

    fn element(name: &str, lower_bound: u32, upper_bound: i32) -> XdtoElementEdit {
        XdtoElementEdit {
            owner: "Запрос".to_owned(),
            name: name.to_owned(),
            primitive: "string".to_owned(),
            lower_bound,
            upper_bound,
            nillable: true,
        }
    }

    #[test]
    fn adds_optional_nil_and_unbounded_elements_without_changing_refs_or_inline_types() {
        let input = format!(
            "\u{feff}<p:package xmlns:p=\"{XDTO}\" xmlns:tns=\"urn:test\" targetNamespace=\"urn:test\">\r\n\t<p:property name=\"Ответ\" localName=\"XMLResponse\"/>\r\n\t<p:objectType name=\"Запрос\" ordered=\"true\">\r\n\t\t<p:property ref=\"tns:Ответ\"/>\r\n\t\t<p:property name=\"Неизменное\" localName=\"xml-inline\"><p:typeDef/></p:property>\r\n\t</p:objectType>\r\n</p:package>\r\n"
        );
        let add = |name, upper| XdtoTypeOperation::AddElement {
            element: element(name, 0, upper),
        };
        let single = type_plan(&input, &add("Содержание", 1)).unwrap();
        let multi = type_plan(single.output(), &add("Элементы", -1)).unwrap();
        let document = parse(multi.output()).unwrap();
        let model = super::super::type_nodes(document.root_element())
            .next()
            .unwrap();
        let props = summaries(model);
        assert_eq!(props.len(), 4);
        assert_eq!(props[0].reference.as_deref(), Some("tns:Ответ"));
        assert!(!props[1].editable);
        assert_eq!(
            (
                props[2].lower_bound,
                props[2].upper_bound,
                props[2].nillable
            ),
            (Some(0), Some(1), Some(true))
        );
        assert_eq!(
            (props[3].lower_bound, props[3].upper_bound),
            (Some(0), Some(-1))
        );
        for plan in [&single, &multi] {
            let edit = &plan.replacements()[0];
            assert!(edit.range.is_empty());
            assert_eq!(plan.output().replacen(&edit.text, "", 1), plan.original());
        }
        assert!(type_plan(&input, &add("XMLResponse", 1)).is_err());
        assert!(type_plan(&input, &add("Ответ", 1)).is_err());
        assert!(type_plan(&input, &add("xml-inline", 1)).is_err());
        assert!(type_plan(&input, &add("Некорректное", -2)).is_err());
        assert!(
            type_plan(
                &input.replace("ordered=\"true\"", "base=\"tns:Parent\""),
                &add("Новое", 1)
            )
            .is_err()
        );
    }

    #[test]
    fn edits_only_the_requested_attributes_and_rejects_non_elements() {
        let input = format!(
            r#"<package xmlns="{XDTO}" xmlns:x="{XS}" targetNamespace="urn:test"><objectType name="Запрос"><property name="Код" type='x:string' localName='id' qualified='0' nillable='1'/><property name="Атрибут" form="Attribute" type="x:string"/><property name="Фикс" type="x:string" default="x" fixed="true"/></objectType></package>"#
        );
        let mut edit = element("Код", 0, -1);
        edit.primitive = "boolean".into();
        let after = type_plan(&input, &XdtoTypeOperation::SetElement { element: edit }).unwrap();
        assert_eq!(after.output(),input.replace("type='x:string' localName='id' qualified='0' nillable='1'","type='x:boolean' localName='id' qualified='0' nillable='1' lowerBound=\"0\" upperBound=\"-1\""));
        let noop = element("Код", 1, 1);
        assert!(
            type_plan(&input, &XdtoTypeOperation::SetElement { element: noop })
                .unwrap()
                .is_empty()
        );
        for name in ["Атрибут", "Фикс"] {
            assert!(
                type_plan(
                    &input,
                    &XdtoTypeOperation::SetElement {
                        element: element(name, 0, -1)
                    }
                )
                .is_err()
            );
        }
        assert!(
            type_plan(
                &input,
                &XdtoTypeOperation::SetElement {
                    element: element("Код", 2, 1)
                }
            )
            .is_err()
        );
    }
}
