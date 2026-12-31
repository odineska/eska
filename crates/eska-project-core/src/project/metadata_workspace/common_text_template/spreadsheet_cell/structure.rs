//! Shared exact source review, byte plan and publication for spreadsheet structure.
use super::{
    EditError, Guard, MAX_MERGE_CHECKS, Merge, Node, ObjectError, ObjectId, PathBuf, PlainFormats,
    ProjectSession, SPREADSHEET, Source, TemplateText, children, column_scope, invalid,
    merge_anchor, merge_bounds, snapshot_bytes, spreadsheet_xml, target_for_cell, unsupported,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CellRange {
    pub row: u32,
    pub column: u32,
    pub end_row: u32,
    pub end_column: u32,
}
impl CellRange {
    pub(super) const fn valid(self) -> bool {
        self.row <= self.end_row
            && self.column <= self.end_column
            && self.end_row < 100_000
            && self.end_column < 4096
    }
    pub(super) const fn contains(self, row: u32, column: u32) -> bool {
        row >= self.row && row <= self.end_row && column >= self.column && column <= self.end_column
    }
}

/// Existing unscoped anchors are safe; scoped merge rectangles stay protected.
pub(super) struct MergeProtection {
    plain: Vec<Merge>,
    scoped: Vec<Merge>,
    budget: usize,
}
impl MergeProtection {
    pub(super) fn read(root: Node<'_, '_>, formats: &PlainFormats) -> Result<Self, ObjectError> {
        let (mut plain, mut scoped) = (Vec::new(), Vec::new());
        for entry in children(root, SPREADSHEET, "merge") {
            let merge = merge_bounds(entry)?;
            if let Some(id) = column_scope(entry, "columnsID")? {
                if !formats.named.contains_key(&id) {
                    return Err(unsupported());
                }
                scoped.push(merge);
            } else {
                plain.push(merge);
            }
        }
        Ok(Self {
            plain,
            scoped,
            budget: MAX_MERGE_CHECKS,
        })
    }
    pub(super) fn allows(
        &mut self,
        row: u32,
        column: u32,
        field: &'static str,
    ) -> Result<bool, ObjectError> {
        self.budget = self
            .budget
            .checked_sub(self.plain.len() + self.scoped.len())
            .ok_or_else(|| invalid(field, "spreadsheet_listing_too_complex"))?;
        Ok(merge_anchor(&self.plain, row, column)
            && !self.scoped.iter().any(|m| {
                (m.row..=m.end_row).contains(&row) && (m.column..=m.end_column).contains(&column)
            }))
    }
}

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

pub(super) type ByteEdit = (Range<usize>, String);
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BytePlan {
    pub bytes: Vec<u8>,
    pub edits: Vec<ByteEdit>,
}
impl std::ops::Deref for BytePlan {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}
pub(super) fn apply_byte_edits(
    bytes: &[u8],
    mut edits: Vec<ByteEdit>,
    added_limit: usize,
) -> Result<BytePlan, ObjectError> {
    edits.sort_unstable_by_key(|(range, _)| range.start);
    let next = render_byte_edits(bytes, &edits, added_limit)?;
    Ok(BytePlan { bytes: next, edits })
}
/// The planner and history both use the same linear exact-byte publisher.
pub(super) fn render_byte_edits(
    bytes: &[u8],
    edits: &[ByteEdit],
    added_limit: usize,
) -> Result<Vec<u8>, ObjectError> {
    let added = edits.iter().map(|(_, body)| body.len()).sum::<usize>();
    if added > added_limit {
        return Err(invalid("cells", "too_large"));
    }
    let mut cursor = 0;
    let mut removed = 0;
    for (range, _) in edits {
        if range.start > range.end || range.start < cursor || range.end > bytes.len() {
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
    pub next: Option<BytePlan>,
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
            let result =
                inputs.snapshot_replacing(&(target.key(), id), &state.path, &next.bytes)?;
            if let Some(guard) = guard {
                self.publish_spreadsheet_plan(
                    &guard,
                    &inputs,
                    (id, &state.snapshot, &result),
                    state.path.clone(),
                    bytes,
                    next,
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
