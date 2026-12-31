//! Existing choice links use parameter names rather than metadata object identities.

use roxmltree::{Document, Node};
use unicode_general_category::{GeneralCategory, get_general_category};

use super::{
    EditError, EditPlan, EditingDocument, FieldStep, PropertyChange, Replacement, patch,
    schema::{MD, READABLE, XS, XSI},
    snapshot, types,
};
use crate::project::metadata_rename::same_name;

/// Recognize the reviewed list wrapper in ordinary and standard attribute properties.
pub(super) fn is_link(node: Node<'_, '_>) -> bool {
    node.has_tag_name((READABLE, "Link"))
        && node.parent().is_some_and(|parent| {
            parent.tag_name().name() == "ChoiceParameterLinks"
                && matches!(parent.tag_name().namespace(), Some(MD | READABLE))
        })
        && node.attributes().len() == 0
        && node.children().filter(Node::is_element).count() == 3
        && ["Name", "DataPath", "ValueChange"].iter().all(|name| {
            node.children()
                .filter(|child| child.has_tag_name((READABLE, *name)))
                .count()
                == 1
        })
}

/// This narrow exception never makes an object's structural `Properties/Name` writable.
pub(super) fn is_name(node: Node<'_, '_>) -> bool {
    node.has_tag_name((READABLE, "Name")) && node.parent().is_some_and(is_link)
}

/// The installed EDT accepts one or two nonempty segments of BMP letters, digits and underscores.
pub fn valid_name(value: &str) -> bool {
    let valid_part = |part: &str| {
        !part.is_empty()
            && part.chars().all(|character| {
                character == '_'
                    || (character.len_utf16() == 1
                        && matches!(
                            get_general_category(character),
                            GeneralCategory::UppercaseLetter
                                | GeneralCategory::LowercaseLetter
                                | GeneralCategory::TitlecaseLetter
                                | GeneralCategory::ModifierLetter
                                | GeneralCategory::OtherLetter
                                | GeneralCategory::DecimalNumber
                        ))
            })
    };
    let mut parts = value.split('.');
    parts.next().is_some_and(valid_part)
        && parts.next().is_none_or(valid_part)
        && parts.next().is_none()
}

/// A scalar patch must not introduce duplicate or ancestor/descendant names in the existing list.
pub(super) fn validate_dependents(
    node: Node<'_, '_>,
    candidate: &Document<'_>,
) -> Result<(), EditError> {
    if !is_name(node) {
        return Ok(());
    }
    let name = candidate
        .descendants()
        .find(|item| is_name(*item) && item.range().start == node.range().start)
        .ok_or(EditError::InvalidXml)?;
    let link = name.parent().ok_or(EditError::InvalidXml)?;
    let list = link.parent().ok_or(EditError::InvalidXml)?;
    let value = name.text().unwrap_or_default();
    for other in list
        .children()
        .filter(|other| is_link(*other) && *other != link)
    {
        let other = other
            .children()
            .find(|item| is_name(*item))
            .and_then(|name| name.text())
            .unwrap_or_default();
        if conflict(value, other) {
            return Err(EditError::InvalidValue);
        }
    }
    Ok(())
}

fn conflict(value: &str, other: &str) -> bool {
    let (prefix, suffix) = value
        .split_once('.')
        .map_or((value, None), |(a, b)| (a, Some(b)));
    let (other_prefix, other_suffix) = other
        .split_once('.')
        .map_or((other, None), |(a, b)| (a, Some(b)));
    same_name(value, other)
        || (same_name(prefix, other_prefix) && suffix.is_some() != other_suffix.is_some())
}

pub fn list_path(path: &[FieldStep]) -> bool {
    matches!(path, [step] if step.occurrence == 0
        && step.key.name == "ChoiceParameterLinks" && step.key.namespace.as_deref() == Some(MD))
}

