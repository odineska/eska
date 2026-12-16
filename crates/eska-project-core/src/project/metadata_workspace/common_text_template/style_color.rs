//! Update only the literal RGB span in a verified, existing style override.

use std::{ops::Range, path::PathBuf};

use serde::Serialize;

use super::{
    EXTRNPROPS, EditError, FileChange, Guard, Inputs, MetadataKind, ObjectError, ObjectId,
    ProjectSession, ProjectType, WorkspaceError, exact_property, invalid, snapshot_bytes,
    sole_object, xml,
};
use crate::project::metadata_edit::{ScalarSchema, TextDomain};

const LIMIT: u64 = 512 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleColorOverride {
    pub snapshot: String,
    pub writable: bool,
    pub value: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleColorEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub changed: bool,
    pub before: String,
    pub after: String,
    pub paths: Vec<PathBuf>,
}

struct Source {
    state: StyleColorOverride,
    inputs: Inputs,
    payload: PathBuf,
    bytes: Vec<u8>,
    range: Range<usize>,
}

const fn unsupported() -> ObjectError {
    invalid("styleColor", "unsupported_style_color_override")
}

fn rgb(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn color_range(bytes: &[u8], item_name: &str) -> Result<Range<usize>, ObjectError> {
    let source = std::str::from_utf8(bytes).map_err(|_| unsupported())?;
    let document = xml::document(source)?;
    let root = document.root_element();
    if !root.has_tag_name((EXTRNPROPS, "Style")) || root.attribute("version") != Some("2.20") {
        return Err(unsupported());
    }
    let key = format!("StyleItem.{item_name}");
    let mut matches = root.children().filter(|node| {
        node.has_tag_name((EXTRNPROPS, "Item")) && node.attribute("name") == Some(&key)
    });
    let row = matches.next().ok_or_else(unsupported)?;
    let mut children = row.children().filter(roxmltree::Node::is_element);
    let color = children.next().ok_or_else(unsupported)?;
    if matches.next().is_some()
        || row.attributes().len() != 1
        || row
            .children()
            .any(|node| node.is_text() && node.text().is_some_and(|text| !text.trim().is_empty()))
        || children.next().is_some()
        || !color.has_tag_name((EXTRNPROPS, "Color"))
        || color.attributes().len() != 0
    {
        return Err(unsupported());
    }
    let mut content = color.children();
    let value = content
        .next()
        .filter(roxmltree::Node::is_text)
        .ok_or_else(unsupported)?;
    let range = value.range();
    // Reject CDATA/entities and whitespace rather than rewriting the representation.
    if content.next().is_some() || !source.get(range.clone()).is_some_and(rgb) {
        return Err(unsupported());
    }
    Ok(range)
}

impl ProjectSession {
    /// Inspect an existing override, without resolving the effective color of any form.
    ///
    /// # Errors
    /// Requires an own declared style and own RGB item in an XML 2.20 extension.
    pub fn style_color_override(
        &self,
        style: &ObjectId,
        item: &ObjectId,
    ) -> Result<StyleColorOverride, ObjectError> {
        Ok(self.style_color_source(style, item)?.state)
    }

    /// Preview or publish the literal change. Apply checks the exact preview and current owners.
    ///
    /// # Errors
    /// Rejects stale snapshots, unsupported sources, invalid RGB and protected files.
    pub fn edit_style_color_override(
        &mut self,
        style: &ObjectId,
        item: &ObjectId,
        snapshot: &str,
        value: &str,
        output: Option<&str>,
    ) -> Result<StyleColorEdit, ObjectError> {
        if !rgb(value) {
            return Err(EditError::InvalidValue.into());
        }
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let source = self.style_color_source(style, item)?;
        if snapshot != source.state.snapshot {
            return Err(EditError::Conflict.into());
        }
        if !source.state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let output_snapshot = snapshot_bytes(
            &serde_json::to_vec(&("style-color-override", style, item, snapshot, value))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|expected| expected != output_snapshot) {
            return Err(EditError::Conflict.into());
        }
        let changed = value != source.state.value;
        let paths = if changed {
            vec![source.payload.clone()]
        } else {
            Vec::new()
        };
        if let Some(guard) = guard
            && changed
        {
            let mut next = source.bytes.clone();
            next.splice(source.range, value.bytes());
            self.publish_template_body(
                &guard,
                &source.inputs,
                FileChange {
                    path: source.payload,
                    before: Some(source.bytes),
                    after: Some(next),
                },
            )?;
        }
        Ok(StyleColorEdit {
            snapshot: source.state.snapshot,
            output_snapshot,
            changed,
            before: source.state.value,
            after: value.to_owned(),
            paths,
        })
    }

    fn style_color_source(&self, style: &ObjectId, item: &ObjectId) -> Result<Source, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        if current.project().configuration().project_type() != ProjectType::Extension {
            return Err(unsupported());
        }
        let style_entry = current.reveal_declared_object(style)?;
        let item_entry = current.reveal_declared_object(item)?;
        if style_entry.kind != MetadataKind::Style || item_entry.kind != MetadataKind::StyleItem {
            return Err(unsupported());
        }
        let mut inputs = Inputs::default();
        for id in [style, item] {
            if !current.extension_owns_style_color_220(id, &mut inputs)? {
                return Err(EditError::ReadOnly.into());
            }
        }
        let descriptor = |id: &ObjectId| {
            current
                .source
                .object_descriptor(id)
                .map_err(WorkspaceError::Source)?
                .map(|location| location.path)
                .ok_or_else(unsupported)
        };
        let style_path = descriptor(style)?;
        let item_path = descriptor(item)?;
        let payload = style_path.with_extension("").join("Ext/Style.xml");
        // Require the paired declaration to be a proven native color, not a font
        // encoded as Color in the payload. Reads verify known IDs before writing.
        let item_fields = current.property_editing(item).map_err(|_| unsupported())?;
        if !item_fields.properties.fields.iter().any(|field| {
            matches!(
                field.schema,
                ScalarSchema::Text {
                    domain: Some(TextDomain::StyleRgb)
                }
            )
        }) {
            return Err(unsupported());
        }
        let root = current.project().source();
        let style_bytes = inputs.required(root, &style_path)?;
        let style_doc =
            xml::document(std::str::from_utf8(&style_bytes).map_err(|_| unsupported())?)?;
        if !exact_property(
            sole_object(style_doc.root_element(), "Style")?,
            "Name",
            &style_entry.name,
        )? {
            return Err(unsupported());
        }
        let bytes = inputs
            .read_with_limit(root, &payload, LIMIT)?
            .ok_or_else(unsupported)?;
        let range = color_range(&bytes, &item_entry.name)?;
        let value = std::str::from_utf8(&bytes[range.clone()])
            .map_err(|_| unsupported())?
            .to_owned();
        let physical = root.join(&payload);
        let writable = current.can_edit(style, &style_path)?
            && current.can_edit(style, &payload)?
            && !std::fs::metadata(physical)
                .map_err(EditError::Io)?
                .permissions()
                .readonly();
        let snapshot = inputs.snapshot(&("style-color-override", style, item))?;
        Ok(Source {
            state: StyleColorOverride {
                snapshot,
                writable,
                value,
                paths: vec![
                    current.source.descriptor().to_owned(),
                    style_path,
                    item_path,
                    payload.clone(),
                ],
            },
            inputs,
            payload,
            bytes,
            range,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{EXTRNPROPS, color_range};

    #[test]
    fn exact_override_rejects_non_native_and_ambiguous_spans() {
        let item = r#"<Item name="StyleItem.F_Color"><Color>#0A2B3C</Color></Item>"#;
        let document = |contents: &str| {
            format!(r#"<Style xmlns="{EXTRNPROPS}" version="2.20">{contents}</Style>"#)
        };
        let valid = format!("\u{feff}<?xml version=\"1.0\"?>\r\n{}", document(item));
        let span = color_range(valid.as_bytes(), "F_Color").unwrap();
        assert_eq!(&valid[span], "#0A2B3C");
        for malformed in [
            document(&format!("{item}{item}")),
            document(&item.replace("#0A2B3C", "&#35;0A2B3C")),
            document(&item.replace("#0A2B3C", "<![CDATA[#0A2B3C]]>")),
            document(&item.replace("#0A2B3C", " #0A2B3C ")),
            document(&item.replace("<Color>", "<Color xmlns='urn:false'>")),
            document(&item.replace("<Color>", "junk<Color>")),
            document(&item.replace("</Color>", "</Color><Color>#AABBCC</Color>")),
            document(item).replace("2.20", "2.22"),
        ] {
            assert!(
                color_range(malformed.as_bytes(), "F_Color").is_err(),
                "{malformed}"
            );
        }
        assert!(color_range(document(item).as_bytes(), "Other").is_err());
    }
}
