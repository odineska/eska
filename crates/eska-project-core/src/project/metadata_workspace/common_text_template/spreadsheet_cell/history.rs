//! Session-local sparse history; never accepts client replacement XML.
use super::super::{Inputs, MAX_COMMON_SPREADSHEET_BYTES};
use super::structure::{ByteEdit, BytePlan, render_byte_edits};
use super::{
    EditError, FileChange, Guard, ObjectError, ObjectId, PathBuf, ProjectSession, Source,
    TemplateText, snapshot_bytes, target_for_cell, unsupported,
};
use crate::project::{
    metadata_edit::MAX_SOURCE_HISTORY_BYTES,
    metadata_workspace::editing_history::{EditedSource, HistoryStep},
};
use serde::Serialize;

#[derive(Debug, Clone)]
pub(in crate::project::metadata_workspace) struct SavedSpreadsheetEdit {
    before: String,
    after: String,
    forward: Vec<ByteEdit>,
    reverse: Vec<ByteEdit>,
}
impl SavedSpreadsheetEdit {
    fn new(
        input: &[u8],
        forward: Vec<ByteEdit>,
        before: &str,
        after: &str,
    ) -> Result<Option<Self>, ObjectError> {
        let stored = forward.iter().try_fold(0usize, |total, (range, text)| {
            total
                .checked_add(range.len())?
                .checked_add(text.len())?
                .checked_add(2 * size_of::<ByteEdit>())
        });
        if stored.is_none_or(|n| n > MAX_SOURCE_HISTORY_BYTES.saturating_sub(128)) {
            return Ok(None);
        }
        let mut reverse = Vec::with_capacity(forward.len());
        let (mut removed, mut inserted) = (0, 0);
        for (range, text) in &forward {
            let start = range.start - removed + inserted;
            let original = std::str::from_utf8(input.get(range.clone()).ok_or_else(unsupported)?)
                .map_err(|_| EditError::InvalidXml)?;
            reverse.push((start..start + text.len(), original.to_owned()));
            removed += range.len();
            inserted += text.len();
        }
        Ok(Some(Self {
            before: before.to_owned(),
            after: after.to_owned(),
            forward,
            reverse,
        }))
    }
    fn matches(&self, expected: &str, undo: bool) -> bool {
        expected == if undo { &self.after } else { &self.before }
    }
    fn result(&self, undo: bool) -> &str {
        if undo { &self.before } else { &self.after }
    }
    fn replay(&self, bytes: &[u8], undo: bool) -> Result<Vec<u8>, ObjectError> {
        render_byte_edits(
            bytes,
            if undo { &self.reverse } else { &self.forward },
            MAX_COMMON_SPREADSHEET_BYTES,
        )
    }
    pub(in crate::project::metadata_workspace) fn bytes(&self) -> usize {
        self.forward
            .iter()
            .chain(&self.reverse)
            .map(|(_, t)| t.len() + size_of::<ByteEdit>())
            .sum::<usize>()
            + self.before.len()
            + self.after.len()
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetHistory {
    pub undo: bool,
    pub redo: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetHistoryEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
}
impl ProjectSession {
    /// One-shot or older clients cannot replay a session history; do not retain unused patches.
    pub fn set_spreadsheet_history_enabled(&mut self, enabled: bool) {
        if self.spreadsheet_history_enabled != enabled {
            self.spreadsheet_history_enabled = enabled;
            if !enabled {
                self.edit_history
                    .retain(|key, _| !matches!(key, EditedSource::Spreadsheet(_)));
            }
        }
    }

    pub(super) fn publish_spreadsheet_plan(
        &mut self,
        guard: &Guard,
        inputs: &Inputs,
        (id, before, after): (&ObjectId, &str, &str),
        path: PathBuf,
        bytes: Vec<u8>,
        plan: BytePlan,
    ) -> Result<(), ObjectError> {
        if !self.spreadsheet_history_enabled {
            return self.publish_template_body(
                guard,
                inputs,
                FileChange {
                    path,
                    before: Some(bytes),
                    after: Some(plan.bytes),
                },
            );
        }
        let source = EditedSource::Spreadsheet(id.clone());
        let saved = SavedSpreadsheetEdit::new(&bytes, plan.edits, before, after)?;
        let result = self.publish_template_body(
            guard,
            inputs,
            FileChange {
                path,
                before: Some(bytes),
                after: Some(plan.bytes),
            },
        );
        if result.is_ok() || matches!(&result, Err(ObjectError::Committed(_))) {
            // A new edit after an external mutation must not retain the now separated history chain.
            if self
                .edit_history
                .get(&source)
                .and_then(|h| h.undo.last())
                .is_some_and(
                    |step| !matches!(step, HistoryStep::Spreadsheet(s) if s.matches(before, true)),
                )
            {
                self.edit_history.remove(&source);
            }
            if let Some(step) = saved {
                self.record_edit(source, HistoryStep::Spreadsheet(Box::new(step)));
            } else {
                self.edit_history.remove(&source);
            }
        }
        result
    }
    /// History availability is tied to the exact composite revision already displayed by the client.
    #[must_use]
    pub fn spreadsheet_edit_history(&self, id: &ObjectId, expected: &str) -> SpreadsheetHistory {
        if !self.spreadsheet_history_enabled {
            return SpreadsheetHistory::default();
        }
        let Some(h) = self
            .edit_history
            .get(&EditedSource::Spreadsheet(id.clone()))
        else {
            return SpreadsheetHistory::default();
        };
        let ready = |s: Option<&HistoryStep>, undo| matches!(s, Some(HistoryStep::Spreadsheet(step)) if step.matches(expected, undo));
        SpreadsheetHistory {
            undo: ready(h.undo.last(), true),
            redo: ready(h.redo.last(), false),
        }
    }
    /// Preview or replay one backend-owned spreadsheet history step with exact source and review guards.
    /// # Errors
    /// Rejects missing/evicted history, changed sources, unsupported layouts, stale reviews or inaccessible files.
    pub fn replay_spreadsheet_edit(
        &mut self,
        id: &ObjectId,
        expected: &str,
        undo: bool,
        output: Option<&str>,
    ) -> Result<SpreadsheetHistoryEdit, ObjectError> {
        if !self.spreadsheet_history_enabled {
            return Err(EditError::HistoryUnavailable.into());
        }
        let target = target_for_cell(id);
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let source = self.template_source(id, target, TemplateText::spreadsheet_bytes)?;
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
        if state.snapshot != expected {
            return Err(EditError::Conflict.into());
        }
        let key = EditedSource::Spreadsheet(id.clone());
        let history = self
            .edit_history
            .get(&key)
            .ok_or(EditError::HistoryUnavailable)?;
        let step = if undo {
            history.undo.last()
        } else {
            history.redo.last()
        };
        let Some(HistoryStep::Spreadsheet(saved)) = step else {
            return Err(EditError::HistoryUnavailable.into());
        };
        if !saved.matches(expected, undo) {
            return Err(EditError::Conflict.into());
        }
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&(
                "spreadsheet-history",
                id,
                expected,
                undo,
                saved.result(undo),
            ))
            .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|hash| hash != reviewed) {
            return Err(EditError::Conflict.into());
        }
        let next = saved.replay(&bytes, undo)?;
        let result_snapshot = inputs.snapshot_replacing(&(target.key(), id), &state.path, &next)?;
        if result_snapshot != saved.result(undo) {
            return Err(EditError::Conflict.into());
        }
        if let Some(guard) = guard {
            let result = self.publish_template_body(
                &guard,
                &inputs,
                FileChange {
                    path: state.path.clone(),
                    before: Some(bytes),
                    after: Some(next),
                },
            );
            if (result.is_ok() || matches!(&result, Err(ObjectError::Committed(_))))
                && let Some(history) = self.edit_history.get_mut(&key)
            {
                let (from, to) = if undo {
                    (&mut history.undo, &mut history.redo)
                } else {
                    (&mut history.redo, &mut history.undo)
                };
                if let Some(step) = from.pop() {
                    to.push(step);
                }
            }
            result?;
        }
        Ok(SpreadsheetHistoryEdit {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            result_snapshot,
            changed: true,
            paths: vec![state.path],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_keeps_adjacent_insertions_and_unicode_exact() {
        let original =
            b"<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'><x>old</x></document>";
        let begin = original.windows(3).position(|b| b == b"old").unwrap();
        let edits = vec![
            (begin..begin, "\u{410}".to_owned()),
            (begin..begin + 3, "\u{411}".to_owned()),
            (begin + 3..begin + 3, "\u{412}".to_owned()),
        ];
        let changed = render_byte_edits(original, &edits, 128).unwrap();
        let step = SavedSpreadsheetEdit::new(original, edits, "one", "two")
            .unwrap()
            .unwrap();
        assert_eq!(step.replay(&changed, true).unwrap(), original);
        assert_eq!(step.replay(original, false).unwrap(), changed);
        assert!(step.matches("two", true));
        assert!(step.matches("one", false));
    }
}
