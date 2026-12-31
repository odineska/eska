//! Atomic insertion of new sparse spreadsheet cells, retaining all existing XML.
use super::{
    CORE, EditError, FileChange, Guard, IndexedNodes, Merge, Node, ObjectError, ObjectId, PathBuf,
    ProjectSession, SPREADSHEET, Source, SpreadsheetFormatPatch, TemplateText, children,
    column_scope, escape, index, indexed, invalid, merge_anchor, merges, required, scalar,
    snapshot_bytes, spreadsheet_xml, target_for_cell, unique, unsupported,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write as _, ops::Range};

const MAX_BATCH: usize = 512;
const MAX_BATCH_BYTES: usize = 256 * 1024;
const CANONICAL_FONT: &str = r#"<font faceName="Arial" height="9.8" bold="false" italic="false" underline="false" strikeout="false" kind="Absolute" scale="100"/>"#;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewSpreadsheetCell {
    pub row: u32,
    pub column: u32,
    pub format_index: Option<u32>,
    pub patch: Option<SpreadsheetFormatPatch>,
    pub content: NewCellContent,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum NewCellContent {
    Text {
        text: String,
    },
    Parameter {
        name: String,
        #[serde(default)]
        #[serde(rename = "detailParameter")]
        detail: Option<String>,
    },
    Template {
        text: String,
    },
    StyleOnly,
}

impl NewCellContent {
    const fn fill_type(&self) -> Option<&'static str> {
        match self {
            Self::Text { .. } => Some("Text"),
            Self::Parameter { .. } => Some("Parameter"),
            Self::Template { .. } => Some("Template"),
            Self::StyleOnly => None,
        }
    }
    fn source_len(&self) -> usize {
        match self {
            Self::Text { text } | Self::Template { text } => text.len(),
            Self::Parameter { name, detail } => name
                .len()
                .saturating_add(detail.as_ref().map_or(0, String::len)),
            Self::StyleOnly => 0,
        }
    }
    fn xml(&self, sp: &Spelling) -> Result<String, ObjectError> {
        match self {
            Self::Text { text } | Self::Template { text } => Ok(format!(
                "<tl>{}<v8:item>{}<v8:lang>ru</v8:lang>{}<v8:content>{}</v8:content>{}</v8:item>{}</tl>",
                sp.line(6),
                sp.line(7),
                sp.line(7),
                escape(text)?,
                sp.line(6),
                sp.line(5)
            )),
            Self::Parameter { name, detail } => {
                let mut xml = format!("<parameter>{}</parameter>", parameter_identifier(name)?);
                if let Some(detail) = detail {
                    write!(
                        xml,
                        "{}<detailParameter>{}</detailParameter>",
                        sp.line(5),
                        parameter_identifier(detail)?
                    )
                    .map_err(|_| unsupported())?;
                }
                Ok(xml)
            }
            Self::StyleOnly => Ok(String::new()),
        }
    }
}

