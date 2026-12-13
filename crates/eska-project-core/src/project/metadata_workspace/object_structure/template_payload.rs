use std::{collections::BTreeSet, path::PathBuf};

use super::{ProjectSession, WorkspaceError};
use crate::project::metadata_workspace::common_text_template::{
    EXTRNPROPS, HTML_MANIFEST, PAYLOAD, TemplateText, html_path, portable_language,
};
use crate::project::{
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, invalid,
        inventory::{Inputs, text},
        xml,
    },
};
use serde::Serialize;

#[derive(Clone, Copy)]
pub(super) enum InitialTemplate<'a> {
    Text(&'a [u8]),
    Html {
        bytes: &'a [u8],
        language: &'a ObjectId,
    },
}

pub(super) enum TemplatePayload<'a> {
    Text(&'a [u8]),
    Html { bytes: &'a [u8], code: String },
}

impl TemplatePayload<'_> {
    pub(super) const fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "TextDocument",
            Self::Html { .. } => "HTMLDocument",
        }
    }

    pub(super) fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        match self {
            Self::Text(bytes) => vec![(PathBuf::from(PAYLOAD), bytes.to_vec())],
            Self::Html { bytes, code } => {
                let manifest = format!(
                    "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Help xmlns=\"{EXTRNPROPS}\" version=\"2.20\">\n\t<Page>{code}</Page>\n</Help>\n"
                );
                vec![
                    (PathBuf::from(HTML_MANIFEST), manifest.into_bytes()),
                    (html_path(code), bytes.to_vec()),
                ]
            }
        }
    }
}

impl<'a> InitialTemplate<'a> {
    pub(super) fn resolve(
        self,
        project: &ProjectSession,
        inputs: &mut Inputs,
    ) -> Result<TemplatePayload<'a>, ObjectError> {
        match self {
            Self::Text(bytes) => {
                TemplateText::validate(bytes)?;
                Ok(TemplatePayload::Text(bytes))
            }
            Self::Html { bytes, language } => {
                TemplateText::validate(bytes)?;
                let code = project.html_creation_code(language, inputs)?;
                Ok(TemplatePayload::Html { bytes, code })
            }
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlCreationLanguage {
    pub object: ObjectId,
    pub name: String,
    pub code: String,
}

impl ProjectSession {
    /// Discover registered configuration languages usable for HTML creation.
    ///
    /// # Errors
    /// Rejects unsupported versions and ambiguous languages.
    pub fn html_creation_languages(&self) -> Result<Vec<HtmlCreationLanguage>, ObjectError> {
        let source = self.source.reopen().map_err(WorkspaceError::Source)?;
        Self::open(source)?.html_creation_languages_with_inputs(&mut Inputs::default())
    }

    fn html_creation_code(
        &self,
        language: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<String, ObjectError> {
        self.html_creation_languages_with_inputs(inputs)?
            .into_iter()
            .find(|entry| &entry.object == language)
            .map(|entry| entry.code)
            .ok_or_else(|| invalid("languageObject", "undeclared_language"))
    }

    fn html_creation_languages_with_inputs(
        &self,
        inputs: &mut Inputs,
    ) -> Result<Vec<HtmlCreationLanguage>, ObjectError> {
        let root = self.project().source();
        let configuration = inputs.required(root, self.source.descriptor())?;
        let document = xml::document(text(&configuration)?)?;
        let node = document.root_element();
        if self.source.root().kind() != MetadataKind::Configuration
            || node.attribute("version") != Some("2.20")
        {
            return Err(invalid("html", "unsupported_version"));
        }
        let mut registrations = node
            .children()
            .filter(|n| n.has_tag_name((xml::MD, "Configuration")))
            .flat_map(|n| {
                n.children()
                    .filter(|n| n.has_tag_name((xml::MD, "ChildObjects")))
            })
            .flat_map(|n| {
                n.children()
                    .filter(|n| n.has_tag_name((xml::MD, "Language")))
            });
        let bad = || invalid("languageObject", "invalid_language_descriptor");
        let mut names = BTreeSet::new();
        let mut codes = BTreeSet::new();
        let mut languages = Vec::new();
        for registration in &mut registrations {
            let name = registration
                .text()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(bad)?;
            if !names.insert(name.to_lowercase()) {
                return Err(invalid("languageObject", "ambiguous_language"));
            }
            let id = ObjectId::from_parts(None, MetadataKind::Language.as_str(), name);
            let descriptor = self
                .source
                .object_descriptor(&id)
                .map_err(WorkspaceError::Source)?
                .ok_or_else(bad)?;
            let raw = inputs.required(root, &descriptor.path)?;
            let code = read_language_code(&raw, name)?;
            if !codes.insert(code.to_ascii_lowercase()) {
                return Err(invalid("languageObject", "ambiguous_language"));
            }
            if portable_language(&code) {
                languages.push(HtmlCreationLanguage {
                    object: id,
                    name: name.to_owned(),
                    code,
                });
            }
        }
        Ok(languages)
    }
}

fn read_language_code(raw: &[u8], expected_name: &str) -> Result<String, ObjectError> {
    let bad = || invalid("languageObject", "invalid_language_descriptor");
    let document = xml::document(text(raw)?)?;
    let root = document.root_element();
    let mut objects = root.children().filter(roxmltree::Node::is_element);
    let lang = objects
        .next()
        .filter(|n| n.has_tag_name((xml::MD, "Language")))
        .ok_or_else(bad)?;
    if root.attribute("version") != Some("2.20") || objects.next().is_some() {
        return Err(bad());
    }
    let mut properties = lang
        .children()
        .filter(|n| n.has_tag_name((xml::MD, "Properties")));
    let props = properties.next().ok_or_else(bad)?;
    if properties.next().is_some() {
        return Err(bad());
    }
    let field = |key| -> Result<&str, ObjectError> {
        let mut nodes = props.children().filter(|n| n.has_tag_name((xml::MD, key)));
        let node = nodes.next().ok_or_else(bad)?;
        if nodes.next().is_some() || node.children().count() != 1 {
            return Err(bad());
        }
        node.text().filter(|s| !s.is_empty()).ok_or_else(bad)
    };
    if field("Name")? != expected_name {
        return Err(bad());
    }
    Ok(field("LanguageCode")?.to_owned())
}
