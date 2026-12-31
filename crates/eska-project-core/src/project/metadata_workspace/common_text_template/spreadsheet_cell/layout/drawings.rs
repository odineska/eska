//! Drawing positions and lazily fetched static picture resources.
use super::{
    BTreeMap, EditError, Node, ObjectError, ObjectId, ProjectSession, SPREADSHEET, Serialize,
    Target, TemplateText, children, display_texts, index, integer, invalid, plain, spreadsheet_xml,
    target_for_cell, unique,
};
use crate::project::metadata_workspace::common_picture::{MAX_COMMON_PNG_BYTES, validate_png};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{borrow::Cow, collections::BTreeSet};

const MAX_PICTURES_PER_REQUEST: usize = 8;
const MAX_PICTURE_BATCH_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Drawing {
    pub(super) id: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) names: Vec<String>,
    pub(super) kind: String,
    pub(super) format: Option<u32>,
    pub(super) begin_row: u32,
    pub(super) begin_row_offset: i32,
    pub(super) end_row: u32,
    pub(super) end_row_offset: i32,
    pub(super) begin_column: u32,
    pub(super) begin_column_offset: i32,
    pub(super) end_column: u32,
    pub(super) end_column_offset: i32,
    pub(super) columns_id: Option<String>,
    pub(super) z_order: u32,
    pub(super) picture_index: Option<u32>,
    pub(super) picture_size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) auto_size: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) value_kind: Option<&'static str>,
    pub(super) detail_parameter: Option<String>,
    pub(super) parameter: Option<String>,
    pub(super) value: Option<String>,
    pub(super) texts: BTreeMap<String, String>,
}

/// Only the supported embedded resources are compared by content. A reference
/// cannot be resolved using two captured XML documents alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum PictureIdentity {
    Placeholder,
    Png([u8; 32]),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Picture {
    pub(super) index: u32,
    /// A bounded static PNG candidate, not a promise that the data is valid.
    available: bool,
    reference: bool,
    placeholder: bool,
    #[serde(skip)]
    pub(super) identity: Option<PictureIdentity>,
}

fn drawing(root: Node<'_, '_>, text_budget: &mut usize) -> Option<Drawing> {
    let value = |name| index(root, name).ok().flatten();
    let offset = |name| integer(root, name).filter(|v| v.unsigned_abs() <= 1_000_000);
    Some(Drawing {
        id: value("id")?,
        names: Vec::new(),
        kind: plain(root, "drawingType")?,
        format: value("formatIndex"),
        begin_row: value("beginRow")?,
        begin_row_offset: offset("beginRowOffset")?,
        end_row: value("endRow")?,
        end_row_offset: offset("endRowOffset")?,
        begin_column: value("beginColumn")?,
        begin_column_offset: offset("beginColumnOffset")?,
        end_column: value("endColumn")?,
        end_column_offset: offset("endColumnOffset")?,
        columns_id: match super::super::scalar(root, "columnsID").ok()? {
            Some(id) => {
                super::super::column_set_id(id).ok()?;
                Some(id.to_ascii_lowercase())
            }
            None => None,
        },
        z_order: value("zOrder")?,
        picture_index: value("pictureIndex"),
        picture_size: plain(root, "pictureSize"),
        auto_size: super::flag(root, "autoSize"),
        value_kind: unique(root, SPREADSHEET, "value")
            .ok()
            .flatten()
            .and_then(|v| {
                let type_name =
                    v.attribute(("http://www.w3.org/2001/XMLSchema-instance", "type"))?;
                let (prefix, kind) = type_name.split_once(':')?;
                if kind == "string"
                    && v.lookup_namespace_uri(Some(prefix))
                        == Some("http://www.w3.org/2001/XMLSchema")
                {
                    Some(if v.text().is_some_and(|t| !t.is_empty()) {
                        "string"
                    } else {
                        "emptyString"
                    })
                } else {
                    None
                }
            }),
        detail_parameter: plain(root, "detailParameter")
            .map(|text| super::text_budget(text_budget, &text))
            .transpose()
            .ok()?,
        parameter: plain(root, "parameter")
            .map(|text| super::text_budget(text_budget, &text))
            .transpose()
            .ok()?,
        value: plain(root, "value")
            .map(|text| super::text_budget(text_budget, &text))
            .transpose()
            .ok()?,
        texts: display_texts(root, text_budget).ok()?,
    })
}

