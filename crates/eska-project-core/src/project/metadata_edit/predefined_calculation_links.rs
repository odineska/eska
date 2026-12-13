//! Designer stores ordered calculation links as direct `CalculationType` rows.
use super::{EditError, EditPlan, Replacement, ScalarSchema, patch, predefined::NS, schema::MD};
use crate::project::{metadata_model::PropertyKey, metadata_rename::validate_name};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};

pub const DOMAIN: &str = "PredefinedCalculationBase";
pub const LEADING_DOMAIN: &str = "PredefinedCalculationLeading";
pub const DISPLACED_DOMAIN: &str = "PredefinedCalculationDisplaced";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum List {
    Base,
    Leading,
    Displaced,
}

impl List {
    pub const ALL: [Self; 3] = [Self::Base, Self::Leading, Self::Displaced];

    pub const fn tag(self) -> &'static str {
        match self {
            Self::Base => "Base",
            Self::Leading => "Leading",
            Self::Displaced => "Displaced",
        }
    }
    pub const fn domain(self) -> &'static str {
        match self {
            Self::Base => DOMAIN,
            Self::Leading => LEADING_DOMAIN,
            Self::Displaced => DISPLACED_DOMAIN,
        }
    }
    pub fn key(self) -> PropertyKey {
        PropertyKey {
            name: self.tag().to_owned(),
            namespace: Some(NS.to_owned()),
        }
    }
}

const FAMILY: &str = "ChartOfCalculationTypes";
const XR: &str = "http://v8.1c.ru/8.3/xcf/readable";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

fn plain<'a>(node: Node<'a, '_>) -> Result<&'a str, EditError> {
    let mut children = node.children();
    let value = children
        .next()
        .filter(Node::is_text)
        .and_then(|row| row.text())
        .ok_or(EditError::UnsupportedValue)?;
    if children.next().is_some() {
        return Err(EditError::UnsupportedValue);
    }
    Ok(value)
}

fn child<'a, 'b>(
    parent: Node<'a, 'b>,
    ns: &str,
    name: &str,
) -> Result<Option<Node<'a, 'b>>, EditError> {
    let mut nodes = parent
        .children()
        .filter(|node| node.has_tag_name((ns, name)));
    let first = nodes.next();
    if nodes.next().is_some() {
        return Err(EditError::InvalidXml);
    }
    Ok(first)
}

fn elements<'a, 'b>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children().filter(|child| {
        !child.is_text() || child.text().is_none_or(|value| !value.trim().is_empty())
    })
}

fn properties<'a, 'b>(input: &'a Document<'b>, expected: &str) -> Result<Node<'a, 'b>, EditError> {
    let owner = child(input.root_element(), MD, FAMILY)?.ok_or(EditError::UnsupportedValue)?;
    let props = child(owner, MD, "Properties")?.ok_or(EditError::InvalidXml)?;
    if plain(child(props, MD, "Name")?.ok_or(EditError::InvalidXml)?)? != expected {
        return Err(EditError::Conflict);
    }
    Ok(props)
}

pub fn uses_action_period(input: &Document<'_>, expected: &str) -> Result<bool, EditError> {
    let props = properties(input, expected)?;
    match child(props, MD, "ActionPeriodUse")?
        .map(plain)
        .transpose()?
    {
        Some("true" | "1") => Ok(true),
        None | Some("false" | "0") => Ok(false),
        Some(_) => Err(EditError::InvalidValue),
    }
}

pub fn declared_plans<'a>(
    input: &'a Document<'_>,
    expected: &str,
) -> Result<BTreeSet<&'a str>, EditError> {
    let props = properties(input, expected)?;
    let mode = plain(
        child(props, MD, "DependenceOnCalculationTypes")?.ok_or(EditError::UnsupportedValue)?,
    )?;
    if !matches!(mode, "OnActionPeriod" | "OnRegistrationPeriod") {
        return Err(EditError::UnsupportedValue);
    }
    let list = child(props, MD, "BaseCalculationTypes")?.ok_or(EditError::UnsupportedValue)?;
    let mut seen = BTreeSet::new();
    let mut plans = BTreeSet::new();
    for row in elements(list) {
        let typed = row.attribute((XSI, "type")).is_some_and(|tag| {
            let (prefix, name) = tag
                .split_once(':')
                .map_or((None, tag), |(prefix, name)| (Some(prefix), name));
            name == "MDObjectRef" && row.lookup_namespace_uri(prefix) == Some(XR)
        });
        if !row.has_tag_name((XR, "Item")) || !typed {
            return Err(EditError::UnsupportedValue);
        }
        let name = plain(row)?
            .strip_prefix("ChartOfCalculationTypes.")
            .ok_or(EditError::InvalidValue)?;
        validate_name(name).map_err(|_| EditError::InvalidValue)?;
        if !seen.insert(name.to_lowercase()) {
            return Err(EditError::InvalidValue);
        }
        plans.insert(name);
    }
    Ok(plans)
}

