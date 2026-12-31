//! Typed creation of native text-parameter and picture drawings.
use super::structure::{Spelling, StructurePlan, apply_byte_edits, queue_insert};
use super::{
    EditError, Node, ObjectError, ObjectId, PathBuf, ProjectSession, SPREADSHEET, children,
    column_scope, column_set_id, escape, index, indexed, invalid, required, scalar, snapshot_bytes,
    spreadsheet_xml, unsupported,
};
use crate::project::metadata_workspace::common_picture::validate_png;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

const MAX_PNG_BYTES: usize = 512 * 1024;
const MAX_PICTURE_BYTES: usize = MAX_PNG_BYTES / 3 * 4 + 8;
const MAX_DRAWING_XML: usize = 1024 * 1024;
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XS: &str = "http://www.w3.org/2001/XMLSchema";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PictureSpec {
    Empty,
    Png { base64: String },
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NamedPicture {
    pub key: String,
    pub spec: PictureSpec,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum PictureRef {
    Existing(u32),
    Key(String),
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DrawingKind {
    Picture,
    Text,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum PictureSize {
    Proportionally,
    Stretch,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DrawingSpec {
    pub key: String,
    pub kind: DrawingKind,
    pub format_index: u32,
    pub begin_row: u32,
    pub begin_row_offset: i32,
    pub end_row: u32,
    pub end_row_offset: i32,
    pub begin_column: u32,
    pub begin_column_offset: i32,
    pub end_column: u32,
    pub end_column_offset: i32,
    pub columns_id: Option<String>,
    pub auto_size: bool,
    pub picture_size: PictureSize,
    pub z_order: Option<u32>,
    pub picture: Option<PictureRef>,
    pub parameter: Option<String>,
    pub detail_parameter: Option<String>,
    pub names: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DrawingBookRequest {
    pub pictures: Vec<NamedPicture>,
    pub drawings: Vec<DrawingSpec>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawingReceipt {
    pub picture_ids: BTreeMap<String, u32>,
    pub drawing_ids: BTreeMap<String, u32>,
    pub added_pictures: usize,
    pub added_drawings: usize,
    pub added_names: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetDrawingEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub drawings: DrawingReceipt,
}

const fn bad() -> ObjectError {
    invalid("drawings", "invalid_spreadsheet_drawing")
}
fn key_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn identifier(s: &str) -> bool {
    let mut c = s.chars();
    s.len() <= 128
        && c.next().is_some_and(|ch| ch == '_' || ch.is_alphabetic())
        && c.all(|ch| ch == '_' || ch.is_alphanumeric())
}
fn bounded_png(s: &str) -> Result<Vec<u8>, ObjectError> {
    if s.len() > MAX_PICTURE_BYTES {
        return Err(bad());
    }
    let bytes = STANDARD.decode(s).map_err(|_| bad())?;
    if bytes.len() > MAX_PNG_BYTES {
        return Err(bad());
    }
    validate_png(&bytes)?;
    Ok(bytes)
}
type PicIdentity = Option<String>; // None = explicit empty picture, Some = verified SHA.
fn existing_picture(node: Node<'_, '_>) -> Option<PicIdentity> {
    if node.attribute("ref").is_some() || node.children().any(|n| n.is_element()) {
        return None;
    }
    let text = node.text().unwrap_or("");
    if text.trim().is_empty() && node.attributes().len() == 0 {
        return Some(None);
    }
    if node.attributes().len() != 1
        || node.attribute("t") != Some("false")
        || text.len() > MAX_PICTURE_BYTES + 4096
    {
        return None;
    }
    let compact = text
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect::<String>();
    let Ok(bytes) = bounded_png(&compact) else {
        return None;
    };
    Some(Some(snapshot_bytes(&bytes)))
}

struct DrawingPlanner<'a, 'input> {
    root: Node<'a, 'input>,
    sp: Spelling,
    row_count: u32,
    sizes: BTreeMap<Option<u128>, u32>,
    rows: BTreeMap<u32, Option<u128>>,
    formats: Vec<Node<'a, 'input>>,
    pictures: BTreeMap<u32, Option<PicIdentity>>,
    picture_keys: BTreeMap<String, u32>,
    drawing_ids: BTreeSet<u32>,
    z_orders: BTreeSet<u32>,
    names: BTreeSet<String>,
    drawing_keys: BTreeMap<String, u32>,
    inserts: BTreeMap<usize, String>,
    added_pictures: usize,
    added_drawings: usize,
    added_names: usize,
}
impl<'a, 'input> DrawingPlanner<'a, 'input> {
    fn new(root: Node<'a, 'input>, text: &str) -> Result<Self, ObjectError> {
        if !super::insert::supports_layout(root)
            || root.lookup_namespace_uri(Some("xsi")) != Some(XSI)
            || root.lookup_namespace_uri(Some("xs")) != Some(XS)
        {
            return Err(unsupported());
        }
        let row_count = index(root, "height")?
            .unwrap_or(0)
            .max(index(root, "vgRows")?.unwrap_or(0));
        let mut sizes = BTreeMap::new();
        for set in children(root, SPREADSHEET, "columns") {
            let size = index(set, "size")?.ok_or_else(unsupported)?;
            if !(1..=4096).contains(&size) || sizes.insert(column_scope(set, "id")?, size).is_some()
            {
                return Err(unsupported());
            }
        }
        if !sizes.contains_key(&None) || row_count > 100_000 {
            return Err(unsupported());
        }
        let rows = indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)?
            .into_iter()
            .map(|(i, entry)| {
                let row = required(entry, SPREADSHEET, "row")?;
                let scope = column_scope(row, "columnsID")?;
                if !sizes.contains_key(&scope) {
                    return Err(unsupported());
                }
                Ok((i, scope))
            })
            .collect::<Result<BTreeMap<_, _>, ObjectError>>()?;
        let formats = children(root, SPREADSHEET, "format").collect::<Vec<_>>();
        let mut pictures = BTreeMap::new();
        for item in children(root, SPREADSHEET, "picture") {
            let i = index(item, "index")?
                .ok_or_else(unsupported)?
                .checked_add(1)
                .ok_or_else(unsupported)?;
            let content = required(item, SPREADSHEET, "picture")?;
            if pictures.insert(i, existing_picture(content)).is_some() {
                return Err(unsupported());
            }
        }
        let mut drawing_ids = BTreeSet::new();
        let mut z_orders = BTreeSet::new();
        for drawing in children(root, SPREADSHEET, "drawing") {
            let id = index(drawing, "id")?.ok_or_else(unsupported)?;
            let z = index(drawing, "zOrder")?.ok_or_else(unsupported)?;
            if !drawing_ids.insert(id)
                || !z_orders.insert(z)
                || index(drawing, "pictureIndex")?.is_some_and(|i| !pictures.contains_key(&i))
            {
                return Err(unsupported());
            }
        }
        let mut names = BTreeSet::new();
        for name in children(root, SPREADSHEET, "namedItem") {
            let value = scalar(name, "name")?.ok_or_else(unsupported)?;
            if !names.insert(value.to_lowercase()) {
                return Err(unsupported());
            }
            if index(name, "drawingID")?.is_some_and(|i| !drawing_ids.contains(&i)) {
                return Err(unsupported());
            }
        }
        if formats.len() > 50_000
            || pictures.len() > 20_000
            || drawing_ids.len() > 20_000
            || names.len() > 50_000
        {
            return Err(unsupported());
        }
        Ok(Self {
            root,
            sp: Spelling::for_root(text, root),
            row_count,
            sizes,
            rows,
            formats,
            pictures,
            picture_keys: BTreeMap::new(),
            drawing_ids,
            z_orders,
            names,
            drawing_keys: BTreeMap::new(),
            inserts: BTreeMap::new(),
            added_pictures: 0,
            added_drawings: 0,
            added_names: 0,
        })
    }
    fn add_pictures(&mut self, request: &DrawingBookRequest) -> Result<(), ObjectError> {
        let mut bytes_total = 0_usize;
        for p in &request.pictures {
            if !key_ok(&p.key) || self.picture_keys.contains_key(&p.key) {
                return Err(bad());
            }
            let (identity, inner) = match &p.spec {
                PictureSpec::Empty => (None, String::from("<picture/>")),
                PictureSpec::Png { base64 } => {
                    let bytes = bounded_png(base64)?;
                    bytes_total = bytes_total.saturating_add(bytes.len());
                    if bytes_total > MAX_PNG_BYTES {
                        return Err(bad());
                    }
                    (
                        Some(snapshot_bytes(&bytes)),
                        format!("<picture t=\"false\">{}</picture>", STANDARD.encode(bytes)),
                    )
                }
            };
            if let Some((id, _)) = self
                .pictures
                .iter()
                .find(|(_, v)| v.as_ref() == Some(&identity))
            {
                self.picture_keys.insert(p.key.clone(), *id);
                continue;
            }
            let id = self
                .pictures
                .last_key_value()
                .map_or(0, |(i, _)| *i)
                .checked_add(1)
                .ok_or_else(bad)?;
            if id > 20_000 {
                return Err(bad());
            }
            let body = format!(
                "<picture>{}<index>{}</index>{}{inner}{}</picture>",
                self.sp.line(2),
                id - 1,
                self.sp.line(2),
                self.sp.line(1)
            );
            let after = children(self.root, SPREADSHEET, "picture")
                .last()
                .or_else(|| children(self.root, SPREADSHEET, "format").last())
                .ok_or_else(unsupported)?;
            queue_insert(
                &mut self.inserts,
                after.range().end,
                &body,
                self.sp.line(1),
                false,
            );
            self.pictures.insert(id, Some(identity));
            self.picture_keys.insert(p.key.clone(), id);
            self.added_pictures += 1;
        }
        Ok(())
    }
    fn picture_id(&self, p: &PictureRef) -> Result<u32, ObjectError> {
        let id = match p {
            PictureRef::Existing(id) => *id,
            PictureRef::Key(key) => *self.picture_keys.get(key).ok_or_else(bad)?,
        };
        if !self.pictures.get(&id).is_some_and(Option::is_some) {
            return Err(bad());
        }
        Ok(id)
    }
    fn validate_drawing(&self, d: &DrawingSpec) -> Result<(), ObjectError> {
        if !key_ok(&d.key)
            || self.drawing_keys.contains_key(&d.key)
            || d.auto_size
            || d.names.len() > 8
            || d.begin_row >= self.row_count
            || d.end_row >= self.row_count
            || (d.end_row, d.end_row_offset) <= (d.begin_row, d.begin_row_offset)
            || (d.end_column, d.end_column_offset) <= (d.begin_column, d.begin_column_offset)
            || [
                d.begin_row_offset,
                d.end_row_offset,
                d.begin_column_offset,
                d.end_column_offset,
            ]
            .into_iter()
            .any(|v| v.unsigned_abs() > 1_000_000)
        {
            return Err(bad());
        }
        let explicit = d.columns_id.as_deref().map(column_set_id).transpose()?;
        for (row, col) in [(d.begin_row, d.begin_column), (d.end_row, d.end_column)] {
            let actual = self.rows.get(&row).copied().flatten();
            if explicit.is_some() && explicit != actual {
                return Err(bad());
            }
            if col >= *self.sizes.get(&actual).ok_or_else(unsupported)? {
                return Err(bad());
            }
        }
        let format = d
            .format_index
            .checked_sub(1)
            .and_then(|i| self.formats.get(i as usize))
            .ok_or_else(bad)?;
        let fill = scalar(*format, "fillType")?;
        match d.kind {
            DrawingKind::Picture => {
                if d.picture.is_none()
                    || d.parameter.is_some()
                    || !matches!(fill, None | Some("Text"))
                {
                    return Err(bad());
                }
            }
            DrawingKind::Text => {
                if d.picture.is_some()
                    || !d.parameter.as_deref().is_some_and(identifier)
                    || fill != Some("Parameter")
                {
                    return Err(bad());
                }
            }
        }
        if d.detail_parameter
            .as_ref()
            .is_some_and(|v| v.is_empty() || v.len() > 4096)
        {
            return Err(bad());
        }
        Ok(())
    }
    fn drawing_body(&self, d: &DrawingSpec, id: u32, z: u32) -> Result<String, ObjectError> {
        let sp = &self.sp;
        let mut body = format!(
            "<drawing>{}<drawingType>{:?}</drawingType>{}<id>{id}</id>{}<formatIndex>{}</formatIndex>",
            sp.line(2),
            d.kind,
            sp.line(2),
            sp.line(2),
            d.format_index
        );
        if let Some(param) = &d.parameter {
            write!(
                body,
                "{}<parameter>{}</parameter>{}<value xsi:type=\"xs:string\"/>",
                sp.line(2),
                escape(param)?,
                sp.line(2)
            )
            .map_err(|_| bad())?;
        }
        if let Some(detail) = &d.detail_parameter {
            write!(
                body,
                "{}<detailParameter>{}</detailParameter>",
                sp.line(2),
                escape(detail)?
            )
            .map_err(|_| bad())?;
        }
        for (tag, v) in [
            ("beginRow", i64::from(d.begin_row)),
            ("beginRowOffset", i64::from(d.begin_row_offset)),
            ("endRow", i64::from(d.end_row)),
            ("endRowOffset", i64::from(d.end_row_offset)),
            ("beginColumn", i64::from(d.begin_column)),
            ("beginColumnOffset", i64::from(d.begin_column_offset)),
            ("endColumn", i64::from(d.end_column)),
            ("endColumnOffset", i64::from(d.end_column_offset)),
        ] {
            write!(body, "{}<{tag}>{v}</{tag}>", sp.line(2)).map_err(|_| bad())?;
        }
        if let Some(scope) = &d.columns_id {
            write!(
                body,
                "{}<columnsID>{}</columnsID>",
                sp.line(2),
                escape(scope)?
            )
            .map_err(|_| bad())?;
        }
        write!(
            body,
            "{}<autoSize>false</autoSize>{}<pictureSize>{:?}</pictureSize>{}<zOrder>{z}</zOrder>",
            sp.line(2),
            sp.line(2),
            d.picture_size,
            sp.line(2)
        )
        .map_err(|_| bad())?;
        if let Some(p) = &d.picture {
            write!(
                body,
                "{}<pictureIndex>{}</pictureIndex>",
                sp.line(2),
                self.picture_id(p)?
            )
            .map_err(|_| bad())?;
        }
        write!(body, "{}</drawing>", sp.line(1)).map_err(|_| bad())?;
        Ok(body)
    }
    fn add_drawings(&mut self, request: &DrawingBookRequest) -> Result<(), ObjectError> {
        let mut added_names = Vec::new();
        for d in &request.drawings {
            self.validate_drawing(d)?;
            let id = self
                .drawing_ids
                .last()
                .copied()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or_else(bad)?;
            let z = d
                .z_order
                .unwrap_or_else(|| self.z_orders.last().copied().unwrap_or(0).saturating_add(1));
            if id > 20_000 || z == 0 || !self.z_orders.insert(z) {
                return Err(bad());
            }
            self.drawing_ids.insert(id);
            let body = self.drawing_body(d, id, z)?;
            let after = children(self.root, SPREADSHEET, "drawing")
                .last()
                .or_else(|| children(self.root, SPREADSHEET, "rowsItem").last())
                .or_else(|| children(self.root, SPREADSHEET, "columns").last())
                .ok_or_else(unsupported)?;
            queue_insert(
                &mut self.inserts,
                after.range().end,
                &body,
                self.sp.line(1),
                false,
            );
            self.added_drawings += 1;
            self.drawing_keys.insert(d.key.clone(), id);
            for name in &d.names {
                if !identifier(name) || !self.names.insert(name.to_lowercase()) {
                    return Err(bad());
                }
                added_names.push((name, id));
                self.added_names += 1;
            }
        }
        added_names.sort_unstable_by_key(|(n, _)| n.to_lowercase());
        let after = children(self.root, SPREADSHEET, "namedItem")
            .last()
            .or_else(|| children(self.root, SPREADSHEET, "merge").last())
            .or_else(|| children(self.root, SPREADSHEET, "vgRows").next())
            .or_else(|| children(self.root, SPREADSHEET, "height").next());
        for (name, id) in added_names {
            let body = format!(
                "<namedItem xsi:type=\"NamedItemDrawing\">{}<name>{}</name>{}<drawingID>{id}</drawingID>{}</namedItem>",
                self.sp.line(2),
                escape(name)?,
                self.sp.line(2),
                self.sp.line(1)
            );
            queue_insert(
                &mut self.inserts,
                after.ok_or_else(unsupported)?.range().end,
                &body,
                self.sp.line(1),
                false,
            );
        }
        Ok(())
    }
}
pub(super) fn supports_layout(root: Node<'_, '_>) -> bool {
    super::regions::supports_layout(root) && root.lookup_namespace_uri(Some("xs")) == Some(XS)
}

fn drawing_plan(
    bytes: &[u8],
    request: &DrawingBookRequest,
) -> Result<StructurePlan<DrawingReceipt>, ObjectError> {
    if request.pictures.len() > 32
        || request.drawings.len() > 128
        || request.pictures.is_empty() && request.drawings.is_empty()
    {
        return Err(bad());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let mut planner = DrawingPlanner::new(doc.root_element(), text)?;
    planner.add_pictures(request)?;
    planner.add_drawings(request)?;
    let receipt = DrawingReceipt {
        picture_ids: planner.picture_keys,
        drawing_ids: planner.drawing_keys,
        added_pictures: planner.added_pictures,
        added_drawings: planner.added_drawings,
        added_names: planner.added_names,
    };
    let next = if planner.inserts.is_empty() {
        None
    } else {
        Some(apply_byte_edits(
            bytes,
            planner
                .inserts
                .into_iter()
                .map(|(i, s)| (i..i, s))
                .collect(),
            MAX_DRAWING_XML,
        )?)
    };
    Ok(StructurePlan { next, receipt })
}
impl ProjectSession {
    /// Author native placeholder/PNG pictures and parameter text drawings with deterministic reviewed mappings.
    /// # Errors
    /// Rejects stale/protected layouts, unsupported drawing kinds, invalid picture bytes or geometry and names.
    pub fn define_spreadsheet_drawings(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &DrawingBookRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetDrawingEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-drawings",
            snapshot,
            request,
            output,
            |bytes| drawing_plan(bytes, request),
        )?;
        Ok(SpreadsheetDrawingEdit {
            snapshot: result.snapshot,
            output_snapshot: result.output_snapshot,
            result_snapshot: result.result_snapshot,
            changed: result.changed,
            paths: result.paths,
            drawings: result.receipt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAAMIM////ZwAAHu8E/KPItPcAAAAASUVORK5CYII=";
    const BLANK: &str = concat!(
        "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
        "<languageSettings><currentLanguage>ru</currentLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
        "<columns><size>8</size></columns><templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows>",
        "<format><width>72</width></format><format><fillType>Parameter</fillType></format></document>"
    );
    fn drawing(key: &str, kind: DrawingKind, format: u32) -> DrawingSpec {
        DrawingSpec {
            key: key.into(),
            kind,
            format_index: format,
            begin_row: 0,
            begin_row_offset: 1,
            end_row: 2,
            end_row_offset: 4,
            begin_column: 0,
            begin_column_offset: 0,
            end_column: 3,
            end_column_offset: 8,
            columns_id: None,
            auto_size: false,
            picture_size: PictureSize::Proportionally,
            z_order: None,
            picture: None,
            parameter: None,
            detail_parameter: None,
            names: vec![],
        }
    }
    fn request() -> DrawingBookRequest {
        let mut first = drawing("first", DrawingKind::Picture, 1);
        first.picture = Some(PictureRef::Key("empty".into()));
        first.names = vec!["Печать".into()];
        let mut second = drawing("second", DrawingKind::Picture, 1);
        second.picture = Some(PictureRef::Key("again".into()));
        let mut third = drawing("text", DrawingKind::Text, 2);
        third.parameter = Some("ФИО".into());
        third.picture_size = PictureSize::Stretch;
        let mut fourth = drawing("real", DrawingKind::Picture, 1);
        fourth.picture = Some(PictureRef::Key("png".into()));
        DrawingBookRequest {
            pictures: vec![
                NamedPicture {
                    key: "empty".into(),
                    spec: PictureSpec::Empty,
                },
                NamedPicture {
                    key: "again".into(),
                    spec: PictureSpec::Empty,
                },
                NamedPicture {
                    key: "png".into(),
                    spec: PictureSpec::Png { base64: PNG.into() },
                },
            ],
            drawings: vec![first, second, third, fourth],
        }
    }
    #[test]
    fn drawing_book_authoring_preserves_native_picture_and_name_records() {
        let request = request();
        let result = drawing_plan(BLANK.as_bytes(), &request).unwrap();
        assert_eq!(result.receipt.added_pictures, 2);
        assert_eq!(
            result.receipt.picture_ids["empty"],
            result.receipt.picture_ids["again"]
        );
        assert_eq!(result.receipt.added_drawings, 4);
        assert_eq!(result.receipt.added_names, 1);
        let bytes = result.next.unwrap();
        let xml = std::str::from_utf8(&bytes).unwrap();
        assert!(xml.contains("<parameter>ФИО</parameter><value xsi:type=\"xs:string\"/>"));
        assert!(xml.contains(
            "<namedItem xsi:type=\"NamedItemDrawing\"><name>Печать</name><drawingID>1</drawingID>"
        ));
        assert!(xml.contains(&format!("<picture t=\"false\">{PNG}</picture>")));
        assert!(xml.contains("</columns><drawing>"));
        assert!(xml.contains("</format><picture>"));
        let noop = DrawingBookRequest {
            pictures: request.pictures,
            drawings: vec![],
        };
        let before = drawing_plan(&bytes, &noop).unwrap();
        assert!(before.next.is_none());
    }
    #[test]
    fn drawing_book_authoring_rejects_bad_picture_wrong_fill_names_and_coordinates() {
        let mut req = request();
        req.pictures[2].spec = PictureSpec::Png {
            base64: "not-a-png".into(),
        };
        assert!(drawing_plan(BLANK.as_bytes(), &req).is_err());
        let mut req = request();
        req.drawings[2].format_index = 1;
        assert!(drawing_plan(BLANK.as_bytes(), &req).is_err());
        let mut req = request();
        req.drawings[1].names = vec!["ПЕЧАТЬ".into()];
        assert!(drawing_plan(BLANK.as_bytes(), &req).is_err());
        let mut req = request();
        req.drawings[0].end_column = 8;
        assert!(drawing_plan(BLANK.as_bytes(), &req).is_err());
    }
}
