//! Copy a cell's explicitly referenced format instead of editing shared formatting.
use super::{
    EditError, FileChange, Guard, Node, ObjectError, ObjectId, PathBuf, ProjectSession,
    SPREADSHEET, Source, Target, TemplateText, children, index, invalid, plain_cell,
    portable_language, required, scalar, snapshot_bytes, spreadsheet_xml, text_content,
    translations, unsupported,
};
use serde::{Deserialize, Serialize};

const FIELDS: [&str; 3] = ["backColor", "textColor", "horizontalAlignment"];

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpreadsheetFormatPatch {
    pub back_color: Option<String>,
    pub text_color: Option<String>,
    pub horizontal_alignment: Option<String>,
}

impl SpreadsheetFormatPatch {
    fn values(&self) -> [Option<&str>; 3] {
        [
            self.back_color.as_deref(),
            self.text_color.as_deref(),
            self.horizontal_alignment.as_deref(),
        ]
    }
    pub(super) fn validate(&self) -> Result<(), ObjectError> {
        let rgb = |value: &str| {
            value.len() == 7
                && value.starts_with('#')
                && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        };
        if self.values().iter().all(Option::is_none)
            || self.back_color.as_deref().is_some_and(|v| !rgb(v))
            || self.text_color.as_deref().is_some_and(|v| !rgb(v))
            || self
                .horizontal_alignment
                .as_deref()
                .is_some_and(|v| !matches!(v, "Left" | "Center" | "Right"))
        {
            return Err(invalid("format", "unsupported_spreadsheet_format"));
        }
        Ok(())
    }
    fn read(format: Node<'_, '_>) -> Result<Self, ObjectError> {
        Ok(Self {
            back_color: scalar(format, FIELDS[0])?.map(str::to_owned),
            text_color: scalar(format, FIELDS[1])?.map(str::to_owned),
            horizontal_alignment: scalar(format, FIELDS[2])?.map(str::to_owned),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetFormatEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub before: SpreadsheetFormatPatch,
    pub after: SpreadsheetFormatPatch,
    pub paths: Vec<PathBuf>,
}

pub(super) fn supported_source(source: &Source<TemplateText>, target: Target<'_>) -> bool {
    // Exact native imports/exports cover these four owned Designer XML 2.20
    // profiles. External files and other descriptor versions remain closed.
    matches!(
        target,
        Target::Spreadsheet
            | Target::DocumentSpreadsheet
            | Target::ReportSpreadsheet
            | Target::DataProcessorSpreadsheet
    ) && source
        .inputs
        .files
        .get(&source.state.source_paths[1])
        .and_then(Option::as_deref)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|text| roxmltree::Document::parse(text).ok())
        .is_some_and(|document| document.root_element().attribute("version") == Some("2.20"))
}

pub(super) fn cloneable_format(format: Node<'_, '_>) -> bool {
    format.attributes().len() == 0
        && format.lookup_namespace_uri(None) == Some(SPREADSHEET)
        && FIELDS.iter().all(|&key| scalar(format, key).is_ok())
        && format.first_element_child().is_some()
        && !format.children().filter(Node::is_element).any(|child| {
            child.tag_name().namespace() != Some(SPREADSHEET)
                || matches!(
                    child.tag_name().name(),
                    "baseFormatIndex" | "formatIndex" | "parentFormat"
                )
        })
}

fn whitespace_before<'a>(source: &'a str, node: Node<'_, '_>) -> &'a str {
    let start = node.range().start;
    let preceding = &source[..start];
    let offset = preceding.trim_end_matches(char::is_whitespace).len();
    &preceding[offset..]
}

