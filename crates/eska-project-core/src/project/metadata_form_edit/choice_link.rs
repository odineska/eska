//! Edit one proven choice link without rewriting the surrounding form XML.

use roxmltree::Node;
use serde::Serialize;

use super::{FormEditError, FormTarget, document, invalid, use_always};
use crate::project::{
    forms::FORM_NAMESPACE as FORM,
    metadata_edit::{Replacement, text_plan},
    metadata_rename::validate_name,
};

pub const OWNER_FILTER: &str = "Отбор.Владелец";

const XR: &str = "http://v8.1c.ru/8.3/xcf/readable";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XS: &str = "http://www.w3.org/2001/XMLSchema";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChoicePolicy {
    DontChange,
    Clear,
}

impl ChoicePolicy {
    #[allow(clippy::trivially_copy_pass_by_ref)] // serde passes the field by reference.
    fn does_not_clear(&self) -> bool {
        *self == Self::DontChange
    }

    const fn xml(self) -> &'static str {
        match self {
            Self::DontChange => "DontChange",
            Self::Clear => "Clear",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkSite {
    pub target: FormTarget,
    pub binding: String,
    #[serde(skip)]
    pub object: String,
    pub parameter: String,
    pub source: String,
    pub removable: bool,
    #[serde(skip_serializing_if = "ChoicePolicy::does_not_clear")]
    pub policy: ChoicePolicy,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditableFormChoiceLink {
    #[serde(flatten)]
    pub site: LinkSite,
    pub sources: Vec<String>,
}

pub fn direct_field<'a>(path: &'a str, object: &str) -> Option<&'a str> {
    let (prefix, field) = path.split_once('.')?;
    validate_name(field).ok()?;
    (prefix == object).then_some(field)
}

fn profile<'a, 'i>(node: Node<'a, 'i>) -> Option<(LinkSite, Node<'a, 'i>)> {
    let (object, binding) = field_binding(node)?;
    let list = use_always::one(node, FORM, "ChoiceParameterLinks")?;
    let (parameter, path, policy) = singleton(list)?;
    if node.document().root_element().attribute("version") == Some("2.22")
        && (policy != ChoicePolicy::DontChange || layout(node, Some(list))?.0 != policy)
    {
        return None;
    }
    match policy {
        ChoicePolicy::DontChange if !root_field(node) => return None,
        ChoicePolicy::Clear => {
            let (layout_policy, _, owner_only) = layout(node, Some(list))?;
            if layout_policy != policy || (owner_only && parameter != OWNER_FILTER) {
                return None;
            }
        }
        ChoicePolicy::DontChange => {}
    }
    let source = path.text()?;
    direct_field(source, object)?;
    Some((
        LinkSite {
            target: document::target_of(node)?,
            binding: binding.to_owned(),
            object: object.to_owned(),
            parameter: parameter.to_owned(),
            source: source.to_owned(),
            policy,
            removable: list.descendants().all(|node| match node.node_type() {
                roxmltree::NodeType::Element => true,
                roxmltree::NodeType::Text => node.parent().is_some_and(|parent| {
                    parent != list && !parent.has_tag_name((XR, "Link"))
                        || node.text().is_some_and(|t| t.trim().is_empty())
                }),
                _ => false,
            }),
        },
        path,
    ))
}

fn field_binding<'a>(node: Node<'a, '_>) -> Option<(&'a str, &'a str)> {
    use use_always::{declared_type, main_attribute, one, scalar};
    let root = node.document().root_element();
    if !node.has_tag_name((FORM, "InputField")) {
        return None;
    }
    let object = main_attribute(root)?;
    let (kind, _) = declared_type(object)?.split_once('.')?;
    if !matches!(
        (root.attribute("version"), kind),
        (Some("2.20"), "DocumentObject" | "CatalogObject") | (Some("2.22"), "DocumentObject")
    ) {
        return None;
    }
    let object = object.attribute("name")?;
    let binding = scalar(one(node, FORM, "DataPath")?)?;
    direct_field(binding, object)?;
    Some((object, binding))
}

