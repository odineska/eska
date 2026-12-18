use super::{
    EditError, FileChange, Guard, Node, ObjectError, ObjectId, Parsed, ProjectSession,
    RestrictionProfile, Source, children, invalid, parse, restriction_payload, restriction_scalar,
    scalar, snapshot_bytes, unique, xml,
};
use serde::{Deserialize, Serialize};
use std::{ops::Range, path::PathBuf};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestrictionConditionChange {
    block_index: usize,
    before: String,
    condition: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestrictionConditionEdit {
    snapshot: String,
    output_snapshot: String,
    right: &'static str,
    block_index: usize,
    fields: Vec<String>,
    before: String,
    after: String,
    pub paths: Vec<PathBuf>,
}

const CONDITIONS: &[&str] = &["ГДЕ ИСТИНА", "ГДЕ ЛОЖЬ"];
const PRESERVED_NEIGHBOR: &str = "ГДЕ 1 = 1";

const fn unsupported() -> ObjectError {
    invalid("restrictions", "unsupported_role_restrictions_edit")
}

impl ProjectSession {
    /// Review or publish one natively verified literal replacement in an explicitly enabled
    /// Document Read restriction. The selector and both revisions are tied to the same pair.
    /// # Errors
    /// Unsupported declarations, protected source or a stale/invalid review.
    pub fn edit_role_restriction_condition(
        &mut self,
        object: &ObjectId,
        role: &ObjectId,
        snapshot: &str,
        change: &RestrictionConditionChange,
        output: Option<&str>,
    ) -> Result<RestrictionConditionEdit, ObjectError> {
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let source = self.role_source((object, role), true)?;
        if snapshot != source.snapshot {
            return Err(ObjectError::RoleRightsReviewRequired);
        }
        if !source.writable {
            return Err(EditError::ReadOnly.into());
        }
        let text = std::str::from_utf8(&source.bytes).map_err(|_| unsupported())?;
        let doc = xml::document(text)?;
        let root = doc.root_element();
        let parsed = parse(root, &source)?;
        let (fields, next) = replacement(&source, &parsed, root, text, change)?;
        let out = snapshot_bytes(
            &serde_json::to_vec(&(
                "role-restriction-condition:review:v1",
                object,
                role,
                snapshot,
                change,
                snapshot_bytes(next.as_bytes()),
            ))
            .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|expected| expected != out) {
            return Err(ObjectError::RoleRightsReviewRequired);
        }
        let path = source.paths.last().ok_or_else(unsupported)?.clone();
        if let Some(guard) = guard {
            self.publish_template_body(
                &guard,
                &source.inputs,
                FileChange {
                    path: path.clone(),
                    before: Some(source.bytes),
                    after: Some(next.into_bytes()),
                },
            )?;
        }
        Ok(RestrictionConditionEdit {
            snapshot: source.snapshot,
            output_snapshot: out,
            right: "Read",
            block_index: change.block_index,
            fields,
            before: change.before.clone(),
            after: change.condition.clone(),
            paths: vec![path],
        })
    }
}

fn replacement(
    source: &Source,
    parsed: &Parsed<'_, '_>,
    root: Node<'_, '_>,
    text: &str,
    change: &RestrictionConditionChange,
) -> Result<(Vec<String>, String), ObjectError> {
    if source.restrictions_profile != Some(RestrictionProfile::Xml220)
        || !parsed.explicit_defaults
        || change.block_index > 1
        || change.before == change.condition
        || !CONDITIONS.contains(&change.before.as_str())
        || !CONDITIONS.contains(&change.condition.as_str())
    {
        return Err(unsupported());
    }
    let plain_value = |node, name| {
        unique(node, name)
            .ok()
            .flatten()
            .and_then(restriction_scalar)
    };
    if plain_value(root, "setForAttributesByDefault") != Some("true")
        || plain_value(root, "independentRightsOfChildObjects") != Some("false")
        || root.children().filter(Node::is_element).any(|node| {
            node.tag_name().namespace() != Some(super::NS)
                || !matches!(
                    node.tag_name().name(),
                    "object"
                        | "restrictionTemplate"
                        | "setForNewObjects"
                        | "setForAttributesByDefault"
                        | "independentRightsOfChildObjects"
                )
        })
    {
        return Err(unsupported());
    }
    let fact = parsed
        .facts
        .get("Read")
        .filter(|f| f.enabled)
        .ok_or_else(unsupported)?;
    let object = parsed.object.ok_or_else(unsupported)?;
    if restriction_payload(object, &["name"], Some("right")) {
        return Err(unsupported());
    }
    let right = fact.value.parent().ok_or_else(unsupported)?;
    if restriction_payload(right, &["name", "value"], Some("restrictionByCondition")) {
        return Err(unsupported());
    }
    let mut list = children(right, "restrictionByCondition");
    let (Some(first), Some(second), None) = (list.next(), list.next(), list.next()) else {
        return Err(unsupported());
    };
    let (first_fields, first_text, first_span) = literal_parts(first, text)?;
    let (second_fields, second_text, second_span) = literal_parts(second, text)?;
    if !first_fields.is_empty()
        || !matches!(
            (change.block_index, second_fields.as_slice()),
            (0, ["Ref"]) | (1, ["Number", "Ref"])
        )
    {
        return Err(unsupported());
    }
    let (fields, before, span, neighbor) = if change.block_index == 0 {
        (first_fields, first_text, first_span, second_text)
    } else {
        (second_fields, second_text, second_span, first_text)
    };
    if neighbor != PRESERVED_NEIGHBOR {
        return Err(unsupported());
    }
    if before != change.before {
        return Err(ObjectError::RoleRightsReviewRequired);
    }
    let mut next = text.to_owned();
    next.replace_range(span, &change.condition);
    Ok((fields.into_iter().map(str::to_owned).collect(), next))
}

fn literal_parts<'a>(
    block: Node<'a, '_>,
    text: &'a str,
) -> Result<(Vec<&'a str>, &'a str, Range<usize>), ObjectError> {
    if restriction_payload(block, &["field", "condition"], None) {
        return Err(unsupported());
    }
    let fields = children(block, "field")
        .map(scalar)
        .collect::<Result<Vec<_>, _>>()?;
    let node = unique(block, "condition")?.ok_or_else(unsupported)?;
    let value = restriction_scalar(node).ok_or_else(unsupported)?;
    let span = node.first_child().ok_or_else(unsupported)?.range();
    // Reject CDATA/entities/markup rather than guessing which raw bytes to change.
    if text.get(span.clone()) != Some(value) {
        return Err(unsupported());
    }
    Ok((fields, value, span))
}
