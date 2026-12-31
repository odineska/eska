//! Limited XML editor for one existing localized plain-text cell.
mod copy_range;
mod drawing_authoring;
mod format_edit;
mod geometry;
mod history;
pub(in crate::project::metadata_workspace) use history::SavedSpreadsheetEdit;
pub use history::{SpreadsheetHistory, SpreadsheetHistoryEdit};
mod insert;
mod paint_format;
mod regions;
mod rename_layout;
mod replace_text;
mod structure;
mod style_book;
pub use copy_range::{CopiedCell, CopyRangeReceipt, CopyRangeRequest, SpreadsheetCopyRangeEdit};
pub use drawing_authoring::{DrawingBookRequest, SpreadsheetDrawingEdit};
pub use format_edit::{SpreadsheetFormatEdit, SpreadsheetFormatPatch};
pub use geometry::{GeometryRequest, SpreadsheetGeometryEdit};
pub use insert::{InsertedCellAddress, NewCellContent, NewSpreadsheetCell, SpreadsheetInsertEdit};
pub use paint_format::{
    PaintFormatReceipt, PaintFormatRequest, PaintedCell, SpreadsheetPaintFormatEdit,
};
pub use regions::{RegionsRequest, SpreadsheetRegionsEdit};
pub use rename_layout::{
    LayoutRenameKind, LayoutRenameReceipt, LayoutRenameRequest, RenameLocation, RenamedOccurrence,
    SpreadsheetRenameLayoutEdit,
};
pub use replace_text::{
    ReplaceRange, ReplaceTextReceipt, ReplaceTextRequest, ReplacedCell, SpreadsheetReplaceTextEdit,
};
pub use style_book::{SpreadsheetStyleBookEdit, StyleBookRequest};
mod layout;
pub use layout::{
    InspectionRange, InspectionView, SpreadsheetCellChange, SpreadsheetChangeKind,
    SpreadsheetColumnSetChange, SpreadsheetComparison, SpreadsheetComparisonPage,
    SpreadsheetComparisonQuery, SpreadsheetComparisonView, SpreadsheetDrawingChange,
    SpreadsheetInspection, SpreadsheetInspectionQuery, SpreadsheetLayout, SpreadsheetPictures,
    SpreadsheetRowChange, captured_spreadsheet_pictures, compare_spreadsheets,
    spreadsheet_authoring_schema, spreadsheet_edit_schema, spreadsheet_full_schema,
    spreadsheet_read_schema, spreadsheet_static_schema, visual_compare_spreadsheets,
};

use super::{
    EditError, FileChange, Guard, ObjectError, ObjectId, ProjectSession, SPREADSHEET, Source,
    Target, TemplateText, invalid, portable_language, snapshot_bytes, spreadsheet_xml,
};
use roxmltree::Node;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range, path::PathBuf};

const CORE: &str = "http://v8.1c.ru/8.1/data/core";
const TEXT_LIMIT: usize = 16 * 1024;
const OPERATION: &str = "common-spreadsheet-cell";

#[derive(Clone, Debug, Deserialize, Serialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpreadsheetCellAddress {
    /// Zero-based row in the exported document.
    pub row: u32,
    /// Zero-based column, after resolving the sparse column indexes.
    pub column: u32,
    pub language: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetCellState {
    pub snapshot: String,
    pub writable: bool,
    pub text: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetCellEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub before: String,
    pub after: String,
    pub paths: Vec<PathBuf>,
}