/// A single canonical link in either a form field or a metadata attribute.
pub fn singleton<'a, 'i>(list: Node<'a, 'i>) -> Option<(&'a str, Node<'a, 'i>, ChoicePolicy)> {
    use use_always::{one, scalar};
    let link = one(list, XR, "Link")?;
    if list.attributes().len() != 0
        || list.children().filter(Node::is_element).count() != 1
        || link.attributes().len() != 0
        || link.children().filter(Node::is_element).count() != 3
    {
        return None;
    }
    let parameter = scalar(one(link, XR, "Name")?)?;
    validate_name(parameter.strip_prefix("Отбор.")?).ok()?;
    let path = one(link, XR, "DataPath")?;
    let (prefix, name) = path.attribute((XSI, "type"))?.split_once(':')?;
    if path.attributes().len() != 1
        || name != "string"
        || path.lookup_namespace_uri(Some(prefix)) != Some(XS)
        || path.children().any(|child| !child.is_text())
    {
        return None;
    }
    let policy = match scalar(one(link, XR, "ValueChange")?)? {
        "DontChange" => ChoicePolicy::DontChange,
        "Clear" => ChoicePolicy::Clear,
        _ => return None,
    };
    Some((parameter, path, policy))
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceLinkAdd {
    pub target: FormTarget,
    #[serde(skip_serializing_if = "ChoicePolicy::does_not_clear")]
    pub policy: ChoicePolicy,
    pub parameter: String,
    pub sources: Vec<String>,
}

pub struct EmptyField {
    pub owner_filter_only: bool,
    pub target: FormTarget,
    pub object: String,
    pub binding: String,
    pub policy: ChoicePolicy,
}

fn root_field(node: Node<'_, '_>) -> bool {
    node.parent() == use_always::one(node.document().root_element(), FORM, "ChildItems")
}

fn ordinary_group_field(node: Node<'_, '_>) -> bool {
    let mut field = node;
    for _ in 0..16 {
        let Some(group) = field.parent().and_then(|items| items.parent()) else {
            return false;
        };
        if !group.has_tag_name((FORM, "UsualGroup"))
            || field.parent() != use_always::one(group, FORM, "ChildItems")
        {
            return false;
        }
        if root_field(group) {
            return true;
        }
        field = group;
    }
    false
}

fn layout<'a, 'i>(
    node: Node<'a, 'i>,
    link: Option<Node<'a, 'i>>,
) -> Option<(ChoicePolicy, Node<'a, 'i>, bool)> {
    let mut children = node.children().filter(Node::is_element).peekable();
    if !children.next()?.has_tag_name((FORM, "DataPath")) {
        return None;
    }
    let quick = children
        .next_if(|n| n.has_tag_name((FORM, "QuickChoice")))
        .map(|n| use_always::scalar(n).unwrap_or(""));
    let edit_mode = children
        .next_if(|n| n.has_tag_name((FORM, "EditMode")))
        .map(|n| use_always::scalar(n).unwrap_or(""));
    let xml_220 = node.document().root_element().attribute("version") == Some("2.20");
    let policy = match (quick, edit_mode) {
        (Some("true"), None) if root_field(node) => ChoicePolicy::DontChange,
        (None, None) if xml_220 && root_field(node) => ChoicePolicy::DontChange,
        (None, None | Some("EnterOnInput")) if xml_220 && ordinary_group_field(node) => {
            ChoicePolicy::Clear
        }
        _ => return None,
    };
    if let Some(link) = link
        && children.next() != Some(link)
    {
        return None;
    }
    let menu = children.next()?;
    if !menu.has_tag_name((FORM, "ContextMenu"))
        || !children.next()?.has_tag_name((FORM, "ExtendedTooltip"))
    {
        return None;
    }
    let owner_filter_only = if let Some(events) = children.next() {
        if policy != ChoicePolicy::Clear
            || edit_mode != Some("EnterOnInput")
            || !existing_on_change(events)
        {
            return None;
        }
        true
    } else {
        false
    };
    if children.next().is_some()
        || node.children().any(|child| {
            !child.is_element()
                && !child
                    .text()
                    .is_some_and(|text| child.is_text() && text.trim().is_empty())
        })
        || [("xr", XR), ("xsi", XSI), ("xs", XS)]
            .into_iter()
            .any(|(prefix, uri)| node.lookup_namespace_uri(Some(prefix)) != Some(uri))
        || node.lookup_namespace_uri(None) != Some(FORM)
    {
        return None;
    }
    Some((policy, menu, owner_filter_only))
}

// Preserve just the verified native event shape; never create, inspect or invoke its BSL.
fn existing_on_change(events: Node<'_, '_>) -> bool {
    if !events.has_tag_name((FORM, "Events")) || events.attributes().len() != 0 {
        return false;
    }
    let mut content = events
        .children()
        .filter(|n| !(n.is_text() && n.text().is_some_and(|s| s.trim().is_empty())));
    let Some(event) = content.next() else {
        return false;
    };
    content.next().is_none()
        && event.has_tag_name((FORM, "Event"))
        && event.attributes().len() == 1
        && event.attribute("name") == Some("OnChange")
        && event.children().count() == 1
        && event.first_child().is_some_and(|n| n.is_text())
        && event.text().is_some_and(|name| validate_name(name).is_ok())
}

fn empty_field<'a, 'i>(node: Node<'a, 'i>) -> Option<(EmptyField, Node<'a, 'i>)> {
    let (object, binding) = field_binding(node)?;
    let (policy, menu, owner_filter_only) = layout(node, None)?;
    Some((
        EmptyField {
            owner_filter_only,
            target: document::target_of(node)?,
            object: object.to_owned(),
            binding: binding.to_owned(),
            policy,
        },
        menu,
    ))
}

pub struct EmptyFields {
    pub xml_version: &'static str,
    pub fields: Vec<EmptyField>,
    pub unavailable: std::collections::BTreeSet<String>,
}

fn choice_xml_version(root: Node<'_, '_>) -> Option<&'static str> {
    match root.attribute("version")? {
        "2.20" => Some("2.20"),
        "2.22" => Some("2.22"),
        _ => None,
    }
}