fn copy_format(
    source: &str,
    format: Node<'_, '_>,
    before: &SpreadsheetFormatPatch,
    after: &SpreadsheetFormatPatch,
) -> Result<String, ObjectError> {
    // Only edit the known scalar spans inside the copy. All other format
    // attributes, text, namespaces and fields remain byte-identical.
    let span = format.range();
    let mut copy = source[span.clone()].to_owned();
    let last = format.last_element_child().ok_or_else(unsupported)?;
    let gap = whitespace_before(source, last);
    let mut appended = String::new();
    let mut replacements = Vec::new();
    for ((key, old), new) in FIELDS.into_iter().zip(before.values()).zip(after.values()) {
        if old == new {
            continue;
        }
        let value = new.ok_or_else(unsupported)?;
        if let Some(node) = super::unique(format, SPREADSHEET, key)? {
            let range = text_content(source, node)?.range;
            replacements.push((range.start - span.start..range.end - span.start, value));
        } else {
            use std::fmt::Write;
            write!(&mut appended, "{gap}<{key}>{value}</{key}>")
                .map_err(|_| EditError::InvalidValue)?;
        }
    }
    copy.insert_str(last.range().end - span.start, &appended);
    replacements.sort_unstable_by_key(|(span, _)| std::cmp::Reverse(span.start));
    for (range, value) in replacements {
        copy.replace_range(range, value);
    }
    Ok(copy)
}

struct Plan {
    before: SpreadsheetFormatPatch,
    after: SpreadsheetFormatPatch,
    bytes: Option<Vec<u8>>,
}

fn plan(
    bytes: &[u8],
    row: u32,
    column: u32,
    patch: &SpreadsheetFormatPatch,
) -> Result<Plan, ObjectError> {
    patch.validate()?;
    let source = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(source)?;
    let root = doc.root_element();
    let cell = plain_cell(root, row, column)?;
    if !translations(cell)?.iter().any(|(lang, item)| {
        portable_language(lang) && item.is_some_and(|node| text_content(source, node).is_ok())
    }) {
        return Err(unsupported());
    }
    let f = index(cell, "f")?
        .filter(|&i| i != 0)
        .ok_or_else(unsupported)?;
    let formats: Vec<_> = children(root, SPREADSHEET, "format").collect();
    let format = *formats.get((f - 1) as usize).ok_or_else(unsupported)?;
    if !cloneable_format(format) {
        return Err(unsupported());
    }
    let before = SpreadsheetFormatPatch::read(format)?;
    let after = SpreadsheetFormatPatch {
        back_color: patch
            .back_color
            .as_ref()
            .map(|v| v.to_ascii_uppercase())
            .or_else(|| before.back_color.clone()),
        text_color: patch
            .text_color
            .as_ref()
            .map(|v| v.to_ascii_uppercase())
            .or_else(|| before.text_color.clone()),
        horizontal_alignment: patch
            .horizontal_alignment
            .clone()
            .or_else(|| before.horizontal_alignment.clone()),
    };
    if before == after {
        return Ok(Plan {
            before,
            after,
            bytes: None,
        });
    }
    let copy = copy_format(source, format, &before, &after)?;
    // Reuse an exact existing record if possible. Never alter or remove an
    // existing format: rows, column sets, drawings and other cells can share it.
    let existing = formats
        .iter()
        .position(|&node| source[node.range()] == copy);
    let new_index = existing.map_or(formats.len() + 1, |i| i + 1);
    let reference = text_content(source, required(cell, SPREADSHEET, "f")?)?.range;
    let value = new_index.to_string();
    let mut edits = vec![(reference, value)];
    if existing.is_none() {
        let last = *formats.last().ok_or_else(unsupported)?;
        let at = last.range().end;
        let gap = whitespace_before(source, last);
        let mut insert = String::with_capacity(gap.len() + copy.len());
        insert.push_str(gap);
        insert.push_str(&copy);
        edits.push((at..at, insert));
    }
    edits.sort_unstable_by_key(|(span, _)| span.start);
    let count = edits.iter().fold(source.len(), |len, (range, value)| {
        len - range.len() + value.len()
    });
    if count > super::super::MAX_COMMON_SPREADSHEET_BYTES {
        return Err(invalid("format", "too_large"));
    }
    let mut result = Vec::with_capacity(count);
    let mut cursor = 0;
    for (range, value) in edits {
        result.extend_from_slice(&bytes[cursor..range.start]);
        result.extend_from_slice(value.as_bytes());
        cursor = range.end;
    }
    result.extend_from_slice(&bytes[cursor..]);
    // Do not admit a result beyond the same parser limits as the input.
    spreadsheet_xml(std::str::from_utf8(&result).map_err(|_| EditError::InvalidXml)?)?;
    Ok(Plan {
        before,
        after,
        bytes: Some(result),
    })
}