pub(super) fn drawings(
    root: Node<'_, '_>,
    budget: &mut usize,
) -> (Vec<Drawing>, BTreeMap<u32, Vec<String>>) {
    let mut result: Vec<_> = children(root, SPREADSHEET, "drawing")
        .filter_map(|node| drawing(node, budget))
        .collect();
    let mut names: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for item in children(root, SPREADSHEET, "namedItem") {
        if let (Some(id), Some(name)) =
            (index(item, "drawingID").ok().flatten(), plain(item, "name"))
            && matches!(unique(item, SPREADSHEET, "area"), Ok(None))
            && let Ok(name) = super::text_budget(budget, &name)
        {
            names.entry(id).or_default().push(name);
        }
    }
    for drawing in &mut result {
        drawing.names = names.remove(&drawing.id).unwrap_or_default();
    }
    (result, names)
}

fn picture_entry<'a, 'input>(node: Node<'a, 'input>) -> Option<(u32, Node<'a, 'input>)> {
    let index = index(node, "index").ok().flatten()?.checked_add(1)?;
    let inner = unique(node, SPREADSHEET, "picture").ok().flatten()?;
    Some((index, inner))
}

pub(super) fn pictures(root: Node<'_, '_>, compare_content: bool) -> Vec<Picture> {
    children(root, SPREADSHEET, "picture")
        .filter_map(picture_entry)
        .map(|(index, node)| {
            let leaf = !node.children().any(|v| v.is_element());
            let placeholder = leaf
                && node.attributes().len() == 0
                && node.text().is_none_or(|v| v.trim().is_empty());
            // Native Designer exports embedded PNG as t="false"; other flags
            // and references remain opaque rather than inferred as pixels.
            let embedded = leaf
                && (node.attributes().len() == 0
                    || node.attributes().len() == 1 && node.attribute("t") == Some("false"));
            let identity = if !compare_content || !embedded {
                None
            } else if placeholder {
                Some(PictureIdentity::Placeholder)
            } else {
                node.text()
                    .and_then(|text| bytes(text).ok())
                    .filter(|bytes| validate_png(bytes).is_ok())
                    .map(|bytes| PictureIdentity::Png(Sha256::digest(bytes).into()))
            };
            Picture {
                index,
                available: node.attribute("ref").is_none()
                    && node
                        .text()
                        .is_some_and(|text| text.trim_start().starts_with("iVBORw0KGgo")),
                reference: node.attribute("ref").is_some(),
                placeholder,
                identity,
            }
        })
        .collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetPictures {
    snapshot: String,
    pictures: Vec<PictureResult>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PictureResult {
    index: u32,
    #[serde(flatten)]
    content: PictureContent,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum PictureContent {
    #[serde(rename_all = "camelCase")]
    Ready {
        mime_type: &'static str,
        data: String,
        width: u32,
        height: u32,
        file_name: String,
    },
    Missing,
    Unsupported,
    TooLarge,
    Invalid,
}

fn bytes(text: &str) -> Result<Vec<u8>, PictureContent> {
    let text = text.trim();
    if text.len() > MAX_COMMON_PNG_BYTES.div_ceil(3) * 4 + 64 * 1024 {
        return Err(PictureContent::TooLarge);
    }
    let clean = if text.bytes().any(|b| b.is_ascii_whitespace()) {
        Cow::Owned(
            text.chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect::<String>(),
        )
    } else {
        Cow::Borrowed(text)
    };
    if !clean.starts_with("iVBORw0KGgo") {
        return Err(PictureContent::Unsupported);
    }
    let bytes = STANDARD
        .decode(clean.as_bytes())
        .map_err(|_| PictureContent::Invalid)?;
    if bytes.len() > MAX_COMMON_PNG_BYTES {
        return Err(PictureContent::TooLarge);
    }
    Ok(bytes)
}

fn picture_content(index: u32, node: Option<Node<'_, '_>>, budget: &mut usize) -> PictureContent {
    let Some(node) = node else {
        return PictureContent::Missing;
    };
    if node.attribute("ref").is_some() {
        return PictureContent::Unsupported;
    }
    let Some(text) = node.text().filter(|s| !s.trim().is_empty()) else {
        return PictureContent::Missing;
    };
    let bytes = match bytes(text) {
        Ok(value) => value,
        Err(reason) => return reason,
    };
    let Some(remaining) = budget.checked_sub(bytes.len()) else {
        return PictureContent::TooLarge;
    };
    let Ok(info) = validate_png(&bytes) else {
        return PictureContent::Invalid;
    };
    *budget = remaining;
    PictureContent::Ready {
        mime_type: "image/png",
        data: STANDARD.encode(bytes),
        width: info.width,
        height: info.height,
        file_name: format!("Picture-{index}.png"),
    }
}

fn get_pictures(bytes: &[u8], requested: &[u32]) -> Result<Vec<PictureResult>, ObjectError> {
    if requested.len() > MAX_PICTURES_PER_REQUEST
        || requested.contains(&0)
        || requested.iter().collect::<BTreeSet<_>>().len() != requested.len()
    {
        return Err(invalid("pictureIndices", "invalid_picture_indices"));
    }
    let doc = spreadsheet_xml(std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?)?;
    let mut entries = BTreeMap::new();
    for (index, node) in
        children(doc.root_element(), SPREADSHEET, "picture").filter_map(picture_entry)
    {
        if entries.insert(index, node).is_some() {
            return Err(invalid("pictureIndices", "duplicate_picture_index"));
        }
    }
    let mut budget = MAX_PICTURE_BATCH_BYTES;
    Ok(requested
        .iter()
        .map(|&index| PictureResult {
            index,
            content: picture_content(index, entries.get(&index).copied(), &mut budget),
        })
        .collect())
}

/// Fetch images from the exact captured XML revision, never from a live path.
/// # Errors
/// Rejects malformed, oversized or stale revisions and invalid picture indices.
pub fn captured_spreadsheet_pictures(
    bytes: &[u8],
    expected: &str,
    indices: &[u32],
) -> Result<SpreadsheetPictures, ObjectError> {
    TemplateText::spreadsheet_bytes(bytes)?;
    let snapshot = crate::project::metadata_edit::snapshot_bytes(bytes);
    if snapshot != expected {
        return Err(EditError::Conflict.into());
    }
    if indices.is_empty() {
        return Err(invalid("pictureIndices", "invalid_picture_indices"));
    }
    Ok(SpreadsheetPictures {
        snapshot,
        pictures: get_pictures(bytes, indices)?,
    })
}

impl ProjectSession {
    /// Fetch only requested bounded PNGs from the exact same declared layout snapshot.
    /// # Errors
    /// Rejects stale snapshots, invalid resource identity and oversized or duplicate requests.
    pub fn spreadsheet_pictures(
        &self,
        id: &ObjectId,
        external: bool,
        expected: &str,
        indices: &[u32],
    ) -> Result<SpreadsheetPictures, ObjectError> {
        if indices.is_empty() || indices.len() > MAX_PICTURES_PER_REQUEST {
            return Err(invalid("pictureIndices", "invalid_picture_indices"));
        }
        let target = if external {
            Target::ExternalSpreadsheet
        } else {
            target_for_cell(id)
        };
        let source = self.template_source(id, target, TemplateText::spreadsheet_bytes)?;
        if source.state.snapshot != expected {
            return Err(EditError::Conflict.into());
        }
        let pictures = get_pictures(&source.bytes, indices)?;
        Ok(SpreadsheetPictures {
            snapshot: source.state.snapshot,
            pictures,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{PictureContent, SPREADSHEET, STANDARD, get_pictures};
    use base64::Engine as _;
    fn png() -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        {
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[0, 0, 0, 255, 255, 0, 0, 255])
                .unwrap();
        }
        bytes
    }
    #[test]
    fn only_requested_static_pngs_decode_and_references_stay_unsupported() {
        let data = STANDARD.encode(png());
        let body = format!(
            "<document xmlns='{SPREADSHEET}'><picture><index>0</index><picture>{data}</picture></picture><picture><index>1</index><picture ref='StdPicture.SomeIcon'/></picture><picture><index>2</index><picture>iVBORw0KGgoAAAAA</picture></picture><picture><index>3</index><picture/></picture></document>"
        );
        let results = get_pictures(body.as_bytes(), &[4, 2, 1, 3, 9]).unwrap();
        assert!(matches!(results[0].content, PictureContent::Missing));
        assert!(matches!(results[1].content, PictureContent::Unsupported));
        assert!(
            matches!(&results[2].content, PictureContent::Ready { width:2,height:1,data:actual,.. } if actual==&data)
        );
        assert!(matches!(results[3].content, PictureContent::Invalid));
        assert!(matches!(results[4].content, PictureContent::Missing));
        assert!(get_pictures(body.as_bytes(), &[1, 1]).is_err());
        assert!(get_pictures(body.as_bytes(), &[0]).is_err());
    }
}
