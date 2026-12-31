//! Typed style records based on the native Designer XML 2.20 vocabulary.
use super::structure::{Spelling, StructurePlan, apply_byte_edits, queue_insert};
use super::{
    EditError, Node, ObjectError, ObjectId, PathBuf, ProjectSession, SPREADSHEET, children, escape,
    index, invalid, spreadsheet_xml, unsupported,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StyleBookRequest {
    pub fonts: Vec<Named<FontSpec>>,
    pub lines: Vec<Named<LineSpec>>,
    pub formats: Vec<Named<FormatSpec>>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Named<T> {
    pub key: String,
    pub spec: T,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FontSpec {
    pub name: String,
    pub height: f32,
    pub decorations: Vec<Decoration>,
    pub kind: FontKind,
    pub scale: u32,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Decoration {
    Bold,
    Italic,
    Underline,
    Strikeout,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum FontKind {
    Absolute,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LineKind {
    Cell,
    Drawing,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum LineStyle {
    None,
    Solid,
    Dotted,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineSpec {
    pub kind: LineKind,
    pub width: u32,
    pub gap: bool,
    pub style: LineStyle,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum StyleRef {
    Existing(u32),
    Key(String),
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Horizontal {
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Vertical {
    Top,
    Center,
    Bottom,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Placement {
    Wrap,
    Cut,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Fill {
    Text,
    Parameter,
    Template,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Pattern {
    WithoutPattern,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormatSpec {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub font: Option<StyleRef>,
    pub back_color: Option<String>,
    pub text_color: Option<String>,
    pub border_color: Option<String>,
    pub horizontal_alignment: Option<Horizontal>,
    pub vertical_alignment: Option<Vertical>,
    pub text_placement: Option<Placement>,
    pub fill_type: Option<Fill>,
    // None means no explicit <format> property; empty map means <format/>.
    pub number_format: Option<BTreeMap<String, String>>,
    pub pattern: Option<Pattern>,
    pub hyper_link: Option<bool>,
    pub border: Option<StyleRef>,
    pub left_border: Option<StyleRef>,
    pub right_border: Option<StyleRef>,
    pub top_border: Option<StyleRef>,
    pub bottom_border: Option<StyleRef>,
    pub drawing_border: Option<StyleRef>,
    pub drawing_have_left_border: Option<bool>,
    pub drawing_have_top_border: Option<bool>,
    pub drawing_have_right_border: Option<bool>,
    pub drawing_have_bottom_border: Option<bool>,
    pub hidden: Option<bool>,
    pub indent: Option<u32>,
}

const fn invalid_style() -> ObjectError {
    invalid("styles", "invalid_spreadsheet_style")
}
fn attr(value: &str) -> Result<String, ObjectError> {
    Ok(escape(value)?.replace('"', "&quot;"))
}
fn key_ok(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn unique_keys<T>(values: &[Named<T>], max: usize) -> bool {
    if values.len() > max {
        return false;
    }
    let mut keys = BTreeSet::new();
    values
        .iter()
        .all(|r| key_ok(&r.key) && keys.insert(r.key.as_str()))
}

impl StyleBookRequest {
    fn validate_count(&self) -> Result<(), ObjectError> {
        if self.fonts.is_empty() && self.lines.is_empty() && self.formats.is_empty()
            || !unique_keys(&self.fonts, 64)
            || !unique_keys(&self.lines, 64)
            || !unique_keys(&self.formats, 128)
        {
            return Err(invalid_style());
        }
        Ok(())
    }
}

impl FontSpec {
    fn encode(&self) -> Result<String, ObjectError> {
        let unique: BTreeSet<_> = self.decorations.iter().copied().collect();
        if self.name.is_empty()
            || self.name.len() > 128
            || !self.height.is_finite()
            || !(1.0..=200.0).contains(&self.height)
            || self.scale != 100
            || unique.len() != self.decorations.len()
        {
            return Err(invalid_style());
        }
        let name = attr(&self.name)?;
        Ok(format!(
            r#"<font faceName="{name}" height="{}" bold="{}" italic="{}" underline="{}" strikeout="{}" kind="Absolute" scale="100"/>"#,
            self.height,
            unique.contains(&Decoration::Bold),
            unique.contains(&Decoration::Italic),
            unique.contains(&Decoration::Underline),
            unique.contains(&Decoration::Strikeout)
        ))
    }
}

impl LineSpec {
    fn encode(&self) -> Result<String, ObjectError> {
        if self.width > 20
            || self.gap
            || !matches!(
                (self.kind, self.style),
                (LineKind::Cell, LineStyle::None | LineStyle::Solid)
                    | (
                        LineKind::Drawing,
                        LineStyle::Dotted | LineStyle::Solid | LineStyle::None
                    )
            )
        {
            return Err(invalid_style());
        }
        let kind = match self.kind {
            LineKind::Cell => "SpreadsheetDocumentCellLineType",
            LineKind::Drawing => "SpreadsheetDocumentDrawingLineType",
        };
        let style = match self.style {
            LineStyle::None => "None",
            LineStyle::Solid => "Solid",
            LineStyle::Dotted => "Dotted",
        };
        Ok(format!(
            r#"<line width="{}" gap="false"><v8ui:style xsi:type="v8ui:{kind}">{style}</v8ui:style></line>"#,
            self.width
        ))
    }
}

#[derive(Default)]
struct StyleRefs {
    fonts: BTreeMap<String, u32>,
    cell_lines: BTreeMap<String, u32>,
    drawing_lines: BTreeMap<String, u32>,
    existing_fonts: usize,
    // Read actual native line xsi:type to certify per-kind use, not simply index bounds.
    existing_lines: Vec<Option<LineKind>>,
}
impl StyleRefs {
    fn font(&self, value: &StyleRef) -> Result<u32, ObjectError> {
        match value {
            StyleRef::Existing(id) if (*id as usize) < self.existing_fonts => Ok(*id),
            StyleRef::Key(key) => self.fonts.get(key).copied().ok_or_else(invalid_style),
            StyleRef::Existing(_) => Err(invalid_style()),
        }
    }
    fn line(&self, value: &StyleRef, kind: LineKind) -> Result<u32, ObjectError> {
        match value {
            StyleRef::Existing(id)
                if self.existing_lines.get(*id as usize) == Some(&Some(kind)) =>
            {
                Ok(*id)
            }
            StyleRef::Key(key) => match kind {
                LineKind::Cell => self.cell_lines.get(key),
                LineKind::Drawing => self.drawing_lines.get(key),
            }
            .copied()
            .ok_or_else(invalid_style),
            StyleRef::Existing(_) => Err(invalid_style()),
        }
    }
}
fn color(value: &str) -> Result<String, ObjectError> {
    if value == "style:FieldBackColor" {
        return Ok(value.to_owned());
    }
    if value.len() == 7
        && value.starts_with('#')
        && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    {
        return Ok(value.to_ascii_uppercase());
    }
    Err(invalid_style())
}
macro_rules! scalar_field {
    ($out:ident,$name:literal,$value:expr) => {
        if let Some(value) = $value {
            write!($out, "<{}>{}</{}>", $name, value, $name).map_err(|_| invalid_style())?;
        }
    };
}
macro_rules! enum_field {
    ($out:ident,$name:literal,$value:expr) => {
        if let Some(value) = $value {
            write!($out, "<{}>{:?}</{}>", $name, value, $name).map_err(|_| invalid_style())?;
        }
    };
}
impl FormatSpec {
    fn encode(&self, refs: &StyleRefs) -> Result<String, ObjectError> {
        if self.text_color.as_deref() == Some("style:FieldBackColor")
            || self.border_color.as_deref() == Some("style:FieldBackColor")
            || self.width.is_some_and(|v| v > 100_000)
            || self.height.is_some_and(|v| v > 100_000)
            || self.indent.is_some_and(|v| v > 1000)
        {
            return Err(invalid_style());
        }
        let mut out = String::from("<format>");
        scalar_field!(out, "width", self.width);
        scalar_field!(out, "height", self.height);
        enum_field!(out, "horizontalAlignment", self.horizontal_alignment);
        enum_field!(out, "verticalAlignment", self.vertical_alignment);
        enum_field!(out, "textPlacement", self.text_placement);
        scalar_field!(
            out,
            "font",
            self.font.as_ref().map(|r| refs.font(r)).transpose()?
        );
        scalar_field!(
            out,
            "backColor",
            self.back_color.as_deref().map(color).transpose()?
        );
        scalar_field!(
            out,
            "textColor",
            self.text_color.as_deref().map(color).transpose()?
        );
        scalar_field!(
            out,
            "borderColor",
            self.border_color.as_deref().map(color).transpose()?
        );
        for (name, reference) in [
            ("border", &self.border),
            ("leftBorder", &self.left_border),
            ("rightBorder", &self.right_border),
            ("topBorder", &self.top_border),
            ("bottomBorder", &self.bottom_border),
        ] {
            if let Some(reference) = reference {
                let value = refs.line(reference, LineKind::Cell)?;
                write!(&mut out, "<{name}>{value}</{name}>").map_err(|_| invalid_style())?;
            }
        }
        scalar_field!(
            out,
            "drawingBorder",
            self.drawing_border
                .as_ref()
                .map(|r| refs.line(r, LineKind::Drawing))
                .transpose()?
        );
        scalar_field!(out, "drawingHaveLeftBorder", self.drawing_have_left_border);
        scalar_field!(out, "drawingHaveTopBorder", self.drawing_have_top_border);
        scalar_field!(
            out,
            "drawingHaveRightBorder",
            self.drawing_have_right_border
        );
        scalar_field!(
            out,
            "drawingHaveBottomBorder",
            self.drawing_have_bottom_border
        );
        if let Some(pattern) = &self.number_format {
            if pattern.is_empty() {
                out.push_str("<format/>");
            } else {
                if pattern.len() > 1 {
                    return Err(invalid_style());
                }
                out.push_str("<format>");
                for (language, value) in pattern {
                    if language != "ru" || value.len() > 4096 {
                        return Err(invalid_style());
                    }
                    write!(
                        &mut out,
                        "<v8:item><v8:lang>ru</v8:lang><v8:content>{}</v8:content></v8:item>",
                        escape(value)?
                    )
                    .map_err(|_| invalid_style())?;
                }
                out.push_str("</format>");
            }
        }
        enum_field!(out, "fillType", self.fill_type);
        enum_field!(out, "pattern", self.pattern);
        scalar_field!(out, "hyperLink", self.hyper_link);
        scalar_field!(out, "hidden", self.hidden);
        scalar_field!(out, "indent", self.indent);
        if out == "<format>" {
            return Ok("<format/>".into());
        }
        out.push_str("</format>");
        Ok(out)
    }
}

const UI: &str = "http://v8.1c.ru/8.1/data/ui";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const STYLE: &str = "http://v8.1c.ru/8.1/data/ui/style";
const WRAPPER: &str = concat!(
    "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" ",
    "xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" ",
    "xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">"
);
const MAX_STYLE_BYTES: usize = 256 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleBookReceipt {
    pub font_ids: BTreeMap<String, u32>,
    pub line_ids: BTreeMap<String, u32>,
    pub format_ids: BTreeMap<String, u32>,
    pub added_fonts: usize,
    pub added_lines: usize,
    pub added_formats: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetStyleBookEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub styles: StyleBookReceipt,
}

// A semantic key retains namespaces, attributes and every field; unknown source
// fields prevent reusing a generated record. Whitespace between tags is not data.
fn key_part(out: &mut Vec<u8>, part: &[u8]) -> Result<(), ObjectError> {
    let size = u32::try_from(part.len()).map_err(|_| invalid_style())?;
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(part);
    Ok(())
}
fn qname(node: Node<'_, '_>, value: &str) -> Option<String> {
    let (prefix, name) = value.split_once(':')?;
    let ns = node.lookup_namespace_uri(Some(prefix))?;
    Some(format!("{{{ns}}}{name}"))
}
pub(super) fn canonical_key(node: Node<'_, '_>, depth: u8) -> Result<Vec<u8>, ObjectError> {
    if depth > 8 {
        return Err(invalid_style());
    }
    let mut out = Vec::new();
    key_part(
        &mut out,
        node.tag_name().namespace().unwrap_or("").as_bytes(),
    )?;
    key_part(&mut out, node.tag_name().name().as_bytes())?;
    let mut attrs: Vec<_> = node.attributes().collect();
    attrs.sort_unstable_by_key(|attr| (attr.namespace().unwrap_or(""), attr.name()));
    out.extend_from_slice(
        &u32::try_from(attrs.len())
            .map_err(|_| invalid_style())?
            .to_be_bytes(),
    );
    for attr in attrs {
        key_part(&mut out, attr.namespace().unwrap_or("").as_bytes())?;
        key_part(&mut out, attr.name().as_bytes())?;
        if attr.namespace() == Some(XSI) && attr.name() == "type" {
            let expanded = qname(node, attr.value()).ok_or_else(invalid_style)?;
            key_part(&mut out, expanded.as_bytes())?;
        } else {
            key_part(&mut out, attr.value().as_bytes())?;
        }
    }
    let mut children = Vec::new();
    for child in node.children().filter(Node::is_element) {
        children.push(canonical_key(child, depth + 1)?);
    }
    let has_children = !children.is_empty();
    children.sort_unstable();
    out.extend_from_slice(
        &u32::try_from(children.len())
            .map_err(|_| invalid_style())?
            .to_be_bytes(),
    );
    for child in children {
        key_part(&mut out, &child)?;
    }
    let text: String = node
        .children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .filter(|t| !has_children || !t.trim().is_empty())
        .collect();
    if matches!(
        node.tag_name().name(),
        "backColor" | "textColor" | "borderColor"
    ) && text.contains(':')
    {
        let expanded = qname(node, &text).ok_or_else(invalid_style)?;
        key_part(&mut out, expanded.as_bytes())?;
    } else {
        key_part(&mut out, text.as_bytes())?;
    }
    Ok(out)
}
pub(super) fn line_kind(node: Node<'_, '_>) -> Option<LineKind> {
    let mut children = node.children().filter(|n| n.has_tag_name((UI, "style")));
    let style = children.next()?;
    if children.next().is_some() {
        return None;
    }
    let kind = style.attribute((XSI, "type"))?;
    let (prefix, name) = kind.split_once(':')?;
    if style.lookup_namespace_uri(Some(prefix)) != Some(UI) {
        return None;
    }
    match name {
        "SpreadsheetDocumentCellLineType" => Some(LineKind::Cell),
        "SpreadsheetDocumentDrawingLineType" => Some(LineKind::Drawing),
        _ => None,
    }
}

/// Native line style is in the UI namespace, not the surrounding spreadsheet namespace.
pub(super) fn line_style(node: Node<'_, '_>) -> Option<String> {
    line_kind(node)?;
    let item = node.children().find(|n| n.has_tag_name((UI, "style")))?;
    if item.children().any(|n| n.is_element()) {
        return None;
    }
    item.text().map(str::to_owned)
}

// Format only the newly generated element. Existing payload whitespace stays byte-for-byte.
fn render_record(
    text: &str,
    node: Node<'_, '_>,
    sp: &Spelling,
    depth: usize,
    out: &mut String,
) -> Result<(), ObjectError> {
    let raw = &text[node.range()];
    if !node.children().any(|n| n.is_element()) {
        out.push_str(raw);
        return Ok(());
    }
    let open = raw.find('>').ok_or_else(invalid_style)? + 1;
    let close = raw.rfind("</").ok_or_else(invalid_style)?;
    out.push_str(&raw[..open]);
    for child in node.children().filter(Node::is_element) {
        out.push_str(sp.line((depth + 1).min(7)));
        render_record(text, child, sp, depth + 1, out)?;
    }
    out.push_str(sp.line(depth.min(7)));
    out.push_str(&raw[close..]);
    Ok(())
}

struct Records {
    ids: BTreeMap<String, u32>,
    added: Vec<String>,
}
fn resolve_records(
    root: Node<'_, '_>,
    tag: &'static str,
    base: u32,
    encoded: Vec<(String, String)>,
    sp: &Spelling,
) -> Result<Records, ObjectError> {
    if encoded.is_empty() {
        return Ok(Records {
            ids: BTreeMap::new(),
            added: Vec::new(),
        });
    }
    let total = encoded.iter().map(|(_, xml)| xml.len()).sum::<usize>();
    if total > MAX_STYLE_BYTES {
        return Err(invalid_style());
    }
    let mut generated = String::with_capacity(WRAPPER.len() + total + 11);
    generated.push_str(WRAPPER);
    for (_, fragment) in &encoded {
        generated.push_str(fragment);
    }
    generated.push_str("</document>");
    let doc = spreadsheet_xml(&generated)?;
    let expected = encoded.len();
    let mut requested = Vec::with_capacity(expected);
    let mut want = BTreeSet::new();
    for ((name, _), node) in encoded
        .into_iter()
        .zip(children(doc.root_element(), SPREADSHEET, tag))
    {
        let key = canonical_key(node, 0)?;
        want.insert(key.clone());
        let mut pretty = String::new();
        render_record(&generated, node, sp, 1, &mut pretty)?;
        requested.push((name, key, pretty));
    }
    if requested.len() != expected {
        return Err(invalid_style());
    }
    let existing_count = children(root, SPREADSHEET, tag).count();
    let mut resolved = BTreeMap::<Vec<u8>, u32>::new();
    for (index, node) in children(root, SPREADSHEET, tag).enumerate() {
        if want.is_empty() {
            break;
        }
        // Unknown records are never parsed as supported style specs; if their
        // exact full key differs they don't match any requested style.
        let Ok(key) = canonical_key(node, 0) else {
            continue;
        };
        if want.remove(&key) {
            resolved.insert(
                key,
                u32::try_from(index).map_err(|_| invalid_style())? + base,
            );
        }
    }
    let mut ids = BTreeMap::new();
    let mut added = Vec::new();
    for (name, key, fragment) in requested {
        let id = if let Some(id) = resolved.get(&key) {
            *id
        } else {
            let id =
                u32::try_from(existing_count + added.len()).map_err(|_| invalid_style())? + base;
            resolved.insert(key, id);
            added.push(fragment);
            id
        };
        ids.insert(name, id);
    }
    Ok(Records { ids, added })
}

fn encode_font_batch(values: &[Named<FontSpec>]) -> Result<Vec<(String, String)>, ObjectError> {
    values
        .iter()
        .map(|named| Ok((named.key.clone(), named.spec.encode()?)))
        .collect()
}
fn encode_line_batch(values: &[Named<LineSpec>]) -> Result<Vec<(String, String)>, ObjectError> {
    values
        .iter()
        .map(|named| Ok((named.key.clone(), named.spec.encode()?)))
        .collect()
}
fn encode_format_batch(
    values: &[Named<FormatSpec>],
    refs: &StyleRefs,
) -> Result<Vec<(String, String)>, ObjectError> {
    values
        .iter()
        .map(|named| Ok((named.key.clone(), named.spec.encode(refs)?)))
        .collect()
}

fn verify_old_references(
    root: Node<'_, '_>,
    font_count: usize,
    line_count: usize,
    font_added: bool,
    line_added: bool,
) -> Result<(), ObjectError> {
    if !font_added && !line_added {
        return Ok(());
    }
    for format in children(root, SPREADSHEET, "format") {
        if font_added && index(format, "font")?.is_some_and(|id| id as usize >= font_count) {
            return Err(unsupported());
        }
        if line_added {
            for field in [
                "border",
                "leftBorder",
                "rightBorder",
                "topBorder",
                "bottomBorder",
                "drawingBorder",
            ] {
                if index(format, field)?.is_some_and(|id| id as usize >= line_count) {
                    return Err(unsupported());
                }
            }
        }
    }
    Ok(())
}
fn append_records(
    root: Node<'_, '_>,
    tag: &'static str,
    before: Option<Node<'_, '_>>,
    records: &[String],
    sp: &Spelling,
    inserts: &mut BTreeMap<usize, String>,
) -> Result<(), ObjectError> {
    if records.is_empty() {
        return Ok(());
    }
    if let Some(last) = children(root, SPREADSHEET, tag).last() {
        for record in records {
            queue_insert(inserts, last.range().end, record, sp.line(1), false);
        }
    } else {
        let anchor = before.ok_or_else(unsupported)?;
        for record in records {
            queue_insert(inserts, anchor.range().start, record, sp.line(1), true);
        }
    }
    Ok(())
}
pub(super) fn supports_layout(root: Node<'_, '_>) -> bool {
    super::insert::supports_layout(root)
        && root.lookup_namespace_uri(Some("style")) == Some(STYLE)
        && root.lookup_namespace_uri(Some("v8ui")) == Some(UI)
        && root.lookup_namespace_uri(Some("xsi")) == Some(XSI)
        && children(root, SPREADSHEET, "format").next().is_some()
}

fn style_book_plan(
    bytes: &[u8],
    request: &StyleBookRequest,
) -> Result<StructurePlan<StyleBookReceipt>, ObjectError> {
    request.validate_count()?;
    let text = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(text)?;
    let root = doc.root_element();
    if !supports_layout(root) {
        return Err(unsupported());
    }
    let sp = Spelling::for_root(text, root);
    let existing_fonts = children(root, SPREADSHEET, "font").count();
    let existing_lines: Vec<_> = children(root, SPREADSHEET, "line").map(line_kind).collect();
    let format_count = children(root, SPREADSHEET, "format").count();
    if existing_fonts > 20_000 || existing_lines.len() > 20_000 || format_count > 50_000 {
        return Err(invalid_style());
    }
    let fonts = resolve_records(root, "font", 0, encode_font_batch(&request.fonts)?, &sp)?;
    let lines = resolve_records(root, "line", 0, encode_line_batch(&request.lines)?, &sp)?;
    let mut refs = StyleRefs {
        fonts: fonts.ids.clone(),
        existing_fonts,
        existing_lines,
        ..StyleRefs::default()
    };
    for named in &request.lines {
        let id = *lines.ids.get(&named.key).ok_or_else(invalid_style)?;
        match named.spec.kind {
            LineKind::Cell => refs.cell_lines.insert(named.key.clone(), id),
            LineKind::Drawing => refs.drawing_lines.insert(named.key.clone(), id),
        };
    }
    let formats = resolve_records(
        root,
        "format",
        1,
        encode_format_batch(&request.formats, &refs)?,
        &sp,
    )?;
    let font_count = refs.existing_fonts;
    let line_count = refs.existing_lines.len();
    if font_count + fonts.added.len() > 20_000
        || line_count + lines.added.len() > 20_000
        || format_count + formats.added.len() > 50_000
    {
        return Err(invalid_style());
    }
    verify_old_references(
        root,
        font_count,
        line_count,
        !fonts.added.is_empty(),
        !lines.added.is_empty(),
    )?;
    if !formats.added.is_empty() {
        super::insert::verify_format_references(root, format_count)?;
    }
    let first_format = children(root, SPREADSHEET, "format").next();
    let first_font = children(root, SPREADSHEET, "font").next();
    let mut insertions = BTreeMap::new();
    append_records(
        root,
        "line",
        first_font.or(first_format),
        &lines.added,
        &sp,
        &mut insertions,
    )?;
    append_records(
        root,
        "font",
        first_format,
        &fonts.added,
        &sp,
        &mut insertions,
    )?;
    append_records(root, "format", None, &formats.added, &sp, &mut insertions)?;
    let receipt = StyleBookReceipt {
        font_ids: fonts.ids,
        line_ids: lines.ids,
        format_ids: formats.ids,
        added_fonts: fonts.added.len(),
        added_lines: lines.added.len(),
        added_formats: formats.added.len(),
    };
    let next = if insertions.is_empty() {
        None
    } else {
        Some(apply_byte_edits(
            bytes,
            insertions
                .into_iter()
                .map(|(at, body)| (at..at, body))
                .collect(),
            MAX_STYLE_BYTES,
        )?)
    };
    Ok(StructurePlan { next, receipt })
}

impl ProjectSession {
    /// Define or reuse exact semantic font, line and format records in one reviewed plan.
    /// # Errors
    /// Rejects stale snapshots, unsupported style vocabulary or protected files.
    pub fn define_spreadsheet_styles(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &StyleBookRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetStyleBookEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-define-styles",
            snapshot,
            request,
            output,
            |bytes| style_book_plan(bytes, request),
        )?;
        Ok(SpreadsheetStyleBookEdit {
            snapshot: result.snapshot,
            output_snapshot: result.output_snapshot,
            result_snapshot: result.result_snapshot,
            changed: result.changed,
            paths: result.paths,
            styles: result.receipt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLANK: &str = concat!(
        "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\r\n",
        "\t<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>\r\n",
        "\t<columns><size>8</size></columns>\r\n\t<rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>\r\n",
        "\t<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows>\r\n",
        "\t<format><width>72</width></format>\r\n</document>"
    );

    fn named<T>(key: &str, spec: T) -> Named<T> {
        Named {
            key: key.into(),
            spec,
        }
    }
    fn font(height: f32, decorations: Vec<Decoration>) -> FontSpec {
        FontSpec {
            name: "Arial".into(),
            height,
            decorations,
            kind: FontKind::Absolute,
            scale: 100,
        }
    }
    fn line(kind: LineKind, width: u32, style: LineStyle) -> LineSpec {
        LineSpec {
            kind,
            width,
            gap: false,
            style,
        }
    }
    fn key(value: &str) -> StyleRef {
        StyleRef::Key(value.into())
    }
    fn book() -> StyleBookRequest {
        let header = FormatSpec {
            font: Some(key("heading")),
            horizontal_alignment: Some(Horizontal::Center),
            vertical_alignment: Some(Vertical::Top),
            text_placement: Some(Placement::Wrap),
            left_border: Some(key("thin")),
            bottom_border: Some(key("thick")),
            fill_type: Some(Fill::Text),
            ..FormatSpec::default()
        };
        StyleBookRequest {
            fonts: vec![
                named("regular", font(9.8, vec![])),
                named("heading", font(14.3, vec![Decoration::Bold])),
                named("same", font(9.8, vec![])),
            ],
            lines: vec![
                named("thin", line(LineKind::Cell, 1, LineStyle::Solid)),
                named("thick", line(LineKind::Cell, 2, LineStyle::Solid)),
                named("dots", line(LineKind::Drawing, 1, LineStyle::Dotted)),
            ],
            formats: vec![
                named(
                    "default",
                    FormatSpec {
                        width: Some(72),
                        ..FormatSpec::default()
                    },
                ),
                named("header", header.clone()),
                named("sameHeader", header),
                named(
                    "parameter",
                    FormatSpec {
                        font: Some(key("regular")),
                        fill_type: Some(Fill::Parameter),
                        horizontal_alignment: Some(Horizontal::Right),
                        number_format: Some(BTreeMap::from([("ru".into(), "ЧЦ=15; ЧДЦ=2".into())])),
                        ..FormatSpec::default()
                    },
                ),
                named(
                    "picture",
                    FormatSpec {
                        drawing_border: Some(key("dots")),
                        hyper_link: Some(false),
                        ..FormatSpec::default()
                    },
                ),
                named(
                    "signature",
                    FormatSpec {
                        drawing_have_bottom_border: Some(true),
                        back_color: Some("style:FieldBackColor".into()),
                        pattern: Some(Pattern::WithoutPattern),
                        fill_type: Some(Fill::Parameter),
                        ..FormatSpec::default()
                    },
                ),
                named(
                    "explicitEmptyNumber",
                    FormatSpec {
                        number_format: Some(BTreeMap::new()),
                        ..FormatSpec::default()
                    },
                ),
            ],
        }
    }

    #[test]
    fn style_book_generates_native_record_order_and_deduplicates() {
        let req = book();
        let result = style_book_plan(BLANK.as_bytes(), &req).unwrap();
        let data = result.receipt;
        assert_eq!(data.font_ids["regular"], data.font_ids["same"]);
        assert_eq!(data.format_ids["default"], 1);
        assert_eq!(data.format_ids["header"], data.format_ids["sameHeader"]);
        assert_eq!(data.added_fonts, 2);
        assert_eq!(data.added_lines, 3);
        assert_eq!(data.added_formats, 5);
        let bytes = result.next.unwrap();
        let doc = spreadsheet_xml(std::str::from_utf8(&bytes).unwrap()).unwrap();
        let root = doc.root_element();
        let lines = children(root, SPREADSHEET, "line").collect::<Vec<_>>();
        let fonts = children(root, SPREADSHEET, "font").collect::<Vec<_>>();
        let formats = children(root, SPREADSHEET, "format").collect::<Vec<_>>();
        assert!(
            lines[2].range().end < fonts[0].range().start
                && fonts[1].range().end < formats[0].range().start
        );
        assert_eq!(line_kind(lines[0]), Some(LineKind::Cell));
        assert_eq!(line_kind(lines[2]), Some(LineKind::Drawing));
        assert_eq!(formats.len(), 6);
        assert_eq!(fonts.len(), 2);
        assert_eq!(
            index(formats[(data.format_ids["header"] - 1) as usize], "font").unwrap(),
            Some(data.font_ids["heading"])
        );
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains("<format><width>72</width></format>"));
        assert!(text.contains("<v8:content>ЧЦ=15; ЧДЦ=2</v8:content>"));
        assert!(text.contains("<backColor>style:FieldBackColor</backColor>"));
        let again = style_book_plan(&bytes, &req).unwrap();
        assert!(again.next.is_none());
        assert_eq!(again.receipt.font_ids, data.font_ids);
        assert_eq!(again.receipt.line_ids, data.line_ids);
        assert_eq!(again.receipt.format_ids, data.format_ids);
    }

    #[test]
    fn style_book_rejects_unknown_reference_kind_and_dangling_references() {
        let mut req = book();
        req.formats[1].spec.bottom_border = Some(key("dots"));
        assert!(style_book_plan(BLANK.as_bytes(), &req).is_err());
        let mut req = book();
        req.formats[1].spec.font = Some(StyleRef::Existing(100));
        assert!(style_book_plan(BLANK.as_bytes(), &req).is_err());
        let mut req = book();
        req.formats[1].spec.back_color = Some("<bad>".into());
        assert!(style_book_plan(BLANK.as_bytes(), &req).is_err());
        let malformed = BLANK.replace("<defaultFormatIndex>1", "<defaultFormatIndex>99");
        assert!(style_book_plan(malformed.as_bytes(), &book()).is_err());
        let wrong = BLANK.replace(
            "<format><width>72</width></format>",
            "<format><width>72</width><font>99</font></format>",
        );
        assert!(style_book_plan(wrong.as_bytes(), &book()).is_err());
    }

    #[test]
    fn style_book_does_not_reuse_existing_record_with_opaque_fields() {
        let initial = BLANK.replace(
            "<format><width>72</width></format>",
            "<format><width>72</width><unknown>true</unknown></format>",
        );
        let result = style_book_plan(initial.as_bytes(), &book()).unwrap();
        assert_ne!(result.receipt.format_ids["default"], 1);
        assert!(
            std::str::from_utf8(&result.next.unwrap())
                .unwrap()
                .contains("<format><width>72</width><unknown>true</unknown></format>")
        );
    }
}