const PAGE_SIZE: usize = 32;
const MAX_MERGE_CHECKS: usize = 2_000_000;
const EXCERPT_CHARS: usize = 96;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpreadsheetCellCursor {
    snapshot: String,
    after: SpreadsheetCellAddress,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetCellChoice {
    address: SpreadsheetCellAddress,
    excerpt: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetCellPage {
    pub snapshot: String,
    pub writable: bool,
    items: Vec<SpreadsheetCellChoice>,
    next: Option<SpreadsheetCellCursor>,
}

fn target_for_cell(id: &ObjectId) -> Target<'static> {
    if id.as_str().starts_with("document:") && id.as_str().contains("/template:") {
        Target::DocumentSpreadsheet
    } else if id.as_str().starts_with("report:") && id.as_str().contains("/template:") {
        Target::ReportSpreadsheet
    } else if id.as_str().starts_with("data-processor:") && id.as_str().contains("/template:") {
        Target::DataProcessorSpreadsheet
    } else {
        Target::Spreadsheet
    }
}

impl ProjectSession {
    /// Read a supported existing localized plain-text cell.
    /// # Errors
    /// Rejects unsupported owners, layouts, coordinates and text records.
    pub fn spreadsheet_cell(
        &self,
        id: &ObjectId,
        address: &SpreadsheetCellAddress,
    ) -> Result<SpreadsheetCellState, ObjectError> {
        self.spreadsheet_cell_in(id, address, target_for_cell(id))
    }

    /// Read a declared cell of an external processor or report.
    /// # Errors
    /// Rejects unsupported owners, layouts, coordinates and text records.
    pub fn external_spreadsheet_cell(
        &self,
        id: &ObjectId,
        address: &SpreadsheetCellAddress,
    ) -> Result<SpreadsheetCellState, ObjectError> {
        self.spreadsheet_cell_in(id, address, Target::ExternalSpreadsheet)
    }

    fn spreadsheet_cell_in(
        &self,
        id: &ObjectId,
        address: &SpreadsheetCellAddress,
        target: Target<'_>,
    ) -> Result<SpreadsheetCellState, ObjectError> {
        let source = self.template_source(id, target, TemplateText::spreadsheet_bytes)?;
        let cell = locate(&source.bytes, address)?;
        Ok(SpreadsheetCellState {
            snapshot: source.state.snapshot,
            writable: source.state.writable,
            text: cell.text,
            paths: source
                .state
                .source_paths
                .into_iter()
                .chain(source.state.parent_descriptor)
                .collect(),
        })
    }

    /// Discover a bounded page of existing single-line editable text.
    /// # Errors
    /// Rejects unsupported layouts, stale cursors or excessive merge complexity.
    pub fn spreadsheet_cells(
        &self,
        id: &ObjectId,
        cursor: Option<&SpreadsheetCellCursor>,
    ) -> Result<SpreadsheetCellPage, ObjectError> {
        self.spreadsheet_cells_in(id, cursor, target_for_cell(id))
    }

    /// List editable cells of an external processor or report template.
    /// # Errors
    /// Rejects unsupported profiles, stale cursors or excessive merge complexity.
    pub fn external_spreadsheet_cells(
        &self,
        id: &ObjectId,
        cursor: Option<&SpreadsheetCellCursor>,
    ) -> Result<SpreadsheetCellPage, ObjectError> {
        self.spreadsheet_cells_in(id, cursor, Target::ExternalSpreadsheet)
    }

    fn spreadsheet_cells_in(
        &self,
        id: &ObjectId,
        cursor: Option<&SpreadsheetCellCursor>,
        target: Target<'_>,
    ) -> Result<SpreadsheetCellPage, ObjectError> {
        let source = self.template_source(id, target, TemplateText::spreadsheet_bytes)?;
        if let Some(cursor) = cursor {
            if cursor.snapshot != source.state.snapshot {
                return Err(EditError::Conflict.into());
            }
            if !portable_language(&cursor.after.language) {
                return Err(unsupported());
            }
        }
        let mut items = choices(&source.bytes, cursor.map(|cursor| &cursor.after))?;
        let next = if items.len() > PAGE_SIZE {
            items.pop();
            items.last().map(|last| SpreadsheetCellCursor {
                snapshot: source.state.snapshot.clone(),
                after: last.address.clone(),
            })
        } else {
            None
        };
        Ok(SpreadsheetCellPage {
            snapshot: source.state.snapshot,
            writable: source.state.writable,
            items,
            next,
        })
    }

    /// Preview or publish a scalar edit without rewriting formatting or other cells.
    /// # Errors
    /// Rejects stale snapshots, unsupported text and protected files.
    pub fn edit_spreadsheet_cell(
        &mut self,
        id: &ObjectId,
        address: &SpreadsheetCellAddress,
        snapshot: &str,
        new_text: &str,
        output: Option<&str>,
    ) -> Result<SpreadsheetCellEdit, ObjectError> {
        self.edit_spreadsheet_cell_in(id, address, snapshot, new_text, output, target_for_cell(id))
    }

    /// Preview or edit one localized cell of an external processor or report.
    /// # Errors
    /// Rejects stale snapshots, unsupported text and protected files.
    pub fn edit_external_spreadsheet_cell(
        &mut self,
        id: &ObjectId,
        address: &SpreadsheetCellAddress,
        snapshot: &str,
        new_text: &str,
        output: Option<&str>,
    ) -> Result<SpreadsheetCellEdit, ObjectError> {
        self.edit_spreadsheet_cell_in(
            id,
            address,
            snapshot,
            new_text,
            output,
            Target::ExternalSpreadsheet,
        )
    }

    fn edit_spreadsheet_cell_in(
        &mut self,
        id: &ObjectId,
        address: &SpreadsheetCellAddress,
        snapshot: &str,
        new_text: &str,
        output: Option<&str>,
        target: Target<'_>,
    ) -> Result<SpreadsheetCellEdit, ObjectError> {
        let escaped = escape(new_text)?;
        let operation = match target {
            Target::DocumentSpreadsheet => "document-spreadsheet-cell",
            Target::ReportSpreadsheet => "report-spreadsheet-cell",
            Target::DataProcessorSpreadsheet => "data-processor-spreadsheet-cell",
            Target::ExternalSpreadsheet => "external-spreadsheet-cell",
            _ => OPERATION,
        };
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let source = self.template_source(id, target, TemplateText::spreadsheet_bytes)?;
        let history = output.is_some()
            && self.spreadsheet_history_enabled
            && format_edit::supported_source(&source, target);
        let Source {
            state,
            inputs,
            bytes,
            ..
        } = source;
        if state.snapshot != snapshot {
            return Err(EditError::Conflict.into());
        }
        if !state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let cell = locate(&bytes, address)?;
        let changed = cell.text != new_text;
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&(operation, id, address, snapshot, new_text))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|output| output != reviewed) {
            return Err(EditError::Conflict.into());
        }
        let (paths, result_snapshot) = if changed {
            let count = bytes.len() - cell.range.len() + escaped.len();
            if count > super::MAX_COMMON_SPREADSHEET_BYTES {
                return Err(invalid("text", "too_large"));
            }
            let mut next = Vec::with_capacity(count);
            next.extend_from_slice(&bytes[..cell.range.start]);
            next.extend_from_slice(escaped.as_bytes());
            next.extend_from_slice(&bytes[cell.range.end..]);
            let result_snapshot =
                inputs.snapshot_replacing(&(target.key(), id), &state.path, &next)?;
            let path = state.path;
            if let Some(guard) = guard {
                if history {
                    self.publish_spreadsheet_plan(
                        &guard,
                        &inputs,
                        (id, &state.snapshot, &result_snapshot),
                        path.clone(),
                        bytes,
                        structure::BytePlan {
                            bytes: next,
                            edits: vec![(cell.range, escaped)],
                        },
                    )?;
                } else {
                    self.publish_template_body(
                        &guard,
                        &inputs,
                        FileChange {
                            path: path.clone(),
                            before: Some(bytes),
                            after: Some(next),
                        },
                    )?;
                }
            }
            (vec![path], result_snapshot)
        } else {
            (Vec::new(), state.snapshot.clone())
        };
        Ok(SpreadsheetCellEdit {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            result_snapshot,
            changed,
            before: cell.text,
            after: new_text.to_owned(),
            paths,
        })
    }
}

