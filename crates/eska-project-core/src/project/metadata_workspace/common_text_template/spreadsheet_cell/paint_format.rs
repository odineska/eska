//! Copy only the explicit appearance of a cell, preserving destination content and geometry.
use super::structure::{CellRange, MergeProtection, Spelling, StructurePlan, apply_byte_edits};
use super::style_book::{LineKind, canonical_key, line_kind};
use super::{
    EditError, Node, ObjectError, ObjectId, PathBuf, PlainFormats, ProjectSession, SPREADSHEET,
    children, column_scope, index, indexed, invalid, required, spreadsheet_xml, text_content,
    unsupported,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CELLS: u32 = 512;
const MAX_FORMATS: usize = 50_000;
const MAX_ADDED_BYTES: usize = 256 * 1024;
const APPEARANCE: &[&str] = &[
    "font",
    "backColor",
    "textColor",
    "borderColor",
    "horizontalAlignment",
    "verticalAlignment",
    "textPlacement",
    "border",
    "leftBorder",
    "rightBorder",
    "topBorder",
    "bottomBorder",
    "pattern",
    "indent",
];
const PRESERVED: &[&str] = &[
    "width",
    "height",
    "fillType",
    "format",
    "hyperLink",
    "hidden",
];

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PaintFormatRequest {
    pub source_row: u32,
    pub source_column: u32,
    pub range: CellRange,
}
impl PaintFormatRequest {
    fn count(self) -> Result<u32, ObjectError> {
        if self.source_row >= 100_000 || self.source_column >= 4096 || !self.range.valid() {
            return Err(invalid("paint", "invalid_spreadsheet_range"));
        }
        let count = (self.range.end_row - self.range.row + 1)
            .checked_mul(self.range.end_column - self.range.column + 1)
            .ok_or_else(|| invalid("paint", "too_large"))?;
        if count > MAX_CELLS {
            return Err(invalid("paint", "too_large"));
        }
        Ok(count)
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintedCell {
    pub row: u32,
    pub column: u32,
    pub before_format: u32,
    pub after_format: u32,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintFormatReceipt {
    pub source_format: u32,
    pub skipped_cells: u32,
    pub missing_cells: u32,
    pub unchanged_cells: u32,
    pub added_formats: u32,
    pub cells: Vec<PaintedCell>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetPaintFormatEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub receipt: PaintFormatReceipt,
}

type FormatKey = Vec<Vec<u8>>;
struct FormatParts<'a, 'input> {
    appearance: Vec<Node<'a, 'input>>,
    preserved: Vec<Node<'a, 'input>>,
    key: FormatKey,
}
struct Catalogue<'a, 'input> {
    formats: Vec<Node<'a, 'input>>,
    fonts: usize,
    lines: Vec<Option<LineKind>>,
    root: Node<'a, 'input>,
}
fn scalar_value<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    (node.attributes().len() == 0
        && node.children().count() == 1
        && node.first_child().is_some_and(|n| n.is_text()))
    .then(|| node.text())
    .flatten()
}
fn rgb(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}
impl<'a, 'input> Catalogue<'a, 'input> {
    fn new(root: Node<'a, 'input>) -> Result<Self, ObjectError> {
        let formats: Vec<_> = children(root, SPREADSHEET, "format").collect();
        if formats.len() > MAX_FORMATS {
            return Err(unsupported());
        }
        let fonts = children(root, SPREADSHEET, "font").count();
        let lines = children(root, SPREADSHEET, "line").map(line_kind).collect();
        Ok(Self {
            formats,
            fonts,
            lines,
            root,
        })
    }
    fn value_ok(&self, field: Node<'_, '_>, name: &str) -> bool {
        if name == "format" {
            // Number formatting is preserved, never copied. Its exact subtree key is retained.
            return field.attributes().len() == 0;
        }
        let Some(value) = scalar_value(field) else {
            return false;
        };
        let number = || value.parse::<usize>().ok();
        match name {
            "font" => number().is_some_and(|v| v < self.fonts),
            "border" | "leftBorder" | "rightBorder" | "topBorder" | "bottomBorder" => {
                number().is_some_and(|v| self.lines.get(v) == Some(&Some(LineKind::Cell)))
            }
            "backColor" => {
                rgb(value)
                    || (value == "style:FieldBackColor"
                        && self.root.lookup_namespace_uri(Some("style"))
                            == Some("http://v8.1c.ru/8.1/data/ui/style"))
            }
            "textColor" | "borderColor" => rgb(value),
            "horizontalAlignment" => matches!(value, "Left" | "Center" | "Right"),
            "verticalAlignment" => matches!(value, "Top" | "Center" | "Bottom"),
            "textPlacement" => matches!(value, "Wrap" | "Cut"),
            "pattern" => value == "WithoutPattern",
            "indent" => number().is_some_and(|v| v <= 1000),
            "width" | "height" => number().is_some_and(|v| v <= 100_000),
            "fillType" => matches!(value, "Text" | "Parameter" | "Template"),
            "hyperLink" | "hidden" => matches!(value, "true" | "false"),
            _ => false,
        }
    }
    fn read(&self, id: u32) -> Result<FormatParts<'a, 'input>, ObjectError> {
        let f = *self
            .formats
            .get(id.checked_sub(1).ok_or_else(unsupported)? as usize)
            .ok_or_else(unsupported)?;
        if f.attributes().len() != 0
            || f.namespaces()
                .any(|ns| self.root.lookup_namespace_uri(ns.name()) != Some(ns.uri()))
            || f.children()
                .any(|c| !c.is_element() && !c.text().is_some_and(|t| t.trim().is_empty()))
        {
            return Err(unsupported());
        }
        let mut appearance = Vec::new();
        let mut preserved = Vec::new();
        let mut names = BTreeSet::new();
        for field in f.children().filter(Node::is_element) {
            let name = field.tag_name().name();
            if field.tag_name().namespace() != Some(SPREADSHEET)
                || !names.insert(name)
                || field
                    .namespaces()
                    .any(|ns| self.root.lookup_namespace_uri(ns.name()) != Some(ns.uri()))
                || !self.value_ok(field, name)
            {
                return Err(unsupported());
            }
            if APPEARANCE.contains(&name) {
                appearance.push(field);
            } else if PRESERVED.contains(&name) {
                preserved.push(field);
            } else {
                return Err(unsupported());
            }
        }
        let key = format_key(&appearance, &preserved)?;
        Ok(FormatParts {
            appearance,
            preserved,
            key,
        })
    }
}
fn format_key(
    appearance: &[Node<'_, '_>],
    preserved: &[Node<'_, '_>],
) -> Result<FormatKey, ObjectError> {
    let mut key = appearance
        .iter()
        .chain(preserved)
        .map(|n| canonical_key(*n, 0))
        .collect::<Result<Vec<_>, _>>()?;
    key.sort_unstable();
    Ok(key)
}
fn explicit_reference(cell: Node<'_, '_>) -> Result<u32, ObjectError> {
    if cell.attributes().len() != 0
        || cell.children().filter(Node::is_element).any(|n| {
            n.tag_name().namespace() != Some(SPREADSHEET)
                || !matches!(
                    n.tag_name().name(),
                    "f" | "tl" | "parameter" | "detailParameter"
                )
        })
    {
        return Err(unsupported());
    }
    let f = required(cell, SPREADSHEET, "f")?;
    if f.attributes().len() != 0 {
        return Err(unsupported());
    }
    index(cell, "f")?
        .filter(|id| *id > 0)
        .ok_or_else(unsupported)
}
struct Candidate<'a, 'input> {
    row: u32,
    column: u32,
    cell: Node<'a, 'input>,
    scope: Option<u128>,
}
fn candidates<'a, 'input>(
    root: Node<'a, 'input>,
    request: PaintFormatRequest,
) -> Result<(Candidate<'a, 'input>, Vec<Candidate<'a, 'input>>), ObjectError> {
    let mut source = None;
    let mut targets = Vec::new();
    for (row, entry) in indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)? {
        if row >= 100_000 {
            return Err(unsupported());
        }
        if row != request.source_row && !(request.range.row..=request.range.end_row).contains(&row)
        {
            continue;
        }
        let r = required(entry, SPREADSHEET, "row")?;
        let scope = column_scope(r, "columnsID")?;
        for (column, entry) in indexed(children(r, SPREADSHEET, "c"), "i", true)? {
            if column >= 4096 {
                return Err(unsupported());
            }
            let selected = row == request.source_row && column == request.source_column;
            let target = request.range.contains(row, column);
            if !selected && !target {
                continue;
            }
            let cell = required(entry, SPREADSHEET, "c")?;
            if selected {
                source = Some(Candidate {
                    row,
                    column,
                    cell,
                    scope,
                });
            }
            if target {
                targets.push(Candidate {
                    row,
                    column,
                    cell,
                    scope,
                });
            }
        }
    }
    Ok((source.ok_or_else(unsupported)?, targets))
}
struct FormatPlanner<'a, 'input> {
    catalogue: Catalogue<'a, 'input>,
    source: FormatParts<'a, 'input>,
    ids: Option<BTreeMap<FormatKey, u32>>,
    remapped: BTreeMap<u32, Option<u32>>,
    additions: Vec<String>,
    added_bytes: usize,
}
impl FormatPlanner<'_, '_> {
    fn result(
        &mut self,
        before: u32,
        text: &str,
        sp: &Spelling,
    ) -> Result<Option<u32>, ObjectError> {
        if let Some(value) = self.remapped.get(&before) {
            return Ok(*value);
        }
        let Some(result) = self.prepare(before, text, sp)? else {
            self.remapped.insert(before, None);
            return Ok(None);
        };
        self.remapped.insert(before, Some(result));
        Ok(Some(result))
    }
    fn prepare(
        &mut self,
        before: u32,
        text: &str,
        sp: &Spelling,
    ) -> Result<Option<u32>, ObjectError> {
        let Ok(parts) = self.catalogue.read(before) else {
            return Ok(None);
        };
        let key = format_key(&self.source.appearance, &parts.preserved)?;
        if key == parts.key {
            return Ok(Some(before));
        }
        if key.is_empty() {
            return Ok(None);
        }
        let existing_count =
            u32::try_from(self.catalogue.formats.len()).map_err(|_| unsupported())?;
        let ids = self.ids.get_or_insert_with(|| {
            let mut ids = BTreeMap::new();
            for i in 1..=existing_count {
                if let Ok(f) = self.catalogue.read(i) {
                    ids.entry(f.key).or_insert(i);
                }
            }
            ids
        });
        if let Some(id) = ids.get(&key) {
            return Ok(Some(*id));
        }
        let length = self.catalogue.formats.len() + self.additions.len() + 1;
        if length > MAX_FORMATS {
            return Err(unsupported());
        }
        let mut fragment = String::from("<format>");
        for field in self.source.appearance.iter().chain(&parts.preserved) {
            fragment.push_str(sp.line(2));
            fragment.push_str(&text[field.range()]);
        }
        fragment.push_str(sp.line(1));
        fragment.push_str("</format>");
        self.added_bytes = self.added_bytes.saturating_add(fragment.len());
        if self.added_bytes > MAX_ADDED_BYTES {
            return Err(invalid("paint", "too_large"));
        }
        let id = u32::try_from(length).map_err(|_| unsupported())?;
        ids.insert(key, id);
        self.additions.push(fragment);
        Ok(Some(id))
    }
}
fn paint_plan(
    bytes: &[u8],
    request: PaintFormatRequest,
) -> Result<StructurePlan<PaintFormatReceipt>, ObjectError> {
    let count = request.count()?;
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let root = doc.root_element();
    let formats = PlainFormats::read(root)?;
    let mut merges = MergeProtection::read(root, &formats)?;
    let (source, targets) = candidates(root, request)?;
    if source.scope.is_some() || !merges.allows(source.row, source.column, "paint")? {
        return Err(unsupported());
    }
    let source_format = explicit_reference(source.cell)?;
    let catalogue = Catalogue::new(root)?;
    let source_parts = catalogue.read(source_format)?;
    let mut planner = FormatPlanner {
        catalogue,
        source: source_parts,
        ids: None,
        remapped: BTreeMap::new(),
        additions: Vec::new(),
        added_bytes: 0,
    };
    let mut receipt = PaintFormatReceipt {
        source_format,
        skipped_cells: 0,
        missing_cells: count - u32::try_from(targets.len()).map_err(|_| unsupported())?,
        unchanged_cells: 0,
        added_formats: 0,
        cells: Vec::new(),
    };
    let sp = Spelling::for_root(text, root);
    let mut edits = Vec::new();
    for target in targets {
        if target.scope != source.scope || !merges.allows(target.row, target.column, "paint")? {
            receipt.skipped_cells += 1;
            continue;
        }
        let Ok(before) = explicit_reference(target.cell) else {
            receipt.skipped_cells += 1;
            continue;
        };
        let Some(after) = planner.result(before, text, &sp)? else {
            receipt.skipped_cells += 1;
            continue;
        };
        if before == after {
            receipt.unchanged_cells += 1;
            continue;
        }
        let cell = text_content(text, required(target.cell, SPREADSHEET, "f")?)?;
        edits.push((cell.range, after.to_string()));
        receipt.cells.push(PaintedCell {
            row: target.row,
            column: target.column,
            before_format: before,
            after_format: after,
        });
    }
    if !planner.additions.is_empty() {
        super::insert::verify_format_references(root, planner.catalogue.formats.len())?;
        let at = planner
            .catalogue
            .formats
            .last()
            .ok_or_else(unsupported)?
            .range()
            .end;
        let mut appended =
            String::with_capacity(planner.added_bytes + planner.additions.len() * sp.line(1).len());
        for fragment in &planner.additions {
            appended.push_str(sp.line(1));
            appended.push_str(fragment);
        }
        receipt.added_formats =
            u32::try_from(planner.additions.len()).map_err(|_| unsupported())?;
        edits.push((at..at, appended));
    }
    let next = (!edits.is_empty())
        .then(|| apply_byte_edits(bytes, edits, MAX_ADDED_BYTES * 2))
        .transpose()?;
    Ok(StructurePlan { next, receipt })
}
impl ProjectSession {
    /// Review or atomically publish changes to explicitly referenced cell appearance.
    /// # Errors
    /// Rejects stale reviews, unknown source styles, unsupported source profiles and oversized requests.
    pub fn paint_spreadsheet_format(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &PaintFormatRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetPaintFormatEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-paint-format",
            snapshot,
            request,
            output,
            |bytes| paint_plan(bytes, *request),
        )?;
        Ok(SpreadsheetPaintFormatEdit {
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
            r#"<document xmlns="{SPREADSHEET}" xmlns:v8="http://v8.1c.ru/8.1/data/core" xmlns:v8ui="http://v8.1c.ru/8.1/data/ui" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><columns><size>8</size></columns><rowsItem><index>0</index><row><c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Source</v8:content></v8:item></tl></c></c><c><c><f>2</f><parameter>Item</parameter><detailParameter>Details</detailParameter></c></c><c><c><f>2</f><parameter>Other</parameter></c></c><c><c><f>3</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>[Text]</v8:content></v8:item></tl></c></c><c><c><f>4</f></c></c><c><i>6</i><c><f>5</f></c></c></row></rowsItem><format><font>0</font><backColor>#FF0000</backColor><topBorder>0</topBorder><horizontalAlignment>Right</horizontalAlignment><fillType>Text</fillType></format><format><textColor>#000000</textColor><fillType>Parameter</fillType><width>24</width></format><format><fillType>Template</fillType></format><format><fillType>Text</fillType><unknown>opaque</unknown></format><format><font>0</font><backColor>#FF0000</backColor><topBorder>0</topBorder><horizontalAlignment>Right</horizontalAlignment><fillType>Template</fillType></format><font/><line width="1" gap="false"><v8ui:style xsi:type="v8ui:SpreadsheetDocumentCellLineType">Solid</v8ui:style></line><merge><r>0</r><c>3</c><w>1</w></merge></document>"#
        )
    }
    const fn request() -> PaintFormatRequest {
        PaintFormatRequest {
            source_row: 0,
            source_column: 0,
            range: CellRange {
                row: 0,
                column: 0,
                end_row: 0,
                end_column: 7,
            },
        }
    }
    #[test]
    fn direct_appearance_reuses_formats_and_keeps_content_geometry_and_other_bytes() {
        let raw = body();
        let result = paint_plan(raw.as_bytes(), request()).unwrap();
        assert_eq!(result.receipt.source_format, 1);
        assert_eq!(result.receipt.added_formats, 1);
        assert_eq!(result.receipt.missing_cells, 2);
        assert_eq!(result.receipt.skipped_cells, 1);
        assert_eq!(result.receipt.unchanged_cells, 2);
        assert_eq!(result.receipt.cells.len(), 3);
        assert_eq!(
            result.receipt.cells[0].after_format,
            result.receipt.cells[1].after_format
        );
        assert_eq!(result.receipt.cells[2].after_format, 5);
        let out = String::from_utf8(result.next.unwrap().bytes).unwrap();
        assert!(out.contains(
            "<f>6</f><parameter>Item</parameter><detailParameter>Details</detailParameter>"
        ));
        assert!(out.contains("<fillType>Parameter</fillType><width>24</width>"));
        assert!(out.contains("<format><textColor>#000000</textColor><fillType>Parameter</fillType><width>24</width></format>"));
        let again = paint_plan(out.as_bytes(), request()).unwrap();
        assert!(again.next.is_none());
    }
    #[test]
    fn rejects_invalid_source_and_dangling_references_before_addition() {
        let raw = body();
        assert!(
            paint_plan(
                raw.replace("<font>0</font>", "<font>9</font>").as_bytes(),
                request()
            )
            .is_err()
        );
        assert!(paint_plan(raw.replace("<f>5</f>", "<f>99</f>").as_bytes(), request()).is_err());
        assert!(
            paint_plan(
                raw.replace("<topBorder>0</topBorder>", "<topBorder>9</topBorder>")
                    .as_bytes(),
                request()
            )
            .is_err()
        );
        let mut r = request();
        r.range.end_row = 512;
        assert!(paint_plan(raw.as_bytes(), r).is_err());
    }
}
