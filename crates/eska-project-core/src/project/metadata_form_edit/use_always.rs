//! Edit one "Use always" membership without rewriting neighbouring XML.

use std::collections::BTreeSet;

use roxmltree::Node;

use super::{FormEditError, document, invalid, render};
use crate::project::{
    forms::FORM_NAMESPACE,
    metadata_edit::{Replacement, escape_xml, types::CFG},
    metadata_rename::validate_name,
};

const DCS_SETTINGS: &str = "http://v8.1c.ru/8.1/data-composition-system/settings";
const CORE: &str = "http://v8.1c.ru/8.1/data/core";

pub(super) fn one<'a, 'i>(node: Node<'a, 'i>, namespace: &str, name: &str) -> Option<Node<'a, 'i>> {
    let mut matches = node
        .children()
        .filter(|n| n.has_tag_name((namespace, name)));
    let child = matches.next()?;
    matches.next().is_none().then_some(child)
}

pub(super) fn scalar<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    if node.attributes().len() != 0 || node.children().any(|n| !n.is_text()) {
        return None;
    }
    node.text()
}

pub(super) fn main_attribute<'a, 'i>(root: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    if !root.has_tag_name((FORM_NAMESPACE, "Form")) {
        return None;
    }
    let attrs = one(root, FORM_NAMESPACE, "Attributes")?;
    let mut main = attrs.children().filter(|node| {
        node.has_tag_name((FORM_NAMESPACE, "Attribute"))
            && one(*node, FORM_NAMESPACE, "MainAttribute")
                .and_then(scalar)
                .is_some_and(|v| matches!(v, "true" | "1"))
    });
    let node = main.next()?;
    let name = node.attribute("name")?;
    (main.next().is_none()
        && validate_name(name).is_ok()
        && attrs
            .children()
            .filter(|n| {
                n.has_tag_name((FORM_NAMESPACE, "Attribute"))
                    && n.attribute("name")
                        .is_some_and(|other| other.to_lowercase() == name.to_lowercase())
            })
            .take(2)
            .count()
            == 1)
        .then_some(node)
}

pub(super) fn field_list<'a, 'i>(
    attr: Node<'a, 'i>,
) -> Option<(Option<Node<'a, 'i>>, BTreeSet<&'a str>)> {
    let mut lists = attr
        .children()
        .filter(|n| n.has_tag_name((FORM_NAMESPACE, "UseAlways")));
    let Some(list) = lists.next() else {
        return Some((None, BTreeSet::new()));
    };
    if lists.next().is_some() || list.attributes().len() != 0 {
        return None;
    }
    let mut values = BTreeSet::new();
    for node in list.children() {
        if node.is_text() && node.text().is_some_and(|s| s.trim().is_empty()) {
            continue;
        }
        if !node.has_tag_name((FORM_NAMESPACE, "Field")) {
            return None;
        }
        let value = scalar(node)?;
        if value.trim() != value || value.is_empty() || !values.insert(value) {
            return None;
        }
    }
    Some((Some(list), values))
}

pub(super) fn declared_type<'a>(attr: Node<'a, '_>) -> Option<&'a str> {
    let types = one(attr, FORM_NAMESPACE, "Type")?;
    let member = one(types, CORE, "Type")?;
    if types.children().filter(Node::is_element).count() != 1 {
        return None;
    }
    let (prefix, name) = scalar(member)?.split_once(':')?;
    (member.lookup_namespace_uri(Some(prefix)) == Some(CFG)).then_some(name)
}

/// The narrow manual profile is a single projection of explicitly named
/// columns from the own table. Reject expressions, joins, multiple queries,
/// duplicate output aliases and anything else whose output we cannot prove.
pub fn manual_projection<'a>(query: &'a str, table: &str) -> Option<Vec<(&'a str, &'a str)>> {
    if query.len() > 32 * 1024 {
        return None;
    }
    let (family, object) = table.split_once('.')?;
    let source_family = match family {
        "Catalog" => "справочник",
        "Document" => "документ",
        _ => return None,
    };
    let mut words = query.split_whitespace();
    if words.next()?.to_lowercase() != "выбрать" {
        return None;
    }
    let mut aliases = BTreeSet::new();
    let mut projected = Vec::new();
    let source = loop {
        let (qualifier, column) = words.next()?.split_once('.')?;
        if words.next()?.to_lowercase() != "как" {
            return None;
        }
        let next = words.next()?;
        let output = next.strip_suffix(',').unwrap_or(next);
        for ident in [qualifier, column, output] {
            validate_name(ident).ok()?;
        }
        if projected.len() >= 256 || !aliases.insert(output.to_lowercase()) {
            return None;
        }
        projected.push((qualifier, column, output));
        if next.ends_with(',') {
            continue;
        }
        if words.next()?.to_lowercase() != "из" {
            return None;
        }
        let (kind, name) = words.next()?.split_once('.')?;
        if kind.to_lowercase() != source_family
            || name != object
            || words.next()?.to_lowercase() != "как"
        {
            return None;
        }
        let table_alias = words.next()?;
        validate_name(table_alias).ok()?;
        if words.next().is_some() {
            return None;
        }
        break table_alias;
    };
    let result: Vec<_> = projected
        .into_iter()
        .map(|(qualifier, column, output)| (qualifier == source).then_some((column, output)))
        .collect::<Option<_>>()?;
    result
        .iter()
        .any(|(column, output)| *column == "Ссылка" && *output == "Ссылка")
        .then_some(result)
}

