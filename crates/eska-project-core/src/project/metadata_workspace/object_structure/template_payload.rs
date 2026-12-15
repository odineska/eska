use std::{collections::BTreeSet, path::PathBuf};

use super::{ProjectSession, WorkspaceError};
use crate::project::metadata_workspace::common_text_template::{
    BINARY_PAYLOAD, EXTRNPROPS, HTML_MANIFEST, PAYLOAD, TemplateBinary, TemplateText, XML_PAYLOAD,
    exact_property, html_path, portable_language, reject_adopted, sole_object,
    validate_spreadsheet, verify_external_template_owner, verify_registration,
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
pub(super) enum ExternalTemplateKind {
    Spreadsheet,
    Text,
    Binary,
    HtmlRu,
}

impl ExternalTemplateKind {
    const fn descriptor_type(self) -> &'static str {
        match self {
            Self::Spreadsheet => "SpreadsheetDocument",
            Self::Text => "TextDocument",
            Self::Binary => "BinaryData",
            Self::HtmlRu => "HTMLDocument",
        }
    }

    const fn payload(self) -> &'static str {
        match self {
            Self::Spreadsheet => XML_PAYLOAD,
            Self::Text => PAYLOAD,
            Self::Binary => BINARY_PAYLOAD,
            Self::HtmlRu => HTML_MANIFEST,
        }
    }

    const fn field(self) -> &'static str {
        match self {
            Self::Spreadsheet => "spreadsheet",
            Self::Text => "text",
            Self::Binary => "payload",
            Self::HtmlRu => "html",
        }
    }

    fn validate(self, bytes: &[u8]) -> Result<(), ObjectError> {
        match self {
            Self::Spreadsheet => validate_spreadsheet(bytes).map(|_| ()),
            Self::Text | Self::HtmlRu => TemplateText::validate(bytes).map(|_| ()),
            Self::Binary => TemplateBinary::summarize(bytes).map(|_| ()),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum NestedTemplateKind {
    Spreadsheet(MetadataKind),
    External(ExternalTemplateKind),
}

impl NestedTemplateKind {
    pub(super) const fn initial<'a>(
        self,
        bytes: &'a [u8],
        owner: &'a ObjectId,
    ) -> InitialTemplate<'a> {
        match self {
            Self::Spreadsheet(kind) => InitialTemplate::NestedSpreadsheet(bytes, owner, kind),
            Self::External(kind) => InitialTemplate::External(bytes, owner, kind),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum InitialTemplate<'a> {
    Binary(&'a [u8]),
    Spreadsheet(&'a [u8]),
    NestedSpreadsheet(&'a [u8], &'a ObjectId, MetadataKind),
    External(&'a [u8], &'a ObjectId, ExternalTemplateKind),
    Text(&'a [u8]),
    Html {
        bytes: &'a [u8],
        language: &'a ObjectId,
    },
}

pub(super) enum TemplatePayload<'a> {
    Binary(&'a [u8]),
    Spreadsheet(&'a [u8]),
    External(&'a [u8], ExternalTemplateKind),
    Text(&'a [u8]),
    Html { bytes: &'a [u8], code: String },
}

impl TemplatePayload<'_> {
    pub(super) const fn kind(&self) -> &'static str {
        match self {
            Self::Binary(_) => "BinaryData",
            Self::Spreadsheet(_) => "SpreadsheetDocument",
            Self::External(_, kind) => kind.descriptor_type(),
            Self::Text(_) => "TextDocument",
            Self::Html { .. } => "HTMLDocument",
        }
    }

    pub(super) fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        match self {
            Self::Binary(bytes) => vec![(PathBuf::from(BINARY_PAYLOAD), bytes.to_vec())],
            Self::External(bytes, ExternalTemplateKind::HtmlRu) => Self::Html {
                bytes,
                code: "ru".into(),
            }
            .files(),
            Self::External(bytes, kind) => vec![(PathBuf::from(kind.payload()), bytes.to_vec())],
            Self::Spreadsheet(bytes) => {
                vec![(PathBuf::from(XML_PAYLOAD), bytes.to_vec())]
            }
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
            Self::Binary(bytes) | Self::Spreadsheet(bytes) => {
                let spreadsheet = matches!(self, Self::Spreadsheet(_));
                let root = project.project().source();
                let configuration = inputs.required(root, project.source.descriptor())?;
                let document = xml::document(text(&configuration)?)?;
                let version = document.root_element().attribute("version");
                let supported_version = matches!(version, Some("2.20" | "2.22"))
                    || !spreadsheet && version == Some("2.21");
                if project.source.root().kind() != MetadataKind::Configuration || !supported_version
                {
                    return Err(invalid(
                        if spreadsheet {
                            "spreadsheet"
                        } else {
                            "payload"
                        },
                        "unsupported_version",
                    ));
                }
                if spreadsheet {
                    validate_spreadsheet(bytes)?;
                    Ok(TemplatePayload::Spreadsheet(bytes))
                } else {
                    TemplateBinary::summarize(bytes)?;
                    Ok(TemplatePayload::Binary(bytes))
                }
            }
            Self::NestedSpreadsheet(bytes, owner, kind) => {
                verify_spreadsheet_owner(project, inputs, owner, kind)?;
                validate_spreadsheet(bytes)?;
                Ok(TemplatePayload::Spreadsheet(bytes))
            }
            Self::External(bytes, owner, kind) => {
                if project.source.root().id() != owner {
                    return Err(invalid(kind.field(), "unsupported_owner"));
                }
                let root =
                    inputs.required(project.project().source(), project.source.descriptor())?;
                let xml = xml::document(text(&root)?)?;
                let tag = verify_external_template_owner(
                    project.project().configuration().project_type(),
                    owner,
                    xml.root_element(),
                    kind.field(),
                )?;
                if matches!(kind, ExternalTemplateKind::HtmlRu)
                    && (tag != "ExternalDataProcessor"
                        || xml.root_element().attribute("version") != Some("2.20"))
                {
                    return Err(invalid(kind.field(), "unsupported_version"));
                }
                kind.validate(bytes)?;
                Ok(TemplatePayload::External(bytes, kind))
            }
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

fn verify_spreadsheet_owner(
    project: &ProjectSession,
    inputs: &mut Inputs,
    owner: &ObjectId,
    kind: MetadataKind,
) -> Result<(), ObjectError> {
    let invalid_owner = || match kind {
        MetadataKind::Document => invalid("document", "undeclared_document"),
        MetadataKind::Report => invalid("report", "undeclared_report"),
        MetadataKind::DataProcessor => invalid("dataProcessor", "undeclared_data_processor"),
        _ => invalid("spreadsheet", "unsupported_owner"),
    };
    let root = project.project().source();
    let configuration = inputs.required(root, project.source.descriptor())?;
    let configuration = xml::document(text(&configuration)?)?;
    let descriptor = project
        .source
        .object_descriptor(owner)
        .map_err(WorkspaceError::Source)?
        .ok_or_else(invalid_owner)?;
    let owner_xml = inputs.required(root, &descriptor.path)?;
    let owner_xml = xml::document(text(&owner_xml)?)?;
    let version = configuration.root_element().attribute("version");
    let supported_version = matches!(version, Some("2.20" | "2.22"))
        || matches!(kind, MetadataKind::Report | MetadataKind::DataProcessor)
            && version == Some("2.21");
    if project.source.root().kind() != MetadataKind::Configuration
        || !supported_version
        || owner_xml.root_element().attribute("version") != version
    {
        return Err(invalid("spreadsheet", "unsupported_version"));
    }
    let object = sole_object(owner_xml.root_element(), kind.designer_tag())?;
    let name = xml::properties(object)?
        .children()
        .find(|field| field.has_tag_name((xml::MD, "Name")))
        .and_then(|field| field.text())
        .map(str::trim)
        .ok_or_else(invalid_owner)?;
    if !exact_property(object, "Name", name)?
        || ObjectId::from_parts(None, kind.as_str(), name) != *owner
    {
        return Err(invalid_owner());
    }
    verify_registration(
        configuration.root_element(),
        "Configuration",
        kind.designer_tag(),
        name,
    )?;
    reject_adopted(object)?;
    Ok(())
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

    pub(in crate::project::metadata_workspace) fn html_creation_languages_with_inputs(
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
