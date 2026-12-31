//! Read-only comparison of sparse spreadsheet projections. The numbers stored in
//! native format/font/line catalogs are local references, not cross-version IDs.
mod drawing;
pub use drawing::SpreadsheetDrawingChange;

use super::{
    ColumnSet, Layout, LayoutCell, ObjectError, Row, Serialize, TemplateText, read_layout_inner,
};
use super::{EditError, ObjectId, ProjectSession, Target, target_for_cell};
use crate::project::metadata_objects::invalid;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SpreadsheetChangeKind {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetCellChange {
    pub row: u32,
    pub column: u32,
    pub kind: SpreadsheetChangeKind,
    pub content_changed: bool,
    /// The cell's own declared format, not inherited row or column defaults.
    pub format_changed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetRowChange {
    pub row: u32,
    pub format_changed: bool,
    pub column_set_changed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetColumnSetChange {
    pub id: Option<String>,
    pub kind: SpreadsheetChangeKind,
    pub size_changed: bool,
    pub default_format_changed: bool,
    pub columns: Vec<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // Independent comparison dimensions on the wire.
pub struct SpreadsheetComparison {
    /// This comparison is limited to declared cell content, supported formatting,
    /// row/column settings, areas and merges; it does not evaluate printing.
    pub projection_only: bool,
    pub uncompared: Vec<&'static str>,
    /// Exact bytes may differ even when the supported projection is identical.
    pub source_changed: bool,
    pub dimensions_changed: bool,
    pub document_settings_changed: bool,
    pub default_format_changed: bool,
    pub areas_changed: bool,
    pub merges_changed: bool,
    /// Unambiguous equivalent scopes whose generated UUIDs differ.
    pub remapped_column_sets: usize,
    pub cells: Vec<SpreadsheetCellChange>,
    pub rows: Vec<SpreadsheetRowChange>,
    pub column_sets: Vec<SpreadsheetColumnSetChange>,
    pub drawings: Vec<SpreadsheetDrawingChange>,
    pub remapped_drawings: usize,
    pub picture_resources_changed: bool,
}

const fn invalid_reference() -> ObjectError {
    invalid("spreadsheet", "invalid_spreadsheet_comparison_reference")
}

// Each known catalog record is interned once in a dictionary shared by both
// sides. Cell comparison uses only IDs; no repeated format serialization or
// duplication of large localized number-format strings per cell.
#[derive(Default)]
struct Catalog(HashMap<Vec<u8>, u32>);
impl Catalog {
    fn intern(&mut self, value: &impl Serialize) -> Result<u32, ObjectError> {
        let key = serde_json::to_vec(value).map_err(|_| invalid_reference())?;
        let next = u32::try_from(self.0.len()).map_err(|_| invalid_reference())?;
        Ok(*self.0.entry(key).or_insert(next))
    }
    fn ids<T: Serialize>(&mut self, values: &[T]) -> Result<Vec<u32>, ObjectError> {
        values.iter().map(|value| self.intern(value)).collect()
    }
}

#[derive(Default)]
struct Catalogs {
    fonts: Catalog,
    lines: Catalog,
    formats: Catalog,
}
impl Catalogs {
    fn formats(&mut self, layout: Option<&Layout>) -> Result<Vec<u32>, ObjectError> {
        let Some(layout) = layout else {
            return Ok(Vec::new());
        };
        let fonts = self.fonts.ids(&layout.fonts)?;
        let lines = self.lines.ids(&layout.lines)?;
        layout
            .formats
            .iter()
            .map(|format| {
                let mut normalized =
                    serde_json::to_value(format).map_err(|_| invalid_reference())?;
                for (field, reference, ids) in [
                    ("font", format.font, &fonts),
                    ("border", format.border, &lines),
                    ("leftBorder", format.left_border, &lines),
                    ("rightBorder", format.right_border, &lines),
                    ("topBorder", format.top_border, &lines),
                    ("bottomBorder", format.bottom_border, &lines),
                    ("drawingBorder", format.drawing_border, &lines),
                ] {
                    normalized[field] = match reference {
                        None => Value::Null,
                        Some(index) => {
                            Value::from(*ids.get(index as usize).ok_or_else(invalid_reference)?)
                        }
                    };
                }
                self.formats.intern(&normalized)
            })
            .collect()
    }
}
fn style(ids: &[u32], index: Option<u32>) -> Result<Option<u32>, ObjectError> {
    index.filter(|&i| i != 0).map_or(Ok(None), |i| {
        ids.get((i - 1) as usize)
            .copied()
            .map(Some)
            .ok_or_else(invalid_reference)
    })
}

/// Merge two strictly ordered sparse sequences without materializing a dense
/// rectangle or allocating a map for all cells.
fn join<K: Ord, V, I: Iterator<Item = (K, V)>, J: Iterator<Item = (K, V)>>(
    left: I,
    right: J,
    mut f: impl FnMut(K, Option<V>, Option<V>) -> Result<(), ObjectError>,
) -> Result<(), ObjectError> {
    let (mut a, mut b) = (left.peekable(), right.peekable());
    loop {
        let order = match (a.peek(), b.peek()) {
            (None, None) => return Ok(()),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some((ka, _)), Some((kb, _))) => ka.cmp(kb),
        };
        match order {
            Ordering::Less => {
                let (key, value) = a.next().expect("peeked left");
                f(key, Some(value), None)?;
            }
            Ordering::Greater => {
                let (key, value) = b.next().expect("peeked right");
                f(key, None, Some(value))?;
            }
            Ordering::Equal => {
                let (key, value) = a.next().expect("peeked left");
                f(key, Some(value), Some(b.next().expect("peeked right").1))?;
            }
        }
    }
}
fn rows(layout: Option<&Layout>) -> impl Iterator<Item = (u32, &Row)> {
    layout
        .into_iter()
        .flat_map(|layout| layout.rows.iter().map(|row| (row.index, row)))
}
fn cells(layout: Option<&Layout>) -> impl Iterator<Item = ((u32, u32), &LayoutCell)> {
    rows(layout).flat_map(|(index, row)| {
        row.cells
            .iter()
            .map(move |cell| ((index, cell.column), cell))
    })
}
fn same_content(a: &LayoutCell, b: &LayoutCell) -> bool {
    a.texts == b.texts
        && a.parameter == b.parameter
        && a.detail_parameter == b.detail_parameter
        && a.value == b.value
}
fn compare_cells(
    left: Option<&Layout>,
    right: Option<&Layout>,
    formats: [&[u32]; 2],
) -> Result<Vec<SpreadsheetCellChange>, ObjectError> {
    let mut changes = Vec::new();
    join(cells(left), cells(right), |(row, column), a, b| {
        let format_changed = style(formats[0], a.and_then(|v| v.format))?
            != style(formats[1], b.and_then(|v| v.format))?;
        let content_changed = match (a, b) {
            (Some(a), Some(b)) => !same_content(a, b),
            (Some(c), None) | (None, Some(c)) => {
                !c.texts.is_empty()
                    || c.parameter.is_some()
                    || c.detail_parameter.is_some()
                    || c.value.is_some()
            }
            (None, None) => false,
        };
        if a.is_none() || b.is_none() || content_changed || format_changed {
            changes.push(SpreadsheetCellChange {
                row,
                column,
                kind: match (a, b) {
                    (None, _) => SpreadsheetChangeKind::Added,
                    (_, None) => SpreadsheetChangeKind::Removed,
                    _ => SpreadsheetChangeKind::Changed,
                },
                content_changed,
                format_changed,
            });
        }
        Ok(())
    })?;
    Ok(changes)
}
fn compare_rows(
    left: Option<&Layout>,
    right: Option<&Layout>,
    formats: [&[u32]; 2],
    aliases: &ScopeAliases<'_>,
) -> Result<Vec<SpreadsheetRowChange>, ObjectError> {
    let mut changes = Vec::new();
    join(rows(left), rows(right), |row, a, b| {
        let format_changed = style(formats[0], a.and_then(|v| v.format))?
            != style(formats[1], b.and_then(|v| v.format))?;
        let column_set_changed = a.and_then(|v| v.columns_id.as_deref())
            != b.and_then(|v| v.columns_id.as_deref())
                .map(|id| aliases.resolve(id));
        if format_changed || column_set_changed {
            changes.push(SpreadsheetRowChange {
                row,
                format_changed,
                column_set_changed,
            });
        }
        Ok(())
    })?;
    Ok(changes)
}
fn sets(layout: Option<&Layout>) -> Result<BTreeMap<Option<&str>, &ColumnSet>, ObjectError> {
    let mut sets = BTreeMap::new();
    if let Some(layout) = layout {
        for set in &layout.column_sets {
            if sets.insert(set.id.as_deref(), set).is_some() {
                return Err(invalid_reference());
            }
        }
        if layout
            .rows
            .iter()
            .any(|row| row.columns_id.is_some() && !sets.contains_key(&row.columns_id.as_deref()))
        {
            return Err(invalid_reference());
        }
    }
    Ok(sets)
}
/// Generated scope UUIDs are local identities. Keep common UUIDs first; match
/// different UUIDs only when both the declared geometry and observed row use
/// identify a unique equivalent set. Ambiguity is reported as a structural diff.
#[derive(Default)]
struct ScopeAliases<'a>(BTreeMap<&'a str, &'a str>);
impl<'a> ScopeAliases<'a> {
    fn resolve(&self, id: &'a str) -> &'a str {
        self.0.get(id).copied().unwrap_or(id)
    }
}
#[derive(PartialEq, Eq, Hash)]
struct ScopeSignature {
    size: u32,
    default: Option<u32>,
    columns: Vec<(u32, Option<u32>)>,
    rows: Vec<u32>,
}
fn unmatched_scopes<'a>(
    layout: Option<&'a Layout>,
    other: &BTreeMap<Option<&str>, &ColumnSet>,
    formats: &[u32],
) -> Result<HashMap<ScopeSignature, Vec<&'a str>>, ObjectError> {
    let Some(layout) = layout else {
        return Ok(HashMap::new());
    };
    let mut uses: HashMap<&str, Vec<u32>> = HashMap::new();
    for row in &layout.rows {
        if let Some(id) = row.columns_id.as_deref()
            && !other.contains_key(&Some(id))
        {
            uses.entry(id).or_default().push(row.index);
        }
    }
    let mut result: HashMap<ScopeSignature, Vec<&str>> = HashMap::new();
    for set in &layout.column_sets {
        if let Some(id) = set.id.as_deref()
            && !other.contains_key(&Some(id))
        {
            let signature = ScopeSignature {
                size: set.size,
                default: style(formats, set.default_format)?,
                columns: set
                    .columns
                    .iter()
                    .map(|&(column, index)| Ok((column, style(formats, Some(index))?)))
                    .collect::<Result<_, ObjectError>>()?,
                rows: uses.remove(id).unwrap_or_default(),
            };
            result.entry(signature).or_default().push(id);
        }
    }
    Ok(result)
}
fn scope_aliases<'a>(
    left: Option<&'a Layout>,
    right: Option<&'a Layout>,
    formats: [&[u32]; 2],
) -> Result<ScopeAliases<'a>, ObjectError> {
    let (ls, rs) = (sets(left)?, sets(right)?);
    let l = unmatched_scopes(left, &rs, formats[0])?;
    let r = unmatched_scopes(right, &ls, formats[1])?;
    let mut aliases = ScopeAliases::default();
    for (signature, ids) in r {
        if let ([right], Some(left)) = (ids.as_slice(), l.get(&signature))
            && let [left] = left.as_slice()
        {
            aliases.0.insert(*right, *left);
        }
    }
    Ok(aliases)
}
fn areas_changed(a: Option<&Layout>, b: Option<&Layout>, aliases: &ScopeAliases<'_>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a.is_some() != b.is_some();
    };
    a.areas.len() != b.areas.len()
        || a.areas.iter().zip(&b.areas).any(|(a, b)| {
            (
                &a.name,
                &a.kind,
                a.begin_row,
                a.end_row,
                a.begin_column,
                a.end_column,
                a.columns_id.as_deref(),
            ) != (
                &b.name,
                &b.kind,
                b.begin_row,
                b.end_row,
                b.begin_column,
                b.end_column,
                b.columns_id.as_deref().map(|id| aliases.resolve(id)),
            )
        })
}
fn merges_changed(a: Option<&Layout>, b: Option<&Layout>, aliases: &ScopeAliases<'_>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a.is_some() != b.is_some();
    };
    a.merges.len() != b.merges.len()
        || a.merges.iter().zip(&b.merges).any(|(a, b)| {
            (
                a.row,
                a.column,
                a.end_row,
                a.end_column,
                a.columns_id.as_deref(),
            ) != (
                b.row,
                b.column,
                b.end_row,
                b.end_column,
                b.columns_id.as_deref().map(|id| aliases.resolve(id)),
            )
        })
}
fn column_entries(set: Option<&ColumnSet>) -> impl Iterator<Item = (u32, u32)> + '_ {
    set.map_or(&[][..], |v| v.columns.as_slice())
        .iter()
        .copied()
}
fn compare_columns(
    left: Option<&Layout>,
    right: Option<&Layout>,
    formats: [&[u32]; 2],
    aliases: &ScopeAliases<'_>,
) -> Result<Vec<SpreadsheetColumnSetChange>, ObjectError> {
    let mut changes = Vec::new();
    let canonical_right: BTreeMap<_, _> = sets(right)?
        .into_iter()
        .map(|(id, set)| (id.map(|id| aliases.resolve(id)), set))
        .collect();
    join(
        sets(left)?.into_iter(),
        canonical_right.into_iter(),
        |id, a, b| {
            let size_changed = a.map(|v| v.size) != b.map(|v| v.size);
            let default_format_changed = style(formats[0], a.and_then(|v| v.default_format))?
                != style(formats[1], b.and_then(|v| v.default_format))?;
            let mut changed_columns = Vec::new();
            join(column_entries(a), column_entries(b), |column, l, r| {
                if style(formats[0], l)? != style(formats[1], r)? {
                    changed_columns.push(column);
                }
                Ok(())
            })?;
            if a.is_none()
                || b.is_none()
                || size_changed
                || default_format_changed
                || !changed_columns.is_empty()
            {
                changes.push(SpreadsheetColumnSetChange {
                    id: id.map(str::to_owned),
                    kind: match (a, b) {
                        (None, _) => SpreadsheetChangeKind::Added,
                        (_, None) => SpreadsheetChangeKind::Removed,
                        _ => SpreadsheetChangeKind::Changed,
                    },
                    size_changed,
                    default_format_changed,
                    columns: changed_columns,
                });
            }
            Ok(())
        },
    )?;
    Ok(changes)
}