fn parameter_identifier(name: &str) -> Result<String, ObjectError> {
    let mut chars = name.chars();
    if name.len() > 128
        || !chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        || !chars.all(|c| c == '_' || c.is_alphanumeric())
    {
        return Err(invalid("cell", "invalid_spreadsheet_parameter"));
    }
    escape(name)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetInsertEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub inserted: usize,
    pub cells: Vec<InsertedCellAddress>,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InsertedCellAddress {
    pub row: u32,
    pub column: u32,
}

struct Spelling {
    // Precompute the indentation levels, no allocation per cell separator.
    lines: [String; 8],
}
impl Spelling {
    fn for_root(text: &str, root: Node<'_, '_>) -> Self {
        let first = root
            .first_element_child()
            .map_or(0, |node| node.range().start);
        let before = &text[..first];
        let ws = &before[before.trim_end_matches(char::is_whitespace).len()..];
        let (newline, unit) = if let Some((lead, indent)) = ws.rsplit_once('\n') {
            (
                if lead.ends_with('\r') { "\r\n" } else { "\n" },
                if indent.len() <= 32 { indent } else { "\t" },
            )
        } else {
            ("", "")
        };
        Self {
            lines: std::array::from_fn(|depth| format!("{newline}{}", unit.repeat(depth))),
        }
    }
    fn line(&self, depth: usize) -> &str {
        &self.lines[depth]
    }
}
fn queue_insert(
    edits: &mut BTreeMap<usize, String>,
    at: usize,
    fragment: &str,
    separator: &str,
    before: bool,
) {
    let value = edits.entry(at).or_default();
    if before {
        value.push_str(fragment);
        value.push_str(separator);
    } else {
        value.push_str(separator);
        value.push_str(fragment);
    }
}

#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
struct FormatKey {
    fill: Option<&'static str>,
    font: Option<u32>,
    back_color: Option<String>,
    text_color: Option<String>,
    horizontal: Option<String>,
}

impl FormatKey {
    fn fields(&self) -> Vec<(&'static str, String)> {
        let mut fields = Vec::with_capacity(5);
        if let Some(font) = self.font {
            fields.push(("font", font.to_string()));
        }
        if let Some(color) = &self.back_color {
            fields.push(("backColor", color.clone()));
        }
        if let Some(color) = &self.text_color {
            fields.push(("textColor", color.clone()));
        }
        if let Some(align) = &self.horizontal {
            fields.push(("horizontalAlignment", align.clone()));
        }
        if let Some(fill) = self.fill {
            fields.push(("fillType", fill.to_owned()));
        }
        fields
    }
}
struct FormatBuilder<'a, 'input> {
    formats: Vec<Node<'a, 'input>>,
    fonts: Vec<Node<'a, 'input>>,
    resolved: BTreeMap<FormatKey, u32>,
    added_count: usize,
    resolved_font: Option<u32>,
    added_formats: String,
    added_font: bool,
}

impl<'a, 'input> FormatBuilder<'a, 'input> {
    fn new(root: Node<'a, 'input>) -> Self {
        Self {
            formats: children(root, SPREADSHEET, "format").collect(),
            fonts: children(root, SPREADSHEET, "font").collect(),
            resolved: BTreeMap::new(),
            added_count: 0,
            resolved_font: None,
            added_formats: String::new(),
            added_font: false,
        }
    }
    fn font(&mut self) -> Result<u32, ObjectError> {
        if let Some(font) = self.resolved_font {
            return Ok(font);
        }
        let known = |node: &Node<'_, '_>| {
            node.attributes().len() == 8
                && node.attribute("faceName") == Some("Arial")
                && node.attribute("height") == Some("9.8")
                && ["bold", "italic", "underline", "strikeout"]
                    .iter()
                    .all(|key| node.attribute(*key) == Some("false"))
                && node.attribute("kind") == Some("Absolute")
                && node.attribute("scale") == Some("100")
                && !node
                    .children()
                    .any(|n| n.is_element() || n.text().is_some_and(|t| !t.trim().is_empty()))
        };
        if let Some(index) = self.fonts.iter().position(known) {
            let font = u32::try_from(index).map_err(|_| unsupported())?;
            self.resolved_font = Some(font);
            return Ok(font);
        }
        // Adding a font must not accidentally make dangling source indices valid.
        for format in &self.formats {
            if index(*format, "font")?.is_some_and(|font| font as usize >= self.fonts.len()) {
                return Err(unsupported());
            }
        }
        self.added_font = true;
        let font = u32::try_from(self.fonts.len()).map_err(|_| unsupported())?;
        self.resolved_font = Some(font);
        Ok(font)
    }
    fn format(
        &mut self,
        requested: Option<u32>,
        value: &NewCellContent,
        patch: Option<&SpreadsheetFormatPatch>,
        sp: &Spelling,
    ) -> Result<u32, ObjectError> {
        let mode = value.fill_type();
        if let Some(id) = requested {
            if patch.is_some() {
                return Err(invalid("format", "ambiguous_spreadsheet_format"));
            }
            let i = id.checked_sub(1).ok_or_else(unsupported)?;
            let fmt = *self.formats.get(i as usize).ok_or_else(unsupported)?;
            if fmt.attributes().len() != 0
                || fmt.children().filter(Node::is_element).any(|n| {
                    n.tag_name().namespace() != Some(SPREADSHEET)
                        || matches!(
                            n.tag_name().name(),
                            "baseFormatIndex" | "formatIndex" | "parentFormat"
                        )
                })
            {
                return Err(unsupported());
            }
            let actual = scalar(fmt, "fillType")?;
            if (mode.is_some() && actual != mode && !(mode == Some("Text") && actual.is_none()))
                || (mode.is_none() && !matches!(actual, None | Some("Text")))
            {
                return Err(invalid("format", "incompatible_spreadsheet_fill_type"));
            }
            if index(fmt, "font")?.is_some_and(|f| f as usize >= self.fonts.len()) {
                return Err(unsupported());
            }
            return Ok(id);
        }
        if let Some(patch) = patch {
            patch.validate()?;
        } else if mode.is_none() {
            return Err(invalid("format", "style_only_requires_format"));
        }
        let font = if mode.is_some() {
            Some(self.font()?)
        } else {
            None
        };
        let key = FormatKey {
            fill: mode,
            font,
            back_color: patch
                .and_then(|p| p.back_color.as_ref())
                .map(|v| v.to_ascii_uppercase()),
            text_color: patch
                .and_then(|p| p.text_color.as_ref())
                .map(|v| v.to_ascii_uppercase()),
            horizontal: patch.and_then(|p| p.horizontal_alignment.clone()),
        };
        if let Some(id) = self.resolved.get(&key) {
            return Ok(*id);
        }
        let fields = key.fields();
        for (i, fmt) in self.formats.iter().enumerate() {
            if fmt.attributes().len() == 0
                && fmt.children().filter(Node::is_element).count() == fields.len()
                && fields
                    .iter()
                    .all(|(name, value)| scalar(*fmt, name).ok().flatten() == Some(value.as_str()))
            {
                let id = u32::try_from(i + 1).map_err(|_| unsupported())?;
                self.resolved.insert(key, id);
                return Ok(id);
            }
        }
        let id =
            u32::try_from(self.formats.len() + self.added_count + 1).map_err(|_| unsupported())?;
        self.resolved.insert(key, id);
        self.added_count += 1;
        write!(self.added_formats, "{}<format>", sp.line(1)).map_err(|_| unsupported())?;
        for (name, value) in fields {
            write!(self.added_formats, "{}<{name}>{value}</{name}>", sp.line(2))
                .map_err(|_| unsupported())?;
        }
        write!(self.added_formats, "{}</format>", sp.line(1)).map_err(|_| unsupported())?;
        Ok(id)
    }
    fn append_formats(
        self,
        edits: &mut Vec<(Range<usize>, String)>,
        sp: &Spelling,
    ) -> Result<(), ObjectError> {
        let first = self.formats.first().ok_or_else(unsupported)?;
        let last = self.formats.last().ok_or_else(unsupported)?;
        if self.added_font {
            // Insert before first format, after the prior existing font if present.
            if let Some(font) = self.fonts.last() {
                let at = font.range().end;
                edits.push((at..at, format!("{}{CANONICAL_FONT}", sp.line(1))));
            } else {
                let at = first.range().start;
                edits.push((at..at, format!("{CANONICAL_FONT}{}", sp.line(1))));
            }
        }
        if !self.added_formats.is_empty() {
            let at = last.range().end;
            edits.push((at..at, self.added_formats));
        }
        Ok(())
    }
}

fn cell_xml(
    cell: &NewSpreadsheetCell,
    formats: &mut FormatBuilder<'_, '_>,
    sp: &Spelling,
) -> Result<String, ObjectError> {
    let f = formats.format(cell.format_index, &cell.content, cell.patch.as_ref(), sp)?;
    let body = cell.content.xml(sp)?;
    let inner = if body.is_empty() {
        String::new()
    } else {
        format!("{}{body}", sp.line(5))
    };
    Ok(format!(
        "<c>{}<i>{}</i>{}<c>{}<f>{f}</f>{inner}{}</c>{}</c>",
        sp.line(4),
        cell.column,
        sp.line(4),
        sp.line(5),
        sp.line(4),
        sp.line(3)
    ))
}

// Insert only absent records, never regenerate existing row or root XML.
// All row and cell indices checked once; pre-sort and coalesce insertions.
pub(super) fn supports_layout(root: Node<'_, '_>) -> bool {
    if root.lookup_namespace_uri(None) != Some(SPREADSHEET)
        || root.lookup_namespace_uri(Some("v8")) != Some(CORE)
    {
        return false;
    }
    let Ok(lang) = required(root, SPREADSHEET, "languageSettings") else {
        return false;
    };
    scalar(lang, "currentLanguage").ok().flatten() == Some("ru")
        && children(lang, SPREADSHEET, "languageInfo")
            .any(|entry| scalar(entry, "id").ok().flatten() == Some("ru"))
}

type RowCells<'a> = BTreeMap<u32, &'a NewSpreadsheetCell>;
type RowBatches<'a> = BTreeMap<u32, RowCells<'a>>;

struct InsertionPlanner<'a, 'input> {
    root: Node<'a, 'input>,
    rows: IndexedNodes<'a, 'input>,
    columns: BTreeMap<Option<u128>, u32>,
    last_columns: Option<Node<'a, 'input>>,
    row_count: u32,
    merged: Vec<Merge>,
    formats: FormatBuilder<'a, 'input>,
    spelling: Spelling,
    inserts: BTreeMap<usize, String>,
    edits: Vec<(Range<usize>, String)>,
}

impl<'a, 'input> InsertionPlanner<'a, 'input> {
    fn new(root: Node<'a, 'input>, text: &str, added: usize) -> Result<Self, ObjectError> {
        if !supports_layout(root) {
            return Err(unsupported());
        }
        let rows = indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)?;
        let existing_count = rows.iter().try_fold(0_usize, |total, (_, entry)| {
            let row = required(*entry, SPREADSHEET, "row")?;
            Ok::<_, ObjectError>(total.saturating_add(children(row, SPREADSHEET, "c").count()))
        })?;
        if existing_count.saturating_add(added) > 50_000 {
            return Err(unsupported());
        }
        let row_count = index(root, "height")?
            .unwrap_or(0)
            .max(index(root, "vgRows")?.unwrap_or(0));
        if row_count > 100_000 {
            return Err(unsupported());
        }
        let mut columns = BTreeMap::new();
        let mut last_columns = None;
        for set in children(root, SPREADSHEET, "columns") {
            if columns
                .insert(
                    column_scope(set, "id")?,
                    index(set, "size")?.ok_or_else(unsupported)?,
                )
                .is_some()
            {
                return Err(unsupported());
            }
            last_columns = Some(set);
        }
        let merged = merges(root)?;
        if added.saturating_mul(merged.len()) > super::MAX_MERGE_CHECKS {
            return Err(unsupported());
        }
        let formats = FormatBuilder::new(root);
        if formats.formats.len() > 50_000 || formats.fonts.len() > 20_000 {
            return Err(unsupported());
        }
        Ok(Self {
            root,
            rows,
            columns,
            last_columns,
            row_count,
            merged,
            formats,
            spelling: Spelling::for_root(text, root),
            inserts: BTreeMap::new(),
            edits: Vec::new(),
        })
    }

    fn sort<'request>(
        &self,
        request: &'request [NewSpreadsheetCell],
    ) -> Result<RowBatches<'request>, ObjectError> {
        let mut sorted = RowBatches::new();
        for cell in request {
            if cell.row >= self.row_count
                || !merge_anchor(&self.merged, cell.row, cell.column)
                || sorted
                    .entry(cell.row)
                    .or_default()
                    .insert(cell.column, cell)
                    .is_some()
            {
                return Err(invalid("cells", "invalid_spreadsheet_coordinate"));
            }
        }
        Ok(sorted)
    }

    fn plan_row(&mut self, r: u32, cells: RowCells<'_>) -> Result<(), ObjectError> {
        let position = self.rows.binary_search_by_key(&r, |(index, _)| *index);
        let existing = if let Ok(i) = position {
            Some(required(self.rows[i].1, SPREADSHEET, "row")?)
        } else {
            None
        };
        let scope = existing
            .map(|row| column_scope(row, "columnsID"))
            .transpose()?
            .flatten();
        let width = *self.columns.get(&scope).ok_or_else(unsupported)?;
        if width > 4096 || cells.keys().any(|c| *c >= width) {
            return Err(invalid("cells", "invalid_spreadsheet_coordinate"));
        }
        if let Some(row) = existing {
            self.existing_row(row, cells)
        } else {
            self.missing_row(r, position.err().ok_or_else(unsupported)?, &cells)
        }
    }

    fn existing_row(
        &mut self,
        row: Node<'a, 'input>,
        cells: RowCells<'_>,
    ) -> Result<(), ObjectError> {
        if row.children().filter(Node::is_element).any(|n| {
            n.tag_name().namespace() != Some(SPREADSHEET)
                || !matches!(
                    n.tag_name().name(),
                    "c" | "empty" | "columnsID" | "formatIndex"
                )
        }) {
            return Err(unsupported());
        }
        let present = indexed(children(row, SPREADSHEET, "c"), "i", true)?;
        if let Some(empty) = unique(row, SPREADSHEET, "empty")? {
            if !present.is_empty() || empty.text() != Some("true") {
                return Err(unsupported());
            }
            let mut body = String::new();
            for cell in cells.values() {
                if !body.is_empty() {
                    body.push_str(self.spelling.line(3));
                }
                body.push_str(&cell_xml(cell, &mut self.formats, &self.spelling)?);
            }
            self.edits.push((empty.range(), body));
            return Ok(());
        }
        let last = present.last().ok_or_else(unsupported)?.1.range().end;
        for (c, cell) in cells {
            let pos = present
                .binary_search_by_key(&c, |(index, _)| *index)
                .err()
                .ok_or_else(|| invalid("cells", "spreadsheet_cell_exists"))?;
            let at = present.get(pos).map_or(last, |(_, n)| n.range().start);
            queue_insert(
                &mut self.inserts,
                at,
                &cell_xml(cell, &mut self.formats, &self.spelling)?,
                self.spelling.line(3),
                pos < present.len(),
            );
        }
        Ok(())
    }

    fn missing_row(&mut self, r: u32, pos: usize, cells: &RowCells<'_>) -> Result<(), ObjectError> {
        let sp = &self.spelling;
        let mut body = format!(
            "<rowsItem>{}<index>{r}</index>{}<row>",
            sp.line(2),
            sp.line(2)
        );
        for cell in cells.values() {
            body.push_str(sp.line(3));
            body.push_str(&cell_xml(cell, &mut self.formats, sp)?);
        }
        write!(body, "{}</row>{}</rowsItem>", sp.line(2), sp.line(1)).map_err(|_| unsupported())?;
        let at = if let Some((_, next)) = self.rows.get(pos) {
            next.range().start
        } else {
            self.rows
                .last()
                .map(|(_, n)| *n)
                .or(self.last_columns)
                .ok_or_else(unsupported)?
                .range()
                .end
        };
        queue_insert(
            &mut self.inserts,
            at,
            &body,
            sp.line(1),
            pos < self.rows.len(),
        );
        Ok(())
    }

    fn finish(mut self, bytes: &[u8]) -> Result<Vec<u8>, ObjectError> {
        if self
            .formats
            .formats
            .len()
            .saturating_add(self.formats.added_count)
            > 50_000
            || self
                .formats
                .fonts
                .len()
                .saturating_add(usize::from(self.formats.added_font))
                > 20_000
        {
            return Err(unsupported());
        }
        // Only adding a format can resolve a previously dangling source reference.
        // Reusing an existing format doesn't require this second bounded traversal.
        if self.formats.added_count > 0 {
            verify_format_references(self.root, self.formats.formats.len())?;
        }
        self.edits
            .extend(self.inserts.into_iter().map(|(at, body)| (at..at, body)));
        self.formats
            .append_formats(&mut self.edits, &self.spelling)?;
        apply_insert_edits(bytes, self.edits)
    }
}

