//! Exact sparse row/column geometry changes, sharing reviewed publication.
use super::structure::{Spelling, StructurePlan, apply_byte_edits, queue_insert};
use super::{
    EditError, Node, ObjectError, ObjectId, PathBuf, ProjectSession, SPREADSHEET, children,
    column_scope, column_set_id, index, indexed, invalid, required, scalar, snapshot_bytes,
    spreadsheet_xml, unique, unsupported,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    ops::Range,
};

const MAX_GEOMETRY_BYTES: usize = 256 * 1024;
const MAX_COLUMNS: u32 = 4096;
const MAX_ROWS: u32 = 100_000;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum ColumnTarget {
    Main,
    Existing(String),
    Create(String),
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum RowScope {
    Main,
    Existing(String),
    Key(String),
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColumnPatch {
    pub index: i32,
    pub format_index: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColumnSetPatch {
    pub target: ColumnTarget,
    pub size: Option<u32>,
    pub columns: Vec<ColumnPatch>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RowPatch {
    pub row: u32,
    pub format_index: Option<u32>,
    pub scope: Option<RowScope>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GeometryRequest {
    pub default_format: Option<u32>,
    pub column_sets: Vec<ColumnSetPatch>,
    pub rows: Vec<RowPatch>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryReceipt {
    pub column_set_ids: BTreeMap<String, String>,
    pub changed_column_records: usize,
    pub changed_rows: usize,
    pub default_changed: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetGeometryEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub geometry: GeometryReceipt,
}

const fn bad() -> ObjectError {
    invalid("geometry", "invalid_spreadsheet_geometry")
}
fn key_ok(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn uuid_for(snapshot: &str, key: &str) -> String {
    let mut digest = snapshot_bytes(format!("spreadsheet-column-set:{snapshot}:{key}").as_bytes());
    // RFC variant + deterministic name-based identifier, only for new native layout identity.
    digest.replace_range(12..13, "5");
    digest.replace_range(16..17, "8");
    format!(
        "{}-{}-{}-{}-{}",
        &digest[..8],
        &digest[8..12],
        &digest[12..16],
        &digest[16..20],
        &digest[20..32]
    )
}
fn validate_format(value: u32, formats: &[bool]) -> Result<(), ObjectError> {
    if value == 0 || formats.get((value - 1) as usize) == Some(&true) {
        Ok(())
    } else {
        Err(bad())
    }
}
fn field_xml(name: &str, value: impl std::fmt::Display) -> String {
    format!("<{name}>{value}</{name}>")
}
fn editable_field<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> Result<Option<Node<'a, 'input>>, ObjectError> {
    let field = unique(node, SPREADSHEET, name)?;
    if let Some(field) = field
        && (field.attributes().len() != 0 || field.children().any(|n| n.is_element()))
    {
        return Err(unsupported());
    }
    Ok(field)
}
type ByteEdits = Vec<(Range<usize>, String)>;
fn structural_fields(node: Node<'_, '_>, allowed: &[&str]) -> Result<(), ObjectError> {
    if node.attributes().len() != 0
        || node.children().filter(Node::is_element).any(|n| {
            n.tag_name().namespace() != Some(SPREADSHEET) || !allowed.contains(&n.tag_name().name())
        })
    {
        return Err(unsupported());
    }
    Ok(())
}

struct GeometryPlanner<'a, 'input> {
    root: Node<'a, 'input>,
    sp: Spelling,
    formats: Vec<bool>,
    row_count: u32,
    sets: BTreeMap<Option<u128>, (Node<'a, 'input>, u32)>,
    sizes: BTreeMap<Option<u128>, u32>,
    row_nodes: super::IndexedNodes<'a, 'input>,
    changed_scopes: BTreeMap<u32, Option<u128>>,
    created: BTreeMap<String, String>,
    edits: ByteEdits,
    inserts: BTreeMap<usize, String>,
    changed_column_records: usize,
    changed_rows: usize,
    has_attachments: bool,
}
impl<'a, 'input> GeometryPlanner<'a, 'input> {
    fn new(root: Node<'a, 'input>, text: &str) -> Result<Self, ObjectError> {
        if !super::insert::supports_layout(root) {
            return Err(unsupported());
        }
        let formats = children(root, SPREADSHEET, "format")
            .map(|n| {
                Ok::<_, ObjectError>(
                    n.attributes().len() == 0
                        && matches!(scalar(n, "fillType")?, None | Some("Text")),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let row_count = index(root, "height")?
            .unwrap_or(0)
            .max(index(root, "vgRows")?.unwrap_or(0));
        if row_count > MAX_ROWS || formats.len() > 50_000 {
            return Err(unsupported());
        }
        let mut sets = BTreeMap::new();
        for set in children(root, SPREADSHEET, "columns") {
            let id = column_scope(set, "id")?;
            let size = index(set, "size")?.ok_or_else(unsupported)?;
            if !(1..=MAX_COLUMNS).contains(&size) || sets.insert(id, (set, size)).is_some() {
                return Err(unsupported());
            }
        }
        if !sets.contains_key(&None) || sets.len() > 4096 {
            return Err(unsupported());
        }
        let sizes = sets.iter().map(|(id, (_, size))| (*id, *size)).collect();
        let row_nodes = indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)?;
        Ok(Self {
            root,
            sp: Spelling::for_root(text, root),
            formats,
            row_count,
            sets,
            sizes,
            row_nodes,
            changed_scopes: BTreeMap::new(),
            created: BTreeMap::new(),
            edits: Vec::new(),
            inserts: BTreeMap::new(),
            changed_column_records: 0,
            changed_rows: 0,
            has_attachments: ["merge", "namedItem", "drawing"]
                .into_iter()
                .any(|name| children(root, SPREADSHEET, name).next().is_some()),
        })
    }
    fn set_field(
        &mut self,
        node: Node<'a, 'input>,
        field: &'static str,
        value: &str,
        depth: usize,
        before: Option<Node<'a, 'input>>,
    ) -> Result<bool, ObjectError> {
        if let Some(old) = editable_field(node, field)? {
            if old.text() == Some(value) {
                return Ok(false);
            }
            self.edits.push((old.range(), field_xml(field, value)));
        } else {
            let body = field_xml(field, value);
            if let Some(anchor) = before {
                queue_insert(
                    &mut self.inserts,
                    anchor.range().start,
                    &body,
                    self.sp.line(depth),
                    true,
                );
            } else {
                let anchor = node.last_element_child().ok_or_else(unsupported)?;
                queue_insert(
                    &mut self.inserts,
                    anchor.range().end,
                    &body,
                    self.sp.line(depth),
                    false,
                );
            }
        }
        Ok(true)
    }
    fn column_body(&self, index: i32, format: u32) -> String {
        let sp = &self.sp;
        format!(
            "<columnsItem>{}<index>{index}</index>{}<column>{}<formatIndex>{format}</formatIndex>{}</column>{}</columnsItem>",
            sp.line(3),
            sp.line(3),
            sp.line(4),
            sp.line(3),
            sp.line(2)
        )
    }
    fn column_records(
        &mut self,
        patch: &ColumnSetPatch,
        set: Node<'a, 'input>,
    ) -> Result<(), ObjectError> {
        structural_fields(set, &["id", "size", "formatIndex", "columnsItem"])?;
        let mut records = BTreeMap::new();
        for entry in children(set, SPREADSHEET, "columnsItem") {
            structural_fields(entry, &["index", "column"])?;
            let col = scalar(entry, "index")?
                .ok_or_else(unsupported)?
                .parse::<i32>()
                .map_err(|_| unsupported())?;
            if !(-1..4096).contains(&col) || records.insert(col, entry).is_some() {
                return Err(unsupported());
            }
        }
        let mut columns = patch.columns.iter().collect::<Vec<_>>();
        columns.sort_unstable_by_key(|c| c.index);
        for item in columns {
            if item.index == -1 && unique(set, SPREADSHEET, "formatIndex")?.is_some() {
                if records.contains_key(&-1) {
                    return Err(unsupported());
                }
                if self.set_field(set, "formatIndex", &item.format_index.to_string(), 2, None)? {
                    self.changed_column_records += 1;
                }
                continue;
            }
            if let Some(entry) = records.get(&item.index) {
                let col = required(*entry, SPREADSHEET, "column")?;
                structural_fields(col, &["formatIndex"])?;
                if self.set_field(col, "formatIndex", &item.format_index.to_string(), 4, None)? {
                    self.changed_column_records += 1;
                }
            } else {
                let body = self.column_body(item.index, item.format_index);
                let next = records.range((item.index + 1)..).next().map(|(_, n)| *n);
                let previous = records
                    .range(..item.index)
                    .next_back()
                    .map(|(_, n)| *n)
                    .or_else(|| children(set, SPREADSHEET, "size").next())
                    .ok_or_else(unsupported)?;
                let at = next.map_or_else(|| previous.range().end, |n| n.range().start);
                queue_insert(
                    &mut self.inserts,
                    at,
                    &body,
                    self.sp.line(2),
                    next.is_some(),
                );
                self.changed_column_records += 1;
            }
        }
        Ok(())
    }
    fn patch_columns(
        &mut self,
        request: &GeometryRequest,
        snapshot: &str,
    ) -> Result<(), ObjectError> {
        let mut touched = BTreeSet::new();
        for patch in &request.column_sets {
            let mut seen = BTreeSet::new();
            for col in &patch.columns {
                if !(-1..4096).contains(&col.index) || !seen.insert(col.index) {
                    return Err(bad());
                }
                validate_format(col.format_index, &self.formats)?;
            }
            if patch.size.is_some_and(|s| !(1..=MAX_COLUMNS).contains(&s)) {
                return Err(bad());
            }
            let id = match &patch.target {
                ColumnTarget::Main => None,
                ColumnTarget::Existing(id) => Some(column_set_id(id)?),
                ColumnTarget::Create(key) => {
                    if !key_ok(key) || self.created.contains_key(key) {
                        return Err(bad());
                    }
                    let id = uuid_for(snapshot, key);
                    let numeric = column_set_id(&id)?;
                    if self.sizes.contains_key(&Some(numeric)) {
                        return Err(bad());
                    }
                    self.created.insert(key.clone(), id);
                    Some(numeric)
                }
            };
            if !touched.insert(id) {
                return Err(bad());
            }
            if matches!(patch.target, ColumnTarget::Create(_)) {
                let size = patch.size.ok_or_else(bad)?;
                let val = self
                    .created
                    .values()
                    .find(|v| column_set_id(v).ok() == id)
                    .ok_or_else(bad)?;
                let mut body = format!(
                    "<columns>{}<id>{val}</id>{}<size>{size}</size>",
                    self.sp.line(2),
                    self.sp.line(2)
                );
                let mut cols = patch.columns.iter().collect::<Vec<_>>();
                cols.sort_unstable_by_key(|c| c.index);
                for c in cols {
                    body.push_str(self.sp.line(2));
                    body.push_str(&self.column_body(c.index, c.format_index));
                }
                write!(body, "{}</columns>", self.sp.line(1)).map_err(|_| bad())?;
                let last = children(self.root, SPREADSHEET, "columns")
                    .last()
                    .ok_or_else(unsupported)?;
                queue_insert(
                    &mut self.inserts,
                    last.range().end,
                    &body,
                    self.sp.line(1),
                    false,
                );
                self.changed_column_records += patch.columns.len() + 1;
                self.sizes.insert(id, size);
            } else {
                let (set, old_size) = *self.sets.get(&id).ok_or_else(bad)?;
                if let Some(size) = patch.size
                    && size != old_size
                {
                    // Width changes that might alter named objects require separate proof.
                    if self.has_attachments {
                        return Err(unsupported());
                    }
                    if self.set_field(set, "size", &size.to_string(), 2, None)? {
                        self.changed_column_records += 1;
                    }
                    self.sizes.insert(id, size);
                }
                // Preserve exact stable insertion order for several new columns at one byte position.
                self.column_records(patch, set)?;
            }
        }
        Ok(())
    }
    fn row_scope(&self, value: &RowScope) -> Result<Option<u128>, ObjectError> {
        let id = match value {
            RowScope::Main => None,
            RowScope::Existing(id) => Some(column_set_id(id)?),
            RowScope::Key(key) => Some(column_set_id(self.created.get(key).ok_or_else(bad)?)?),
        };
        if !self.sizes.contains_key(&id) {
            return Err(bad());
        }
        Ok(id)
    }
    fn scope_name(&self, id: u128) -> Result<String, ObjectError> {
        if let Some((set, _)) = self.sets.get(&Some(id)) {
            return scalar(*set, "id")?.map(str::to_owned).ok_or_else(bad);
        }
        self.created
            .values()
            .find(|s| column_set_id(s).ok() == Some(id))
            .cloned()
            .ok_or_else(bad)
    }
    fn patch_rows(&mut self, request: &GeometryRequest) -> Result<(), ObjectError> {
        let mut sorted = request.rows.iter().collect::<Vec<_>>();
        sorted.sort_unstable_by_key(|r| r.row);
        let mut previous = None;
        for patch in sorted {
            if patch.row >= self.row_count || previous == Some(patch.row) {
                return Err(bad());
            }
            previous = Some(patch.row);
            if let Some(format) = patch.format_index {
                validate_format(format, &self.formats)?;
            }
            let pos = self.row_nodes.binary_search_by_key(&patch.row, |(i, _)| *i);
            let row = pos
                .ok()
                .map(|i| required(self.row_nodes[i].1, SPREADSHEET, "row"))
                .transpose()?;
            let old = row
                .map(|r| column_scope(r, "columnsID"))
                .transpose()?
                .flatten();
            let scope = patch
                .scope
                .as_ref()
                .map(|s| self.row_scope(s))
                .transpose()?
                .unwrap_or(old);
            if scope != old && self.has_attachments {
                return Err(unsupported());
            }
            if let Some(row) = row {
                structural_fields(row, &["c", "empty", "columnsID", "formatIndex"])?;
                let mut changed = false;
                if scope != old {
                    if let Some(id) = scope {
                        let name = self.scope_name(id)?;
                        changed |=
                            self.set_field(row, "columnsID", &name, 3, row.first_element_child())?;
                    } else if let Some(old) = editable_field(row, "columnsID")? {
                        self.edits.push((old.range(), String::new()));
                        changed = true;
                    }
                    self.changed_scopes.insert(patch.row, scope);
                }
                if let Some(format) = patch.format_index {
                    let before = row.children().find(|n| {
                        n.has_tag_name((SPREADSHEET, "c")) || n.has_tag_name((SPREADSHEET, "empty"))
                    });
                    changed |=
                        self.set_field(row, "formatIndex", &format.to_string(), 3, before)?;
                }
                self.changed_rows += usize::from(changed);
            } else {
                self.new_row(patch, scope, pos.err().ok_or_else(bad)?)?;
            }
        }
        Ok(())
    }
    fn new_row(
        &mut self,
        patch: &RowPatch,
        scope: Option<u128>,
        pos: usize,
    ) -> Result<(), ObjectError> {
        let mut body = format!(
            "<rowsItem>{}<index>{}</index>{}<row>",
            self.sp.line(2),
            patch.row,
            self.sp.line(2)
        );
        if let Some(id) = scope {
            write!(
                body,
                "{}<columnsID>{}</columnsID>",
                self.sp.line(3),
                self.scope_name(id)?
            )
            .map_err(|_| bad())?;
        }
        if let Some(format) = patch.format_index {
            write!(
                body,
                "{}<formatIndex>{format}</formatIndex>",
                self.sp.line(3)
            )
            .map_err(|_| bad())?;
        }
        write!(
            body,
            "{}<empty>true</empty>{}</row>{}</rowsItem>",
            self.sp.line(3),
            self.sp.line(2),
            self.sp.line(1)
        )
        .map_err(|_| bad())?;
        let next = self.row_nodes.get(pos).map(|(_, n)| *n);
        let last = self
            .row_nodes
            .last()
            .map(|(_, n)| *n)
            .or_else(|| children(self.root, SPREADSHEET, "columns").last())
            .ok_or_else(unsupported)?;
        queue_insert(
            &mut self.inserts,
            next.map_or_else(|| last.range().end, |n| n.range().start),
            &body,
            self.sp.line(1),
            next.is_some(),
        );
        self.changed_rows += 1;
        Ok(())
    }
    fn validate_cells(&self) -> Result<(), ObjectError> {
        let resized: BTreeSet<_> = self
            .sets
            .iter()
            .filter_map(|(scope, (_, old))| {
                (self.sizes.get(scope).is_some_and(|size| size < old)).then_some(*scope)
            })
            .collect();
        if resized.is_empty() && self.changed_scopes.is_empty() {
            return Ok(());
        }
        for (r, entry) in &self.row_nodes {
            let row = required(*entry, SPREADSHEET, "row")?;
            let old = column_scope(row, "columnsID")?;
            if !resized.contains(&old) && !self.changed_scopes.contains_key(r) {
                continue;
            }
            let scope = self.changed_scopes.get(r).copied().unwrap_or(old);
            let size = *self.sizes.get(&scope).ok_or_else(unsupported)?;
            let mut previous: Option<u32> = None;
            for cell in children(row, SPREADSHEET, "c") {
                let column = match (index(cell, "i")?, previous) {
                    (Some(value), _) => value,
                    (None, Some(prior)) => prior.checked_add(1).ok_or_else(unsupported)?,
                    (None, None) => 0,
                };
                if column >= size || previous.is_some_and(|p| column <= p) {
                    return Err(bad());
                }
                previous = Some(column);
            }
        }
        Ok(())
    }
}
pub(super) fn supports_layout(root: Node<'_, '_>) -> bool {
    super::insert::supports_layout(root)
        && children(root, SPREADSHEET, "columns")
            .any(|set| column_scope(set, "id").ok() == Some(None))
        && children(root, SPREADSHEET, "format").next().is_some()
}

fn geometry_plan(
    bytes: &[u8],
    snapshot: &str,
    request: &GeometryRequest,
) -> Result<StructurePlan<GeometryReceipt>, ObjectError> {
    if request.rows.len() > 512
        || request.column_sets.len() > 32
        || request
            .column_sets
            .iter()
            .map(|s| s.columns.len())
            .sum::<usize>()
            > 4096
        || request.rows.is_empty()
            && request.column_sets.is_empty()
            && request.default_format.is_none()
    {
        return Err(bad());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let root = doc.root_element();
    let mut planner = GeometryPlanner::new(root, text)?;
    let default_changed = if let Some(value) = request.default_format {
        if value == 0 {
            return Err(bad());
        }
        validate_format(value, &planner.formats)?;
        let before = children(root, SPREADSHEET, "height").next();
        planner.set_field(root, "defaultFormatIndex", &value.to_string(), 1, before)?
    } else {
        false
    };
    planner.patch_columns(request, snapshot)?;
    planner.patch_rows(request)?;
    planner.validate_cells()?;
    let receipt = GeometryReceipt {
        column_set_ids: planner.created,
        changed_column_records: planner.changed_column_records,
        changed_rows: planner.changed_rows,
        default_changed,
    };
    planner
        .edits
        .extend(planner.inserts.into_iter().map(|(at, body)| (at..at, body)));
    let next = if planner.edits.is_empty() {
        None
    } else {
        Some(apply_byte_edits(bytes, planner.edits, MAX_GEOMETRY_BYTES)?)
    };
    Ok(StructurePlan { next, receipt })
}
impl ProjectSession {
    /// Configure sparse row formats and independent native column sets using exact reviewed writes.
    /// # Errors
    /// Rejects stale/protected or unsupported layouts and out-of-bounds/duplicate records.
    pub fn configure_spreadsheet_geometry(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &GeometryRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetGeometryEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-geometry",
            snapshot,
            request,
            output,
            |bytes| geometry_plan(bytes, snapshot, request),
        )?;
        Ok(SpreadsheetGeometryEdit {
            snapshot: result.snapshot,
            output_snapshot: result.output_snapshot,
            result_snapshot: result.result_snapshot,
            changed: result.changed,
            paths: result.paths,
            geometry: result.receipt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BLANK: &str = concat!(
        "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\">",
        "<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
        "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>",
        "<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows>",
        "<format><width>80</width></format><format><height>20</height></format><format><width>30</width></format></document>"
    );
    fn req(value: serde_json::Value) -> GeometryRequest {
        serde_json::from_value(value).unwrap()
    }
    fn example() -> GeometryRequest {
        req(serde_json::json!({
            "defaultFormat":1,"columnSets":[
              {"target":"main","columns":[{"index":1,"formatIndex":1},{"index":0,"formatIndex":3}]},
              {"target":{"create":"small"},"size":3,"columns":[{"index":0,"formatIndex":3},{"index":4,"formatIndex":1}]}],
            "rows":[{"row":0,"formatIndex":2},{"row":4,"formatIndex":2,"scope":{"key":"small"}},{"row":5,"scope":{"key":"small"}}]
        }))
    }
    #[test]
    fn geometry_builds_scopes_and_empty_rows_preserves_records_past_declared_size() {
        let request = example();
        let result = geometry_plan(BLANK.as_bytes(), "snapshot", &request).unwrap();
        let id = result.receipt.column_set_ids["small"].clone();
        let output = result.next.unwrap();
        let xml = std::str::from_utf8(&output).unwrap();
        assert!(xml.contains(&format!("<id>{id}</id><size>3</size>")));
        assert!(xml.contains("<index>4</index><column><formatIndex>1</formatIndex></column>"));
        assert!(xml.contains(&format!("<index>4</index><row><columnsID>{id}</columnsID><formatIndex>2</formatIndex><empty>true</empty>")));
        assert!(
            xml.contains("<index>0</index><row><formatIndex>2</formatIndex><empty>true</empty>")
        );
        assert_eq!(
            geometry_plan(BLANK.as_bytes(), "snapshot", &request)
                .unwrap()
                .next,
            Some(output.clone())
        );
        let read = spreadsheet_xml(xml).unwrap();
        let root = read.root_element();
        let sets = children(root, SPREADSHEET, "columns").collect::<Vec<_>>();
        assert_eq!(sets.len(), 2);
        assert_eq!(
            super::super::ColumnFormats::read(sets[1])
                .unwrap()
                .columns
                .get(&4),
            Some(&Some(1))
        );
    }
    #[test]
    fn geometry_refuses_conflicting_or_orphaning_changes() {
        let source = BLANK.replace("<empty>true</empty>", "<c><i>7</i><c><f>3</f></c></c>");
        let shrink = req(
            serde_json::json!({"columnSets":[{"target":"main","size":7,"columns":[]}],"rows":[]}),
        );
        assert!(geometry_plan(source.as_bytes(), "snapshot", &shrink).is_err());
        let assign = req(
            serde_json::json!({"columnSets":[{"target":{"create":"small"},"size":3,"columns":[]}],"rows":[{"row":0,"scope":{"key":"small"}}]}),
        );
        assert!(geometry_plan(source.as_bytes(), "snapshot", &assign).is_err());
        let with_merge = BLANK.replace(
            "<templateMode>",
            "<merge><r>0</r><c>0</c><w>2</w></merge><templateMode>",
        );
        assert!(geometry_plan(with_merge.as_bytes(), "snapshot", &assign).is_err());
        let duplicate = req(serde_json::json!({"columnSets":[],"rows":[{"row":0},{"row":0}]}));
        assert!(geometry_plan(BLANK.as_bytes(), "snapshot", &duplicate).is_err());
    }
}