struct Cell {
    range: Range<usize>,
    text: String,
}

const fn unsupported() -> ObjectError {
    invalid("cell", "unsupported_spreadsheet_cell")
}

fn children<'a, 'input>(
    node: Node<'a, 'input>,
    ns: &'static str,
    tag: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(move |child| child.has_tag_name((ns, tag)))
}

fn unique<'a, 'input>(
    node: Node<'a, 'input>,
    ns: &'static str,
    tag: &'static str,
) -> Result<Option<Node<'a, 'input>>, ObjectError> {
    let mut matching = children(node, ns, tag);
    let first = matching.next();
    if matching.next().is_some() {
        return Err(unsupported());
    }
    Ok(first)
}

fn required<'a, 'input>(
    node: Node<'a, 'input>,
    ns: &'static str,
    tag: &'static str,
) -> Result<Node<'a, 'input>, ObjectError> {
    unique(node, ns, tag)?.ok_or_else(unsupported)
}

fn scalar<'a>(node: Node<'a, '_>, key: &'static str) -> Result<Option<&'a str>, ObjectError> {
    unique(node, SPREADSHEET, key)?
        .map(|child| {
            if child.children().count() != 1 || !child.first_child().is_some_and(|n| n.is_text()) {
                return Err(unsupported());
            }
            child.text().ok_or_else(unsupported)
        })
        .transpose()
}

