//! Sparse, bounded visual projection of a declared Designer spreadsheet.
//! This is a view of the template, never a generated print result.
use super::{
    BTreeMap, CORE, ColumnFormats, EditError, MAX_MERGE_CHECKS, Node, ObjectError, ObjectId,
    PathBuf, PlainFormats, ProjectSession, SPREADSHEET, Serialize, Target, TemplateText, children,
    column_scope, index, indexed, invalid, merge_anchor, merges, portable_language, required,
    scalar, spreadsheet_xml, target_for_cell, text_content, translations, unique, unsupported,
};
use std::collections::BTreeSet;

mod comparison;
mod drawings;
pub use comparison::{
    SpreadsheetCellChange, SpreadsheetChangeKind, SpreadsheetColumnSetChange,
    SpreadsheetComparison, SpreadsheetComparisonPage, SpreadsheetComparisonQuery,
    SpreadsheetComparisonView, SpreadsheetDrawingChange, SpreadsheetRowChange,
    compare_spreadsheets, visual_compare_spreadsheets,
};
mod inspection;
pub use drawings::{SpreadsheetPictures, captured_spreadsheet_pictures};
pub use inspection::{
    InspectionRange, InspectionView, SpreadsheetInspection, SpreadsheetInspectionQuery,
    spreadsheet_authoring_schema, spreadsheet_edit_schema, spreadsheet_full_schema,
    spreadsheet_read_schema, spreadsheet_static_schema,
};

const MAX_LAYOUT_CELLS: usize = 50_000;
const MAX_LAYOUT_TEXT: usize = 2 * 1024 * 1024;
const MAX_LAYOUT_ROWS: u32 = 100_000;
const MAX_LAYOUT_COLUMNS: u32 = 4_096;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // Independent negotiated wire capabilities.
pub struct SpreadsheetLayout {
    snapshot: String,
    /// Overall source write permission; a cell additionally needs an editable language.
    writable: bool,
    format_writable: bool,
    insert_writable: bool,
    style_writable: bool,
    geometry_writable: bool,
    regions_writable: bool,
    drawings_writable: bool,
    pub paths: Vec<PathBuf>,
    layout: Layout,
}

