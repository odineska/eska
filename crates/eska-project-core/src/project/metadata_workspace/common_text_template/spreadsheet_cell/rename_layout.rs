//! Rename verified names in the layout only; BSL references are never rewritten implicitly.
use super::replace_text::{display_content, patch_raw};
use super::structure::{MergeProtection, StructurePlan, apply_byte_edits};
use super::{
    CORE, EditError, Node, ObjectError, ObjectId, PathBuf, PlainFormats, ProjectSession,
    SPREADSHEET, children, escape, index, indexed, invalid, portable_language, required, scalar,
    spreadsheet_xml, text_content, translations, unique, unsupported,
};
use crate::project::metadata_rename::{bsl::is_identifier, same_name};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, ops::Range};

const MAX_OCCURRENCES: usize = 512;
const MAX_BYTES: usize = 256 * 1024;
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LayoutRenameKind {
    Area,
    Parameter,
    Detail,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayoutRenameRequest {
    pub kind: LayoutRenameKind,
    pub from: String,
    pub to: String,
    /// This operation deliberately does not modify any BSL file.
    pub acknowledge_code_unchanged: bool,
}
impl LayoutRenameRequest {
    fn validate(&self) -> Result<(), ObjectError> {
        if !self.acknowledge_code_unchanged
            || self.from == self.to
            || self.from.len() > 256
            || self.from.chars().count() > 128
            || self.to.len() > 256
            || self.to.chars().count() > 128
            || !is_identifier(&self.from)
            || !is_identifier(&self.to)
        {
            return Err(bad());
        }
        Ok(())
    }
    const fn field(&self) -> &'static str {
        match self.kind {
            LayoutRenameKind::Area => "name",
            LayoutRenameKind::Parameter => "parameter",
            LayoutRenameKind::Detail => "detailParameter",
        }
    }
}
const fn bad() -> ObjectError {
    invalid("rename", "invalid_spreadsheet_rename")
}
#[derive(Debug, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RenameLocation {
    Area,
    Cell {
        row: u32,
        column: u32,
    },
    Template {
        row: u32,
        column: u32,
        language: String,
    },
    Drawing {
        drawing_id: u32,
    },
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamedOccurrence {
    #[serde(flatten)]
    pub location: RenameLocation,
    pub count: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRenameReceipt {
    pub occurrences: Vec<RenamedOccurrence>,
    pub total: usize,
    pub code_unchanged: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetRenameLayoutEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub receipt: LayoutRenameReceipt,
}

/// Only exact, balanced native bracket substitutions are understood. A malformed
/// expression involving the selected name must not produce a partial rename.
fn placeholders(
    text: &str,
    request: &LayoutRenameRequest,
) -> Result<Vec<Range<usize>>, ObjectError> {
    let mut ranges = Vec::new();
    let mut depth = 0usize;
    let mut malformed = false;
    let mut start = 0;
    for (at, ch) in text.char_indices() {
        match ch {
            '[' => {
                depth += 1;
                start = at + 1;
                if depth > 1 {
                    malformed = true;
                }
            }
            ']' => {
                if depth == 0 {
                    malformed = true;
                    continue;
                }
                let name = &text[start..at];
                if same_name(name, &request.from) {
                    if depth != 1 {
                        return Err(unsupported());
                    }
                    if name != request.to {
                        ranges.push(start..at);
                    }
                } else if same_name(name, &request.to) {
                    return Err(bad());
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    if (malformed || depth != 0) && !ranges.is_empty() {
        return Err(unsupported());
    }
    Ok(ranges)
}
fn matching_placeholder(text: &str, request: &LayoutRenameRequest) -> bool {
    let mut start = None;
    for (at, ch) in text.char_indices() {
        if ch == '[' {
            start = Some(at + 1);
        } else if ch == ']'
            && let Some(from) = start.take()
        {
            let name = &text[from..at];
            if same_name(name, &request.from) || same_name(name, &request.to) {
                return true;
            }
        }
    }
    false
}

struct Planner<'a, 'input> {
    text: &'input str,
    request: &'a LayoutRenameRequest,
    formats: Vec<Node<'a, 'input>>,
    receipt: LayoutRenameReceipt,
    edits: Vec<(Range<usize>, String)>,
    visited: Vec<usize>,
}
impl Planner<'_, '_> {
    fn append(
        &mut self,
        location: RenameLocation,
        range: Range<usize>,
        raw: String,
        count: usize,
    ) -> Result<(), ObjectError> {
        self.receipt.total = self.receipt.total.checked_add(count).ok_or_else(bad)?;
        if self.receipt.total > MAX_OCCURRENCES {
            return Err(invalid("rename", "too_large"));
        }
        self.receipt
            .occurrences
            .push(RenamedOccurrence { location, count });
        self.edits.push((range, raw));
        Ok(())
    }
    fn name_action(&self, value: &str) -> Result<bool, ObjectError> {
        if same_name(value, &self.request.from) {
            Ok(true)
        } else if same_name(value, &self.request.to) {
            Err(bad())
        } else {
            Ok(false)
        }
    }
    fn field(
        &mut self,
        parent: Node<'_, '_>,
        name: &'static str,
    ) -> Result<Option<super::Cell>, ObjectError> {
        let Some(node) = unique(parent, SPREADSHEET, name)? else {
            return Ok(None);
        };
        self.visited.push(node.range().start);
        if node.children().count() == 0 {
            return Ok(None);
        }
        if node.attributes().len() != 0 || node.children().any(|n| !n.is_text()) {
            return Err(unsupported());
        }
        let value = display_content(node).ok_or_else(unsupported)?;
        if self.name_action(&value)? && value != self.request.to {
            Ok(Some(text_content(self.text, node)?))
        } else {
            Ok(None)
        }
    }
    fn fill(&self, parent: Node<'_, '_>, field: &'static str) -> Result<Option<&str>, ObjectError> {
        let Some(id) = index(parent, field)?.filter(|v| *v != 0) else {
            return Ok(None);
        };
        let f = *self
            .formats
            .get((id - 1) as usize)
            .ok_or_else(unsupported)?;
        if f.attributes().len() != 0
            || f.children().filter(Node::is_element).any(|child| {
                matches!(
                    child.tag_name().name(),
                    "baseFormatIndex" | "formatIndex" | "parentFormat"
                ) || child.tag_name().name() == "fillType"
                    && child.tag_name().namespace() != Some(SPREADSHEET)
            })
        {
            return Err(unsupported());
        }
        scalar(f, "fillType")
    }
    fn areas(&mut self, root: Node<'_, '_>) -> Result<(), ObjectError> {
        for item in children(root, SPREADSHEET, "namedItem") {
            let node = required(item, SPREADSHEET, "name")?;
            let name = text_content(self.text, node)?;
            let area = unique(item, SPREADSHEET, "area")?;
            // Named drawings share the native namedItem namespace: never collide.
            if same_name(&name.text, &self.request.to) && !same_name(&name.text, &self.request.from)
            {
                return Err(bad());
            }
            if !same_name(&name.text, &self.request.from) {
                continue;
            }
            if area.is_none()
                || item.attribute((XSI, "type")) != Some("NamedItemCells")
                || unique(item, SPREADSHEET, "drawingID")?.is_some()
                || !self.receipt.occurrences.is_empty()
            {
                return Err(unsupported());
            }
            self.append(
                RenameLocation::Area,
                name.range,
                escape(&self.request.to)?,
                1,
            )?;
        }
        Ok(())
    }
    fn cell(
        &mut self,
        cell: Node<'_, '_>,
        row: Node<'_, '_>,
        at: (u32, u32),
        formats: &PlainFormats,
        merges: &mut MergeProtection,
    ) -> Result<(), ObjectError> {
        let (r, c) = at;
        if let Some(value) = self.field(cell, self.request.field())? {
            if self.fill(cell, "f")? != Some("Parameter") || !merges.allows(r, c, "rename")? {
                return Err(unsupported());
            }
            self.append(
                RenameLocation::Cell { row: r, column: c },
                value.range,
                escape(&self.request.to)?,
                1,
            )?;
        }
        if self.request.kind != LayoutRenameKind::Parameter {
            return Ok(());
        }
        let Some(tl) = unique(cell, SPREADSHEET, "tl")? else {
            return Ok(());
        };
        let mut relevant = false;
        for item in tl
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "content")
        {
            let Some(text) = display_content(item) else {
                if self.fill(cell, "f")? == Some("Template")
                    || formats
                        .require_text(formats.row_formats(row)?, cell, c)
                        .is_err()
                {
                    return Err(unsupported());
                }
                continue;
            };
            if matching_placeholder(&text, self.request) {
                if item.tag_name().namespace() != Some(CORE) {
                    return Err(unsupported());
                }
                relevant = true;
            }
        }
        if !relevant {
            return Ok(());
        }
        if self.fill(cell, "f")? != Some("Template") {
            // Brackets in proven literal text are never renamed. An inherited or
            // unresolved fill type is ambiguous and blocks the whole operation.
            formats.require_text(formats.row_formats(row)?, cell, c)?;
            return Ok(());
        }
        if !merges.allows(r, c, "rename")? {
            return Err(unsupported());
        }
        let items = translations(cell)?;
        if children(tl, CORE, "item").count() != tl.children().filter(Node::is_element).count() {
            return Err(unsupported());
        }
        for (lang, node) in items {
            if !portable_language(lang) {
                return Err(unsupported());
            }
            let old = text_content(self.text, node.ok_or_else(unsupported)?)?;
            let ranges = placeholders(&old.text, self.request)?;
            if ranges.is_empty() {
                continue;
            }
            let raw = patch_raw(
                &self.text[old.range.clone()],
                &old.text,
                &ranges,
                &self.request.to,
            )?;
            self.append(
                RenameLocation::Template {
                    row: r,
                    column: c,
                    language: lang.to_owned(),
                },
                old.range,
                raw,
                ranges.len(),
            )?;
        }
        Ok(())
    }
    fn parameters(&mut self, root: Node<'_, '_>) -> Result<(), ObjectError> {
        let formats = PlainFormats::read(root)?;
        let mut merges = MergeProtection::read(root, &formats)?;
        for (row, entry) in indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)? {
            let r = required(entry, SPREADSHEET, "row")?;
            for (col, entry) in indexed(children(r, SPREADSHEET, "c"), "i", true)? {
                if row >= 100_000 || col >= 4096 {
                    return Err(unsupported());
                }
                self.cell(
                    required(entry, SPREADSHEET, "c")?,
                    r,
                    (row, col),
                    &formats,
                    &mut merges,
                )?;
            }
        }
        let mut ids = BTreeSet::new();
        for drawing in children(root, SPREADSHEET, "drawing") {
            let id = index(drawing, "id")?.ok_or_else(unsupported)?;
            if !ids.insert(id) {
                return Err(unsupported());
            }
            if let Some(value) = self.field(drawing, self.request.field())? {
                if self.request.kind == LayoutRenameKind::Detail
                    || scalar(drawing, "drawingType")? != Some("Text")
                    || self.fill(drawing, "formatIndex")? != Some("Parameter")
                {
                    return Err(unsupported());
                }
                self.append(
                    RenameLocation::Drawing { drawing_id: id },
                    value.range,
                    escape(&self.request.to)?,
                    1,
                )?;
            }
            // Drawing substitution text is not a native write profile yet.
            if self.request.kind == LayoutRenameKind::Parameter
                && self.fill(drawing, "formatIndex")? == Some("Template")
                && drawing
                    .descendants()
                    .filter_map(|n| n.text())
                    .any(|t| matching_placeholder(t, self.request))
            {
                return Err(unsupported());
            }
        }
        self.visited.sort_unstable();
        // Reject an unrecognized occurrence instead of presenting an incomplete rename.
        for node in root
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == self.request.field())
        {
            if self.visited.binary_search(&node.range().start).is_err() {
                if node.children().count() == 0 {
                    continue;
                }
                let value = text_content(self.text, node)?;
                if self.name_action(&value.text)? {
                    return Err(unsupported());
                }
            }
        }
        Ok(())
    }
}
fn rename_plan(
    bytes: &[u8],
    request: &LayoutRenameRequest,
) -> Result<StructurePlan<LayoutRenameReceipt>, ObjectError> {
    request.validate()?;
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let root = doc.root_element();
    let mut plan = Planner {
        text,
        request,
        formats: children(root, SPREADSHEET, "format").collect(),
        receipt: LayoutRenameReceipt {
            occurrences: Vec::new(),
            total: 0,
            code_unchanged: true,
        },
        edits: Vec::new(),
        visited: Vec::new(),
    };
    match request.kind {
        LayoutRenameKind::Area => plan.areas(root)?,
        _ => plan.parameters(root)?,
    }
    if plan.edits.is_empty() {
        return Err(bad());
    }
    let next = Some(apply_byte_edits(bytes, plan.edits, MAX_BYTES)?);
    Ok(StructurePlan {
        next,
        receipt: plan.receipt,
    })
}
impl ProjectSession {
    /// Review or apply an exact layout-only rename; no BSL source is modified.
    /// # Errors
    /// Rejects unknown or ambiguous names, collisions, unverified source profiles and stale reviews.
    pub fn rename_spreadsheet_layout(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &LayoutRenameRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetRenameLayoutEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-rename-layout",
            snapshot,
            request,
            output,
            |bytes| rename_plan(bytes, request),
        )?;
        Ok(SpreadsheetRenameLayoutEdit {
            snapshot: result.snapshot,
            output_snapshot: result.output_snapshot,
            result_snapshot: result.result_snapshot,
            changed: result.changed,
            paths: result.paths,
            receipt: result.receipt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn body() -> String {
        format!(
            r#"<document xmlns="{SPREADSHEET}" xmlns:v8="{CORE}" xmlns:xsi="{XSI}"><columns><size>5</size></columns><rowsItem><index>0</index><row><c><c><f>1</f><parameter>Имя</parameter><detailParameter>Деталь</detailParameter></c></c><c><c><f>2</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>&#x5b;иМя&#x5d; [Имя] &amp; [Сосед]</v8:content></v8:item></tl></c></c><c><c><f>3</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>[Имя]</v8:content></v8:item></tl></c></c></row></rowsItem><format><fillType>Parameter</fillType></format><format><fillType>Template</fillType></format><format><fillType>Text</fillType></format><drawing><drawingType>Text</drawingType><id>12</id><formatIndex>1</formatIndex><parameter>Имя</parameter></drawing><namedItem xsi:type="NamedItemCells"><name>Имя</name><area><type>Rows</type></area></namedItem></document>"#
        )
    }
    fn request(kind: LayoutRenameKind, from: &str, to: &str) -> LayoutRenameRequest {
        LayoutRenameRequest {
            kind,
            from: from.into(),
            to: to.into(),
            acknowledge_code_unchanged: true,
        }
    }
    #[test]
    fn rename_parameter_preserves_area_literal_text_entities_and_unrelated_template_names() {
        let b = body();
        let plan = rename_plan(
            b.as_bytes(),
            &request(LayoutRenameKind::Parameter, "Имя", "Новое"),
        )
        .unwrap();
        assert_eq!(plan.receipt.total, 4);
        assert_eq!(plan.receipt.occurrences.len(), 3);
        let out = String::from_utf8(plan.next.unwrap().bytes).unwrap();
        assert_eq!(
            out,
            b.replace("<parameter>Имя</parameter>", "<parameter>Новое</parameter>")
                .replace("&#x5b;иМя&#x5d; [Имя]", "&#x5b;Новое&#x5d; [Новое]")
        );
        assert!(
            rename_plan(
                out.as_bytes(),
                &request(LayoutRenameKind::Parameter, "Новое", "Сосед")
            )
            .is_err()
        );
    }
    #[test]
    fn area_and_detail_are_independent_and_unverified_templates_fail_closed() {
        let b = body();
        let area = rename_plan(
            b.as_bytes(),
            &request(LayoutRenameKind::Area, "Имя", "Область"),
        )
        .unwrap();
        assert_eq!(area.receipt.total, 1);
        assert_eq!(
            String::from_utf8(area.next.unwrap().bytes).unwrap(),
            b.replace("<name>Имя</name>", "<name>Область</name>")
        );
        let detail = rename_plan(
            b.as_bytes(),
            &request(LayoutRenameKind::Detail, "Деталь", "ДетальНовая"),
        )
        .unwrap();
        assert_eq!(detail.receipt.total, 1);
        assert_eq!(
            String::from_utf8(detail.next.unwrap().bytes).unwrap(),
            b.replace(
                "<detailParameter>Деталь</detailParameter>",
                "<detailParameter>ДетальНовая</detailParameter>"
            )
        );
        let r = request(LayoutRenameKind::Parameter, "Имя", "Новое");
        assert!(rename_plan(b.replace("[Имя] &amp;", "[[Имя]] &amp;").as_bytes(), &r).is_err());
        assert!(
            rename_plan(
                b.replace(
                    "<parameter>Имя</parameter>",
                    "<parameter>Имя</parameter><parameter>Имя</parameter>"
                )
                .as_bytes(),
                &r
            )
            .is_err()
        );
        assert!(
            rename_plan(
                b.as_bytes(),
                &LayoutRenameRequest {
                    acknowledge_code_unchanged: false,
                    ..r
                }
            )
            .is_err()
        );
    }
}