fn index(node: Node<'_, '_>, key: &'static str) -> Result<Option<u32>, ObjectError> {
    scalar(node, key)?
        .map(str::parse)
        .transpose()
        .map_err(|_| unsupported())
}

// The descriptor's cell <tl> is also used for substitution templates. An
// absent fillType on a verified style does not prove that inherited styles
// are text. Check the applicable row, column and default styles as well.
#[derive(Default)]
struct ColumnFormats {
    default: Option<u32>,
    columns: BTreeMap<u32, Option<u32>>,
}

impl ColumnFormats {
    fn read(set: Node<'_, '_>) -> Result<Self, ObjectError> {
        let mut default = None;
        let mut columns = BTreeMap::new();
        for entry in children(set, SPREADSHEET, "columnsItem") {
            let col = scalar(entry, "index")?.ok_or_else(unsupported)?;
            let format = index(required(entry, SPREADSHEET, "column")?, "formatIndex")?;
            if col == "-1" {
                if default.replace(format).is_some() {
                    return Err(unsupported());
                }
            } else {
                let col = col.parse().map_err(|_| unsupported())?;
                // Platform exports may retain format records at or past the set's size.
                if columns.insert(col, format).is_some() {
                    return Err(unsupported());
                }
            }
        }
        Ok(Self {
            default: default.flatten(),
            columns,
        })
    }

    fn at(&self, column: u32) -> Option<u32> {
        self.columns.get(&column).copied().flatten()
    }
}

struct PlainFormats {
    formats: Vec<bool>,
    default: Option<u32>,
    main: ColumnFormats,
    named: BTreeMap<u128, ColumnFormats>,
}

fn column_set_id(id: &str) -> Result<u128, ObjectError> {
    if id.len() != 36 {
        return Err(unsupported());
    }
    id.bytes().enumerate().try_fold(0_u128, |value, (i, ch)| {
        if matches!(i, 8 | 13 | 18 | 23) {
            return if ch == b'-' {
                Ok(value)
            } else {
                Err(unsupported())
            };
        }
        let digit = char::from(ch).to_digit(16).ok_or_else(unsupported)?;
        Ok((value << 4) | u128::from(digit))
    })
}

// Other spellings or namespace lookalikes must never silently select the main layout.
fn column_scope(node: Node<'_, '_>, supported: &'static str) -> Result<Option<u128>, ObjectError> {
    if node.children().filter(Node::is_element).any(|field| {
        let tag = field.tag_name();
        matches!(tag.name(), "id" | "columnsID" | "columnsId" | "columnSetID")
            && (tag.name() != supported || tag.namespace() != Some(SPREADSHEET))
    }) {
        return Err(unsupported());
    }
    scalar(node, supported)?.map(column_set_id).transpose()
}

impl PlainFormats {
    fn read(root: Node<'_, '_>) -> Result<Self, ObjectError> {
        let formats: Vec<bool> = children(root, SPREADSHEET, "format")
            .map(|format| {
                Ok(format.attributes().len() == 0
                    && !format.children().filter(Node::is_element).any(|field| {
                        matches!(
                            field.tag_name().name(),
                            "baseFormatIndex" | "formatIndex" | "parentFormat"
                        ) || (field.tag_name().name() == "fillType"
                            && field.tag_name().namespace() != Some(SPREADSHEET))
                    })
                    && matches!(scalar(format, "fillType")?, None | Some("Text")))
            })
            .collect::<Result<_, ObjectError>>()?;
        let mut main = None;
        let mut named = BTreeMap::new();
        for set in children(root, SPREADSHEET, "columns") {
            let columns = ColumnFormats::read(set)?;
            if let Some(id) = column_scope(set, "id")? {
                if named.insert(id, columns).is_some() {
                    return Err(unsupported());
                }
            } else if main.replace(columns).is_some() {
                return Err(unsupported());
            }
        }
        Ok(Self {
            formats,
            default: index(root, "defaultFormatIndex")?,
            main: main.unwrap_or_default(),
            named,
        })
    }

