//! Sparse structural diagnostics. Never expands a sheet into a dense matrix.
use super::super::{Layout, LayoutCell, LayoutMerge};
use super::{DEFAULT_LIMIT, SpreadsheetInspectionQuery};
use crate::project::metadata_rename::{bsl::is_identifier, same_name};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CHECKS: usize = 1_000_000;
const MAX_DIAGNOSTICS: usize = 100_000;
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Location<'a> {
    row: u32,
    column: u32,
    columns_id: Option<&'a str>,
}
const fn at(row: u32, column: u32, scope: Option<&str>) -> Location<'_> {
    Location {
        row,
        column,
        columns_id: scope,
    }
}
struct Page {
    offset: usize,
    limit: usize,
    total: usize,
    errors: usize,
    warnings: usize,
    items: Vec<Value>,
    complete: bool,
}
impl Page {
    fn add(
        &mut self,
        code: &'static str,
        error: bool,
        location: Option<Location<'_>>,
        subject: impl Serialize,
    ) {
        if self.total >= MAX_DIAGNOSTICS {
            self.complete = false;
            return;
        }
        if (self.offset..self.offset + self.limit).contains(&self.total) {
            self.items.push(json!({"code":code,"severity":if error{"error"}else{"warning"},"location":location,"subject":subject}));
        }
        self.total += 1;
        if error {
            self.errors += 1;
        } else {
            self.warnings += 1;
        }
    }
    fn finish(self) -> Value {
        let next = (self.offset + self.items.len() < self.total && !self.items.is_empty())
            .then_some(self.offset + self.items.len());
        json!({"offset":self.offset,"nextOffset":next,"total":self.total,"items":self.items,"errors":self.errors,"warnings":self.warnings,"complete":self.complete,"projectionOnly":true,"formats":[]})
    }
}
fn bad_format(layout: &Layout, value: Option<u32>) -> bool {
    value.is_some_and(|i| i > 0 && i as usize > layout.formats.len())
}
fn format_refs(layout: &Layout, p: &mut Page) {
    if bad_format(layout, layout.default_format) {
        p.add(
            "missingFormat",
            true,
            None,
            json!({"source":"default","format":layout.default_format}),
        );
    }
    for (i, format) in layout.formats.iter().enumerate() {
        if format
            .font
            .is_some_and(|id| id as usize >= layout.fonts.len())
        {
            p.add(
                "missingFont",
                true,
                None,
                json!({"format":i+1,"font":format.font}),
            );
        }
        for (field, index) in [
            ("border", format.border),
            ("leftBorder", format.left_border),
            ("rightBorder", format.right_border),
            ("topBorder", format.top_border),
            ("bottomBorder", format.bottom_border),
            ("drawingBorder", format.drawing_border),
        ] {
            if index.is_some_and(|id| id as usize >= layout.lines.len()) {
                p.add(
                    "missingLine",
                    true,
                    None,
                    json!({"format":i+1,"field":field,"line":index}),
                );
            }
        }
    }
}
fn check_parameter(p: &mut Page, name: Option<&str>, role: &str, where_: Location<'_>) {
    if role == "parameter"
        && let Some(name) = name
        && !is_identifier(name)
    {
        p.add(
            "invalidParameter",
            false,
            Some(where_),
            json!({"name":name,"role":role}),
        );
    }
}
fn grid(
    layout: &Layout,
    p: &mut Page,
    scopes: &BTreeSet<Option<&str>>,
    first_rows: &BTreeMap<Option<&str>, u32>,
) {
    for set in &layout.column_sets {
        if bad_format(layout, set.default_format) {
            p.add(
                "missingFormat",
                true,
                None,
                json!({"source":"columnSet","columnsId":set.id,"format":set.default_format}),
            );
        }
        for &(column, format) in &set.columns {
            if bad_format(layout, Some(format)) {
                p.add(
                    "missingFormat",
                    true,
                    first_rows
                        .get(&set.id.as_deref())
                        .map(|row| at(*row, column, set.id.as_deref())),
                    json!({"source":"column","format":format}),
                );
            }
        }
    }
    for row in &layout.rows {
        let scope = row.columns_id.as_deref();
        if !scopes.contains(&scope) {
            p.add(
                "unknownColumnSet",
                true,
                Some(at(row.index, 0, scope)),
                json!({"source":"row","columnsId":scope}),
            );
        }
        if bad_format(layout, row.format) {
            p.add(
                "missingFormat",
                true,
                Some(at(row.index, 0, scope)),
                json!({"source":"row","format":row.format}),
            );
        }
        for cell in &row.cells {
            let location = at(row.index, cell.column, scope);
            if bad_format(layout, cell.format) {
                p.add(
                    "missingFormat",
                    true,
                    Some(location),
                    json!({"source":"cell","format":cell.format}),
                );
            }
            check_parameter(p, cell.parameter.as_deref(), "parameter", location);
            check_parameter(p, cell.detail_parameter.as_deref(), "detail", location);
        }
    }
}
fn content(cell: &LayoutCell) -> bool {
    cell.parameter.is_some()
        || cell.detail_parameter.is_some()
        || cell.value.is_some()
        || cell.texts.values().any(|s| !s.is_empty())
}
fn intersects(a: &LayoutMerge, b: &LayoutMerge) -> bool {
    a.columns_id == b.columns_id
        && a.row.max(b.row) <= a.end_row.min(b.end_row)
        && a.column.max(b.column) <= a.end_column.min(b.end_column)
}
fn merge_checks(layout: &Layout, p: &mut Page, scopes: &BTreeSet<Option<&str>>) {
    let mut checks = 0;
    let mut ordered: Vec<_> = layout.merges.iter().collect();
    ordered.sort_unstable_by_key(|m| (m.row, m.column, m.end_row, m.end_column));
    for (i, merge) in ordered.iter().enumerate() {
        let scope = merge.columns_id.as_deref();
        let origin = at(merge.row, merge.column, scope);
        if !scopes.contains(&scope) {
            p.add(
                "unknownColumnSet",
                true,
                Some(origin),
                json!({"source":"merge","columnsId":scope}),
            );
        }
        for other in ordered
            .iter()
            .skip(i + 1)
            .take_while(|m| m.row <= merge.end_row)
        {
            checks += 1;
            if checks > MAX_CHECKS {
                p.complete = false;
                return;
            }
            if intersects(merge, other) {
                p.add(
                    "overlappingMerge",
                    true,
                    Some(origin),
                    json!({"other":at(other.row,other.column,other.columns_id.as_deref())}),
                );
            }
        }
        let start = layout.rows.partition_point(|r| r.index < merge.row);
        for row in layout.rows[start..]
            .iter()
            .take_while(|r| r.index <= merge.end_row)
        {
            checks += 1;
            if checks > MAX_CHECKS {
                p.complete = false;
                return;
            }
            if row.columns_id != merge.columns_id {
                continue;
            }
            let start = row.cells.partition_point(|c| c.column < merge.column);
            for cell in row.cells[start..]
                .iter()
                .take_while(|c| c.column <= merge.end_column)
            {
                checks += 1;
                if checks > MAX_CHECKS {
                    p.complete = false;
                    return;
                }
                if (row.index, cell.column) != (merge.row, merge.column) && content(cell) {
                    p.add(
                        "coveredCellContent",
                        false,
                        Some(at(row.index, cell.column, scope)),
                        json!({"anchor":origin}),
                    );
                }
            }
        }
    }
}
#[derive(Default)]
struct Names<'a> {
    lower: BTreeMap<String, Vec<&'a str>>,
    upper: BTreeMap<String, Vec<&'a str>>,
}
impl<'a> Names<'a> {
    fn duplicate(&mut self, name: &'a str) -> bool {
        let lower = self.lower.entry(name.to_lowercase()).or_default();
        let upper = self.upper.entry(name.to_uppercase()).or_default();
        let duplicate = lower
            .iter()
            .chain(upper.iter())
            .any(|prior| same_name(prior, name));
        lower.push(name);
        upper.push(name);
        duplicate
    }
}
fn area_diagnostics<'a>(
    layout: &'a Layout,
    p: &mut Page,
    scopes: &BTreeSet<Option<&str>>,
    first_rows: &BTreeMap<Option<&str>, u32>,
    names: &mut Names<'a>,
) {
    for area in &layout.areas {
        let scope = area.columns_id.as_deref();
        let first = first_rows.get(&scope).copied().unwrap_or(0);
        let location = at(
            u32::try_from(area.begin_row).unwrap_or(first),
            u32::try_from(area.begin_column).unwrap_or(0),
            scope,
        );
        if names.duplicate(&area.name) {
            p.add(
                "duplicateNamedItem",
                true,
                Some(location),
                json!({"name":area.name,"kind":"area"}),
            );
        }
        if !scopes.contains(&scope) {
            p.add(
                "unknownColumnSet",
                true,
                Some(location),
                json!({"source":"area","name":area.name,"columnsId":scope}),
            );
        }
        let valid = match area.kind.as_str() {
            "Rows" => {
                area.begin_row >= 0
                    && area.end_row >= area.begin_row
                    && area.begin_column == -1
                    && area.end_column == -1
            }
            "Columns" => {
                area.begin_column >= 0
                    && area.end_column >= area.begin_column
                    && area.begin_row == -1
                    && area.end_row == -1
            }
            "Rectangle" => {
                area.begin_row >= 0
                    && area.end_row >= area.begin_row
                    && area.begin_column >= 0
                    && area.end_column >= area.begin_column
            }
            _ => false,
        };
        if !valid {
            p.add(
                "invalidArea",
                matches!(area.kind.as_str(), "Rows" | "Columns" | "Rectangle"),
                Some(location),
                json!({"name":area.name,"kind":area.kind}),
            );
        }
    }
}
fn drawing_diagnostics<'a>(
    layout: &'a Layout,
    p: &mut Page,
    scopes: &BTreeSet<Option<&str>>,
    names: &mut Names<'a>,
) {
    let pictures: BTreeSet<_> = layout
        .pictures
        .iter()
        .map(|picture| picture.index)
        .collect();
    let mut ids = BTreeSet::new();
    for drawing in &layout.drawings {
        let location = at(
            drawing.begin_row,
            drawing.begin_column,
            drawing.columns_id.as_deref(),
        );
        if !ids.insert(drawing.id) {
            p.add(
                "duplicateDrawingId",
                true,
                Some(location),
                json!({"drawingId":drawing.id}),
            );
        }
        for name in &drawing.names {
            if names.duplicate(name) {
                p.add(
                    "duplicateNamedItem",
                    true,
                    Some(location),
                    json!({"name":name,"kind":"drawing"}),
                );
            }
        }
        if bad_format(layout, drawing.format) {
            p.add(
                "missingFormat",
                true,
                Some(location),
                json!({"source":"drawing","format":drawing.format,"drawingId":drawing.id}),
            );
        }
        if drawing
            .picture_index
            .is_some_and(|id| !pictures.contains(&id))
        {
            p.add(
                "missingPicture",
                true,
                Some(location),
                json!({"drawingId":drawing.id,"pictureIndex":drawing.picture_index}),
            );
        }
        if !scopes.contains(&drawing.columns_id.as_deref()) {
            p.add(
                "unknownColumnSet",
                true,
                Some(location),
                json!({"source":"drawing","drawingId":drawing.id}),
            );
        }
        check_parameter(p, drawing.parameter.as_deref(), "parameter", location);
        check_parameter(p, drawing.detail_parameter.as_deref(), "detail", location);
    }
}
fn projection_diagnostics(layout: &Layout, p: &mut Page) {
    for (id, missing) in &layout.unresolved_drawing_names {
        for name in missing {
            p.add(
                "danglingDrawingName",
                layout.drawing_count == layout.drawings.len(),
                None,
                json!({"drawingId":id,"name":name}),
            );
        }
    }
    if layout.malformed_areas > 0 {
        p.complete = false;
        p.add(
            "malformedArea",
            false,
            None,
            json!({"count":layout.malformed_areas}),
        );
    }
    if layout.drawing_count != layout.drawings.len()
        || layout.picture_count != layout.pictures.len()
    {
        p.complete = false;
        p.add("incompleteProjection",false,None,json!({"drawings":[layout.drawings.len(),layout.drawing_count],"pictures":[layout.pictures.len(),layout.picture_count]}));
    }
}
pub(super) fn read(layout: &Layout, request: &SpreadsheetInspectionQuery) -> Value {
    let limit = request.limit.unwrap_or(DEFAULT_LIMIT);
    let mut p = Page {
        offset: request.offset.unwrap_or(0),
        limit,
        total: 0,
        errors: 0,
        warnings: 0,
        items: Vec::with_capacity(limit),
        complete: true,
    };
    let mut scopes = BTreeSet::new();
    for set in &layout.column_sets {
        if !scopes.insert(set.id.as_deref()) {
            p.add(
                "duplicateColumnSet",
                true,
                None,
                json!({"columnsId":set.id}),
            );
        }
    }
    scopes.insert(None); // Native documents can use an implicit main band.
    let mut first_rows = BTreeMap::new();
    for row in &layout.rows {
        first_rows
            .entry(row.columns_id.as_deref())
            .or_insert(row.index);
    }
    format_refs(layout, &mut p);
    grid(layout, &mut p, &scopes, &first_rows);
    merge_checks(layout, &mut p, &scopes);
    let mut names = Names::default();
    area_diagnostics(layout, &mut p, &scopes, &first_rows, &mut names);
    drawing_diagnostics(layout, &mut p, &scopes, &mut names);
    projection_diagnostics(layout, &mut p);
    p.finish()
}

