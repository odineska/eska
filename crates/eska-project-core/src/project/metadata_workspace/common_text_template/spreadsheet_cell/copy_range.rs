//! Copy explicit native records within one verified layout; never accept client XML.
use super::insert::{InsertedCellAddress, RowSpan, prepare_copied_cells, row_spans, span_at};
use super::structure::{CellRange, Spelling, StructurePlan, queue_insert};
use super::{
    CORE, EditError, Node, ObjectError, ObjectId, PathBuf, PlainFormats, ProjectSession,
    SPREADSHEET, children, column_scope, index, indexed, invalid, merge_anchor, merges,
    portable_language, required, scalar, spreadsheet_xml, text_content, translations, unique,
    unsupported,
};
use crate::project::metadata_rename::bsl::is_identifier;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write as _};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CopyRangeRequest {
    pub source: CellRange,
    pub destination: InsertedCellAddress,
}
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopiedCell {
    pub source_row: u32,
    pub source_column: u32,
    pub row: u32,
    pub column: u32,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyRangeReceipt {
    pub cells: Vec<CopiedCell>,
    pub merges: Vec<CellRange>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetCopyRangeEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub receipt: CopyRangeReceipt,
}
const MAX_POSITIONS: u32 = 512;
const fn bad() -> ObjectError {
    invalid("copyRange", "invalid_spreadsheet_copy_range")
}
const fn overlaps(a: CellRange, b: CellRange) -> bool {
    a.row <= b.end_row && b.row <= a.end_row && a.column <= b.end_column && b.column <= a.end_column
}
const fn includes(a: CellRange, b: CellRange) -> bool {
    a.contains(b.row, b.column) && a.contains(b.end_row, b.end_column)
}
impl CopyRangeRequest {
    fn target(self) -> Result<CellRange, ObjectError> {
        let s = self.source;
        if !s.valid() {
            return Err(bad());
        }
        let h = s.end_row - s.row + 1;
        let w = s.end_column - s.column + 1;
        if h.saturating_mul(w) > MAX_POSITIONS {
            return Err(bad());
        }
        let t = CellRange {
            row: self.destination.row,
            column: self.destination.column,
            end_row: self.destination.row.checked_add(h - 1).ok_or_else(bad)?,
            end_column: self.destination.column.checked_add(w - 1).ok_or_else(bad)?,
        };
        if !t.valid() || overlaps(s, t) {
            return Err(bad());
        }
        Ok(t)
    }
    const fn relocate(self, row: u32, column: u32) -> (u32, u32) {
        (
            self.destination.row + row - self.source.row,
            self.destination.column + column - self.source.column,
        )
    }
}
fn native_body<'input>(
    text: &'input str,
    cell: Node<'_, 'input>,
    formats: &[Node<'_, '_>],
) -> Result<&'input str, ObjectError> {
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
    let f = index(cell, "f")?
        .filter(|v| *v > 0)
        .ok_or_else(unsupported)?;
    let format = *formats.get((f - 1) as usize).ok_or_else(unsupported)?;
    if format.attributes().len() != 0
        || format.children().filter(Node::is_element).any(|n| {
            matches!(
                n.tag_name().name(),
                "baseFormatIndex" | "formatIndex" | "parentFormat"
            ) || n.tag_name().name() == "fillType" && n.tag_name().namespace() != Some(SPREADSHEET)
        })
    {
        return Err(unsupported());
    }
    let fill = scalar(format, "fillType")?;
    let parameter = unique(cell, SPREADSHEET, "parameter")?;
    let detail = unique(cell, SPREADSHEET, "detailParameter")?;
    let tl = unique(cell, SPREADSHEET, "tl")?;
    match (parameter, detail, tl) {
        (Some(p), d, None) if fill == Some("Parameter") => {
            for n in [Some(p), d].into_iter().flatten() {
                let value = text_content(text, n)?;
                if !is_identifier(&value.text) {
                    return Err(unsupported());
                }
            }
        }
        (None, None, Some(tl)) if matches!(fill, None | Some("Text" | "Template")) => {
            let items = translations(cell)?;
            if items.is_empty()
                || items.len() != tl.children().filter(Node::is_element).count()
                || children(tl, CORE, "item").any(|item| {
                    item.children().filter(Node::is_element).count() != 2
                        || item.children().filter(Node::is_element).any(|n| {
                            n.tag_name().namespace() != Some(CORE)
                                || !matches!(n.tag_name().name(), "lang" | "content")
                        })
                })
            {
                return Err(unsupported());
            }
            for (lang, node) in items {
                if !portable_language(lang) {
                    return Err(unsupported());
                }
                text_content(text, node.ok_or_else(unsupported)?)?;
            }
        }
        (None, None, None) => {}
        _ => return Err(unsupported()),
    }
    // Raw local namespace overrides cannot move to another parent. Every allowed
    // element and attribute has already been constrained to native namespaces.
    if cell.descendants().any(|n| {
        n.is_comment()
            || n.is_pi()
            || n.is_text()
                && n.parent().is_some_and(|parent| {
                    matches!(parent.tag_name().name(), "c" | "tl" | "item")
                        && !n.text().unwrap_or("").trim().is_empty()
                })
    }) || cell.descendants().filter(Node::is_element).any(|n| {
        // The copied fragment must use the canonical native lexical prefixes;
        // an alias inherited only from the source row cannot be transplanted.
        let raw = &text[n.range()];
        let tag = raw
            .strip_prefix('<')
            .unwrap_or("")
            .split(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))
            .next()
            .unwrap_or("");
        let canonical = match n.tag_name().namespace() {
            Some(SPREADSHEET) => tag == n.tag_name().name(),
            Some(CORE) => tag.strip_prefix("v8:") == Some(n.tag_name().name()),
            _ => false,
        };
        !canonical
            || n.attributes().len() != 0
            || n.lookup_namespace_uri(None) != Some(SPREADSHEET)
            || n.lookup_namespace_uri(Some("v8")) != Some(CORE)
    }) {
        return Err(unsupported());
    }
    Ok(&text[cell.range()])
}
fn merge_fragment(sp: &Spelling, m: CellRange) -> Result<String, ObjectError> {
    let mut body = format!(
        "<merge>{}<r>{}</r>{}<c>{}</c>",
        sp.line(2),
        m.row,
        sp.line(2),
        m.column
    );
    if m.end_row != m.row {
        write!(body, "{}<h>{}</h>", sp.line(2), m.end_row - m.row).map_err(|_| bad())?;
    }
    if m.end_column != m.column {
        write!(body, "{}<w>{}</w>", sp.line(2), m.end_column - m.column).map_err(|_| bad())?;
    }
    write!(body, "{}</merge>", sp.line(1)).map_err(|_| bad())?;
    Ok(body)
}