    fn row_formats(
        &self,
        row: Node<'_, '_>,
    ) -> Result<(Option<u32>, Option<&ColumnFormats>), ObjectError> {
        let columns = column_scope(row, "columnsID")?
            .map(|id| self.named.get(&id).ok_or_else(unsupported))
            .transpose()?;
        Ok((index(row, "formatIndex")?, columns))
    }

    fn require_text(
        &self,
        (row, selected): (Option<u32>, Option<&ColumnFormats>),
        cell: Node<'_, '_>,
        column: u32,
    ) -> Result<(), ObjectError> {
        // Check both the selected layout and main layout conservatively; an unverified
        // override must not make an inherited template/parameter look like literal text.
        let candidates = [
            index(cell, "f")?,
            row,
            selected.and_then(|set| set.at(column)),
            selected.and_then(|set| set.default),
            self.main.at(column),
            self.main.default,
            self.default,
        ];
        if candidates.into_iter().flatten().any(|index| {
            index != 0
                && !self
                    .formats
                    .get((index - 1) as usize)
                    .copied()
                    .unwrap_or(false)
        }) {
            return Err(unsupported());
        }
        Ok(())
    }
}

type IndexedNodes<'a, 'input> = Vec<(u32, Node<'a, 'input>)>;

fn indexed<'a, 'input>(
    entries: impl Iterator<Item = Node<'a, 'input>>,
    key: &'static str,
    implicit: bool,
) -> Result<IndexedNodes<'a, 'input>, ObjectError> {
    let mut previous: Option<u32> = None;
    entries
        .map(|entry| {
            let value = match (index(entry, key)?, previous, implicit) {
                (Some(value), _, _) => value,
                (None, Some(prior), true) => prior.checked_add(1).ok_or_else(unsupported)?,
                (None, None, true) => 0,
                _ => return Err(unsupported()),
            };
            if previous.is_some_and(|prior| value <= prior) {
                return Err(unsupported());
            }
            previous = Some(value);
            Ok((value, entry))
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Merge {
    row: u32,
    column: u32,
    end_row: u32,
    end_column: u32,
}

fn merges(root: Node<'_, '_>) -> Result<Vec<Merge>, ObjectError> {
    children(root, SPREADSHEET, "merge")
        .map(|merge| {
            // Untagged merges still cover their coordinates on named rows.
            // Do not infer the meaning of layout-scoped merges.
            if column_scope(merge, "columnsID")?.is_some() {
                return Err(unsupported());
            }
            merge_bounds(merge)
        })
        .collect()
}

fn merge_bounds(merge: Node<'_, '_>) -> Result<Merge, ObjectError> {
    let row = index(merge, "r")?.ok_or_else(unsupported)?;
    let column = index(merge, "c")?.ok_or_else(unsupported)?;
    let end_row = row
        .checked_add(index(merge, "h")?.unwrap_or(0))
        .ok_or_else(unsupported)?;
    let end_column = column
        .checked_add(index(merge, "w")?.unwrap_or(0))
        .ok_or_else(unsupported)?;
    Ok(Merge {
        row,
        column,
        end_row,
        end_column,
    })
}

fn merge_anchor(merges: &[Merge], row: u32, column: u32) -> bool {
    let mut anchor = false;
    for merge in merges {
        if (merge.row..=merge.end_row).contains(&row)
            && (merge.column..=merge.end_column).contains(&column)
        {
            if (row, column) != (merge.row, merge.column) || anchor {
                return false;
            }
            anchor = true;
        }
    }
    true
}

fn translations<'a, 'input>(
    cell: Node<'a, 'input>,
) -> Result<BTreeMap<&'a str, Option<Node<'a, 'input>>>, ObjectError> {
    if cell.attributes().len() != 0
        || cell.children().filter(Node::is_element).any(|child| {
            !child.has_tag_name((SPREADSHEET, "f")) && !child.has_tag_name((SPREADSHEET, "tl"))
        })
    {
        return Err(unsupported());
    }
    let translations = required(cell, SPREADSHEET, "tl")?;
    let mut items = BTreeMap::new();
    for item in children(translations, CORE, "item") {
        let lang = required(item, CORE, "lang")?;
        if lang.children().count() != 1 || !lang.first_child().is_some_and(|n| n.is_text()) {
            return Err(unsupported());
        }
        let lang = lang.text().ok_or_else(unsupported)?;
        items
            .entry(lang)
            .and_modify(|previous| *previous = None)
            .or_insert_with(|| required(item, CORE, "content").ok());
    }
    Ok(items)
}

fn text_content(source: &str, content: Node<'_, '_>) -> Result<Cell, ObjectError> {
    if content.attributes().len() != 0 || content.children().any(|child| !child.is_text()) {
        return Err(unsupported());
    }
    let span = content.range();
    let raw = &source[span.clone()];
    let (begin, end) = raw.find('>').zip(raw.rfind("</")).ok_or_else(unsupported)?;
    let inner = raw.get(begin + 1..end).ok_or_else(unsupported)?;
    if inner.contains('<') {
        return Err(unsupported());
    }
    let text: String = content
        .children()
        .filter_map(|child| child.text())
        .collect();
    if text.len() > TEXT_LIMIT {
        return Err(invalid("text", "too_large"));
    }
    Ok(Cell {
        range: span.start + begin + 1..span.start + end,
        text,
    })
}

fn plain_cell<'a, 'input>(
    root: Node<'a, 'input>,
    row_number: u32,
    column_number: u32,
) -> Result<Node<'a, 'input>, ObjectError> {
    if !merge_anchor(&merges(root)?, row_number, column_number) {
        return Err(unsupported());
    }
    let row = indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)?
        .into_iter()
        .find(|(row, _)| *row == row_number)
        .ok_or_else(unsupported)?
        .1;
    let row = required(row, SPREADSHEET, "row")?;
    let cell = indexed(children(row, SPREADSHEET, "c"), "i", true)?
        .into_iter()
        .find(|(column, _)| *column == column_number)
        .ok_or_else(unsupported)?
        .1;
    let cell = required(cell, SPREADSHEET, "c")?;
    let formats = PlainFormats::read(root)?;
    formats.require_text(formats.row_formats(row)?, cell, column_number)?;
    Ok(cell)
}

fn locate(bytes: &[u8], address: &SpreadsheetCellAddress) -> Result<Cell, ObjectError> {
    if !portable_language(&address.language) {
        return Err(unsupported());
    }
    let source = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(source)?;
    let cell = plain_cell(doc.root_element(), address.row, address.column)?;
    let content = translations(cell)?
        .get(address.language.as_str())
        .copied()
        .flatten()
        .ok_or_else(unsupported)?;
    text_content(source, content)
}

fn choices(
    bytes: &[u8],
    after: Option<&SpreadsheetCellAddress>,
) -> Result<Vec<SpreadsheetCellChoice>, ObjectError> {
    let source = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(source)?;
    let root = doc.root_element();
    let formats = PlainFormats::read(root)?;
    let merges = merges(root)?;
    let mut budget = MAX_MERGE_CHECKS;
    let mut results = Vec::new();
    for (row_index, row) in indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)? {
        if after.is_some_and(|cursor| row_index < cursor.row) {
            continue;
        }
        let Ok(row) = required(row, SPREADSHEET, "row") else {
            continue;
        };
        let Ok(row_formats) = formats.row_formats(row) else {
            continue;
        };
        let Ok(columns) = indexed(children(row, SPREADSHEET, "c"), "i", true) else {
            continue;
        };
        for (column, entry) in columns {
            if after.is_some_and(|cursor| (row_index, column) < (cursor.row, cursor.column)) {
                continue;
            }
            let Ok(cell) = required(entry, SPREADSHEET, "c") else {
                continue;
            };
            let Ok(items) = translations(cell) else {
                continue;
            };
            if formats.require_text(row_formats, cell, column).is_err() {
                continue;
            }
            budget = budget
                .checked_sub(merges.len())
                .ok_or_else(|| invalid("cell", "spreadsheet_listing_too_complex"))?;
            if !merge_anchor(&merges, row_index, column) {
                continue;
            }
            for (language, content) in items {
                if !portable_language(language)
                    || after.is_some_and(|cursor| {
                        (row_index, column, language)
                            <= (cursor.row, cursor.column, cursor.language.as_str())
                    })
                {
                    continue;
                }
                let Some(content) = content else { continue };
                let Ok(cell) = text_content(source, content) else {
                    continue;
                };
                if cell.text.contains(['\r', '\n', '\t']) {
                    continue;
                }
                let mut chars = cell.text.chars();
                let mut excerpt: String = chars.by_ref().take(EXCERPT_CHARS).collect();
                if chars.next().is_some() {
                    excerpt.push('…');
                }
                results.push(SpreadsheetCellChoice {
                    address: SpreadsheetCellAddress {
                        row: row_index,
                        column,
                        language: language.to_owned(),
                    },
                    excerpt,
                });
                if results.len() > PAGE_SIZE {
                    return Ok(results);
                }
            }
        }
    }
    Ok(results)
}