struct List<'a> {
    table: &'a str,
    projection: Option<Vec<(&'a str, &'a str)>>,
}

fn is_blank_text(node: Node<'_, '_>) -> bool {
    node.is_text() && node.text().is_some_and(|text| text.trim().is_empty())
}

fn settings_envelope(node: Node<'_, '_>, names: &[&str]) -> bool {
    let mut children = node.children().filter(|child| !is_blank_text(*child));
    node.attributes().len() == 0
        && names.iter().all(|name| {
            children
                .next()
                .is_some_and(|child| child.has_tag_name((DCS_SETTINGS, *name)))
        })
        && children.next().is_none()
}

fn settings_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, ch)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                ch == b'-'
            } else {
                ch.is_ascii_hexdigit()
            }
        })
}

/// Designer can export default list settings with user-setting IDs but no
/// actual filter, sort, appearance or grouping rules. Match that structure
/// without authoring or rewriting any settings.
fn default_manual_list_settings(node: Node<'_, '_>) -> Option<()> {
    let groups = ["filter", "order", "conditionalAppearance"];
    if !settings_envelope(
        node,
        &[
            groups[0],
            groups[1],
            groups[2],
            "itemsViewMode",
            "itemsUserSettingID",
        ],
    ) || scalar(one(node, DCS_SETTINGS, "itemsViewMode")?)? != "Normal"
    {
        return None;
    }
    let mut ids = BTreeSet::new();
    let mut record = |value: &str| settings_id(value) && ids.insert(value.to_ascii_lowercase());
    if !record(scalar(one(node, DCS_SETTINGS, "itemsUserSettingID")?)?) {
        return None;
    }
    for group in groups {
        let block = one(node, DCS_SETTINGS, group)?;
        if !settings_envelope(block, &["viewMode", "userSettingID"])
            || scalar(one(block, DCS_SETTINGS, "viewMode")?)? != "Normal"
            || !record(scalar(one(block, DCS_SETTINGS, "userSettingID")?)?)
        {
            return None;
        }
    }
    Some(())
}

fn dynamic_list<'a>(attr: Node<'a, '_>) -> Option<List<'a>> {
    let settings = one(attr, FORM_NAMESPACE, "Settings")?;
    let list_settings = one(settings, FORM_NAMESPACE, "ListSettings")?;
    let xsi = "http://www.w3.org/2001/XMLSchema-instance";
    let qname = settings.attribute((xsi, "type"))?;
    let (prefix, ty) = qname
        .split_once(':')
        .map_or((None, qname), |(p, t)| (Some(p), t));
    if ty != "DynamicList"
        || settings.lookup_namespace_uri(prefix) != Some(FORM_NAMESPACE)
        || settings.attributes().len() != 1
        || scalar(one(settings, FORM_NAMESPACE, "DynamicDataRead")?) != Some("true")
    {
        return None;
    }
    let root = attr.document().root_element();
    let name = attr.attribute("name")?;
    let bound_tables = root
        .descendants()
        .filter(|node| {
            node.has_tag_name((FORM_NAMESPACE, "Table"))
                && one(*node, FORM_NAMESPACE, "DataPath").and_then(scalar) == Some(name)
        })
        .take(2)
        .count();
    if bound_tables != 1
        || root
            .children()
            .any(|node| node.has_tag_name((FORM_NAMESPACE, "ConditionalAppearance")))
    {
        return None;
    }
    let table = scalar(one(settings, FORM_NAMESPACE, "MainTable")?)?;
    let count = settings.children().filter(Node::is_element).count();
    let empty_settings =
        list_settings.attributes().len() == 0 && list_settings.children().all(is_blank_text);
    let projection = match scalar(one(settings, FORM_NAMESPACE, "ManualQuery")?)? {
        "false" if count == 4 && empty_settings => None,
        "true"
            if count == 5
                && (empty_settings || default_manual_list_settings(list_settings).is_some()) =>
        {
            Some(manual_projection(
                scalar(one(settings, FORM_NAMESPACE, "QueryText")?)?,
                table,
            )?)
        }
        _ => return None,
    };
    Some(List { table, projection })
}