#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // Independent supported operations.
struct AuthoringReadiness {
    insert: bool,
    style: bool,
    geometry: bool,
    regions: bool,
    drawings: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Layout {
    #[serde(skip)]
    readiness: AuthoringReadiness,
    row_count: u32,
    column_count: u32,
    default_format: Option<u32>,
    default_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    declared_default_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_mode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    document_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    virtual_rows: Option<u32>,
    column_sets: Vec<ColumnSet>,
    formats: Vec<Format>,
    fonts: Vec<Font>,
    lines: Vec<Line>,
    rows: Vec<Row>,
    merges: Vec<LayoutMerge>,
    areas: Vec<Area>,
    #[serde(skip)]
    malformed_areas: usize,
    #[serde(skip)]
    unresolved_drawing_names: BTreeMap<u32, Vec<String>>,
    languages: Vec<String>,
    drawing_count: usize,
    picture_count: usize,
    drawings: Vec<drawings::Drawing>,
    pictures: Vec<drawings::Picture>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ColumnSet {
    id: Option<String>,
    size: u32,
    default_format: Option<u32>,
    columns: Vec<(u32, u32)>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Format {
    width: Option<i32>,
    height: Option<i32>,
    font: Option<u32>,
    back_color: Option<String>,
    text_color: Option<String>,
    border_color: Option<String>,
    horizontal_alignment: Option<String>,
    vertical_alignment: Option<String>,
    text_placement: Option<String>,
    fill_type: Option<String>,
    #[serde(rename = "numberFormat", skip_serializing_if = "Option::is_none")]
    localized_number_pattern: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pattern: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hyper_link: Option<bool>,
    border: Option<u32>,
    left_border: Option<u32>,
    right_border: Option<u32>,
    top_border: Option<u32>,
    bottom_border: Option<u32>,
    drawing_border: Option<u32>,
    drawing_have_left_border: Option<bool>,
    drawing_have_top_border: Option<bool>,
    drawing_have_right_border: Option<bool>,
    drawing_have_bottom_border: Option<bool>,
    hidden: Option<bool>,
    indent: Option<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Font {
    name: Option<String>,
    height: Option<f32>,
    decorations: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<super::style_book::LineKind>,
    style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gap: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    index: u32,
    format: Option<u32>,
    columns_id: Option<String>,
    cells: Vec<LayoutCell>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LayoutCell {
    column: u32,
    format: Option<u32>,
    /// Only text and parameter/value display are projected; no expression is evaluated.
    texts: BTreeMap<String, String>,
    parameter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail_parameter: Option<String>,
    value: Option<String>,
    editable_languages: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format_editable: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LayoutMerge {
    row: u32,
    column: u32,
    end_row: u32,
    end_column: u32,
    columns_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Area {
    name: String,
    kind: String,
    columns_id: Option<String>,
    begin_row: i32,
    end_row: i32,
    begin_column: i32,
    end_column: i32,
}

const fn too_large() -> ObjectError {
    invalid("spreadsheet", "spreadsheet_layout_too_large")
}

fn plain(node: Node<'_, '_>, name: &'static str) -> Option<String> {
    scalar(node, name).ok().flatten().map(str::to_owned)
}

fn integer(node: Node<'_, '_>, name: &'static str) -> Option<i32> {
    scalar(node, name).ok().flatten()?.parse().ok()
}

fn unsigned(node: Node<'_, '_>, name: &'static str) -> Option<u32> {
    index(node, name).ok().flatten()
}

fn flag(node: Node<'_, '_>, name: &'static str) -> Option<bool> {
    scalar(node, name).ok().flatten()?.parse().ok()
}

fn set_id(node: Node<'_, '_>, field: &'static str) -> Result<Option<String>, ObjectError> {
    column_scope(node, field)?;
    Ok(plain(node, field).map(|value| value.to_ascii_lowercase()))
}

impl Format {
    fn from_node(node: Node<'_, '_>, budget: &mut usize) -> Result<Self, ObjectError> {
        Ok(Self {
            width: integer(node, "width"),
            height: integer(node, "height"),
            font: unsigned(node, "font"),
            back_color: plain(node, "backColor"),
            text_color: plain(node, "textColor"),
            border_color: plain(node, "borderColor"),
            horizontal_alignment: plain(node, "horizontalAlignment"),
            vertical_alignment: plain(node, "verticalAlignment"),
            text_placement: plain(node, "textPlacement"),
            fill_type: plain(node, "fillType"),
            localized_number_pattern: unique(node, SPREADSHEET, "format")?
                .map(|container| localized_texts(container, budget))
                .transpose()?,
            pattern: plain(node, "pattern"),
            hyper_link: flag(node, "hyperLink"),
            border: unsigned(node, "border"),
            left_border: unsigned(node, "leftBorder"),
            right_border: unsigned(node, "rightBorder"),
            top_border: unsigned(node, "topBorder"),
            bottom_border: unsigned(node, "bottomBorder"),
            drawing_border: unsigned(node, "drawingBorder"),
            drawing_have_left_border: flag(node, "drawingHaveLeftBorder"),
            drawing_have_top_border: flag(node, "drawingHaveTopBorder"),
            drawing_have_right_border: flag(node, "drawingHaveRightBorder"),
            drawing_have_bottom_border: flag(node, "drawingHaveBottomBorder"),
            hidden: flag(node, "hidden"),
            indent: integer(node, "indent"),
        })
    }
}

impl Font {
    fn from_node(node: Node<'_, '_>) -> Self {
        Self {
            name: node.attribute("faceName").map(str::to_owned),
            height: node
                .attribute("height")
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| value.is_finite() && *value > 0.0),
            decorations: ["bold", "italic", "underline", "strikeout"]
                .into_iter()
                .filter(|key| node.attribute(*key) == Some("true"))
                .collect(),
            kind: node.attribute("kind").map(str::to_owned),
            scale: node.attribute("scale").and_then(|v| v.parse().ok()),
        }
    }
}

fn read_columns(node: Node<'_, '_>) -> Result<ColumnSet, ObjectError> {
    let formats = ColumnFormats::read(node)?;
    let size = index(node, "size")?.unwrap_or(0);
    if size > MAX_LAYOUT_COLUMNS {
        return Err(too_large());
    }
    Ok(ColumnSet {
        id: set_id(node, "id")?,
        size,
        default_format: formats.default.or(index(node, "formatIndex")?),
        columns: formats
            .columns
            .into_iter()
            .filter_map(|(i, format)| format.map(|f| (i, f)))
            .collect(),
    })
}

fn text_budget(budget: &mut usize, value: &str) -> Result<String, ObjectError> {
    *budget = budget.checked_sub(value.len()).ok_or_else(too_large)?;
    Ok(value.to_owned())
}

fn display_texts(
    cell: Node<'_, '_>,
    budget: &mut usize,
) -> Result<BTreeMap<String, String>, ObjectError> {
    unique(cell, SPREADSHEET, "tl")?
        .map_or_else(|| Ok(BTreeMap::new()), |tl| localized_texts(tl, budget))
}

fn localized_texts(
    container: Node<'_, '_>,
    budget: &mut usize,
) -> Result<BTreeMap<String, String>, ObjectError> {
    let mut texts = BTreeMap::new();
    for item in children(container, CORE, "item") {
        let (Some(lang), Some(content)) =
            (unique(item, CORE, "lang")?, unique(item, CORE, "content")?)
        else {
            continue;
        };
        if let Some(lang) = lang.text().filter(|lang| portable_language(lang)) {
            // read-only display may include parameter substitutions and multi-line content;
            // never claim that such text is writable.
            let value: String = content.children().filter_map(|node| node.text()).collect();
            if texts.contains_key(lang) {
                return Err(unsupported());
            }
            texts.insert(lang.to_owned(), text_budget(budget, &value)?);
        }
    }
    Ok(texts)
}

fn area(node: Node<'_, '_>) -> Option<Area> {
    let coords = unique(node, SPREADSHEET, "area").ok().flatten()?;
    Some(Area {
        name: plain(node, "name")?,
        kind: plain(coords, "type")?,
        columns_id: set_id(coords, "columnsID").ok()?,
        begin_row: integer(coords, "beginRow")?,
        end_row: integer(coords, "endRow")?,
        begin_column: integer(coords, "beginColumn")?,
        end_column: integer(coords, "endColumn")?,
    })
}

fn layout_merge(node: Node<'_, '_>) -> Result<LayoutMerge, ObjectError> {
    let row = index(node, "r")?.ok_or_else(unsupported)?;
    let column = index(node, "c")?.ok_or_else(unsupported)?;
    let end_row = row
        .checked_add(index(node, "h")?.unwrap_or(0))
        .ok_or_else(too_large)?;
    let end_column = column
        .checked_add(index(node, "w")?.unwrap_or(0))
        .ok_or_else(too_large)?;
    Ok(LayoutMerge {
        row,
        column,
        end_row,
        end_column,
        columns_id: set_id(node, "columnsID")?,
    })
}

struct RowsProjection {
    row_count: u32,
    column_count: u32,
    languages: BTreeSet<String>,
    rows: Vec<Row>,
}

fn read_rows(
    root: Node<'_, '_>,
    source: &str,
    format_enabled: bool,
    inspect_editability: bool,
) -> Result<RowsProjection, ObjectError> {
    let mut column_count = 0;
    let mut row_count = unsigned(root, "vgRows").unwrap_or(0);
    let mut languages = BTreeSet::new();
    let mut rows = Vec::new();
    let mut cell_budget = MAX_LAYOUT_CELLS;
    let mut budget = MAX_LAYOUT_TEXT;
    let mut merge_budget = MAX_MERGE_CHECKS;
    // Reuse the actual writer's predicates. A view can display a scoped merge
    // even when the existing writer intentionally refuses that entire profile.
    let writable_formats = inspect_editability
        .then(|| PlainFormats::read(root).ok())
        .flatten();
    let writable_merges = inspect_editability.then(|| merges(root).ok()).flatten();
    let cloneable_formats: Vec<_> = if format_enabled {
        children(root, SPREADSHEET, "format")
            .map(super::format_edit::cloneable_format)
            .collect()
    } else {
        Vec::new()
    };
    for (row_i, entry) in indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)? {
        row_count = row_count.max(row_i.checked_add(1).ok_or_else(too_large)?);
        let row = required(entry, SPREADSHEET, "row")?;
        let columns_id = set_id(row, "columnsID")?;
        let row_format = writable_formats
            .as_ref()
            .and_then(|formats| formats.row_formats(row).ok());
        let mut cells = Vec::new();
        for (column, entry) in indexed(children(row, SPREADSHEET, "c"), "i", true)? {
            column_count = column_count.max(column.checked_add(1).ok_or_else(too_large)?);
            cell_budget = cell_budget.checked_sub(1).ok_or_else(too_large)?;
            let node = required(entry, SPREADSHEET, "c")?;
            let texts = display_texts(node, &mut budget)?;
            languages.extend(texts.keys().cloned());
            let parameter = plain(node, "parameter")
                .map(|s| text_budget(&mut budget, &s))
                .transpose()?;
            let detail_parameter = plain(node, "detailParameter")
                .map(|s| text_budget(&mut budget, &s))
                .transpose()?;
            let value = plain(node, "v")
                .map(|s| text_budget(&mut budget, &s))
                .transpose()?;
            let mut editable_languages = Vec::new();
            if let (Some(formats), Some(row_format), Some(merges)) =
                (&writable_formats, row_format, &writable_merges)
                && formats.require_text(row_format, node, column).is_ok()
                && let Some(remaining) = merge_budget.checked_sub(merges.len())
            {
                merge_budget = remaining;
                if merge_anchor(merges, row_i, column)
                    && let Ok(items) = translations(node)
                {
                    for (lang, content) in items {
                        if portable_language(lang)
                            && content.is_some_and(|item| text_content(source, item).is_ok())
                        {
                            editable_languages.push(lang.to_owned());
                        }
                    }
                }
            }
            let format = unsigned(node, "f");
            let format_editable = !editable_languages.is_empty()
                && format
                    .filter(|&i| i != 0)
                    .and_then(|i| cloneable_formats.get((i - 1) as usize))
                    .copied()
                    .unwrap_or(false);
            cells.push(LayoutCell {
                column,
                format,
                texts,
                parameter,
                detail_parameter,
                value,
                editable_languages,
                format_editable: format_editable.then_some(true),
            });
        }
        rows.push(Row {
            index: row_i,
            format: unsigned(row, "formatIndex"),
            columns_id,
            cells,
        });
    }
    Ok(RowsProjection {
        row_count,
        column_count,
        languages,
        rows,
    })
}

fn read_line(node: Node<'_, '_>) -> Line {
    Line {
        width: node
            .attribute("width")
            .and_then(|value| value.parse().ok())
            .or_else(|| unsigned(node, "width")),
        kind: super::style_book::line_kind(node),
        style: super::style_book::line_style(node).or_else(|| plain(node, "style")),
        gap: node.attribute("gap").and_then(|v| v.parse().ok()),
    }
}

fn read_areas(root: Node<'_, '_>) -> (Vec<Area>, usize) {
    let mut areas = Vec::new();
    let mut malformed_areas = 0;
    for item in children(root, SPREADSHEET, "namedItem") {
        if let Some(a) = area(item) {
            areas.push(a);
        } else if children(item, SPREADSHEET, "area").next().is_some() {
            malformed_areas += 1;
        }
    }
    (areas, malformed_areas)
}

fn read_layout(bytes: &[u8], format_enabled: bool) -> Result<Layout, ObjectError> {
    read_layout_inner(bytes, format_enabled, true, false)
}

fn read_layout_inner(
    bytes: &[u8],
    format_enabled: bool,
    inspect_editability: bool,
    compare_picture_content: bool,
) -> Result<Layout, ObjectError> {
    let source = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(source)?;
    let root = doc.root_element();
    let column_sets = children(root, SPREADSHEET, "columns")
        .map(read_columns)
        .collect::<Result<Vec<_>, _>>()?;
    let RowsProjection {
        mut row_count,
        mut column_count,
        mut languages,
        rows,
    } = read_rows(root, source, format_enabled, inspect_editability)?;
    column_count = column_count.max(column_sets.iter().map(|set| set.size).max().unwrap_or(0));
    let merges = children(root, SPREADSHEET, "merge")
        .map(layout_merge)
        .collect::<Result<Vec<_>, _>>()?;
    for merge in &merges {
        row_count = row_count.max(merge.end_row.checked_add(1).ok_or_else(too_large)?);
        column_count = column_count.max(merge.end_column.checked_add(1).ok_or_else(too_large)?);
    }
    let (areas, malformed_areas) = read_areas(root);
    for area in &areas {
        if let Ok(row) = u32::try_from(area.end_row) {
            row_count = row_count.max(row.checked_add(1).ok_or_else(too_large)?);
        }
        if let Ok(column) = u32::try_from(area.end_column) {
            column_count = column_count.max(column.checked_add(1).ok_or_else(too_large)?);
        }
    }
    let mut drawing_text_budget = 128 * 1024;
    let (drawings, unresolved_drawing_names) = drawings::drawings(root, &mut drawing_text_budget);
    for drawing in &drawings {
        row_count = row_count.max(
            drawing
                .begin_row
                .max(drawing.end_row)
                .checked_add(1)
                .ok_or_else(too_large)?,
        );
        column_count = column_count.max(
            drawing
                .begin_column
                .max(drawing.end_column)
                .checked_add(1)
                .ok_or_else(too_large)?,
        );
    }
    let pictures = drawings::pictures(root, compare_picture_content);
    if row_count > MAX_LAYOUT_ROWS || column_count > MAX_LAYOUT_COLUMNS {
        return Err(too_large());
    }
    let language_settings = unique(root, SPREADSHEET, "languageSettings")?;
    let default_language = language_settings.and_then(|settings| {
        plain(settings, "currentLanguage").or_else(|| plain(settings, "defaultLanguage"))
    });
    if let Some(language) = &default_language {
        languages.insert(language.clone());
    }
    let mut format_text_budget = 128 * 1024;
    Ok(Layout {
        readiness: AuthoringReadiness {
            insert: format_enabled
                && super::insert::supports_layout(root)
                && merges.iter().all(|m| m.columns_id.is_none()),
            style: format_enabled && super::style_book::supports_layout(root),
            geometry: format_enabled && super::geometry::supports_layout(root),
            regions: format_enabled && super::regions::supports_layout(root),
            drawings: format_enabled && super::drawing_authoring::supports_layout(root),
        },
        row_count,
        column_count,
        default_format: unsigned(root, "defaultFormatIndex"),
        default_language,
        declared_default_language: language_settings
            .and_then(|node| plain(node, "defaultLanguage")),
        template_mode: flag(root, "templateMode"),
        document_height: unsigned(root, "height"),
        virtual_rows: unsigned(root, "vgRows"),
        column_sets,
        formats: children(root, SPREADSHEET, "format")
            .map(|node| Format::from_node(node, &mut format_text_budget))
            .collect::<Result<_, _>>()?,
        fonts: children(root, SPREADSHEET, "font")
            .map(Font::from_node)
            .collect(),
        lines: children(root, SPREADSHEET, "line").map(read_line).collect(),
        rows,
        merges,
        areas,
        malformed_areas,
        unresolved_drawing_names,
        languages: languages.into_iter().collect(),
        drawing_count: children(root, SPREADSHEET, "drawing").count(),
        picture_count: children(root, SPREADSHEET, "picture").count(),
        drawings,
        pictures,
    })
}

impl ProjectSession {
    /// Read a bounded sparse projection for the visual editor. Does not mutate the source.
    /// # Errors
    /// Rejects unregistered templates, unsupported profiles and oversized layouts.
    pub fn spreadsheet_layout(
        &self,
        id: &ObjectId,
        external: bool,
        format_access: bool,
    ) -> Result<SpreadsheetLayout, ObjectError> {
        let target = if external {
            Target::ExternalSpreadsheet
        } else {
            target_for_cell(id)
        };
        let source = self.template_source(id, target, TemplateText::spreadsheet_bytes)?;
        let format_writable = format_access
            && source.state.writable
            && super::format_edit::supported_source(&source, target);
        let layout = read_layout(&source.bytes, format_writable)?;
        Ok(SpreadsheetLayout {
            snapshot: source.state.snapshot,
            writable: source.state.writable,
            format_writable,
            insert_writable: format_writable && layout.readiness.insert,
            style_writable: format_writable && layout.readiness.style,
            geometry_writable: format_writable && layout.readiness.geometry,
            regions_writable: format_writable && layout.readiness.regions,
            drawings_writable: format_writable && layout.readiness.drawings,
            paths: source
                .state
                .source_paths
                .into_iter()
                .chain(source.state.parent_descriptor)
                .collect(),
            layout,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::read_layout;

    const FIXTURE: &str = r#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core">
<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage></languageSettings>
<columns><size>4</size><columnsItem><index>0</index><column><formatIndex>1</formatIndex></column></columnsItem></columns>
<columns><id>0f728c31-e204-4a0d-847f-8a0e2ddef56b</id><size>4</size><columnsItem><index>0</index><column><formatIndex>2</formatIndex></column></columnsItem></columns>
<rowsItem><index>0</index><row><c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Шапка &amp; счёт</v8:content></v8:item></tl></c></c><c><i>3</i><c><f>3</f><parameter>Сумма</parameter></c></c></row></rowsItem>
<rowsItem><index>5</index><row><columnsID>0f728c31-e204-4a0d-847f-8a0e2ddef56b</columnsID><c><c><f>1</f><tl><v8:item><v8:lang>en</v8:lang><v8:content>Invoice</v8:content></v8:item></tl></c></c></row></rowsItem>
<format><width>32</width><font>0</font><horizontalAlignment>Center</horizontalAlignment></format>
<format><width>64</width></format><format><fillType>Parameter</fillType></format>
<font faceName="Arial" height="10" bold="true"/><line width="1" gap="false"><style>Solid</style></line>
<merge><r>0</r><c>0</c><w>1</w></merge>
<namedItem><name>Header</name><area><type>Rows</type><beginRow>0</beginRow><endRow>0</endRow><beginColumn>-1</beginColumn><endColumn>-1</endColumn><columnsID>0f728c31-e204-4a0d-847f-8a0e2ddef56b</columnsID></area></namedItem>
<vgRows>8</vgRows></document>"#;

    #[test]
    fn sparse_projection_respects_row_column_sets_merges_and_writer_permissions() {
        let layout = read_layout(FIXTURE.as_bytes(), true).unwrap();
        assert_eq!((layout.row_count, layout.column_count), (8, 4));
        assert_eq!(layout.column_sets[0].columns, vec![(0, 1)]);
        assert_eq!(layout.column_sets[1].columns, vec![(0, 2)]);
        assert_eq!(layout.rows[1].index, 5);
        assert_eq!(layout.rows[1].columns_id, layout.column_sets[1].id);
        assert_eq!(layout.rows[0].cells[0].texts["ru"], "Шапка & счёт");
        assert_eq!(layout.rows[0].cells[0].editable_languages, ["ru"]);
        assert_eq!(layout.rows[0].cells[1].column, 3);
        assert_eq!(layout.rows[0].cells[1].parameter.as_deref(), Some("Сумма"));
        assert_eq!(
            layout.rows[0].cells[1].editable_languages,
            [] as [String; 0]
        );
        assert_eq!(layout.merges[0].end_column, 1);
        assert_eq!(layout.areas[0].begin_column, -1);
        assert_eq!(layout.areas[0].columns_id, layout.column_sets[1].id);
        assert_eq!(layout.languages, ["en", "ru"]);
        assert_eq!(layout.fonts[0].height, Some(10.0));
        assert_eq!(layout.fonts[0].decorations, ["bold"]);
        assert_eq!(layout.lines[0].width, Some(1));
        assert_eq!(layout.lines[0].style.as_deref(), Some("Solid"));
    }

    #[test]
    fn scoped_merge_is_visible_but_does_not_expand_write_contract() {
        let xml = FIXTURE.replace(
            "<merge><r>0</r>",
            "<merge><columnsID>0f728c31-e204-4a0d-847f-8a0e2ddef56b</columnsID><r>0</r>",
        );
        let layout = read_layout(xml.as_bytes(), false).unwrap();
        assert_eq!(layout.merges[0].columns_id, layout.column_sets[1].id);
        assert!(
            layout
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .all(|cell| cell.editable_languages.is_empty())
        );
    }

    #[test]
    fn oversized_coordinates_and_duplicate_sparse_indexes_are_not_silently_truncated() {
        assert!(
            read_layout(
                FIXTURE.replace("<vgRows>8", "<vgRows>100001").as_bytes(),
                false
            )
            .is_err()
        );
        assert!(
            read_layout(
                FIXTURE
                    .replace("<index>5</index><row>", "<index>0</index><row>")
                    .as_bytes(),
                false
            )
            .is_err()
        );
    }
}
