//! Update a single literal value in a verified, existing style override.

use std::{collections::BTreeMap, ops::Range, path::PathBuf};

use serde::Serialize;

use super::{
    EXTRNPROPS, EditError, FileChange, Guard, Inputs, MetadataKind, ObjectError, ObjectId,
    ProjectSession, ProjectType, WorkspaceError, exact_property, invalid, snapshot_bytes,
    sole_object, xml,
};
use crate::project::{
    metadata_edit::{style_font_height, style_rgb_schema},
    metadata_model::LocalizedText,
};

use super::super::ObjectSummary;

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

/// One declared style row, in payload order; not the effective style of a form.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleOverrideRow {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<LocalizedText>,
    pub item_id: Option<ObjectId>,
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_height: Option<StyleFontHeightRow>,
    pub kind: StyleOverrideKind,
    pub writable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleFontHeightRow {
    pub item_id: ObjectId,
    pub value: String,
    pub writable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StyleOverrideKind {
    Color,
    Font,
    Other,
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

#[derive(Clone, Copy)]
enum Override {
    Color,
    FontHeight,
}

impl Override {
    const fn identity(self) -> &'static str {
        match self {
            Self::Color => "style-color-override",
            Self::FontHeight => "style-font-height-override",
        }
    }

    fn canonical(self, value: &str) -> Option<String> {
        match self {
            Self::Color => rgb(value).then(|| value.to_owned()),
            Self::FontHeight => style_font_height::canonical(value),
        }
    }

    fn range(
        self,
        source: &str,
        row: roxmltree::Node<'_, '_>,
    ) -> Result<Range<usize>, ObjectError> {
        match self {
            Self::Color => literal_color_range(source, row),
            Self::FontHeight => {
                let font = sole_row_value(row, "Font")?;
                style_font_height::literal_height(source, font, false)
                    .map(|attribute| attribute.range_value())
                    .ok_or_else(unsupported)
            }
        }
    }
}

fn rgb(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn override_range(
    bytes: &[u8],
    item_name: &str,
    mode: Override,
) -> Result<Range<usize>, ObjectError> {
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
    if matches.next().is_some() {
        return Err(unsupported());
    }
    mode.range(source, row)
}

fn sole_row_value<'a, 'input>(
    row: roxmltree::Node<'a, 'input>,
    tag: &str,
) -> Result<roxmltree::Node<'a, 'input>, ObjectError> {
    let mut children = row.children().filter(roxmltree::Node::is_element);
    let value = children.next().ok_or_else(unsupported)?;
    if row.attributes().len() != 1
        || row
            .children()
            .any(|node| node.is_text() && node.text().is_some_and(|text| !text.trim().is_empty()))
        || children.next().is_some()
        || !value.has_tag_name((EXTRNPROPS, tag))
    {
        return Err(unsupported());
    }
    Ok(value)
}

fn literal_color_range(
    source: &str,
    row: roxmltree::Node<'_, '_>,
) -> Result<Range<usize>, ObjectError> {
    let color = sole_row_value(row, "Color")?;
    if color.attributes().len() != 0 {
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
        Ok(self
            .style_override_source(style, item, Override::Color)?
            .state)
    }

    /// Inspect a literal point size, without resolving the effective font.
    ///
    /// # Errors
    /// Requires an own declared style and own font item in an XML 2.20 extension.
    pub fn style_font_height_override(
        &self,
        style: &ObjectId,
        item: &ObjectId,
    ) -> Result<StyleColorOverride, ObjectError> {
        Ok(self
            .style_override_source(style, item, Override::FontHeight)?
            .state)
    }

    /// List the rows of an evidenced own 2.20 extension style without exposing XML.
    ///
    /// # Errors
    /// Reports unknown objects, malformed sources, and invalid paths.
    pub fn style_override_rows(
        &self,
        style: &ObjectId,
    ) -> Result<Vec<StyleOverrideRow>, ObjectError> {
        self.style_override_rows_with_fonts(style, false)
    }

    /// List style rows with optional existing point sizes.
    ///
    /// # Errors
    /// Reports unknown objects, malformed sources, and invalid paths.
    pub fn style_override_rows_with_fonts(
        &self,
        style: &ObjectId,
        include_font_heights: bool,
    ) -> Result<Vec<StyleOverrideRow>, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        let entry = current.reveal_declared_object(style)?;
        let mut inputs = Inputs::default();
        if entry.kind != MetadataKind::Style
            || current.project().configuration().project_type() != ProjectType::Extension
        {
            return Ok(Vec::new());
        }
        let prefix = match current.extension_style_color_prefix_220(&mut inputs) {
            Ok(Some(prefix)) => prefix,
            Ok(None) | Err(ObjectError::Edit(EditError::ReadOnly)) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        if !current.extension_owns_style_color_with_prefix(style, &prefix, &mut inputs)? {
            return Ok(Vec::new());
        }
        let style_path = current.checked_style_descriptor(style, &entry.name, &mut inputs)?;
        let payload = style_path.with_extension("").join("Ext/Style.xml");
        let Some(bytes) = inputs.read_with_limit(current.project().source(), &payload, LIMIT)?
        else {
            return Ok(Vec::new());
        };
        let source = std::str::from_utf8(&bytes).map_err(|_| unsupported())?;
        let document = xml::document(source)?;
        let root = document.root_element();
        if !root.has_tag_name((EXTRNPROPS, "Style")) || root.attribute("version") != Some("2.20") {
            return Ok(Vec::new());
        }
        let writable = current.style_payload_writable(style, &style_path, &payload)?;
        let named = || {
            root.children().filter_map(|row| {
                row.has_tag_name((EXTRNPROPS, "Item"))
                    .then(|| (row.attribute("name"), row))
                    .and_then(|(name, row)| name.map(|name| (name, row)))
            })
        };
        Ok(current.collect_style_rows(named, source, &prefix, writable, include_font_heights))
    }

    fn collect_style_rows<'a, 'input: 'a, I>(
        &mut self,
        named: impl Fn() -> I,
        source: &str,
        prefix: &str,
        writable: bool,
        include_font_heights: bool,
    ) -> Vec<StyleOverrideRow>
    where
        I: Iterator<Item = (&'a str, roxmltree::Node<'a, 'input>)>,
    {
        let mut counts = BTreeMap::<_, usize>::new();
        for (name, _) in named() {
            *counts.entry(name).or_default() += 1;
        }
        let mut rows = Vec::new();
        for (name, row) in named() {
            if counts.get(name) != Some(&1) {
                if counts.remove(name).is_some() {
                    rows.push(StyleOverrideRow {
                        name: name.to_owned(),
                        synonyms: Vec::new(),
                        item_id: None,
                        value: None,
                        font_height: None,
                        kind: StyleOverrideKind::Other,
                        writable: false,
                    });
                }
                continue;
            }
            let kind = match row.children().find(roxmltree::Node::is_element) {
                Some(node) if node.has_tag_name((EXTRNPROPS, "Color")) => StyleOverrideKind::Color,
                Some(node) if node.has_tag_name((EXTRNPROPS, "Font")) => StyleOverrideKind::Font,
                _ => StyleOverrideKind::Other,
            };
            let value = literal_color_range(source, row)
                .ok()
                .map(|range| source[range].to_owned());
            let entry = name.strip_prefix("StyleItem.").and_then(|item| {
                self.declared_style_item(&ObjectId::from_parts(
                    None,
                    MetadataKind::StyleItem.as_str(),
                    item,
                ))
                .ok()
            });
            let item_id = entry.as_ref().and_then(|entry| {
                (value.is_some()
                    && self
                        .check_style_override_item(
                            entry,
                            prefix,
                            &mut Inputs::default(),
                            Override::Color,
                        )
                        .is_ok())
                .then(|| entry.id.clone())
            });
            let font_height = if include_font_heights && matches!(kind, StyleOverrideKind::Font) {
                entry.as_ref().and_then(|entry| {
                    let range = Override::FontHeight.range(source, row).ok()?;
                    self.check_style_override_item(
                        entry,
                        prefix,
                        &mut Inputs::default(),
                        Override::FontHeight,
                    )
                    .ok()?;
                    Some(StyleFontHeightRow {
                        item_id: entry.id.clone(),
                        value: source[range].to_owned(),
                        writable,
                    })
                })
            } else {
                None
            };
            rows.push(StyleOverrideRow {
                name: name.to_owned(),
                synonyms: entry.map_or_else(Vec::new, |entry| entry.synonyms),
                writable: writable && item_id.is_some(),
                item_id,
                value,
                font_height,
                kind,
            });
        }
        rows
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
        self.edit_style_override(style, item, snapshot, value, output, Override::Color)
    }

    /// Preview or apply an edit to the existing literal height.
    ///
    /// # Errors
    /// Rejects unsupported fonts, protected files and edits without a current preview.
    pub fn edit_style_font_height_override(
        &mut self,
        style: &ObjectId,
        item: &ObjectId,
        snapshot: &str,
        value: &str,
        output: Option<&str>,
    ) -> Result<StyleColorEdit, ObjectError> {
        self.edit_style_override(style, item, snapshot, value, output, Override::FontHeight)
    }

    fn edit_style_override(
        &mut self,
        style: &ObjectId,
        item: &ObjectId,
        snapshot: &str,
        value: &str,
        output: Option<&str>,
        mode: Override,
    ) -> Result<StyleColorEdit, ObjectError> {
        let value = mode.canonical(value).ok_or(EditError::InvalidValue)?;
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let source = self.style_override_source(style, item, mode)?;
        if snapshot != source.state.snapshot {
            return Err(EditError::Conflict.into());
        }
        if !source.state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let current = mode
            .canonical(&source.state.value)
            .ok_or_else(unsupported)?;
        let changed = value != current;
        let value = if changed {
            value
        } else {
            source.state.value.clone()
        };
        let output_snapshot = snapshot_bytes(
            &serde_json::to_vec(&(mode.identity(), style, item, snapshot, &value))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|expected| expected != output_snapshot) {
            return Err(EditError::Conflict.into());
        }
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
            after: value,
            paths,
        })
    }

    fn style_override_source(
        &self,
        style: &ObjectId,
        item: &ObjectId,
        mode: Override,
    ) -> Result<Source, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        if current.project().configuration().project_type() != ProjectType::Extension {
            return Err(unsupported());
        }
        let style_entry = current.reveal_declared_object(style)?;
        if style_entry.kind != MetadataKind::Style {
            return Err(unsupported());
        }
        let mut inputs = Inputs::default();
        let prefix = current
            .extension_style_color_prefix_220(&mut inputs)?
            .ok_or(EditError::ReadOnly)?;
        if !current.extension_owns_style_color_with_prefix(style, &prefix, &mut inputs)? {
            return Err(EditError::ReadOnly.into());
        }
        let item_entry = current.declared_style_item(item)?;
        current.check_style_override_item(&item_entry, &prefix, &mut inputs, mode)?;
        let style_path = current.checked_style_descriptor(style, &style_entry.name, &mut inputs)?;
        let item_path = current.style_descriptor_path(item)?;
        let payload = style_path.with_extension("").join("Ext/Style.xml");
        let root = current.project().source();
        let bytes = inputs
            .read_with_limit(root, &payload, LIMIT)?
            .ok_or_else(unsupported)?;
        let range = override_range(&bytes, &item_entry.name, mode)?;
        let value = std::str::from_utf8(&bytes[range.clone()])
            .map_err(|_| unsupported())?
            .to_owned();
        let writable = current.style_payload_writable(style, &style_path, &payload)?;
        let snapshot = inputs.snapshot(&(mode.identity(), style, item))?;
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

    fn style_descriptor_path(&self, id: &ObjectId) -> Result<PathBuf, ObjectError> {
        self.source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .map(|location| location.path)
            .ok_or_else(unsupported)
    }

    fn checked_style_descriptor(
        &self,
        id: &ObjectId,
        name: &str,
        inputs: &mut Inputs,
    ) -> Result<PathBuf, ObjectError> {
        let path = self.style_descriptor_path(id)?;
        let bytes = inputs.required(self.project().source(), &path)?;
        let doc = xml::document(std::str::from_utf8(&bytes).map_err(|_| unsupported())?)?;
        if !exact_property(sole_object(doc.root_element(), "Style")?, "Name", name)? {
            return Err(unsupported());
        }
        Ok(path)
    }

    // Resolve only exact registered top-level StyleItems through the existing typed,
    // namespace-aware descriptor parser. Do not follow arbitrary Style.xml references.
    fn declared_style_item(&mut self, item: &ObjectId) -> Result<ObjectSummary, ObjectError> {
        let entry = self.reveal_declared_object(item)?;
        if entry.kind != MetadataKind::StyleItem || entry.parent.is_some() {
            return Err(unsupported());
        }
        Ok(entry)
    }

    fn check_style_override_item(
        &mut self,
        entry: &ObjectSummary,
        prefix: &str,
        inputs: &mut Inputs,
        mode: Override,
    ) -> Result<(), ObjectError> {
        if !self.extension_owns_style_color_with_prefix(&entry.id, prefix, inputs)? {
            return Err(EditError::ReadOnly.into());
        }
        // Font can be encoded as Color in the payload; require the paired native declaration.
        let path = self.style_descriptor_path(&entry.id)?;
        let bytes = inputs.required(self.project().source(), &path)?;
        let doc = xml::document(std::str::from_utf8(&bytes).map_err(|_| unsupported())?)?;
        let node = sole_object(doc.root_element(), "StyleItem")?;
        let source = std::str::from_utf8(&bytes).map_err(|_| unsupported())?;
        if !super::xml::properties(node)?.children().any(|field| {
            field.has_tag_name((super::xml::MD, "Value"))
                && match mode {
                    Override::Color => style_rgb_schema(field).is_some(),
                    Override::FontHeight => style_font_height::height(source, field).is_some(),
                }
        }) {
            return Err(unsupported());
        }
        Ok(())
    }

    fn style_payload_writable(
        &mut self,
        style: &ObjectId,
        style_path: &std::path::Path,
        payload: &std::path::Path,
    ) -> Result<bool, ObjectError> {
        Ok(self.can_edit(style, style_path)?
            && self.can_edit(style, payload)?
            && !std::fs::metadata(self.project().source().join(payload))
                .map_err(EditError::Io)?
                .permissions()
                .readonly())
    }
}