fn verify_format_references(root: Node<'_, '_>, formats: usize) -> Result<(), ObjectError> {
    for node in root.descendants().filter(Node::is_element).filter(|n| {
        n.tag_name().namespace() == Some(SPREADSHEET)
            && matches!(
                n.tag_name().name(),
                "f" | "formatIndex" | "defaultFormatIndex"
            )
    }) {
        let value = node
            .text()
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(unsupported)?;
        if value > 0 && value as usize > formats {
            return Err(unsupported());
        }
    }
    Ok(())
}

fn apply_insert_edits(
    bytes: &[u8],
    mut edits: Vec<(Range<usize>, String)>,
) -> Result<Vec<u8>, ObjectError> {
    edits.sort_unstable_by_key(|(range, _)| range.start);
    let added = edits.iter().map(|(_, body)| body.len()).sum::<usize>();
    if added > MAX_BATCH_BYTES {
        return Err(invalid("cells", "too_large"));
    }
    let mut cursor = 0;
    let mut removed = 0;
    for (range, _) in &edits {
        if range.start < cursor || range.end > bytes.len() {
            return Err(unsupported());
        }
        removed += range.len();
        cursor = range.end;
    }
    let count = bytes.len() - removed + added;
    if count > super::super::MAX_COMMON_SPREADSHEET_BYTES {
        return Err(invalid("cells", "too_large"));
    }
    let mut next = Vec::with_capacity(count);
    cursor = 0;
    for (range, value) in edits {
        next.extend_from_slice(&bytes[cursor..range.start]);
        next.extend_from_slice(value.as_bytes());
        cursor = range.end;
    }
    next.extend_from_slice(&bytes[cursor..]);
    spreadsheet_xml(std::str::from_utf8(&next).map_err(|_| EditError::InvalidXml)?)?;
    Ok(next)
}