fn verified_version(
    root: Node<'_, '_>,
    ty: Option<&str>,
    list: Option<&List<'_>>,
) -> Option<&'static str> {
    match root.attribute("version") {
        Some("2.20") => Some("2.20"),
        Some("2.22")
            if ty.is_some_and(|name| {
                name.starts_with("DocumentObject.") || name.starts_with("CatalogObject.")
            }) || list.is_some_and(|list| {
                list.table.starts_with("Document.") && list.projection.is_none()
            }) =>
        {
            // Verified with the Windows 8.5.4.2072 thin client. No manual
            // lists or catalog lists on 2.22 yet.
            Some("2.22")
        }
        _ => None,
    }
}

pub struct Scope {
    pub xml_version: &'static str,
    pub name: String,
    pub values: BTreeSet<String>,
    pub list: bool,
    pub projection: Option<Vec<(String, String)>>,
}

pub fn inspect(input: &str, expected_type: &str, expected_table: &str) -> Option<Scope> {
    let doc = document::xml(input).ok()?;
    let attr = main_attribute(doc.root_element())?;
    let ty = declared_type(attr)?;
    let list_profile = if ty == "DynamicList" {
        Some(dynamic_list(attr)?)
    } else {
        None
    };
    let xml_version = verified_version(doc.root_element(), Some(ty), list_profile.as_ref())?;
    let (list, projection) = if let Some(list) = list_profile {
        if list.table != expected_table {
            return None;
        }
        (
            true,
            list.projection.map(|fields| {
                fields
                    .into_iter()
                    .map(|(column, output)| (column.to_owned(), output.to_owned()))
                    .collect()
            }),
        )
    } else {
        if ty != expected_type {
            return None;
        }
        (false, None)
    };
    let (_, values) = field_list(attr)?;
    Some(Scope {
        xml_version,
        name: attr.attribute("name")?.to_owned(),
        values: values.into_iter().map(str::to_owned).collect(),
        list,
        projection,
    })
}

pub(super) fn set(
    input: &str,
    root: Node<'_, '_>,
    path: &str,
    enabled: bool,
) -> Result<Vec<Replacement>, FormEditError> {
    let unsupported = || invalid("useAlways", "unsupported_path");
    let (name, field) = path.split_once('.').ok_or_else(unsupported)?;
    let mut fields = field.split('.');
    validate_name(fields.next().ok_or_else(unsupported)?).map_err(FormEditError::Name)?;
    if let Some(column) = fields.next() {
        validate_name(column).map_err(FormEditError::Name)?;
    }
    if fields.next().is_some() {
        return Err(unsupported());
    }
    let attr = main_attribute(root)
        .filter(|attr| attr.attribute("name") == Some(name))
        .ok_or_else(unsupported)?;
    let (list, values) = field_list(attr).ok_or_else(unsupported)?;
    let disabled = format!("~{path}");
    if values.iter().any(|value| {
        *value != path
            && (value.to_lowercase() == path.to_lowercase()
                || value.to_lowercase() == disabled.to_lowercase())
    }) {
        return Err(unsupported());
    }
    // Object data uses exclusions; supported dynamic lists use inclusions.
    // The workspace independently validates the owner and scope on both snapshots.
    let ty = declared_type(attr);
    let listed = if ty == Some("DynamicList") {
        let profile = dynamic_list(attr).ok_or_else(unsupported)?;
        verified_version(root, ty, Some(&profile)).ok_or_else(unsupported)?;
        if field.contains('.')
            || profile
                .projection
                .is_some_and(|fields| !fields.iter().any(|(_, output)| *output == field))
        {
            return Err(unsupported());
        }
        enabled
    } else {
        verified_version(root, ty, None).ok_or_else(unsupported)?;
        !enabled
    };
    if values.contains(path) == listed {
        return Ok(Vec::new());
    }
    if listed {
        let field = render::tag(list.unwrap_or(attr), "Field");
        let value = format!("<{field}>{}</{field}>", escape_xml(path)?);
        let replacement = if let Some(list) = list {
            document::insert(input, list, &value, None)?
        } else {
            let tag = render::tag(attr, "UseAlways");
            let before = attr.children().find(|n| {
                ["FillCheck", "Settings", "FunctionalOptions", "Columns"]
                    .iter()
                    .any(|name| n.has_tag_name((FORM_NAMESPACE, *name)))
            });
            document::insert(input, attr, &format!("<{tag}>{value}</{tag}>"), before)?
        };
        return Ok(vec![replacement]);
    }
    let list = list.ok_or_else(unsupported)?;
    let node = if values.len() == 1 {
        list
    } else {
        list.children()
            .find(|n| n.has_tag_name((FORM_NAMESPACE, "Field")) && n.text() == Some(path))
            .ok_or_else(unsupported)?
    };
    Ok(vec![Replacement {
        range: node.range(),
        text: String::new(),
    }])
}
