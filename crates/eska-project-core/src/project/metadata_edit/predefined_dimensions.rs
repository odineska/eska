//! Ordered accounting dimensions keep each existing row's flags and lexical XML intact.

use super::{EditError, EditPlan, Replacement, ScalarSchema, patch, predefined::NS, schema::MD};
use crate::project::{metadata_model::PropertyKey, metadata_rename::validate_name};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};

pub const DOMAIN: &str = "PredefinedAccountDimensions";
pub const KEY: &str = "ExtDimensionTypes";

pub struct Rules<'a> {
    pub owner: &'a str,
    pub chart: &'a str,
    pub limit: usize,
    flags: Vec<&'a str>,
}

impl<'a> Rules<'a> {
    pub fn from_descriptor(descriptor: &'a Document<'_>) -> Result<Self, EditError> {
        let account = descriptor
            .root_element()
            .children()
            .find(|node| node.has_tag_name((MD, "ChartOfAccounts")))
            .ok_or(EditError::UnsupportedValue)?;
        let properties = unique_child(account, MD, "Properties")?.ok_or(EditError::InvalidXml)?;
        let text = |name| {
            unique_child(properties, MD, name)?
                .and_then(|node| node.text())
                .ok_or(EditError::UnsupportedValue)
        };
        let owner = text("Name")?;
        let chart = text(KEY)?
            .strip_prefix("ChartOfCharacteristicTypes.")
            .ok_or(EditError::UnsupportedValue)?;
        for name in [owner, chart] {
            validate_name(name).map_err(|_| EditError::InvalidValue)?;
        }
        let limit = text("MaxExtDimensionCount")?
            .parse::<usize>()
            .ok()
            .filter(|value| *value <= super::ext_dimensions::MAX_COUNT as usize)
            .ok_or(EditError::UnsupportedValue)?;
        let mut flags = Vec::new();
        let mut unique = BTreeSet::new();
        for flag in unique_child(account, MD, "ChildObjects")?
            .into_iter()
            .flat_map(|children| children.children())
            .filter(|node| node.has_tag_name((MD, "ExtDimensionAccountingFlag")))
        {
            let properties = unique_child(flag, MD, "Properties")?.ok_or(EditError::InvalidXml)?;
            let name = unique_child(properties, MD, "Name")?
                .and_then(|node| node.text())
                .ok_or(EditError::InvalidXml)?;
            validate_name(name).map_err(|_| EditError::InvalidValue)?;
            if !unique.insert(name.to_lowercase()) {
                return Err(EditError::InvalidValue);
            }
            flags.push(name);
        }
        Ok(Self {
            owner,
            chart,
            limit,
            flags,
        })
    }

    pub fn validate(&self, values: &[String], known: &BTreeSet<String>) -> Result<(), EditError> {
        validate(values)?;
        if values.len() > self.limit || values.iter().any(|value| !known.contains(value)) {
            return Err(EditError::InvalidValue);
        }
        Ok(())
    }

    fn new_row(&self, value: &str) -> Result<String, EditError> {
        use std::fmt::Write as _;
        let value = super::escape_attribute(value)?;
        let mut flags = String::new();
        for name in &self.flags {
            let reference = super::escape_attribute(&format!(
                "ChartOfAccounts.{}.ExtDimensionAccountingFlag.{name}",
                self.owner
            ))?;
            let _ = write!(flags, "<Flag ref=\"{reference}\">false</Flag>");
        }
        Ok(format!(
            "<ExtDimensionType xmlns=\"{NS}\" name=\"{value}\"><Turnover>false</Turnover><AccountingFlags>{flags}</AccountingFlags></ExtDimensionType>"
        ))
    }
}

pub fn key() -> PropertyKey {
    PropertyKey {
        name: KEY.to_owned(),
        namespace: Some(NS.to_owned()),
    }
}

pub fn schema(item: Node<'_, '_>) -> Result<ScalarSchema, EditError> {
    Ok(ScalarSchema::References {
        domain: DOMAIN.to_owned(),
        values: values(item)?,
    })
}

pub fn values(item: Node<'_, '_>) -> Result<Vec<String>, EditError> {
    let values: Vec<_> = rows(item)?
        .into_iter()
        .map(|(value, _)| value.to_owned())
        .collect();
    validate(&values)?;
    Ok(values)
}