pub fn schema(item: Node<'_, '_>, list: List) -> Result<ScalarSchema, EditError> {
    Ok(ScalarSchema::References {
        domain: list.domain().to_owned(),
        values: values(item, list)?,
    })
}

fn validate(values: &[String]) -> Result<(), EditError> {
    let mut names = BTreeSet::new();
    for value in values {
        let (plan, item) = value
            .strip_prefix("ChartOfCalculationTypes.")
            .and_then(|rest| rest.split_once('.'))
            .ok_or(EditError::InvalidValue)?;
        validate_name(plan).map_err(|_| EditError::InvalidValue)?;
        validate_name(item).map_err(|_| EditError::InvalidValue)?;
        if !names.insert(value.to_lowercase()) {
            return Err(EditError::InvalidValue);
        }
    }
    Ok(())
}

pub fn values(item: Node<'_, '_>, list: List) -> Result<Vec<String>, EditError> {
    let result: Vec<_> = rows(item, list)?
        .into_iter()
        .map(|(value, _)| value.to_owned())
        .collect();
    validate(&result)?;
    Ok(result)
}

fn rows<'a, 'b>(item: Node<'a, 'b>, list: List) -> Result<Vec<(&'a str, Node<'a, 'b>)>, EditError> {
    let Some(container) = child(item, NS, list.tag())? else {
        return Ok(Vec::new());
    };
    if container.attributes().len() != 0 {
        return Err(EditError::UnsupportedValue);
    }
    elements(container)
        .map(|row| {
            if row.has_tag_name((NS, "CalculationType")) && row.attributes().len() == 0 {
                Ok((plain(row)?, row))
            } else {
                Err(EditError::UnsupportedValue)
            }
        })
        .collect()
}

pub fn replace(
    input: &str,
    item: Node<'_, '_>,
    list: List,
    desired: &[String],
) -> Result<EditPlan, EditError> {
    validate(desired)?;
    let current = rows(item, list)?;
    let container = child(item, NS, list.tag())?;
    if current
        .iter()
        .map(|(value, _)| *value)
        .eq(desired.iter().map(String::as_str))
    {
        return EditPlan::from_replacements(input, Vec::new());
    }
    if desired.is_empty()
        && let Some(container) = container
    {
        return patch::replacements_plan(
            input,
            vec![Replacement {
                range: container.range(),
                text: String::new(),
            }],
        );
    }
    let raw: BTreeMap<_, _> = current
        .iter()
        .map(|(value, row)| (*value, &input[row.range()]))
        .collect();
    let rendered = |value: &str| -> Result<String, EditError> {
        Ok(match raw.get(value) {
            Some(bytes) => (*bytes).to_owned(),
            None => format!(
                "<CalculationType xmlns=\"{NS}\">{}</CalculationType>",
                patch::escape(value)?
            ),
        })
    };
    let mut changes = Vec::new();
    for (index, (_, row)) in current.iter().enumerate() {
        let range = row.range();
        let text = desired
            .get(index)
            .map_or_else(|| Ok(String::new()), |value| rendered(value))?;
        if input[range.clone()] != text {
            changes.push(Replacement { range, text });
        }
    }
    if desired.len() > current.len() {
        let mut extra = String::new();
        for value in &desired[current.len()..] {
            extra.push_str(&rendered(value)?);
        }
        if let Some(container) = container {
            changes.push(patch::empty_content(input, container, extra)?);
        } else {
            let tag = list.tag();
            let block = format!("<{tag} xmlns=\"{NS}\">{extra}</{tag}>");
            if let Some(next) = item.children().find(|node| {
                List::ALL
                    .into_iter()
                    .any(|next| next > list && node.has_tag_name((NS, next.tag())))
            }) {
                let start = next.range().start;
                changes.push(Replacement {
                    range: start..start,
                    text: block,
                });
            } else {
                changes.push(patch::empty_content(input, item, block)?);
            }
        }
    }
    patch::replacements_plan(input, changes)
}
