//! Shared exact source review, byte plan and publication for spreadsheet structure.
use super::{
    EditError, FileChange, Guard, Node, ObjectError, ObjectId, PathBuf, ProjectSession, Source,
    TemplateText, invalid, snapshot_bytes, spreadsheet_xml, target_for_cell, unsupported,
};
use serde::Serialize;
use std::{collections::BTreeMap, ops::Range};

pub(super) struct Spelling {
    // Precompute the indentation levels, no allocation per cell separator.
    lines: [String; 8],
}
impl Spelling {
    pub(super) fn for_root(text: &str, root: Node<'_, '_>) -> Self {
        let first = root
            .first_element_child()
            .map_or(0, |node| node.range().start);
        let before = &text[..first];
        let ws = &before[before.trim_end_matches(char::is_whitespace).len()..];
        let (newline, unit) = if let Some((lead, indent)) = ws.rsplit_once('\n') {
            (
                if lead.ends_with('\r') { "\r\n" } else { "\n" },
                if indent.len() <= 32 { indent } else { "\t" },
            )
        } else {
            ("", "")
        };
        Self {
            lines: std::array::from_fn(|depth| format!("{newline}{}", unit.repeat(depth))),
        }
    }
    pub(super) fn line(&self, depth: usize) -> &str {
        &self.lines[depth]
    }
}
pub(super) fn queue_insert(
    edits: &mut BTreeMap<usize, String>,
    at: usize,
    fragment: &str,
    separator: &str,
    before: bool,
) {
    let value = edits.entry(at).or_default();
    if before {
        value.push_str(fragment);
        value.push_str(separator);
    } else {
        value.push_str(separator);
        value.push_str(fragment);
    }
}

pub(super) fn apply_byte_edits(
    bytes: &[u8],
    mut edits: Vec<(Range<usize>, String)>,
    added_limit: usize,
) -> Result<Vec<u8>, ObjectError> {
    edits.sort_unstable_by_key(|(range, _)| range.start);
    let added = edits.iter().map(|(_, body)| body.len()).sum::<usize>();
    if added > added_limit {
        return Err(invalid("cells", "too_large"));
    }
    let mut cursor = 0;
    let mut removed = 0;
    for (range, _) in &edits {
        if range.start < cursor || range.end > bytes.len() {
            return Err(unsupported());
        }
        removed += range.len();
        cursor = range.end;
    }
    let count = bytes.len() - removed + added;
    if count > super::super::MAX_COMMON_SPREADSHEET_BYTES {
        return Err(invalid("cells", "too_large"));
    }
    let mut next = Vec::with_capacity(count);
    cursor = 0;
    for (range, value) in edits {
        next.extend_from_slice(&bytes[cursor..range.start]);
        next.extend_from_slice(value.as_bytes());
        cursor = range.end;
    }
    next.extend_from_slice(&bytes[cursor..]);
    spreadsheet_xml(std::str::from_utf8(&next).map_err(|_| EditError::InvalidXml)?)?;
    Ok(next)
}

pub(super) struct StructurePlan<T> {
    pub next: Option<Vec<u8>>,
    pub receipt: T,
}
pub(super) struct StructureOutcome<T> {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    pub receipt: T,
}

impl ProjectSession {
    pub(super) fn edit_spreadsheet_structure<R: Serialize + ?Sized, T>(
        &mut self,
        id: &ObjectId,
        operation: &str,
        snapshot: &str,
        request: &R,
        output: Option<&str>,
        plan: impl FnOnce(&[u8]) -> Result<StructurePlan<T>, ObjectError>,
    ) -> Result<StructureOutcome<T>, ObjectError> {
        let target = target_for_cell(id);
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let source = self.template_source(id, target, TemplateText::spreadsheet_bytes)?;
        if source.state.snapshot != snapshot {
            return Err(EditError::Conflict.into());
        }
        if !source.state.writable {
            return Err(EditError::ReadOnly.into());
        }
        if !super::format_edit::supported_source(&source, target) {
            return Err(unsupported());
        }
        let Source {
            state,
            inputs,
            bytes,
            ..
        } = source;
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&(operation, id, snapshot, request))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|o| o != reviewed) {
            return Err(EditError::Conflict.into());
        }
        let plan = plan(&bytes)?;
        let changed = plan.next.is_some();
        let (result_snapshot, paths) = if let Some(next) = plan.next {
            let result = inputs.snapshot_replacing(&(target.key(), id), &state.path, &next)?;
            if let Some(guard) = guard {
                self.publish_template_body(
                    &guard,
                    &inputs,
                    FileChange {
                        path: state.path.clone(),
                        before: Some(bytes),
                        after: Some(next),
                    },
                )?;
            }
            (result, vec![state.path])
        } else {
            (state.snapshot.clone(), Vec::new())
        };
        Ok(StructureOutcome {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            result_snapshot,
            changed,
            paths,
            receipt: plan.receipt,
        })
    }
}