/// Compare two captured native spreadsheet documents, with `None` denoting an
/// absent revision (addition/removal). No file is opened, written or executed.
///
/// # Errors
/// Rejects invalid, oversized or unsupported projections and ambiguous references.
/// This is not a full XML comparison: callers must not claim equality of native
/// print results or unprojected properties from an empty list of changes.
pub fn compare_spreadsheets(
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<SpreadsheetComparison, ObjectError> {
    let (left, right) = read_pair(before, after)?;
    compare_projections(left.as_ref(), right.as_ref(), before != after)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetComparisonView {
    before: Option<Layout>,
    after: Option<Layout>,
    pub comparison: SpreadsheetComparison,
}

/// Obtain the same comparison together with the two read-only visual layouts.
/// # Errors
/// The same limits and reference checks as [`compare_spreadsheets`] apply.
pub fn visual_compare_spreadsheets(
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<SpreadsheetComparisonView, ObjectError> {
    let (left, right) = read_pair(before, after)?;
    let comparison = compare_projections(left.as_ref(), right.as_ref(), before != after)?;
    Ok(SpreadsheetComparisonView {
        before: left,
        after: right,
        comparison,
    })
}
fn read_pair(
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(Option<Layout>, Option<Layout>), ObjectError> {
    fn read(bytes: Option<&[u8]>) -> Result<Option<Layout>, ObjectError> {
        bytes
            .map(|bytes| {
                TemplateText::spreadsheet_bytes(bytes)?;
                read_layout_inner(bytes, false, false, true)
            })
            .transpose()
    }
    if before.is_none() && after.is_none() {
        return Err(invalid_reference());
    }
    Ok((read(before)?, read(after)?))
}
fn compare_projections(
    a: Option<&Layout>,
    b: Option<&Layout>,
    source_changed: bool,
) -> Result<SpreadsheetComparison, ObjectError> {
    let mut catalog = Catalogs::default();
    let (lf, rf) = (catalog.formats(a)?, catalog.formats(b)?);
    let ids = [lf.as_slice(), rf.as_slice()];
    let aliases = scope_aliases(a, b, ids)?;
    let dimensions_changed =
        a.map(|l| (l.row_count, l.column_count)) != b.map(|l| (l.row_count, l.column_count));
    let document_settings_changed = match (a, b) {
        (Some(a), Some(b)) => {
            a.default_language != b.default_language
                || a.declared_default_language != b.declared_default_language
                || a.template_mode != b.template_mode
                || a.document_height != b.document_height
                || a.virtual_rows != b.virtual_rows
        }
        _ => a.is_some() != b.is_some(),
    };
    let drawings = drawing::compare(a, b, ids, &aliases)?;
    let mut uncompared = Vec::with_capacity(4);
    if !drawings.drawings_complete {
        uncompared.push("drawings");
    }
    if !drawings.picture_resources_complete {
        uncompared.push("pictureResources");
    }
    uncompared.extend(["effectiveCellFormatting", "unprojectedXml"]);
    Ok(SpreadsheetComparison {
        projection_only: true,
        uncompared,
        source_changed,
        dimensions_changed,
        document_settings_changed,
        default_format_changed: style(ids[0], a.and_then(|l| l.default_format))?
            != style(ids[1], b.and_then(|l| l.default_format))?,
        areas_changed: areas_changed(a, b, &aliases),
        merges_changed: merges_changed(a, b, &aliases),
        remapped_column_sets: aliases.0.len(),
        cells: compare_cells(a, b, ids)?,
        rows: compare_rows(a, b, ids, &aliases)?,
        column_sets: compare_columns(a, b, ids, &aliases)?,
        drawings: drawings.changes,
        remapped_drawings: drawings.remapped,
        picture_resources_changed: drawings.picture_resources_changed,
    })
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SpreadsheetComparisonPage {
    Overview,
    Cells,
    Rows,
    ColumnSets,
    Drawings,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpreadsheetComparisonQuery {
    pub before_object_id: ObjectId,
    pub after_object_id: ObjectId,
    pub before_snapshot: Option<String>,
    pub after_snapshot: Option<String>,
    pub view: SpreadsheetComparisonPage,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}
impl SpreadsheetComparisonQuery {
    fn validate(&self) -> Result<(), ObjectError> {
        if self.before_snapshot.is_some() != self.after_snapshot.is_some()
            || self.limit.is_some_and(|limit| !(1..=100).contains(&limit))
            || self.offset.is_some_and(|offset| offset > 200_000)
            || self.offset.unwrap_or(0) > 0 && self.before_snapshot.is_none()
            || matches!(self.view, SpreadsheetComparisonPage::Overview)
                && (self.offset.is_some() || self.limit.is_some())
        {
            return Err(invalid(
                "comparison",
                "invalid_spreadsheet_comparison_query",
            ));
        }
        Ok(())
    }
}
fn page<T: Serialize>(items: &[T], offset: usize, limit: usize) -> Value {
    let total = items.len();
    let items = &items[offset.min(total)..offset.saturating_add(limit).min(total)];
    json!({"offset":offset,"total":total,"nextOffset":(offset+items.len()<total).then_some(offset+items.len()),"items":items})
}
impl SpreadsheetComparison {
    fn summary(&self) -> Value {
        json!({"projectionOnly":self.projection_only,"uncompared":self.uncompared,"sourceChanged":self.source_changed,"dimensionsChanged":self.dimensions_changed,"documentSettingsChanged":self.document_settings_changed,"defaultFormatChanged":self.default_format_changed,"areasChanged":self.areas_changed,"mergesChanged":self.merges_changed,"remappedColumnSets":self.remapped_column_sets,"cellChanges":self.cells.len(),"rowChanges":self.rows.len(),"columnSetChanges":self.column_sets.len(),"drawingChanges":self.drawings.len(),"remappedDrawings":self.remapped_drawings,"pictureResourcesChanged":self.picture_resources_changed})
    }
}
impl ProjectSession {
    /// Compare two declared layouts in the same project. Each page is anchored to
    /// both exact source snapshots. Does not mutate or evaluate the templates.
    /// # Errors
    /// Rejects unsupported owners/layouts, invalid queries and stale snapshots.
    pub fn spreadsheet_comparison(
        &self,
        query: &SpreadsheetComparisonQuery,
        external: bool,
    ) -> Result<Value, ObjectError> {
        query.validate()?;
        let target = |id: &ObjectId| {
            if external {
                Target::ExternalSpreadsheet
            } else {
                target_for_cell(id)
            }
        };
        let before = self.template_source(
            &query.before_object_id,
            target(&query.before_object_id),
            TemplateText::spreadsheet_bytes,
        )?;
        let after = self.template_source(
            &query.after_object_id,
            target(&query.after_object_id),
            TemplateText::spreadsheet_bytes,
        )?;
        if query
            .before_snapshot
            .as_ref()
            .is_some_and(|s| s != &before.state.snapshot)
            || query
                .after_snapshot
                .as_ref()
                .is_some_and(|s| s != &after.state.snapshot)
        {
            return Err(EditError::Conflict.into());
        }
        let comparison = compare_spreadsheets(Some(&before.bytes), Some(&after.bytes))?;
        let mut result = comparison.summary();
        for (field, value) in [
            ("beforeObjectId", json!(query.before_object_id)),
            ("afterObjectId", json!(query.after_object_id)),
            ("beforeSnapshot", json!(before.state.snapshot)),
            ("afterSnapshot", json!(after.state.snapshot)),
            ("view", json!(query.view)),
        ] {
            result[field] = value;
        }
        let offset = query.offset.unwrap_or(0);
        let limit = query.limit.unwrap_or(64);
        let page = match query.view {
            SpreadsheetComparisonPage::Overview => None,
            SpreadsheetComparisonPage::Cells => Some(page(&comparison.cells, offset, limit)),
            SpreadsheetComparisonPage::Rows => Some(page(&comparison.rows, offset, limit)),
            SpreadsheetComparisonPage::ColumnSets => {
                Some(page(&comparison.column_sets, offset, limit))
            }
            SpreadsheetComparisonPage::Drawings => Some(page(&comparison.drawings, offset, limit)),
        };
        if let Some(page) = page
            && let Some(fields) = page.as_object()
        {
            for (key, value) in fields {
                result[key] = value.clone();
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core">
<columns><size>500</size><columnsItem><index>0</index><column><formatIndex>2</formatIndex></column></columnsItem></columns>
<rowsItem><index>2</index><row><formatIndex>2</formatIndex><c><i>1</i><c><f>1</f><parameter>Сумма</parameter></c></c></row></rowsItem>
<rowsItem><index>99999</index><row><c><i>499</i><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Итого</v8:content></v8:item></tl></c></c></row></rowsItem>
<format><font>0</font><border>0</border><fillType>Parameter</fillType></format><format><width>32</width><height>12</height></format>
<font faceName="Arial" height="10" bold="true"/><font faceName="Tahoma" height="12"/>
<line width="1" gap="false"><style>Solid</style></line><line width="2" gap="false"><style>Dotted</style></line>
<merge><r>0</r><c>0</c><w>1</w></merge>
<namedItem><name>Header</name><area><type>Rows</type><beginRow>0</beginRow><endRow>0</endRow><beginColumn>-1</beginColumn><endColumn>-1</endColumn></area></namedItem>
</document>"#;
    fn compare(a: &str, b: &str) -> SpreadsheetComparison {
        compare_spreadsheets(Some(a.as_bytes()), Some(b.as_bytes())).unwrap()
    }
    #[test]
    fn local_catalog_numbers_do_not_cause_cell_or_geometry_changes() {
        let renumbered=XML.replace("<f>1</f>","<f>2</f>")
          .replace("<formatIndex>2</formatIndex>","<formatIndex>1</formatIndex>")
          .replace("<format><font>0</font><border>0</border><fillType>Parameter</fillType></format><format><width>32</width><height>12</height></format>","<format><width>32</width><height>12</height></format><format><font>1</font><border>1</border><fillType>Parameter</fillType></format>")
          .replace(r#"<font faceName="Arial" height="10" bold="true"/><font faceName="Tahoma" height="12"/>"#,r#"<font faceName="Tahoma" height="12"/><font faceName="Arial" height="10" bold="true"/>"#)
          .replace(r#"<line width="1" gap="false"><style>Solid</style></line><line width="2" gap="false"><style>Dotted</style></line>"#,r#"<line width="2" gap="false"><style>Dotted</style></line><line width="1" gap="false"><style>Solid</style></line>"#);
        let diff = compare(XML, &renumbered);
        assert!(diff.source_changed && diff.projection_only);
        assert!(diff.cells.is_empty() && diff.rows.is_empty() && diff.column_sets.is_empty());
        assert!(
            !diff.dimensions_changed
                && !diff.default_format_changed
                && !diff.areas_changed
                && !diff.merges_changed
        );
    }
    #[test]
    fn separate_content_style_geometry_and_structure_changes() {
        let changed = XML
            .replace("Сумма", "СуммаНовая")
            .replace("<width>32</width>", "<width>48</width>")
            .replace("<w>1</w>", "<w>2</w>")
            .replace("<name>Header</name>", "<name>Title</name>")
            .replace("<font>0</font>", "<font>1</font>");
        let diff = compare(XML, &changed);
        assert_eq!(diff.cells.len(), 2);
        assert_eq!((diff.cells[0].row, diff.cells[0].column), (2, 1));
        assert!(diff.cells[0].content_changed && diff.cells[0].format_changed);
        assert_eq!((diff.cells[1].row, diff.cells[1].column), (99999, 499));
        assert!(!diff.cells[1].content_changed && diff.cells[1].format_changed);
        assert_eq!(diff.rows.len(), 1);
        assert!(diff.rows[0].format_changed && !diff.rows[0].column_set_changed);
        assert_eq!(diff.column_sets[0].columns, [0]);
        assert!(diff.merges_changed && diff.areas_changed);
    }
    #[test]
    fn added_removed_and_unprojected_source_changes_are_explicit() {
        let added = compare_spreadsheets(None, Some(XML.as_bytes())).unwrap();
        assert_eq!(added.cells.len(), 2);
        assert!(
            added
                .cells
                .iter()
                .all(|cell| cell.kind == SpreadsheetChangeKind::Added)
        );
        let removed = compare_spreadsheets(Some(XML.as_bytes()), None).unwrap();
        assert!(
            removed
                .cells
                .iter()
                .all(|cell| cell.kind == SpreadsheetChangeKind::Removed)
        );
        let unknown = compare(
            XML,
            &XML.replace("</document>", "<unknown>new</unknown></document>"),
        );
        assert!(unknown.source_changed && unknown.cells.is_empty());
        assert!(unknown.projection_only);
        assert!(!compare(XML, XML).source_changed);
    }
    #[test]
    fn a_regenerated_scope_is_matched_only_with_unique_geometry_and_usage() {
        const A: &str = "0f728c31-e204-4a0d-847f-8a0e2ddef56b";
        const B: &str = "982ba2dc-7a74-49d9-8d5d-1b833bdff13a";
        let before=XML.replace("</columns>",&format!("</columns><columns><id>{A}</id><size>500</size><columnsItem><index>0</index><column><formatIndex>2</formatIndex></column></columnsItem></columns>"))
            .replace("<row><formatIndex>",&format!("<row><columnsID>{A}</columnsID><formatIndex>"))
            .replace("<merge><r>",&format!("<merge><columnsID>{A}</columnsID><r>"))
            .replace("<endColumn>-1</endColumn>",&format!("<endColumn>-1</endColumn><columnsID>{A}</columnsID>"));
        let after = before.replace(A, B);
        let diff = compare(&before, &after);
        assert_eq!(diff.remapped_column_sets, 1);
        assert!(
            diff.rows.is_empty()
                && diff.column_sets.is_empty()
                && !diff.areas_changed
                && !diff.merges_changed
        );
        let changed = after.replace("<size>500</size>", "<size>501</size>");
        let diff = compare(&before, &changed);
        assert_eq!(diff.remapped_column_sets, 0);
        assert!(!diff.rows.is_empty() && !diff.column_sets.is_empty());
    }
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAAMIM////ZwAAHu8E/KPItPcAAAAASUVORK5CYII=";
    fn drawing_xml(resource: &str) -> String {
        XML.replace("</document>", &format!(r"<drawing><drawingType>Picture</drawingType><id>9</id><formatIndex>1</formatIndex><beginRow>2</beginRow><beginRowOffset>0</beginRowOffset><endRow>3</endRow><endRowOffset>0</endRowOffset><beginColumn>1</beginColumn><beginColumnOffset>0</beginColumnOffset><endColumn>4</endColumn><endColumnOffset>0</endColumnOffset><autoSize>false</autoSize><pictureSize>Proportionally</pictureSize><zOrder>1</zOrder><pictureIndex>1</pictureIndex></drawing><namedItem><name>Печать</name><drawingID>9</drawingID></namedItem><picture><index>0</index>{resource}</picture></document>"))
    }
    #[test]
    fn drawings_match_regenerated_ids_and_png_content_not_local_indices() {
        let a = drawing_xml(&format!("<picture t=\"false\">{PNG}</picture>"));
        let b = a
            .replace("<id>9</id>", "<id>1</id>")
            .replace("<drawingID>9</drawingID>", "<drawingID>1</drawingID>")
            .replace(
                "<pictureIndex>1</pictureIndex>",
                "<pictureIndex>3</pictureIndex>",
            )
            .replace("<picture><index>0</index>", "<picture><index>2</index>")
            .replace(PNG, &format!("{}\n{}", &PNG[..32], &PNG[32..]));
        let diff = compare(&a, &b);
        assert!(
            diff.drawings.is_empty()
                && !diff.picture_resources_changed
                && diff.remapped_drawings == 1
        );
        assert_eq!(
            diff.uncompared,
            ["effectiveCellFormatting", "unprojectedXml"]
        );
        let c = b
            .replace("<endRow>3</endRow>", "<endRow>4</endRow>")
            .replace(
                "<pictureSize>Proportionally</pictureSize>",
                "<pictureSize>Stretch</pictureSize>",
            );
        let diff = compare(&a, &c);
        assert_eq!(diff.drawings.len(), 1);
        let d = &diff.drawings[0];
        assert_eq!((d.before_id, d.after_id), (Some(9), Some(1)));
        assert!(
            d.geometry_changed
                && d.format_changed
                && !d.content_changed
                && !d.order_changed
                && !d.resource_changed
        );
        let empty = drawing_xml("<picture/>");
        let diff = compare(&a, &empty);
        assert!(diff.drawings[0].resource_changed && diff.picture_resources_changed);
    }
    #[test]
    fn regenerated_overlapping_drawing_ids_do_not_override_exact_semantics() {
        let base = drawing_xml("<picture/>");
        let first = &base[base.find("<drawing>").unwrap()..base.find("</drawing>").unwrap() + 10];
        let second = first
            .replace("<id>9</id>", "<id>10</id>")
            .replace("<zOrder>1</zOrder>", "<zOrder>2</zOrder>")
            .replace("<endColumn>4</endColumn>", "<endColumn>5</endColumn>");
        let a = base.replace("</document>", &format!("{second}</document>"));
        let b = a
            .replace("<id>9</id>", "<id>11</id>")
            .replace("<id>10</id>", "<id>9</id>")
            .replace("<id>11</id>", "<id>10</id>")
            .replace("<drawingID>9</drawingID>", "<drawingID>10</drawingID>");
        let diff = compare(&a, &b);
        assert!(diff.drawings.is_empty());
        assert_eq!(diff.remapped_drawings, 2);
        let added = compare(XML, &base);
        assert_eq!(added.drawings[0].kind, SpreadsheetChangeKind::Added);
        assert_eq!(added.drawings[0].before_id, None);
        let removed = compare(&base, XML);
        assert_eq!(removed.drawings[0].kind, SpreadsheetChangeKind::Removed);
        assert_eq!(removed.drawings[0].after_id, None);
    }
    #[test]
    fn unsupported_resources_and_malformed_drawing_records_are_not_claimed_compared() {
        let source = drawing_xml("<picture ref=\"CommonPicture.Stamp\"/>");
        let diff = compare(&source, &source);
        assert!(
            diff.uncompared.contains(&"pictureResources") && !diff.uncompared.contains(&"drawings")
        );
        let unknown = source.replace(
            "<drawingType>Picture</drawingType>",
            "<drawingType>Unknown</drawingType>",
        );
        assert!(compare(&unknown, &unknown).uncompared.contains(&"drawings"));
        let malformed = source.replace("<beginRowOffset>0</beginRowOffset>", "");
        let diff = compare(&malformed, &malformed);
        assert!(diff.uncompared.contains(&"drawings"));
        let duplicate = source.replace(
            "</document>",
            "<picture><index>0</index><picture/></picture></document>",
        );
        assert!(
            compare_spreadsheets(Some(duplicate.as_bytes()), Some(duplicate.as_bytes())).is_err()
        );
    }
    #[test]
    fn invalid_format_references_and_wrong_roots_fail_closed() {
        assert!(
            compare_spreadsheets(
                Some(XML.as_bytes()),
                Some(XML.replace("<f>1</f>", "<f>99</f>").as_bytes())
            )
            .is_err()
        );
        assert!(compare_spreadsheets(None, Some(b"<document/>")).is_err());
        assert!(
            compare_spreadsheets(
                None,
                Some(XML.replace("<font>0</font>", "<font>99</font>").as_bytes())
            )
            .is_err()
        );
    }
}