fn row_format(
    row: Option<Node<'_, '_>>,
    formats: &[Node<'_, '_>],
) -> Result<Option<u32>, ObjectError> {
    let Some(row) = row else { return Ok(None) };
    if row.attributes().len() != 0
        || row.lookup_namespace_uri(None) != Some(SPREADSHEET)
        || row.lookup_namespace_uri(Some("v8")) != Some(CORE)
        || column_scope(row, "columnsID")?.is_some()
        || row.children().filter(Node::is_element).any(|n| {
            n.tag_name().namespace() != Some(SPREADSHEET)
                || !matches!(n.tag_name().name(), "c" | "empty" | "formatIndex")
        })
    {
        return Err(unsupported());
    }
    let Some(id) = index(row, "formatIndex")?.filter(|v| *v != 0) else {
        return Ok(None);
    };
    let format = *formats.get((id - 1) as usize).ok_or_else(unsupported)?;
    // Height is geometry, not an inherited cell appearance. Other row formats
    // must be identical at the source and destination.
    if format.attributes().len() == 0
        && format
            .children()
            .filter(Node::is_element)
            .all(|n| n.has_tag_name((SPREADSHEET, "height")))
    {
        Ok(None)
    } else {
        Ok(Some(id))
    }
}
struct CopyPlanner<'a, 'input> {
    root: Node<'a, 'input>,
    text: &'input str,
    request: CopyRangeRequest,
    target: CellRange,
    rows: Vec<RowSpan<'a, 'input>>,
    formats: Vec<Node<'a, 'input>>,
    plain: PlainFormats,
    receipt: CopyRangeReceipt,
    cells: BTreeMap<u32, BTreeMap<u32, &'input str>>,
}
impl<'a, 'input> CopyPlanner<'a, 'input> {
    fn new(
        root: Node<'a, 'input>,
        text: &'input str,
        request: CopyRangeRequest,
    ) -> Result<Self, ObjectError> {
        let target = request.target()?;
        let height = index(root, "height")?
            .unwrap_or(0)
            .max(index(root, "vgRows")?.unwrap_or(0));
        let mut widths = children(root, SPREADSHEET, "columns")
            .filter(|n| column_scope(*n, "id").is_ok_and(|v| v.is_none()));
        let width =
            index(widths.next().ok_or_else(unsupported)?, "size")?.ok_or_else(unsupported)?;
        if widths.next().is_some()
            || width > 4096
            || target.end_row >= height
            || request.source.end_row >= height
            || target.end_column >= width
            || request.source.end_column >= width
        {
            return Err(bad());
        }
        let rows = row_spans(root, height)?;
        Ok(Self {
            root,
            text,
            request,
            target,
            rows,
            formats: children(root, SPREADSHEET, "format").collect(),
            plain: PlainFormats::read(root)?,
            receipt: CopyRangeReceipt {
                cells: Vec::new(),
                merges: Vec::new(),
            },
            cells: BTreeMap::new(),
        })
    }
    fn row_at(&self, row: u32) -> Result<Option<Node<'a, 'input>>, ObjectError> {
        let Some(span) = span_at(&self.rows, row) else {
            return Ok(None);
        };
        if span.start != span.end
            && (scalar(span.row, "empty")? != Some("true")
                || children(span.row, SPREADSHEET, "c").next().is_some())
        {
            return Err(unsupported());
        }
        Ok(Some(span.row))
    }
    fn collect_cells(&mut self, old_merges: &[super::Merge]) -> Result<(), ObjectError> {
        let s = self.request.source;
        for row in s.row..=s.end_row {
            let sr = self.row_at(row)?;
            let (dr, _) = self.request.relocate(row, s.column);
            let dst = self.row_at(dr)?;
            let sf = row_format(sr, &self.formats)?;
            let df = row_format(dst, &self.formats)?;
            if sf != df {
                return Err(unsupported());
            }
            if let Some(dst) = dst
                && indexed(children(dst, SPREADSHEET, "c"), "i", true)?
                    .iter()
                    .any(|(c, _)| self.target.contains(dr, *c))
            {
                return Err(bad());
            }
            let Some(sr) = sr else { continue };
            for (col, wrapper) in indexed(children(sr, SPREADSHEET, "c"), "i", true)? {
                if !s.contains(row, col) {
                    continue;
                }
                if !merge_anchor(old_merges, row, col) {
                    return Err(unsupported());
                }
                let (_, dc) = self.request.relocate(row, col);
                if self.plain.main.at(col) != self.plain.main.at(dc) {
                    return Err(unsupported());
                }
                if wrapper.attributes().len() != 0
                    || wrapper.children().filter(Node::is_element).any(|n| {
                        n.tag_name().namespace() != Some(SPREADSHEET)
                            || !matches!(n.tag_name().name(), "i" | "c")
                    })
                {
                    return Err(unsupported());
                }
                let cell = required(wrapper, SPREADSHEET, "c")?;
                let content = native_body(self.text, cell, &self.formats)?;
                if unique(cell, SPREADSHEET, "tl")?.is_some()
                    && matches!(
                        scalar(
                            self.formats[(index(cell, "f")?.ok_or_else(unsupported)? - 1) as usize],
                            "fillType"
                        )?,
                        None | Some("Text")
                    )
                {
                    self.plain
                        .require_text(self.plain.row_formats(sr)?, cell, col)?;
                    let inherited = dst
                        .map(|r| self.plain.row_formats(r))
                        .transpose()?
                        .unwrap_or((None, None));
                    self.plain.require_text(inherited, cell, dc)?;
                }
                self.cells.entry(dr).or_default().insert(dc, content);
                self.receipt.cells.push(CopiedCell {
                    source_row: row,
                    source_column: col,
                    row: dr,
                    column: dc,
                });
            }
        }
        Ok(())
    }
    fn collect_merges(
        &mut self,
        old: &[super::Merge],
    ) -> Result<Vec<(std::ops::Range<usize>, String)>, ObjectError> {
        let sp = Spelling::for_root(self.text, self.root);
        let mut inserts = BTreeMap::new();
        let mut source_merges = Vec::new();
        let mut nodes = children(self.root, SPREADSHEET, "merge");
        for m in old {
            let node = nodes.next().ok_or_else(unsupported)?;
            let r = CellRange {
                row: m.row,
                column: m.column,
                end_row: m.end_row,
                end_column: m.end_column,
            };
            if overlaps(r, self.target) {
                return Err(bad());
            }
            if !overlaps(r, self.request.source) {
                continue;
            }
            if !includes(self.request.source, r)
                || !r.valid()
                || r.row == r.end_row && r.column == r.end_column
                || source_merges.iter().any(|x| overlaps(*x, r))
                || node.attributes().len() != 0
                || node.children().filter(Node::is_element).any(|n| {
                    n.tag_name().namespace() != Some(SPREADSHEET)
                        || !matches!(n.tag_name().name(), "r" | "c" | "h" | "w")
                })
            {
                return Err(unsupported());
            }
            source_merges.push(r);
            let (row, column) = self.request.relocate(r.row, r.column);
            let (end_row, end_column) = self.request.relocate(r.end_row, r.end_column);
            self.receipt.merges.push(CellRange {
                row,
                column,
                end_row,
                end_column,
            });
        }
        if let Some(last) = children(self.root, SPREADSHEET, "merge").last() {
            for m in &self.receipt.merges {
                queue_insert(
                    &mut inserts,
                    last.range().end,
                    &merge_fragment(&sp, *m)?,
                    sp.line(1),
                    false,
                );
            }
        }
        Ok(inserts.into_iter().map(|(at, b)| (at..at, b)).collect())
    }
}
fn prepare_copy_range(
    bytes: &[u8],
    request: CopyRangeRequest,
) -> Result<StructurePlan<CopyRangeReceipt>, ObjectError> {
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let root = doc.root_element();
    let mut planner = CopyPlanner::new(root, text, request)?;
    let old = merges(root)?;
    if old.len().saturating_mul(MAX_POSITIONS as usize) > super::MAX_MERGE_CHECKS {
        return Err(unsupported());
    }
    let extra = planner.collect_merges(&old)?;
    planner.collect_cells(&old)?;
    let next = prepare_copied_cells(bytes, root, text, planner.cells, extra)?;
    Ok(StructurePlan {
        next: Some(next),
        receipt: planner.receipt,
    })
}
impl ProjectSession {
    /// Preview or apply a same-layout copy of explicit cells and contained merges.
    /// # Errors
    /// Rejects occupied targets, unsupported source records, partial merges and stale reviews.
    pub fn copy_spreadsheet_range(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &CopyRangeRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetCopyRangeEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-copy-range",
            snapshot,
            request,
            output,
            |bytes| prepare_copy_range(bytes, *request),
        )?;
        Ok(SpreadsheetCopyRangeEdit {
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
            r#"<document xmlns="{SPREADSHEET}" xmlns:v8="{CORE}"><languageSettings><currentLanguage>ru</currentLanguage><languageInfo><id>ru</id></languageInfo></languageSettings><height>10</height><columns><size>10</size></columns><rowsItem><index>0</index><row><c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Текст &amp; &#x41;</v8:content></v8:item></tl></c></c><c><i>2</i><c><f>2</f><parameter>Имя</parameter><detailParameter>Деталь</detailParameter></c></c><c><c><f>3</f></c></c></row></rowsItem><merge><r>0</r><c>0</c><w>1</w></merge><format><fillType>Text</fillType></format><format><fillType>Parameter</fillType></format><format><font>1</font></format></document>"#
        )
    }
    fn request() -> CopyRangeRequest {
        CopyRangeRequest {
            source: CellRange {
                row: 0,
                column: 0,
                end_row: 0,
                end_column: 3,
            },
            destination: InsertedCellAddress { row: 2, column: 0 },
        }
    }
    #[test]
    fn copy_records_and_merges_preserves_raw_content_and_source() {
        let b = body();
        let plan = prepare_copy_range(b.as_bytes(), request()).unwrap();
        assert_eq!(plan.receipt.cells.len(), 3);
        assert_eq!(plan.receipt.merges.len(), 1);
        let output = String::from_utf8(plan.next.unwrap().bytes).unwrap();
        assert_eq!(output.matches("Текст &amp; &#x41;").count(), 2);
        assert_eq!(
            output
                .matches("<detailParameter>Деталь</detailParameter>")
                .count(),
            2
        );
        assert!(output.contains("<merge><r>2</r><c>0</c><w>1</w></merge>"));
        let root = spreadsheet_xml(&output).unwrap();
        assert_eq!(
            children(root.root_element(), SPREADSHEET, "rowsItem").count(),
            3
        );
        assert!(prepare_copy_range(output.as_bytes(), request()).is_err());
    }
    #[test]
    fn compressed_empty_ranges_are_split_without_overlapping_rows() {
        let b=body().replace("<merge>","<rowsItem><index>1</index><indexTo>5</indexTo><row><empty>true</empty></row></rowsItem><merge>");
        let result = prepare_copy_range(b.as_bytes(), request())
            .unwrap()
            .next
            .unwrap();
        let doc = spreadsheet_xml(std::str::from_utf8(&result).unwrap()).unwrap();
        let spans = row_spans(doc.root_element(), 10).unwrap();
        assert_eq!(
            spans.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>(),
            vec![(0, 0), (1, 1), (2, 2), (3, 5)]
        );
        assert_eq!(
            children(span_at(&spans, 2).unwrap().row, SPREADSHEET, "c").count(),
            3
        );
        assert_eq!(
            scalar(span_at(&spans, 4).unwrap().row, "empty").unwrap(),
            Some("true")
        );
        let bad = b.replace("<empty>true</empty>", "<c><c><f>3</f></c></c>");
        assert!(prepare_copy_range(bad.as_bytes(), request()).is_err());
    }
    #[test]
    fn copy_rejects_row_specific_namespace_aliases_and_unknown_container_text() {
        let b = body();
        let alias = b
            .replace("<row>", "<row xmlns:q='http://v8.1c.ru/8.1/data/core'>")
            .replace("v8:item", "q:item")
            .replace("v8:lang", "q:lang")
            .replace("v8:content", "q:content");
        assert!(prepare_copy_range(alias.as_bytes(), request()).is_err());
        let target=b.replace("<merge>","<rowsItem><index>2</index><row xmlns:v8='urn:unrecognized'><empty>true</empty></row></rowsItem><merge>");
        assert!(prepare_copy_range(target.as_bytes(), request()).is_err());
        assert!(
            prepare_copy_range(b.replace("<tl>", "<tl>unrecognized").as_bytes(), request())
                .is_err()
        );
    }
    #[test]
    fn copy_fails_closed_for_partial_merge_overlap_and_opaque_content() {
        let b = body();
        let mut r = request();
        r.source.column = 1;
        assert!(prepare_copy_range(b.as_bytes(), r).is_err());
        let mut r = request();
        r.destination.row = 0;
        assert!(prepare_copy_range(b.as_bytes(), r).is_err());
        assert!(
            prepare_copy_range(
                b.replace("<f>1</f>", "<f>1</f><formula>1</formula>")
                    .as_bytes(),
                request()
            )
            .is_err()
        );
        let mut r = request();
        r.destination.column = 9;
        assert!(prepare_copy_range(b.as_bytes(), r).is_err());
        let occupied = b.replace(
            "<merge>",
            "<rowsItem><index>2</index><row><c><i>1</i><c><f>3</f></c></c></row></rowsItem><merge>",
        );
        assert!(prepare_copy_range(occupied.as_bytes(), request()).is_err());
    }
}