fn escape(value: &str) -> Result<String, ObjectError> {
    if value.len() > TEXT_LIMIT {
        return Err(invalid("text", "too_large"));
    }
    let mut result = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '\r' => result.push_str("&#xD;"),
            '\n' => result.push_str("&#xA;"),
            '\t' => result.push_str("&#x9;"),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {
                return Err(invalid("text", "invalid_text"));
            }
            ch => result.push(ch),
        }
    }
    Ok(result)
}

#[cfg(test)]
mod column_tests {
    use super::*;

    const SET: &str = "ec5659fd-ece2-4768-986a-fec291d05381";
    const MAIN: &str = "<columns><size>12</size></columns>";
    const LAYOUTS: &str = "<columns><id>ec5659fd-ece2-4768-986a-fec291d05381</id><size>1</size><columnsItem><index>1</index><column><formatIndex>2</formatIndex></column></columnsItem></columns>";
    const TEXT: &str =
        "<c><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Строка</v8:content></v8:item></tl></c>";
    const MERGE: &str = "<merge><r>4</r><c>2</c><w>1</w></merge>";

    fn sheet(layouts: &str, reference: &str, merge: &str) -> String {
        format!(
            "<document xmlns='{SPREADSHEET}' xmlns:v8='{CORE}'>{MAIN}{layouts}             <rowsItem><index>4</index><row>{reference}             <c>{TEXT}</c><c>{TEXT}</c><c>{TEXT}</c><c>{TEXT}</c></row></rowsItem>             <format/><format><fillType>Parameter</fillType></format>{merge}</document>"
        )
    }