fn prepare_insert(bytes: &[u8], request: &[NewSpreadsheetCell]) -> Result<Vec<u8>, ObjectError> {
    if request.is_empty()
        || request.len() > MAX_BATCH
        || request
            .iter()
            .map(|c| c.content.source_len().saturating_mul(6).saturating_add(256))
            .fold(0_usize, usize::saturating_add)
            > MAX_BATCH_BYTES
    {
        return Err(invalid("cells", "invalid_spreadsheet_batch"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let mut plan = InsertionPlanner::new(doc.root_element(), text, request.len())?;
    for (r, cells) in plan.sort(request)? {
        plan.plan_row(r, cells)?;
    }
    plan.finish(bytes)
}

impl ProjectSession {
    /// Preview or apply a bounded atomic batch of absent sparse cells.
    /// # Errors
    /// Rejects stale snapshots, existing cells, malformed structure and protected files.
    pub fn insert_spreadsheet_cells(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        cells: &[NewSpreadsheetCell],
        output: Option<&str>,
    ) -> Result<SpreadsheetInsertEdit, ObjectError> {
        let target = target_for_cell(id);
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
        if !super::format_edit::supported_source(&source, target) {
            return Err(unsupported());
        }
        let Source {
            state,
            inputs,
            bytes,
            ..
        } = source;
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&("spreadsheet-insert-cells", id, snapshot, cells))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|o| o != reviewed) {
            return Err(EditError::Conflict.into());
        }
        let next = prepare_insert(&bytes, cells)?;
        let result_snapshot = inputs.snapshot_replacing(&(target.key(), id), &state.path, &next)?;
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
        Ok(SpreadsheetInsertEdit {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            result_snapshot,
            changed: true,
            inserted: cells.len(),
            cells: cells
                .iter()
                .map(|c| InsertedCellAddress {
                    row: c.row,
                    column: c.column,
                })
                .collect(),
            paths: vec![state.path],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLANK: &str = concat!(
        "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\">\r\n",
        "\t<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>\r\n",
        "\t<columns><size>8</size></columns>\r\n\t<rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>\r\n",
        "\t<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows>\r\n",
        "\t<format><width>72</width></format>\r\n</document>"
    );

    fn text(row: u32, column: u32, text: &str) -> NewSpreadsheetCell {
        NewSpreadsheetCell {
            row,
            column,
            format_index: None,
            patch: None,
            content: NewCellContent::Text {
                text: text.to_owned(),
            },
        }
    }

    fn coords(bytes: &[u8]) -> Vec<(u32, u32, Option<u32>, String)> {
        let xml = spreadsheet_xml(std::str::from_utf8(bytes).unwrap()).unwrap();
        let root = xml.root_element();
        let mut result = Vec::new();
        for (r, entry) in indexed(children(root, SPREADSHEET, "rowsItem"), "index", false).unwrap()
        {
            for (c, wrapper) in indexed(
                children(
                    required(entry, SPREADSHEET, "row").unwrap(),
                    SPREADSHEET,
                    "c",
                ),
                "i",
                true,
            )
            .unwrap()
            {
                let cell = required(wrapper, SPREADSHEET, "c").unwrap();
                result.push((
                    r,
                    c,
                    index(cell, "f").unwrap(),
                    cell.descendants()
                        .find(|n| n.has_tag_name((CORE, "content")))
                        .and_then(|n| n.text())
                        .unwrap_or("")
                        .to_owned(),
                ));
            }
        }
        result
    }

    #[test]
    fn sparse_insert_creates_native_types_and_deduplicates_formats() {
        let inputs = [
            text(4, 1, "Подвал"),
            NewSpreadsheetCell {
                row: 2,
                column: 6,
                format_index: None,
                patch: Some(SpreadsheetFormatPatch {
                    back_color: Some("#dcebfa".into()),
                    ..SpreadsheetFormatPatch::default()
                }),
                content: NewCellContent::StyleOnly,
            },
            NewSpreadsheetCell {
                row: 0,
                column: 4,
                format_index: None,
                patch: None,
                content: NewCellContent::Template {
                    text: "Счет [Номер]".into(),
                },
            },
            NewSpreadsheetCell {
                row: 0,
                column: 2,
                format_index: None,
                patch: None,
                content: NewCellContent::Parameter {
                    name: "Товар".into(),
                    detail: Some("Номенклатура".into()),
                },
            },
            text(0, 0, "A<&>\r\nБ"),
        ];
        let result = prepare_insert(BLANK.as_bytes(), &inputs).unwrap();
        let entries = coords(&result);
        assert_eq!(
            entries.iter().map(|v| (v.0, v.1)).collect::<Vec<_>>(),
            vec![(0, 0), (0, 2), (0, 4), (2, 6), (4, 1)]
        );
        assert_eq!(entries[0].3, "A<&>\r\nБ");
        assert_eq!(entries[0].2, entries[4].2);
        let s = std::str::from_utf8(&result).unwrap();
        assert!(s.contains("<parameter>Товар</parameter>"));
        assert!(s.contains("<detailParameter>Номенклатура</detailParameter>"));
        assert!(s.contains("<backColor>#DCEBFA</backColor>"));
        assert!(s.contains("<format><width>72</width></format>"));
        let doc = spreadsheet_xml(s).unwrap();
        assert_eq!(children(doc.root_element(), SPREADSHEET, "font").count(), 1);
        assert_eq!(
            children(doc.root_element(), SPREADSHEET, "format").count(),
            5
        );
    }

    #[test]
    fn sparse_insert_preserves_existing_implicit_columns_and_unrelated_bytes() {
        let initial = prepare_insert(
            BLANK.as_bytes(),
            &[
                text(0, 0, "First"),
                text(0, 3, "Third"),
                text(0, 4, "Fourth"),
            ],
        )
        .unwrap();
        let initial = String::from_utf8(initial).unwrap().replace("<i>4</i>", "");
        let original = coords(initial.as_bytes());
        let next = prepare_insert(
            initial.as_bytes(),
            &[
                text(0, 2, "Two"),
                text(0, 1, "One"),
                text(0, 7, "End"),
                text(6, 5, "Other"),
            ],
        )
        .unwrap();
        let all = coords(&next);
        assert_eq!(
            all.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(),
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (0, 7), (6, 5)]
        );
        assert!(original.iter().all(|x| all.contains(x)));
        let s = std::str::from_utf8(&next).unwrap();
        assert_eq!(s.matches("<fillType>Text</fillType>").count(), 1);
        assert_eq!(s.matches("faceName=\"Arial\"").count(), 1);
        assert!(s.contains("<format><width>72</width></format>"));
    }

    #[test]
    fn sparse_insert_rejects_conflicts_bounds_merges_and_bad_content() {
        let original = prepare_insert(BLANK.as_bytes(), &[text(0, 0, "First")]).unwrap();
        for cells in [
            vec![text(0, 0, "Overwrite")],
            vec![text(0, 1, "One"), text(0, 1, "Duplicate")],
            vec![text(10, 0, "Out")],
            vec![text(0, 8, "Out")],
            vec![text(1, 1, "Bad\0")],
            vec![NewSpreadsheetCell {
                row: 1,
                column: 1,
                format_index: Some(999),
                patch: None,
                content: NewCellContent::StyleOnly,
            }],
            vec![NewSpreadsheetCell {
                row: 1,
                column: 1,
                format_index: None,
                patch: None,
                content: NewCellContent::Parameter {
                    name: "Bad space".into(),
                    detail: None,
                },
            }],
            vec![NewSpreadsheetCell {
                row: 1,
                column: 1,
                format_index: None,
                patch: None,
                content: NewCellContent::StyleOnly,
            }],
        ] {
            assert!(prepare_insert(&original, &cells).is_err());
        }
        let merged = BLANK.replace(
            "</document>",
            "<merge><r>1</r><c>1</c><w>1</w></merge></document>",
        );
        assert!(prepare_insert(merged.as_bytes(), &[text(1, 2, "Covered")]).is_err());
        assert!(prepare_insert(merged.as_bytes(), &[text(1, 1, "Anchor")]).is_ok());
        assert!(
            prepare_insert(
                BLANK
                    .replace("<defaultFormatIndex>1", "<defaultFormatIndex>99")
                    .as_bytes(),
                &[text(1, 1, "Danger")]
            )
            .is_err()
        );
    }
}
