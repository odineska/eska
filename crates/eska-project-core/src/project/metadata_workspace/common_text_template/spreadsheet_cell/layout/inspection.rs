//! Bounded semantic inspection for AI/CLI. Reuses the exact visual layout reader;
//! no XML parsing rules live in the CLI or the tool adapter.
use super::{
    Layout, LayoutCell, ObjectError, ObjectId, PathBuf, ProjectSession, SpreadsheetLayout,
};
use crate::project::metadata_edit::EditError;
use crate::project::metadata_objects::invalid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

mod diagnostics;
mod references;
mod schema;
pub use schema::{
    spreadsheet_authoring_schema, spreadsheet_edit_schema, spreadsheet_full_schema,
    spreadsheet_read_schema, spreadsheet_static_schema,
};

const DEFAULT_LIMIT: usize = 64;
const MAX_LIMIT: usize = 100;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InspectionView {
    Overview,
    Areas,
    Parameters,
    Cells,
    Drawings,
    Columns,
    Rows,
    Merges,
    Formats,
    Fonts,
    Lines,
    Pictures,
    References,
    Diagnostics,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InspectionRange {
    pub start_row: u32,
    pub end_row: u32,
    pub start_column: u32,
    pub end_column: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpreadsheetInspectionQuery {
    pub view: InspectionView,
    pub snapshot: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
    pub range: Option<InspectionRange>,
    pub query: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // Independent negotiated wire capabilities.
pub struct SpreadsheetInspection {
    pub object_id: ObjectId,
    pub snapshot: String,
    pub writable: bool,
    pub format_writable: bool,
    pub insert_writable: bool,
    pub style_writable: bool,
    pub geometry_writable: bool,
    pub regions_writable: bool,
    pub drawings_writable: bool,
    pub paths: Vec<PathBuf>,
    pub view: InspectionView,
    #[serde(flatten)]
    pub content: Value,
}

const fn invalid_query() -> ObjectError {
    invalid("inspection", "invalid_spreadsheet_query")
}

impl SpreadsheetInspectionQuery {
    fn validate(&self) -> Result<(), ObjectError> {
        if self
            .limit
            .is_some_and(|limit| !(1..=MAX_LIMIT).contains(&limit))
            || self.offset.is_some_and(|offset| offset > 250_000)
            || self.offset.unwrap_or(0) > 0 && self.snapshot.is_none()
            || self.query.as_ref().is_some_and(|q| {
                q.is_empty()
                    || q.len()
                        > if matches!(self.view, InspectionView::References) {
                            512
                        } else {
                            256
                        }
                    || q.contains('\0')
            })
            || self.query.is_some()
                && !matches!(
                    self.view,
                    InspectionView::Cells
                        | InspectionView::Parameters
                        | InspectionView::Areas
                        | InspectionView::Drawings
                        | InspectionView::References
                )
            || matches!(self.view, InspectionView::References) && self.query.is_none()
            || self.range.is_some()
                && !matches!(
                    self.view,
                    InspectionView::Cells | InspectionView::Parameters
                )
            || matches!(self.view, InspectionView::Overview)
                && (self.offset.is_some()
                    || self.limit.is_some()
                    || self.range.is_some()
                    || self.query.is_some())
        {
            return Err(invalid_query());
        }
        if let Some(range) = self.range
            && (range.start_row > range.end_row || range.start_column > range.end_column)
        {
            return Err(invalid_query());
        }
        Ok(())
    }
}

fn overview(layout: &Layout) -> Value {
    let mut parameters = BTreeSet::new();
    let mut parameter_occurrences = 0;
    let mut detail_parameter_occurrences = 0;
    let mut cell_count = 0;
    for row in &layout.rows {
        cell_count += row.cells.len();
        for cell in &row.cells {
            if let Some(parameter) = &cell.parameter {
                parameters.insert(parameter);
                parameter_occurrences += 1;
            }
            detail_parameter_occurrences += usize::from(cell.detail_parameter.is_some());
        }
    }
    for drawing in &layout.drawings {
        if let Some(parameter) = &drawing.parameter {
            parameters.insert(parameter);
            parameter_occurrences += 1;
        }
        detail_parameter_occurrences += usize::from(drawing.detail_parameter.is_some());
    }
    json!({
        "rowCount":layout.row_count, "columnCount":layout.column_count,
        "cellCount":cell_count, "rowRecordCount":layout.rows.len(), "columnSetCount":layout.column_sets.len(),
        "columnRecordCount": layout.column_sets.iter().map(|set|set.columns.len()+1).sum::<usize>(),
        "defaultLanguage":layout.default_language, "declaredDefaultLanguage":layout.declared_default_language, "languages":layout.languages,
        "defaultFormat":layout.default_format,"documentHeight":layout.document_height,"virtualRows":layout.virtual_rows,"templateMode":layout.template_mode,
        "areaCount":layout.areas.len(), "parameterCount":parameters.len(),
        "parameterOccurrences":parameter_occurrences,"detailParameterOccurrences":detail_parameter_occurrences, "formatCount":layout.formats.len(),
        "fontCount":layout.fonts.len(), "lineCount":layout.lines.len(),
        "drawingCount":layout.drawing_count, "pictureCount":layout.picture_count,
        "namedDrawingCount":layout.drawings.iter().map(|d|d.names.len()).sum::<usize>(),
        "mergeCount":layout.merges.len()
    })
}

fn cell_matches(cell: &LayoutCell, query: &str) -> bool {
    cell.texts
        .values()
        .any(|text| text.to_lowercase().contains(query))
        || cell
            .parameter
            .as_ref()
            .is_some_and(|text| text.to_lowercase().contains(query))
        || cell
            .detail_parameter
            .as_ref()
            .is_some_and(|text| text.to_lowercase().contains(query))
        || cell
            .value
            .as_ref()
            .is_some_and(|text| text.to_lowercase().contains(query))
}

struct Page {
    offset: usize,
    limit: usize,
    total: usize,
    items: Vec<Value>,
    formats: BTreeSet<u32>,
}

impl Page {
    fn includes(&self) -> bool {
        (self.offset..self.offset + self.limit).contains(&self.total)
    }
    fn add(&mut self, value: impl FnOnce() -> Value) {
        if self.includes() {
            self.items.push(value());
        }
        self.total += 1;
    }
    fn finish(self, layout: &Layout) -> Value {
        let next_offset =
            (self.offset + self.items.len() < self.total).then_some(self.offset + self.items.len());
        let formats: Vec<_> = self
            .formats
            .into_iter()
            .filter_map(|id| {
                let format = layout.formats.get(id.checked_sub(1)? as usize)?;
                let lines: Vec<_> = [
                    format.border,
                    format.left_border,
                    format.right_border,
                    format.top_border,
                    format.bottom_border,
                ]
                .into_iter()
                .flatten()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter_map(|id| {
                    layout
                        .lines
                        .get(id as usize)
                        .map(|line| json!({"id":id,"line":line}))
                })
                .collect();
                Some(json!({"id":id,"format":format,
                "font":format.font.and_then(|f|layout.fonts.get(f as usize)),"lines":lines}))
            })
            .collect();
        json!({"offset":self.offset,"nextOffset":next_offset,"total":self.total,"items":self.items,"formats":formats})
    }
}

fn matches_query(query: Option<&str>, text: &str) -> bool {
    query.is_none_or(|q| text.to_lowercase().contains(q))
}

fn in_range(range: Option<InspectionRange>, row: u32, column: u32) -> bool {
    range.is_none_or(|range| {
        (range.start_row..=range.end_row).contains(&row)
            && (range.start_column..=range.end_column).contains(&column)
    })
}

fn cell_page(
    page: &mut Page,
    layout: &Layout,
    request: &SpreadsheetInspectionQuery,
    query: Option<&str>,
) {
    let parameters = matches!(request.view, InspectionView::Parameters);
    for row in &layout.rows {
        for cell in &row.cells {
            if !in_range(request.range, row.index, cell.column) {
                continue;
            }
            if parameters {
                if let Some(name) = &cell.parameter
                    && matches_query(query, name)
                {
                    page.add(|| {
                        json!({"row":row.index,"column":cell.column,
                        "columnsId":row.columns_id,"name":name,"kind":"cell"})
                    });
                }
                if let Some(name) = &cell.detail_parameter
                    && matches_query(query, name)
                {
                    page.add(||json!({"row":row.index,"column":cell.column,"columnsId":row.columns_id,"name":name,"kind":"cellDetail"}));
                }
            } else if query.is_none_or(|q| cell_matches(cell, q)) {
                if page.includes()
                    && let Some(id) = cell.format
                {
                    page.formats.insert(id);
                }
                page.add(|| json!({"row":row.index,"columnsId":row.columns_id,"cell":cell}));
            }
        }
    }
    if parameters {
        for drawing in &layout.drawings {
            if !in_range(request.range, drawing.begin_row, drawing.begin_column) {
                continue;
            }
            for (kind, name) in [
                ("drawing", &drawing.parameter),
                ("drawingDetail", &drawing.detail_parameter),
            ] {
                if let Some(name) = name
                    && matches_query(query, name)
                {
                    page.add(||json!({"row":drawing.begin_row,"column":drawing.begin_column,
                        "columnsId":drawing.columns_id,"name":name,"kind":kind,"drawingId":drawing.id}));
                }
            }
        }
    }
}

fn page(layout: &Layout, request: &SpreadsheetInspectionQuery) -> Result<Value, ObjectError> {
    if matches!(request.view, InspectionView::Overview) {
        return Ok(overview(layout));
    }
    if let Some(range) = request.range
        && (range.end_row >= layout.row_count || range.end_column >= layout.column_count)
    {
        return Err(invalid_query());
    }
    let limit = request.limit.unwrap_or(DEFAULT_LIMIT);
    let mut page = Page {
        offset: request.offset.unwrap_or(0),
        limit,
        total: 0,
        items: Vec::with_capacity(limit),
        formats: BTreeSet::new(),
    };
    let query = request.query.as_ref().map(|q| q.to_lowercase());
    let query = query.as_deref();
    match request.view {
        InspectionView::Areas => {
            for area in layout
                .areas
                .iter()
                .filter(|area| matches_query(query, &area.name))
            {
                page.add(|| json!(area));
            }
        }
        InspectionView::Drawings => {
            for drawing in &layout.drawings {
                if matches_query(query, &drawing.kind)
                    || drawing.names.iter().any(|name| matches_query(query, name))
                    || drawing
                        .parameter
                        .as_ref()
                        .is_some_and(|name| matches_query(query, name))
                    || drawing
                        .detail_parameter
                        .as_ref()
                        .is_some_and(|name| matches_query(query, name))
                    || drawing
                        .texts
                        .values()
                        .any(|text| matches_query(query, text))
                {
                    page.add(|| json!(drawing));
                }
            }
        }
        InspectionView::Cells | InspectionView::Parameters => {
            cell_page(&mut page, layout, request, query);
        }
        InspectionView::Columns => {
            for set in &layout.column_sets {
                page.add(||json!({"kind":"columnSet","id":set.id,"size":set.size,"defaultFormat":set.default_format}));
                for &(column, format) in &set.columns {
                    page.add(||json!({"kind":"column","columnsId":set.id,"column":column,"format":format}));
                }
            }
        }
        InspectionView::Rows => {
            for row in &layout.rows {
                page.add(||json!({"row":row.index,"columnsId":row.columns_id,"format":row.format,"cellCount":row.cells.len()}));
            }
        }
        InspectionView::Merges => {
            for merge in &layout.merges {
                page.add(|| json!(merge));
            }
        }
        InspectionView::Formats => {
            for (index, format) in layout.formats.iter().enumerate() {
                page.add(|| json!({"id":index+1,"format":format}));
            }
        }
        InspectionView::Fonts => {
            for (index, font) in layout.fonts.iter().enumerate() {
                page.add(|| json!({"id":index,"font":font}));
            }
        }
        InspectionView::Lines => {
            for (index, line) in layout.lines.iter().enumerate() {
                page.add(|| json!({"id":index,"line":line}));
            }
        }
        InspectionView::Pictures => {
            for picture in &layout.pictures {
                page.add(|| json!(picture));
            }
        }
        InspectionView::Overview | InspectionView::References | InspectionView::Diagnostics => {
            return Err(invalid_query());
        }
    }
    Ok(page.finish(layout))
}

impl ProjectSession {
    /// Read a bounded semantic overview or page of cell/area/parameter locations.
    /// # Errors
    /// Rejects stale snapshots, unsupported templates and invalid pages.
    pub fn spreadsheet_inspection(
        &self,
        id: &ObjectId,
        external: bool,
        request: &SpreadsheetInspectionQuery,
    ) -> Result<SpreadsheetInspection, ObjectError> {
        request.validate()?;
        let SpreadsheetLayout {
            snapshot,
            writable,
            format_writable,
            insert_writable,
            style_writable,
            geometry_writable,
            regions_writable,
            drawings_writable,
            paths,
            layout,
        } = self.spreadsheet_layout(id, external, true)?;
        if request
            .snapshot
            .as_ref()
            .is_some_and(|expected| expected != &snapshot)
        {
            return Err(EditError::Conflict.into());
        }
        let mut content = match request.view {
            InspectionView::References => references::read(self, id, &layout, request)?,
            InspectionView::Diagnostics => diagnostics::read(&layout, request),
            _ => page(&layout, request)?,
        };
        if matches!(request.view, InspectionView::Overview) {
            content["referenceItemSchema"] = schema::reference_item_schema();
            content["diagnosticItemSchema"] = schema::diagnostic_item_schema();
            content["requestSchemas"] = if writable {
                json!({"preview":spreadsheet_full_schema(false,format_writable,insert_writable,style_writable,geometry_writable,regions_writable,drawings_writable), "apply":spreadsheet_full_schema(true,format_writable,insert_writable,style_writable,geometry_writable,regions_writable,drawings_writable)})
            } else {
                json!({})
            };
        }
        Ok(SpreadsheetInspection {
            object_id: id.clone(),
            snapshot,
            writable,
            format_writable,
            insert_writable,
            style_writable,
            geometry_writable,
            regions_writable,
            drawings_writable,
            paths,
            view: request.view,
            content,
        })
    }
}