pub fn validate(values: &[String]) -> Result<(), EditError> {
    let mut unique = BTreeSet::new();
    if values.len() > super::ext_dimensions::MAX_COUNT as usize
        || values.iter().any(|value| {
            let valid = value
                .strip_prefix("ChartOfCharacteristicTypes.")
                .and_then(|path| path.split_once('.'))
                .is_some_and(|(chart, item)| {
                    validate_name(chart).is_ok() && validate_name(item).is_ok()
                });
            !valid || !unique.insert(value.to_lowercase())
        })
    {
        return Err(EditError::InvalidValue);
    }
    Ok(())
}

fn unique_child<'a, 'b>(
    parent: Node<'a, 'b>,
    ns: &str,
    tag: &str,
) -> Result<Option<Node<'a, 'b>>, EditError> {
    let mut children = parent
        .children()
        .filter(|node| node.has_tag_name((ns, tag)));
    let first = children.next();
    if children.next().is_some() {
        return Err(EditError::InvalidXml);
    }
    Ok(first)
}

fn rows<'a, 'b>(item: Node<'a, 'b>) -> Result<Vec<(&'a str, Node<'a, 'b>)>, EditError> {
    let Some(container) = unique_child(item, NS, KEY)? else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for row in container.children() {
        if row.is_text() && row.text().is_some_and(|value| value.trim().is_empty()) {
            continue;
        }
        if !row.has_tag_name((NS, "ExtDimensionType")) || row.attributes().len() != 1 {
            return Err(EditError::UnsupportedValue);
        }
        rows.push((row.attribute("name").ok_or(EditError::InvalidXml)?, row));
    }
    Ok(rows)
}

/// Replace only ordered row slots. Unchanged rows retain even vendor extensions and lexical flags.
pub fn replace(
    input: &str,
    item: Node<'_, '_>,
    rules: &Rules<'_>,
    values: &[String],
) -> Result<EditPlan, EditError> {
    let current = rows(item)?;
    let by_name: BTreeMap<_, _> = current.iter().map(|(name, node)| (*name, *node)).collect();
    let mut desired = Vec::with_capacity(values.len());
    for name in values {
        desired.push(match by_name.get(name.as_str()) {
            Some(row) => input[row.range()].to_owned(),
            None => rules.new_row(name)?,
        });
    }
    let container = unique_child(item, NS, KEY)?;
    let selected: BTreeSet<_> = values.iter().map(String::as_str).collect();
    let retained: Vec<_> = current
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| selected.contains(name))
        .collect();
    // The usual picker keeps the old order and appends new rows. Do not copy
    // retained rows into other slots merely because an earlier row was removed.
    if values
        .iter()
        .map(String::as_str)
        .take(retained.len())
        .eq(retained.iter().copied())
    {
        let mut replacements: Vec<_> = current
            .iter()
            .filter(|(name, _)| !selected.contains(name))
            .map(|(_, row)| Replacement {
                range: row.range(),
                text: String::new(),
            })
            .collect();
        append(
            input,
            item,
            container,
            &desired[retained.len()..],
            &mut replacements,
        )?;
        return patch::replacements_plan(input, replacements);
    }
    let mut replacements = Vec::new();
    for (index, (_, row)) in current.iter().enumerate() {
        let range = row.range();
        let text = desired.get(index).map_or("", String::as_str);
        if input[range.clone()] != *text {
            replacements.push(Replacement {
                range,
                text: text.to_owned(),
            });
        }
    }
    if desired.len() > current.len() {
        append(
            input,
            item,
            container,
            &desired[current.len()..],
            &mut replacements,
        )?;
    }
    patch::replacements_plan(input, replacements)
}

fn append(
    input: &str,
    item: Node<'_, '_>,
    container: Option<Node<'_, '_>>,
    rows: &[String],
    replacements: &mut Vec<Replacement>,
) -> Result<(), EditError> {
    if !rows.is_empty() {
        let extra = rows.concat();
        replacements.push(match container {
            Some(container) => patch::empty_content(input, container, extra)?,
            None => patch::empty_content(
                input,
                item,
                format!("<{KEY} xmlns=\"{NS}\">{extra}</{KEY}>"),
            )?,
        });
    }
    Ok(())
}