#[cfg(test)]
mod tests {
    use super::{EXTRNPROPS, Override, override_range};

    fn color_range(bytes: &[u8], item: &str) -> Result<std::ops::Range<usize>, super::ObjectError> {
        override_range(bytes, item, Override::Color)
    }

    #[test]
    fn font_override_uses_only_the_native_attribute_literal() {
        let row = r#"<Item name="StyleItem.F_Font"><Font ref="sys:DefaultGUIFont" height="24.0" bold="false" italic="true" kind="WindowsFont"/></Item>"#;
        let document = |body| {
            format!(
                r#"<Style xmlns="{EXTRNPROPS}" xmlns:sys="http://v8.1c.ru/8.1/data/ui/fonts/system" version="2.20">{body}</Style>"#
            )
        };
        let valid = document(row);
        let span = override_range(valid.as_bytes(), "F_Font", Override::FontHeight).unwrap();
        assert_eq!(&valid[span], "24.0");
        let twice = format!("{row}{row}");
        for invalid in [
            document(twice.as_str()),
            valid.replace("2.20", "2.22"),
            valid.replace("24.0", "&#50;4"),
            valid.replace("24.0", "24,5"),
            valid.replace(" height=\"24.0\"", ""),
            valid.replace("italic=\"true\"", "italic=\"1\""),
            valid.replace("<Font ", "<Font xmlns=\"urn:foreign\" "),
            valid.replace("sys:DefaultGUIFont", "sys:HeadingFont"),
            valid.replace("WindowsFont", "AutoFont"),
            valid.replace("<Font ", "stray<Font "),
            valid.replace("</Item>", "<Color>#00AA00</Color></Item>"),
        ] {
            assert!(
                override_range(invalid.as_bytes(), "F_Font", Override::FontHeight).is_err(),
                "{invalid}"
            );
        }
        assert!(override_range(valid.as_bytes(), "F_Font", Override::Color).is_err());
    }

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