impl ProjectSession {
    /// Preview or apply a format copy for one proven existing plain-text cell.
    /// # Errors
    /// Rejects unsupported source profiles, stale snapshots, cells and values.
    pub fn edit_spreadsheet_format(
        &mut self,
        id: &ObjectId,
        row: u32,
        column: u32,
        snapshot: &str,
        patch: &SpreadsheetFormatPatch,
        output: Option<&str>,
    ) -> Result<SpreadsheetFormatEdit, ObjectError> {
        let target = super::target_for_cell(id);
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
        if !supported_source(&source, target) {
            return Err(invalid("format", "unsupported_spreadsheet_format"));
        }
        let Source {
            state,
            inputs,
            bytes,
            ..
        } = source;
        let plan = plan(&bytes, row, column, patch)?;
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&("spreadsheet-format", id, row, column, snapshot, patch))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|o| o != reviewed) {
            return Err(EditError::Conflict.into());
        }
        let changed = plan.bytes.is_some();
        let (paths, result_snapshot) = if let Some(next) = plan.bytes {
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
            (vec![state.path], result)
        } else {
            (Vec::new(), state.snapshot.clone())
        };
        Ok(SpreadsheetFormatEdit {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            result_snapshot,
            changed,
            before: plan.before,
            after: plan.after,
            paths,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BODY: &str = r#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core">
<columns><size>3</size></columns>
<rowsItem><index>0</index><row><c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Товар</v8:content></v8:item></tl></c></c><c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Количество</v8:content></v8:item></tl></c></c></row></rowsItem>
<format><font>3</font><horizontalAlignment>Left</horizontalAlignment><verticalAlignment>Top</verticalAlignment></format>
<font faceName="Arial" height="10"/><vgRows>1</vgRows></document>"#;

    #[test]
    fn spreadsheet_format_copies_shared_record_and_preserves_every_other_byte() {
        let patch = SpreadsheetFormatPatch {
            back_color: Some("#dcebfa".into()),
            horizontal_alignment: Some("Right".into()),
            ..Default::default()
        };
        let edit = plan(BODY.as_bytes(), 0, 0, &patch).unwrap();
        let changed = String::from_utf8(edit.bytes.unwrap()).unwrap();
        let expected = BODY.replacen("<f>1</f>", "<f>2</f>", 1).replace(
            "</format>", "</format>\n<format><font>3</font><horizontalAlignment>Right</horizontalAlignment><verticalAlignment>Top</verticalAlignment><backColor>#DCEBFA</backColor></format>",
        );
        assert_eq!(changed, expected);
        assert_eq!(edit.after.back_color.as_deref(), Some("#DCEBFA"));
        let second = plan(changed.as_bytes(), 0, 1, &patch).unwrap();
        assert_eq!(
            String::from_utf8(second.bytes.unwrap()).unwrap(),
            changed.replacen("<f>1</f>", "<f>2</f>", 1)
        );
        assert!(
            plan(changed.as_bytes(), 0, 0, &patch)
                .unwrap()
                .bytes
                .is_none()
        );
    }

    #[test]
    fn spreadsheet_format_refuses_non_text_implicit_format_and_invalid_values() {
        let patch = SpreadsheetFormatPatch {
            text_color: Some("#A00000".into()),
            ..Default::default()
        };
        for source in [
            BODY.replacen("<f>1</f>", "", 1),
            BODY.replace(
                "<font>3</font>",
                "<font>3</font><fillType>Parameter</fillType>",
            ),
            BODY.replace(
                "<font>3</font>",
                "<font>3</font><baseFormatIndex>1</baseFormatIndex>",
            ),
            BODY.replace(
                "<font>3</font>",
                "<font>3</font><textColor>#112233</textColor><textColor>#223344</textColor>",
            ),
        ] {
            assert!(plan(source.as_bytes(), 0, 0, &patch).is_err());
        }
        assert!(plan(BODY.as_bytes(), 0, 2, &patch).is_err());
        assert!(
            plan(
                BODY.as_bytes(),
                0,
                0,
                &SpreadsheetFormatPatch {
                    back_color: Some("<foo/>".into()),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
}
