//! Typed named areas and lossless rectangular merges for native `SpreadsheetDocument`.
use super::structure::{Spelling, StructurePlan, apply_byte_edits, queue_insert};
use super::{
    EditError, Node, ObjectError, ObjectId, PathBuf, ProjectSession, SPREADSHEET, children,
    column_scope, column_set_id, escape, index, indexed, invalid, merges, required, scalar,
    spreadsheet_xml, unsupported,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    ops::Range,
};

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const MAX_PLAN_BYTES: usize = 256 * 1024;
const MAX_REGION_CHECKS: usize = 1_000_000;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rect {
    pub row: u32,
    pub column: u32,
    pub end_row: u32,
    pub end_column: u32,
}
impl Rect {
    const fn valid(self, row_count: u32) -> bool {
        self.row <= self.end_row
            && self.end_row < row_count
            && self.column <= self.end_column
            && self.end_column < 4096
            && (self.row != self.end_row || self.column != self.end_column)
    }
    const fn intersects(self, other: Self) -> bool {
        self.row <= other.end_row
            && other.row <= self.end_row
            && self.column <= other.end_column
            && other.column <= self.end_column
    }
    fn contains(self, row: u32, col: u32) -> bool {
        (self.row..=self.end_row).contains(&row) && (self.column..=self.end_column).contains(&col)
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum AreaKind {
    Rows,
    Columns,
    Rectangle,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AreaSpec {
    pub name: String,
    pub kind: AreaKind,
    pub begin_row: i32,
    pub end_row: i32,
    pub begin_column: i32,
    pub end_column: i32,
    pub columns_id: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegionsRequest {
    pub areas: Vec<AreaSpec>,
    pub merges: Vec<Rect>,
    pub remove_areas: Vec<String>,
    pub unmerge: Vec<Rect>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionsReceipt {
    pub added_areas: usize,
    pub removed_areas: usize,
    pub merged: usize,
    pub unmerged: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetRegionsEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub regions: RegionsReceipt,
}

const fn bad() -> ObjectError {
    invalid("regions", "invalid_spreadsheet_region")
}
fn name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 128
        && chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}
#[derive(Clone, Copy)]
struct RowInfo<'a, 'input> {
    scope: Option<u128>,
    node: Node<'a, 'input>,
}
struct RegionPlanner<'a, 'input> {
    root: Node<'a, 'input>,
    sp: Spelling,
    rows: BTreeMap<u32, RowInfo<'a, 'input>>,
    sizes: BTreeMap<Option<u128>, u32>,
    row_count: u32,
    check_budget: usize,
    inserts: BTreeMap<usize, String>,
    edits: Vec<(Range<usize>, String)>,
}
impl<'a, 'input> RegionPlanner<'a, 'input> {
    fn new(root: Node<'a, 'input>, text: &str) -> Result<Self, ObjectError> {
        if !super::insert::supports_layout(root)
            || root.lookup_namespace_uri(Some("xsi")) != Some(XSI)
        {
            return Err(unsupported());
        }
        let row_count = index(root, "height")?
            .unwrap_or(0)
            .max(index(root, "vgRows")?.unwrap_or(0));
        if row_count > 100_000 {
            return Err(unsupported());
        }
        let mut sizes = BTreeMap::new();
        for set in children(root, SPREADSHEET, "columns") {
            let size = index(set, "size")?.ok_or_else(unsupported)?;
            if !(1..=4096).contains(&size) || sizes.insert(column_scope(set, "id")?, size).is_some()
            {
                return Err(unsupported());
            }
        }
        if !sizes.contains_key(&None) || sizes.len() > 4096 {
            return Err(unsupported());
        }
        let mut rows = BTreeMap::new();
        for (i, entry) in indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)? {
            let node = required(entry, SPREADSHEET, "row")?;
            let scope = column_scope(node, "columnsID")?;
            if i >= row_count || !sizes.contains_key(&scope) {
                return Err(unsupported());
            }
            rows.insert(i, RowInfo { scope, node });
        }
        Ok(Self {
            root,
            sp: Spelling::for_root(text, root),
            rows,
            sizes,
            row_count,
            check_budget: MAX_REGION_CHECKS,
            inserts: BTreeMap::new(),
            edits: Vec::new(),
        })
    }
    fn budget(&mut self, n: usize) -> Result<(), ObjectError> {
        self.check_budget = self.check_budget.checked_sub(n).ok_or_else(bad)?;
        Ok(())
    }
    fn scope(&self, row: u32) -> Option<u128> {
        self.rows.get(&row).and_then(|r| r.scope)
    }
    fn width(&self, scope: Option<u128>) -> Result<u32, ObjectError> {
        self.sizes.get(&scope).copied().ok_or_else(unsupported)
    }
    fn range_rows(&mut self, start: u32, end: u32) -> Result<(), ObjectError> {
        if end < start || end >= self.row_count {
            return Err(bad());
        }
        self.budget((end - start + 1) as usize)
    }
    fn validate_area(&mut self, a: &AreaSpec) -> Result<(), ObjectError> {
        if !name_ok(&a.name) {
            return Err(bad());
        }
        let scope = a.columns_id.as_deref().map(column_set_id).transpose()?;
        let size = self.width(scope)?;
        let rows = match a.kind {
            AreaKind::Rows | AreaKind::Rectangle => {
                let start = u32::try_from(a.begin_row).map_err(|_| bad())?;
                let end = u32::try_from(a.end_row).map_err(|_| bad())?;
                self.range_rows(start, end)?;
                Some((start, end))
            }
            AreaKind::Columns => {
                if a.begin_row != -1 || a.end_row != -1 {
                    return Err(bad());
                }
                None
            }
        };
        let columns = match a.kind {
            AreaKind::Columns | AreaKind::Rectangle => {
                let start = u32::try_from(a.begin_column).map_err(|_| bad())?;
                let end = u32::try_from(a.end_column).map_err(|_| bad())?;
                if end < start || end >= size {
                    return Err(bad());
                }
                Some(end)
            }
            AreaKind::Rows => {
                if a.begin_column != -1 || a.end_column != -1 {
                    return Err(bad());
                }
                None
            }
        };
        if let Some((start, end)) = rows {
            for row in start..=end {
                let actual = self.scope(row);
                if scope.is_some() && actual != scope {
                    // Designer permits a scoped area over unmaterialized or plain empty main
                    // rows (the native BSP stamp spans three such rows). Never cross an
                    // actually different formatted or populated layout.
                    if actual.is_some()
                        || self.rows.get(&row).is_some_and(|info| {
                            children(info.node, SPREADSHEET, "c").next().is_some()
                                || !index(info.node, "formatIndex").is_ok_and(|v| v.is_none())
                        })
                    {
                        return Err(bad());
                    }
                }
                if columns
                    .is_some_and(|col| self.width(scope.or(actual)).is_ok_and(|size| col >= size))
                {
                    return Err(bad());
                }
            }
        }
        Ok(())
    }
    fn area_body(&self, a: &AreaSpec) -> Result<String, ObjectError> {
        let sp = &self.sp;
        let mut body = format!(
            "<namedItem xsi:type=\"NamedItemCells\">{}<name>{}</name>{}<area>{}<type>{:?}</type>{}<beginRow>{}</beginRow>{}<endRow>{}</endRow>{}<beginColumn>{}</beginColumn>{}<endColumn>{}</endColumn>",
            sp.line(2),
            escape(&a.name)?,
            sp.line(2),
            sp.line(3),
            a.kind,
            sp.line(3),
            a.begin_row,
            sp.line(3),
            a.end_row,
            sp.line(3),
            a.begin_column,
            sp.line(3),
            a.end_column
        );
        if let Some(scope) = &a.columns_id {
            write!(
                body,
                "{}<columnsID>{}</columnsID>",
                sp.line(3),
                escape(scope)?
            )
            .map_err(|_| bad())?;
        }
        write!(body, "{}</area>{}</namedItem>", sp.line(2), sp.line(1)).map_err(|_| bad())?;
        Ok(body)
    }
    fn prepare_areas(&mut self, request: &RegionsRequest) -> Result<(), ObjectError> {
        if request.areas.is_empty() && request.remove_areas.is_empty() {
            return Ok(());
        }
        let mut names = BTreeMap::new();
        for item in children(self.root, SPREADSHEET, "namedItem") {
            let name = scalar(item, "name")?.ok_or_else(unsupported)?;
            if names.insert(name.to_lowercase(), (name, item)).is_some() {
                return Err(unsupported());
            }
        }
        let mut removed = BTreeSet::new();
        for name in &request.remove_areas {
            let k = name.to_lowercase();
            let (exact, item) = *names.get(&k).ok_or_else(bad)?;
            if exact != name
                || !removed.insert(k)
                || item.attribute((XSI, "type")) != Some("NamedItemCells")
                || scalar(item, "drawingID")?.is_some()
            {
                return Err(bad());
            }
            required(item, SPREADSHEET, "area")?;
            self.edits.push((item.range(), String::new()));
        }
        let mut added = BTreeSet::new();
        for a in &request.areas {
            self.validate_area(a)?;
            let k = a.name.to_lowercase();
            if names.contains_key(&k) || !added.insert(k) {
                return Err(bad());
            }
            let body = self.area_body(a)?;
            if let Some(last) = children(self.root, SPREADSHEET, "namedItem").last() {
                queue_insert(
                    &mut self.inserts,
                    last.range().end,
                    &body,
                    self.sp.line(1),
                    false,
                );
            } else {
                let last = children(self.root, SPREADSHEET, "merge")
                    .last()
                    .or_else(|| children(self.root, SPREADSHEET, "vgRows").next())
                    .or_else(|| children(self.root, SPREADSHEET, "height").next())
                    .ok_or_else(unsupported)?;
                queue_insert(
                    &mut self.inserts,
                    last.range().end,
                    &body,
                    self.sp.line(1),
                    false,
                );
            }
        }
        Ok(())
    }
    fn validate_rect(&mut self, rect: Rect) -> Result<(), ObjectError> {
        if !rect.valid(self.row_count) {
            return Err(bad());
        }
        self.range_rows(rect.row, rect.end_row)?;
        let scope = self.scope(rect.row);
        if rect.end_column >= self.width(scope)? {
            return Err(bad());
        }
        for r in rect.row..=rect.end_row {
            if self.scope(r) != scope {
                return Err(bad());
            }
            if let Some(info) = self.rows.get(&r).copied() {
                // Covered native f-only cells are intentionally retained; never lose data or opaque content.
                let entries = indexed(children(info.node, SPREADSHEET, "c"), "i", true)?;
                self.budget(entries.len())?;
                for (c, wrapper) in entries {
                    if !rect.contains(r, c) || (r, c) == (rect.row, rect.column) {
                        continue;
                    }
                    let cell = required(wrapper, SPREADSHEET, "c")?;
                    if cell.attributes().len() != 0
                        || wrapper.attributes().len() != 0
                        || cell
                            .children()
                            .filter(Node::is_text)
                            .any(|n| n.text().is_some_and(|t| !t.trim().is_empty()))
                        || cell
                            .children()
                            .filter(Node::is_element)
                            .any(|n| !n.has_tag_name((SPREADSHEET, "f")))
                        || wrapper.children().filter(Node::is_element).any(|n| {
                            !n.has_tag_name((SPREADSHEET, "i"))
                                && !n.has_tag_name((SPREADSHEET, "c"))
                        })
                    {
                        return Err(bad());
                    }
                    index(cell, "f")?;
                }
            }
        }
        Ok(())
    }
    fn merge_body(&self, rect: Rect) -> Result<String, ObjectError> {
        let sp = &self.sp;
        let mut body = format!(
            "<merge>{}<r>{}</r>{}<c>{}</c>",
            sp.line(2),
            rect.row,
            sp.line(2),
            rect.column
        );
        if rect.end_row != rect.row {
            write!(body, "{}<h>{}</h>", sp.line(2), rect.end_row - rect.row).map_err(|_| bad())?;
        }
        if rect.end_column != rect.column {
            write!(
                body,
                "{}<w>{}</w>",
                sp.line(2),
                rect.end_column - rect.column
            )
            .map_err(|_| bad())?;
        }
        write!(body, "{}</merge>", sp.line(1)).map_err(|_| bad())?;
        Ok(body)
    }
    fn prepare_merges(&mut self, request: &RegionsRequest) -> Result<(), ObjectError> {
        if request.merges.is_empty() && request.unmerge.is_empty() {
            return Ok(());
        }
        // Existing scoped merges are conservatively closed by the same native reader.
        let old = merges(self.root)?;
        let mut existing = BTreeMap::new();
        for (rect, node) in old
            .into_iter()
            .zip(children(self.root, SPREADSHEET, "merge"))
        {
            let rect = Rect {
                row: rect.row,
                column: rect.column,
                end_row: rect.end_row,
                end_column: rect.end_column,
            };
            if existing.insert(rect, node).is_some() {
                return Err(unsupported());
            }
        }
        let mut removed = BTreeSet::new();
        for rect in &request.unmerge {
            let node = existing.get(rect).ok_or_else(bad)?;
            if !removed.insert(*rect) {
                return Err(bad());
            }
            self.edits.push((node.range(), String::new()));
        }
        let mut kept: Vec<_> = existing
            .keys()
            .filter(|r| !removed.contains(r))
            .copied()
            .collect();
        for rect in &request.merges {
            if removed.contains(rect) {
                return Err(bad());
            }
            self.validate_rect(*rect)?;
            self.budget(kept.len())?;
            if kept.iter().any(|other| rect.intersects(*other)) {
                return Err(bad());
            }
            kept.push(*rect);
            let body = self.merge_body(*rect)?;
            if let Some(last) = children(self.root, SPREADSHEET, "merge").last() {
                queue_insert(
                    &mut self.inserts,
                    last.range().end,
                    &body,
                    self.sp.line(1),
                    false,
                );
            } else {
                let last = children(self.root, SPREADSHEET, "vgRows")
                    .next()
                    .or_else(|| children(self.root, SPREADSHEET, "height").next())
                    .ok_or_else(unsupported)?;
                queue_insert(
                    &mut self.inserts,
                    last.range().end,
                    &body,
                    self.sp.line(1),
                    false,
                );
            }
        }
        Ok(())
    }
}
pub(super) fn supports_layout(root: Node<'_, '_>) -> bool {
    super::geometry::supports_layout(root) && root.lookup_namespace_uri(Some("xsi")) == Some(XSI)
}

fn regions_plan(
    bytes: &[u8],
    request: &RegionsRequest,
) -> Result<StructurePlan<RegionsReceipt>, ObjectError> {
    let count = request.areas.len()
        + request.merges.len()
        + request.remove_areas.len()
        + request.unmerge.len();
    if count == 0 || count > 512 {
        return Err(bad());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let root = doc.root_element();
    let mut planner = RegionPlanner::new(root, text)?;
    planner.prepare_merges(request)?;
    planner.prepare_areas(request)?;
    let receipt = RegionsReceipt {
        added_areas: request.areas.len(),
        removed_areas: request.remove_areas.len(),
        merged: request.merges.len(),
        unmerged: request.unmerge.len(),
    };
    planner
        .edits
        .extend(planner.inserts.into_iter().map(|(at, body)| (at..at, body)));
    let next = Some(apply_byte_edits(bytes, planner.edits, MAX_PLAN_BYTES)?);
    Ok(StructurePlan { next, receipt })
}
impl ProjectSession {
    /// Add or remove named areas and lossless native merges using reviewed writes.
    /// # Errors
    /// Rejects stale snapshots, scope conflicts, overlap, unsupported layouts or covered data.
    pub fn edit_spreadsheet_regions(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &RegionsRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetRegionsEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-regions",
            snapshot,
            request,
            output,
            |bytes| regions_plan(bytes, request),
        )?;
        Ok(SpreadsheetRegionsEdit {
            snapshot: result.snapshot,
            output_snapshot: result.output_snapshot,
            result_snapshot: result.result_snapshot,
            changed: result.changed,
            paths: result.paths,
            regions: result.receipt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: &str = concat!(
        "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
        "<languageSettings><currentLanguage>ru</currentLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
        "<columns><size>8</size></columns>",
        "<columns><id>12345678-1234-1234-1234-123456789abc</id><size>4</size></columns>",
        "<rowsItem><index>0</index><row><c><i>0</i><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Anchor</v8:content></v8:item></tl></c></c><c><i>1</i><c><f>2</f></c></c></row></rowsItem>",
        "<rowsItem><index>2</index><row><columnsID>12345678-1234-1234-1234-123456789abc</columnsID><empty>true</empty></row></rowsItem>",
        "<rowsItem><index>3</index><row><columnsID>12345678-1234-1234-1234-123456789abc</columnsID><empty>true</empty></row></rowsItem>",
        "<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows>",
        "<format><width>72</width></format><format><width>30</width></format></document>"
    );
    fn request(value: serde_json::Value) -> RegionsRequest {
        serde_json::from_value(value).unwrap()
    }
    #[test]
    fn regions_build_native_areas_and_merges_without_removing_covered_formats() {
        let op = request(serde_json::json!({
           "areas":[{"name":"Шапка","kind":"Rows","beginRow":0,"endRow":1,"beginColumn":-1,"endColumn":-1},
            {"name":"Данные","kind":"Columns","beginRow":-1,"endRow":-1,"beginColumn":0,"endColumn":2,"columnsId":"12345678-1234-1234-1234-123456789abc"}],
           "merges":[{"row":0,"column":0,"endRow":0,"endColumn":1},{"row":2,"column":0,"endRow":3,"endColumn":2}],"removeAreas":[],"unmerge":[]
        }));
        let result = regions_plan(BASE.as_bytes(), &op).unwrap();
        let output = result.next.unwrap();
        let text = std::str::from_utf8(&output).unwrap();
        assert!(text.contains("<vgRows>10</vgRows><merge>"));
        assert!(text.contains("<namedItem xsi:type=\"NamedItemCells\">"));
        assert!(text.contains("<c><i>1</i><c><f>2</f></c></c>"));
        let inverse = request(
            serde_json::json!({"areas":[],"merges":[],"removeAreas":["Шапка","Данные"],"unmerge":op.merges}),
        );
        let back = regions_plan(&output, &inverse).unwrap().next.unwrap();
        assert_eq!(back.bytes, BASE.as_bytes());
    }
    #[test]
    fn scoped_rectangle_can_extend_through_unmaterialized_rows() {
        let op = request(
            serde_json::json!({"areas":[{"name":"Штамп","kind":"Rectangle","beginRow":2,"endRow":5,"beginColumn":0,"endColumn":2,"columnsId":"12345678-1234-1234-1234-123456789abc"}],"merges":[],"removeAreas":[],"unmerge":[]}),
        );
        assert!(regions_plan(BASE.as_bytes(), &op).is_ok());
        let bad = request(
            serde_json::json!({"areas":[{"name":"Штамп","kind":"Rectangle","beginRow":0,"endRow":5,"beginColumn":0,"endColumn":2,"columnsId":"12345678-1234-1234-1234-123456789abc"}],"merges":[],"removeAreas":[],"unmerge":[]}),
        );
        assert!(regions_plan(BASE.as_bytes(), &bad).is_err());
    }

    #[test]
    fn regions_reject_data_loss_cross_scope_overlap_and_duplicate_names() {
        let with_data = BASE.replace(
            "<c><f>2</f></c>",
            "<c><f>2</f><parameter>Value</parameter></c>",
        );
        let op = request(
            serde_json::json!({"areas":[],"merges":[{"row":0,"column":0,"endRow":0,"endColumn":1}],"removeAreas":[],"unmerge":[]}),
        );
        assert!(regions_plan(with_data.as_bytes(), &op).is_err());
        let cross = request(
            serde_json::json!({"areas":[],"merges":[{"row":1,"column":0,"endRow":2,"endColumn":1}],"removeAreas":[],"unmerge":[]}),
        );
        assert!(regions_plan(BASE.as_bytes(), &cross).is_err());
        let overlap = request(
            serde_json::json!({"areas":[],"merges":[{"row":0,"column":0,"endRow":0,"endColumn":2},{"row":0,"column":1,"endRow":0,"endColumn":3}],"removeAreas":[],"unmerge":[]}),
        );
        assert!(regions_plan(BASE.as_bytes(), &overlap).is_err());
        let duplicate = request(
            serde_json::json!({"areas":[{"name":"Шапка","kind":"Rows","beginRow":0,"endRow":1,"beginColumn":-1,"endColumn":-1},{"name":"ШАПКА","kind":"Rows","beginRow":2,"endRow":3,"beginColumn":-1,"endColumn":-1}],"merges":[],"removeAreas":[],"unmerge":[]}),
        );
        assert!(regions_plan(BASE.as_bytes(), &duplicate).is_err());
    }
}