    fn address(column: u32) -> SpreadsheetCellAddress {
        SpreadsheetCellAddress {
            row: 4,
            column,
            language: "ru".to_owned(),
        }
    }

    #[test]
    fn named_layout_checks_column_style_and_untagged_merge() {
        let linked = format!("<columnsID>{SET}</columnsID>");
        let source = sheet(LAYOUTS, &linked, MERGE);
        let source = source.as_bytes();
        assert_eq!(locate(source, &address(0)).ok().unwrap().text, "Строка");
        assert!(
            locate(source, &address(1)).is_err(),
            "named column parameter style, even at index=size"
        );
        assert!(locate(source, &address(2)).is_ok(), "merge anchor");
        assert!(locate(source, &address(3)).is_err(), "covered slot");
        assert_eq!(
            choices(source, None)
                .unwrap()
                .into_iter()
                .map(|item| item.address.column)
                .collect::<Vec<_>>(),
            [0, 2]
        );
        let ordinary = sheet(LAYOUTS, "", MERGE);
        assert!(
            locate(ordinary.as_bytes(), &address(1)).is_ok(),
            "unreferenced named format must not leak"
        );
    }

    #[test]
    fn unknown_duplicate_or_ambiguous_column_ids_are_not_assumed_to_be_default() {
        let linked = format!("<columnsID>{SET}</columnsID>");
        let wrong = linked.replace(SET, "8c5659fd-ece2-4768-986a-fec291d05381");
        let alias = linked.replace("columnsID", "columnsId");
        let duplicate = format!(
            "{LAYOUTS}{}",
            LAYOUTS.replace(SET, &SET.to_ascii_uppercase())
        );
        let tagged = format!("<merge><r>4</r><c>2</c><w>1</w>{linked}</merge>");
        for source in [
            sheet(LAYOUTS, &wrong, MERGE),
            sheet(LAYOUTS, &alias, MERGE),
            sheet(LAYOUTS, &format!("{linked}{linked}"), MERGE),
            sheet(&duplicate, &linked, MERGE),
            sheet(MAIN, "", MERGE),
            sheet(LAYOUTS, &linked, &tagged),
        ] {
            assert!(locate(source.as_bytes(), &address(0)).is_err());
            assert!(choices(source.as_bytes(), None).map_or(true, |choices| choices.is_empty()));
        }
    }
}