pub fn empty_fields(input: &str, expected_type: &str) -> Option<EmptyFields> {
    let xml = document::xml(input).ok()?;
    let root = xml.root_element();
    let object = use_always::main_attribute(root)?;
    if use_always::declared_type(object)? != expected_type {
        return None;
    }
    let (_, exclusions) = use_always::field_list(object)?;
    let unavailable = exclusions
        .into_iter()
        .map(|path| path.trim_start_matches('~').to_lowercase())
        .collect();
    let fields = use_always::one(root, FORM, "ChildItems")?
        .descendants()
        .filter_map(|node| empty_field(node).map(|(site, _)| site))
        .take(33)
        .collect::<Vec<_>>();
    (fields.len() <= 32).then_some(EmptyFields {
        xml_version: choice_xml_version(root)?,
        fields,
        unavailable,
    })
}

pub(super) fn add(
    input: &str,
    node: Node<'_, '_>,
    parameter: &str,
    source: &str,
) -> Result<Vec<Replacement>, FormEditError> {
    let unsupported = || invalid("choiceLink", "unsupported_addition");
    let (site, menu) = empty_field(node).ok_or_else(unsupported)?;
    validate_name(parameter.strip_prefix("Отбор.").ok_or_else(unsupported)?)
        .map_err(|_| unsupported())?;
    if site.binding == source
        || direct_field(source, &site.object).is_none()
        || (site.owner_filter_only && parameter != OWNER_FILTER)
    {
        return Err(unsupported());
    }
    let offset = menu.range().start;
    let indent = input[..offset]
        .rsplit_once('\n')
        .map(|(_, trail)| trail)
        .filter(|trail| trail.chars().all(|ch| ch == ' ' || ch == '\t'));
    let lines = [
        "<ChoiceParameterLinks>".to_owned(),
        "\t<xr:Link>".to_owned(),
        format!("\t\t<xr:Name>{parameter}</xr:Name>"),
        format!("\t\t<xr:DataPath xsi:type=\"xs:string\">{source}</xr:DataPath>"),
        format!("\t\t<xr:ValueChange>{}</xr:ValueChange>", site.policy.xml()),
        "\t</xr:Link>".to_owned(),
        "</ChoiceParameterLinks>".to_owned(),
    ];
    let content = indent.map_or_else(
        || {
            lines
                .iter()
                .map(|line| line.trim_start())
                .collect::<String>()
        },
        |indent| {
            let nl = if input.contains("\r\n") { "\r\n" } else { "\n" };
            let sep = format!("{nl}{indent}");
            lines.join(&sep) + &sep
        },
    );
    Ok(vec![Replacement {
        range: offset..offset,
        text: content,
    }])
}

pub struct Sites {
    pub xml_version: &'static str,
    pub links: Vec<LinkSite>,
    pub unavailable: std::collections::BTreeSet<String>,
}

pub fn sites(input: &str, expected_type: &str) -> Option<Sites> {
    let xml = document::xml(input).ok()?;
    let root = xml.root_element();
    let object = use_always::main_attribute(root)?;
    if use_always::declared_type(object)? != expected_type {
        return None;
    }
    let (_, exclusions) = use_always::field_list(object)?;
    let unavailable = exclusions
        .into_iter()
        .map(|path| path.trim_start_matches('~').to_lowercase())
        .collect();
    let links: Vec<_> = use_always::one(root, FORM, "ChildItems")?
        .descendants()
        .filter_map(|node| profile(node).map(|(site, _)| site))
        .take(128)
        .collect();
    Some(Sites {
        xml_version: choice_xml_version(root)?,
        links,
        unavailable,
    })
}

pub(super) fn set(
    input: &str,
    node: Node<'_, '_>,
    parameter: &str,
    source: &str,
) -> Result<Vec<Replacement>, FormEditError> {
    let unsupported = invalid("choiceLink", "unsupported_profile");
    let (site, path) = profile(node).ok_or(unsupported)?;
    if site.parameter != parameter
        || site.binding == source
        || direct_field(source, &site.object).is_none()
    {
        return Err(invalid("choiceLink", "unsupported_source"));
    }
    if site.source == source {
        return Ok(Vec::new());
    }
    Ok(text_plan(input, path.range(), source)?
        .replacements()
        .to_vec())
}

/// Remove a verified, unannotated singleton without touching other field settings.
pub(super) fn remove(
    input: &str,
    node: Node<'_, '_>,
    parameter: &str,
) -> Result<Vec<Replacement>, FormEditError> {
    let unsupported = || invalid("choiceLink", "unsupported_removal");
    let (site, _) = profile(node).ok_or_else(unsupported)?;
    if site.parameter != parameter || !site.removable {
        return Err(unsupported());
    }
    let list = use_always::one(node, FORM, "ChoiceParameterLinks").ok_or_else(unsupported)?;
    Ok(vec![Replacement {
        range: crate::project::metadata_edit::types::line_range(input, list.range()),
        text: String::new(),
    }])
}