#[cfg(test)]
mod tests {
    use super::super::super::read_layout;
    use super::super::InspectionView;
    use super::*;
    fn query() -> SpreadsheetInspectionQuery {
        SpreadsheetInspectionQuery {
            view: InspectionView::Diagnostics,
            snapshot: None,
            offset: None,
            limit: None,
            range: None,
            query: None,
        }
    }
    #[test]
    fn diagnostics_report_dangling_references_and_exact_covered_cell() {
        let input=br#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core">
<columns><size>4</size></columns>
<rowsItem><index>0</index><row><c><c><f>2</f></c></c><c><c><f>1</f><parameter>bad-name</parameter></c></c></row></rowsItem>
<rowsItem><index>1</index><row><c><c><f>1</f></c></c></row></rowsItem>
<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>4</height><vgRows>4</vgRows>
<merge><r>0</r><c>0</c><h>1</h><w>1</w></merge><merge><r>1</r><c>0</c><w>2</w></merge>
<namedItem><name>Header</name><area><type>Rows</type><beginRow>0</beginRow><endRow>1</endRow><beginColumn>-1</beginColumn><endColumn>-1</endColumn></area></namedItem>
<namedItem><name>header</name><area><type>Rows</type><beginRow>2</beginRow><endRow>3</endRow><beginColumn>-1</beginColumn><endColumn>-1</endColumn></area></namedItem>
<namedItem><name>MissingDrawing</name><drawingID>42</drawingID></namedItem>
<format><font>5</font><topBorder>8</topBorder></format>
</document>"#;
        let layout = read_layout(input, false).unwrap();
        let result = read(&layout, &query());
        let items = result["items"].as_array().unwrap();
        let codes: Vec<_> = items.iter().filter_map(|v| v["code"].as_str()).collect();
        for code in [
            "missingFormat",
            "missingFont",
            "missingLine",
            "invalidParameter",
            "overlappingMerge",
            "coveredCellContent",
            "duplicateNamedItem",
            "danglingDrawingName",
        ] {
            assert!(codes.contains(&code), "{code}: {result}");
        }
        let covered = items
            .iter()
            .filter(|v| v["code"] == "coveredCellContent")
            .collect::<Vec<_>>();
        assert_eq!(covered.len(), 1);
        assert_eq!(covered[0]["location"]["row"], 0);
        assert_eq!(covered[0]["location"]["column"], 1);
        assert_eq!(covered[0]["severity"], "warning");
        assert_eq!(result["complete"], true);
    }
    #[test]
    fn diagnostics_accept_native_covered_styled_cells_and_empty_main_markers() {
        let input=br#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet"><columns><size>4</size></columns><rowsItem><index>0</index><row><c><c><f>1</f></c></c><c><c><f>0</f></c></c></row></rowsItem><templateMode>true</templateMode><height>4</height><vgRows>4</vgRows><merge><r>0</r><c>0</c><w>1</w></merge><format><width>72</width></format></document>"#;
        let layout = read_layout(input, false).unwrap();
        let result = read(&layout, &query());
        assert_eq!(result["total"], 0, "{result}");
        assert_eq!(result["complete"], true);
    }
    #[test]
    fn diagnostics_do_not_infer_native_parameters_from_bracketed_text() {
        let input=br#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core">
<columns><size>4</size></columns><rowsItem><index>0</index><row>
<c><c><f>1</f><tl><v8:item><v8:lang>en</v8:lang><v8:content>Press [OK]</v8:content></v8:item></tl></c></c>
<c><c><f>1</f><tl><v8:item><v8:lang>en</v8:lang><v8:content>[CounterpartyContract.Date]</v8:content></v8:item></tl></c></c>
<c><c><f>2</f><tl><v8:item><v8:lang>en</v8:lang><v8:content>[NativeName]</v8:content></v8:item></tl></c></c>
</row></rowsItem><templateMode>true</templateMode><height>2</height><vgRows>2</vgRows>
<format><fillType>Text</fillType></format><format><fillType>Template</fillType></format></document>"#;
        let layout = read_layout(input, false).unwrap();
        let result = read(&layout, &query());
        assert_eq!(result["total"], 0, "{result}");
    }
}
