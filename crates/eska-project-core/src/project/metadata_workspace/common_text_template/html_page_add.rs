//! Add one declared page without changing existing HTML bytes or manifest ordering.
use serde::Serialize;
use std::{fs, path::PathBuf};

use super::{
    EXTRNPROPS, EditError, FileChange, Guard, MAX_HTML_PAGES, ObjectError, ObjectId,
    ProjectSession, Target, TemplateLayout, TemplateText, html_languages, html_path, invalid,
    snapshot_bytes, xml,
};
use crate::project::metadata_workspace::HtmlCreationLanguage;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlPageAddState {
    pub snapshot: String,
    pub writable: bool,
    pub languages: Vec<HtmlCreationLanguage>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlPageAddEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub language: String,
    pub after: TemplateText,
    pub paths: [PathBuf; 2],
    pub inputs: Vec<PathBuf>,
}

struct Source {
    layout: TemplateLayout,
    state: HtmlPageAddState,
}

const OPERATION: &str = "common-html-page-add";

impl ProjectSession {
    /// List registered configuration languages not already present in an own HTML template.
    ///
    /// # Errors
    /// Rejects inconsistent inventories, ambiguous languages and unsupported metadata profiles.
    pub fn common_html_page_add_state(
        &self,
        id: &ObjectId,
    ) -> Result<HtmlPageAddState, ObjectError> {
        Ok(self.common_html_page_add_source(id)?.state)
    }

    fn common_html_page_add_source(&self, id: &ObjectId) -> Result<Source, ObjectError> {
        let mut layout = self.template_layout(id, Target::Html(""))?;
        let (manifest, present) = layout.manifest.as_ref().ok_or(EditError::Conflict)?;
        let mut languages = layout
            .current
            .html_creation_languages_with_inputs(&mut layout.inputs)?;
        languages.retain(|entry| {
            present.len() < MAX_HTML_PAGES
                && !present
                    .iter()
                    .any(|code| code.eq_ignore_ascii_case(&entry.code))
        });
        let writable = layout.current.can_edit(id, &layout.descriptor)?
            && layout.current.can_edit(id, manifest)?
            && !fs::metadata(layout.root.join(manifest))
                .map_err(EditError::Io)?
                .permissions()
                .readonly();
        let snapshot = layout.inputs.snapshot(&(OPERATION, id))?;
        Ok(Source {
            layout,
            state: HtmlPageAddState {
                snapshot,
                writable,
                languages,
            },
        })
    }

    /// Preview or publish one new UTF-8 page for the explicitly selected configuration language.
    ///
    /// # Errors
    /// Rejects stale snapshots, unsupported or occupied pages, invalid text and protected paths.
    pub fn add_common_html_page(
        &mut self,
        id: &ObjectId,
        language_object: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<HtmlPageAddEdit, ObjectError> {
        let after = TemplateText::validate(bytes)?;
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let Source { mut layout, state } = self.common_html_page_add_source(id)?;
        if state.snapshot != expected {
            return Err(EditError::Conflict.into());
        }
        if !state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let language = state
            .languages
            .into_iter()
            .find(|entry| &entry.object == language_object)
            .ok_or_else(|| invalid("languageObject", "unavailable_language"))?
            .code;
        let (manifest, existing) = layout.manifest.ok_or(EditError::Conflict)?;
        let page = layout.owner.join(html_path(&language));
        if !layout.current.can_edit(id, &page)? {
            return Err(EditError::ReadOnly.into());
        }
        if layout
            .inputs
            .read_with_limit(&layout.root, &page, 0)?
            .is_some()
        {
            return Err(EditError::Conflict.into());
        }
        let previous = layout.inputs.required(&layout.root, &manifest)?;
        let modified = append_page(&previous, &existing, &language)?;
        let reviewed = layout.inputs.snapshot(&(
            OPERATION,
            id,
            language_object,
            &language,
            expected,
            &page,
            snapshot_bytes(bytes),
            snapshot_bytes(&modified),
        ))?;
        let paths = [manifest, page];
        if let Some(guard) = guard {
            if Some(reviewed.as_str()) != output {
                return Err(EditError::Conflict.into());
            }
            self.publish_template_files(
                &guard,
                &layout.inputs,
                &[
                    FileChange {
                        path: paths[1].clone(),
                        before: None,
                        after: Some(bytes.to_vec()),
                    },
                    FileChange {
                        path: paths[0].clone(),
                        before: Some(previous),
                        after: Some(modified),
                    },
                ],
            )?;
        }
        Ok(HtmlPageAddEdit {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            language,
            after,
            paths,
            inputs: layout.inputs.files.into_keys().collect(),
        })
    }
}

fn append_page(
    previous: &[u8],
    existing: &[String],
    language: &str,
) -> Result<Vec<u8>, ObjectError> {
    let source = std::str::from_utf8(previous).map_err(|_| EditError::InvalidXml)?;
    let document = xml::document(source)?;
    let last = document
        .root_element()
        .children()
        .rfind(|node| node.has_tag_name((EXTRNPROPS, "Page")))
        .ok_or(EditError::InvalidXml)?;
    let end = last.range().end;
    let separator = last
        .prev_sibling()
        .filter(roxmltree::Node::is_text)
        .and_then(|node| source.get(node.range()))
        .filter(|value| {
            value
                .bytes()
                .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        })
        .unwrap_or_default();
    let tag = last.tag_name().name();
    let prefix = last
        .lookup_prefix(EXTRNPROPS)
        .filter(|prefix| !prefix.is_empty());
    let qualified = if source[last.range()].starts_with("<Page") {
        tag.to_owned()
    } else {
        format!("{}:{tag}", prefix.ok_or(EditError::InvalidXml)?)
    };
    let addition = format!("{separator}<{qualified}>{language}</{qualified}>");
    let mut result = Vec::with_capacity(previous.len() + addition.len());
    result.extend_from_slice(&previous[..end]);
    result.extend_from_slice(addition.as_bytes());
    result.extend_from_slice(&previous[end..]);
    let parsed = html_languages(&result, document.root_element().attribute("version"))?;
    if parsed
        .split_last()
        .is_none_or(|(last, prior)| last != language || prior != existing)
    {
        return Err(EditError::InvalidXml.into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addition_preserves_bom_crlf_comments_and_existing_order() {
        let source = format!(
            "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<h:Help xmlns:h=\"{EXTRNPROPS}\" version=\"2.20\">\r\n\t<h:Page>ru</h:Page>\r\n\t<!-- keep -->\r\n</h:Help>"
        );
        let actual = append_page(source.as_bytes(), &["ru".to_owned()], "en").unwrap();
        let expected = source.replace("</h:Page>", "</h:Page>\r\n\t<h:Page>en</h:Page>");
        assert_eq!(actual, expected.as_bytes());
    }
}