pub(super) fn list_address(
    properties: Node<'_, '_>,
    profile: super::EditingProfile,
) -> Option<FieldStep> {
    (profile == super::EditingProfile::Base
        && properties
            .children()
            .any(|node| node.has_tag_name((MD, "ChoiceParameterLinks")) && writable_list(node)))
    .then(|| FieldStep {
        key: crate::project::metadata_model::PropertyKey {
            namespace: Some(MD.to_owned()),
            name: "ChoiceParameterLinks".into(),
        },
        occurrence: 0,
    })
}

/// Row mutations target only the verified XML 2.20 attribute layouts.
pub(super) fn writable_list(node: Node<'_, '_>) -> bool {
    let Some(properties) = node.parent_element() else {
        return false;
    };
    let Some(attribute) = properties.parent_element() else {
        return false;
    };
    let Some(children) = attribute.parent_element() else {
        return false;
    };
    let Some(owner) = children.parent_element() else {
        return false;
    };
    node.has_tag_name((MD, "ChoiceParameterLinks"))
        && properties.has_tag_name((MD, "Properties"))
        && attribute.has_tag_name((MD, "Attribute"))
        && children.has_tag_name((MD, "ChildObjects"))
        && verified_owner(owner)
        && properties
            .children()
            .filter(|n| n.has_tag_name((MD, "ChoiceParameterLinks")))
            .count()
            == 1
        && node.attributes().len() == 0
        && [READABLE, XS, XSI]
            .iter()
            .all(|namespace| node.lookup_prefix(namespace).is_some())
        && node.children().all(|node| {
            if node.is_element() {
                exact_row(node)
            } else {
                node.is_comment() || whitespace(node)
            }
        })
}

fn verified_owner(owner: Node<'_, '_>) -> bool {
    let owner = if owner.has_tag_name((MD, "TabularSection")) {
        owner
            .parent_element()
            .filter(|node| node.has_tag_name((MD, "ChildObjects")))
            .and_then(|node| node.parent_element())
    } else {
        Some(owner)
    };
    owner
        .filter(|owner| {
            ["Catalog", "Document"]
                .iter()
                .any(|tag| owner.has_tag_name((MD, *tag)))
        })
        .and_then(|node| node.parent_element())
        .is_some_and(|root| {
            root.has_tag_name((MD, "MetaDataObject")) && root.attribute("version") == Some("2.20")
        })
}

fn whitespace(node: Node<'_, '_>) -> bool {
    node.is_text() && node.text().is_some_and(|value| value.trim().is_empty())
}

fn exact_row(row: Node<'_, '_>) -> bool {
    is_link(row)
        && row.children().all(|field| {
            if !field.is_element() {
                return whitespace(field);
            }
            if !field.children().all(|child| child.is_text()) {
                return false;
            }
            if super::choice_fields::is_path(field) {
                return field.text().is_some_and(|value| !value.is_empty());
            }
            field.attributes().len() == 0
                && if is_name(field) {
                    field.text().is_some_and(valid_name)
                } else {
                    field.has_tag_name((READABLE, "ValueChange"))
                        && matches!(field.text(), Some("Clear" | "DontChange"))
                }
        })
}

impl EditingDocument<'_> {
    pub(crate) fn plan_choice_link(
        &self,
        expected: &str,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<EditPlan, EditError> {
        if snapshot(self.input) != expected {
            return Err(EditError::Conflict);
        }
        if self.predefined || !list_path(path) || self.profile != super::EditingProfile::Base {
            return Err(EditError::UnsupportedValue);
        }
        let parsed = self.parsed(self.input)?;
        let xml = Document::parse(self.input).map_err(|_| EditError::InvalidXml)?;
        let list = self
            .descriptor_node(&xml, &parsed)?
            .children()
            .find(|child| child.has_tag_name((MD, "Properties")))
            .and_then(|n| {
                n.children()
                    .find(|child| child.has_tag_name((MD, "ChoiceParameterLinks")))
            })
            .filter(|n| writable_list(*n))
            .ok_or(EditError::UnsupportedValue)?;
        let rows: Vec<_> = list
            .children()
            .filter(Node::is_element)
            .map(|row| {
                let name = row
                    .children()
                    .find(|item| is_name(*item))
                    .and_then(|item| item.text())
                    .ok_or(EditError::InvalidXml)?;
                Ok((row, name))
            })
            .collect::<Result<_, EditError>>()?;
        let replacement = match change {
            PropertyChange::AddChoiceLink { name, source } => {
                if !valid_name(name)
                    || !super::choice_fields::valid_path(source)
                    || rows.iter().any(|(_, existing)| conflict(name, existing))
                {
                    return Err(EditError::InvalidValue);
                }
                add(self.input, list, name, source)?
            }
            PropertyChange::RemoveChoiceLink { name } => {
                let mut matches = rows
                    .iter()
                    .filter(|(_, existing)| same_name(name, existing));
                let (row, _) = matches.next().ok_or(EditError::InvalidValue)?;
                if matches.next().is_some() {
                    return Err(EditError::InvalidValue);
                }
                remove(self.input, list, *row)?
            }
            _ => return Err(EditError::UnsupportedValue),
        };
        let plan = patch::replacements_plan(self.input, vec![replacement])?;
        let expected_rows = match change {
            PropertyChange::AddChoiceLink { .. } => rows.len() + 1,
            _ => rows.len() - 1,
        };
        let candidate = Document::parse(plan.output()).map_err(|_| EditError::InvalidXml)?;
        let revised = candidate
            .descendants()
            .find(|node| node.is_element() && node.range().start == list.range().start)
            .filter(|node| writable_list(*node))
            .ok_or(EditError::InvalidXml)?;
        if revised.children().filter(Node::is_element).count() != expected_rows {
            return Err(EditError::InvalidXml);
        }
        let after = self.parsed(plan.output())?;
        if parsed
            .objects
            .iter()
            .map(|object| &object.metadata)
            .ne(after.objects.iter().map(|object| &object.metadata))
        {
            return Err(EditError::UnsupportedValue);
        }
        Ok(plan)
    }
}

fn add(
    input: &str,
    list: Node<'_, '_>,
    name: &str,
    source: &str,
) -> Result<Replacement, EditError> {
    let xr = list
        .lookup_prefix(READABLE)
        .ok_or(EditError::UnsupportedValue)?;
    let xs = list.lookup_prefix(XS).ok_or(EditError::UnsupportedValue)?;
    let xsi = list.lookup_prefix(XSI).ok_or(EditError::UnsupportedValue)?;
    let name = patch::escape(name)?;
    let source = patch::escape(source)?;
    let indent = types::indentation(input, list.range().start);
    let unit = indent.map_or("", |v| if v.contains('\t') { "\t" } else { "    " });
    let nl = indent.map_or("", |_| types::newline(input));
    let indent = indent.unwrap_or("");
    let row = format!(
        "{nl}{indent}{unit}<{xr}:Link>{nl}{indent}{unit}{unit}<{xr}:Name>{name}</{xr}:Name>{nl}{indent}{unit}{unit}<{xr}:DataPath {xsi}:type=\"{xs}:string\">{source}</{xr}:DataPath>{nl}{indent}{unit}{unit}<{xr}:ValueChange>DontChange</{xr}:ValueChange>{nl}{indent}{unit}</{xr}:Link>{nl}{indent}"
    );
    if let Some(tail) = list.last_child().filter(|n| whitespace(*n)) {
        return Ok(Replacement {
            range: tail.range(),
            text: row,
        });
    }
    patch::empty_content(input, list, row)
}

fn remove(input: &str, list: Node<'_, '_>, row: Node<'_, '_>) -> Result<Replacement, EditError> {
    if list
        .children()
        .all(|child| child == row || whitespace(child))
    {
        let raw = &input[list.range()];
        let open = raw.find('>').ok_or(EditError::InvalidXml)?;
        return Ok(Replacement {
            range: list.range().start + open..list.range().end,
            text: "/>".into(),
        });
    }
    Ok(Replacement {
        range: types::line_range(input, row.range()),
        text: String::new(),
    })
}
