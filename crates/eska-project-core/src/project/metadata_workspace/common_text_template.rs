//! Byte-preserving replacement of declared Designer text template payloads.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_edit::{EditError, snapshot_bytes},
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, invalid,
        inventory::{InputChecks, Inputs},
        xml::{self, MD},
    },
    metadata_rename::{inventory::Inventory, transaction::Guard},
    metadata_write::FileChange,
    source_lock::SourceLease,
};

pub const MAX_COMMON_TEMPLATE_TEXT_BYTES: usize = 4 * 1024 * 1024;
pub(super) const PAYLOAD: &str = "Ext/Template.txt";
pub(super) const HTML_MANIFEST: &str = "Ext/Template.xml";
const HTML_PAGES: &str = "Ext/Template";
pub(super) const EXTRNPROPS: &str = "http://v8.1c.ru/8.3/xcf/extrnprops";

#[derive(Clone, Copy)]
enum Target<'a> {
    Text,
    Html(&'a str),
}

impl Target<'_> {
    const fn kind(self) -> &'static str {
        match self {
            Self::Text => "TextDocument",
            Self::Html(_) => "HTMLDocument",
        }
    }

    const fn key(self) -> &'static str {
        match self {
            Self::Text => "common-text-template",
            Self::Html(_) => "common-html-template",
        }
    }

    const fn field(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Html(_) => "html",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TemplateFinalEol {
    None,
    Lf,
    CrLf,
    Cr,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateLineEndings {
    pub lf: usize,
    pub cr_lf: usize,
    pub cr: usize,
    pub final_eol: TemplateFinalEol,
}

impl TemplateLineEndings {
    fn from_bytes(bytes: &[u8]) -> Self {
        let mut lines = Self {
            lf: 0,
            cr_lf: 0,
            cr: 0,
            final_eol: TemplateFinalEol::None,
        };
        let mut previous_cr = false;
        for &byte in bytes {
            match byte {
                b'\r' => lines.cr += 1,
                b'\n' if previous_cr => {
                    lines.cr -= 1;
                    lines.cr_lf += 1;
                }
                b'\n' => lines.lf += 1,
                _ => {}
            }
            previous_cr = byte == b'\r';
        }
        lines.final_eol = if bytes.ends_with(b"\r\n") {
            TemplateFinalEol::CrLf
        } else if bytes.ends_with(b"\n") {
            TemplateFinalEol::Lf
        } else if previous_cr {
            TemplateFinalEol::Cr
        } else {
            TemplateFinalEol::None
        };
        lines
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateText {
    pub byte_length: usize,
    pub snapshot: String,
    pub bom: bool,
    pub line_endings: TemplateLineEndings,
}

impl TemplateText {
    /// Summarize the exact UTF-8 bytes accepted as a text template.
    ///
    /// # Errors
    /// Rejects empty, oversized, invalid UTF-8 and NUL-containing files.
    pub fn validate(bytes: &[u8]) -> Result<Self, ObjectError> {
        if bytes.len() > MAX_COMMON_TEMPLATE_TEXT_BYTES {
            return Err(invalid("text", "too_large"));
        }
        let bom = bytes.starts_with(b"\xef\xbb\xbf");
        let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        if body.is_empty() || body.contains(&0) || std::str::from_utf8(body).is_err() {
            return Err(invalid("text", "invalid_text"));
        }
        Ok(Self {
            byte_length: bytes.len(),
            snapshot: snapshot_bytes(bytes),
            bom,
            line_endings: TemplateLineEndings::from_bytes(body),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonTextTemplateState {
    pub snapshot: String,
    pub writable: bool,
    pub text: TemplateText,
    pub path: PathBuf,
    #[serde(skip)]
    pub source_paths: [PathBuf; 3],
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonTextTemplateEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub before: TemplateText,
    pub after: TemplateText,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonHtmlTemplateState {
    #[serde(flatten)]
    pub page: CommonTextTemplateState,
    pub manifest: PathBuf,
    pub language: String,
    pub languages: Vec<String>,
}

struct TemplateLayout {
    current: ProjectSession,
    root: PathBuf,
    owner: PathBuf,
    root_descriptor: PathBuf,
    descriptor: PathBuf,
    inputs: Inputs,
    manifest: Option<(PathBuf, Vec<String>)>,
}

struct Source {
    state: CommonTextTemplateState,
    inputs: Inputs,
    bytes: Vec<u8>,
    manifest: Option<(PathBuf, Vec<String>)>,
}

impl ProjectSession {
    /// Inspect an existing declared text template in the main configuration.
    ///
    /// # Errors
    /// Rejects unknown templates and unsupported layouts, versions and encodings.
    pub fn common_text_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self.template_source(id, Target::Text)?.state)
    }

    /// Preview or apply an exact replacement of the existing text payload.
    ///
    /// # Errors
    /// Rejects invalid text, protected sources and any mismatch with the reviewed byte digests.
    pub fn replace_common_text_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(id, Target::Text, expected, bytes, output)
    }

    /// Inspect one existing language page declared by a common HTML template.
    ///
    /// # Errors
    /// Rejects missing or ambiguous languages and unsupported descriptor or manifest layout.
    pub fn common_html_template(
        &self,
        id: &ObjectId,
        language: &str,
    ) -> Result<CommonHtmlTemplateState, ObjectError> {
        let source = self.template_source(id, Target::Html(language))?;
        let (manifest, languages) = source.manifest.ok_or(EditError::Conflict)?;
        Ok(CommonHtmlTemplateState {
            page: source.state,
            manifest,
            language: language.into(),
            languages,
        })
    }

    /// Preview or apply an exact UTF-8 byte replacement for one declared page.
    ///
    /// # Errors
    /// Rejects unsupported layouts, stale previews, invalid encodings and protected sources.
    pub fn replace_common_html_template(
        &mut self,
        id: &ObjectId,
        language: &str,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(id, Target::Html(language), expected, bytes, output)
    }

    fn replace_template_page(
        &mut self,
        id: &ObjectId,
        target: Target<'_>,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        let after = TemplateText::validate(bytes)?;
        // Acquire the transaction guard before reopening the source for publication.
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let Source {
            state,
            inputs,
            bytes: previous,
            ..
        } = self.template_source(id, target)?;
        if expected != state.snapshot {
            return Err(EditError::Conflict.into());
        }
        if !state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let changed = previous != bytes;
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&(target.key(), expected, &state.path, &after.snapshot))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if let Some(output) = output
            && output != reviewed
        {
            return Err(EditError::Conflict.into());
        }
        let result_snapshot = if changed {
            inputs.snapshot_replacing(&(target.key(), id), &state.path, bytes)?
        } else {
            state.snapshot.clone()
        };
        let paths = if changed {
            vec![state.path.clone()]
        } else {
            Vec::new()
        };
        if let Some(guard) = guard
            && changed
        {
            let root = self.project().source();
            let dependencies: Vec<_> = inputs.files.keys().map(|path| root.join(path)).collect();
            let _lease = SourceLease::acquire_batch(self.project().root(), &dependencies).map_err(
                |error| {
                    if error.kind() == std::io::ErrorKind::WouldBlock {
                        EditError::Busy
                    } else {
                        EditError::Io(error)
                    }
                },
            )?;
            InputChecks::capture(&inputs)?.verify(root)?;
            self.generation
                .checked_add(1)
                .ok_or(WorkspaceError::GenerationExhausted)?;
            guard.publish_files(
                root,
                &[FileChange {
                    path: state.path,
                    before: Some(previous),
                    after: Some(bytes.to_vec()),
                }],
                &[],
            )?;
            self.changed_paths(&paths)
                .map_err(|error| ObjectError::Committed(Box::new(error)))?;
        }
        Ok(CommonTextTemplateEdit {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            result_snapshot,
            changed,
            before: state.text,
            after,
            paths,
        })
    }

    /// Discover language codes from the existing verified manifest without loading a page.
    ///
    /// # Errors
    /// Rejects unsupported versions, template types, manifests and inventories.
    pub fn common_html_template_languages(
        &self,
        id: &ObjectId,
    ) -> Result<Vec<String>, ObjectError> {
        self.template_layout(id, Target::Html(""))?
            .manifest
            .map(|(_, languages)| languages)
            .ok_or_else(|| EditError::Conflict.into())
    }

    fn template_layout(
        &self,
        id: &ObjectId,
        target: Target<'_>,
    ) -> Result<TemplateLayout, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        let entry = current.reveal_declared_object(id)?;
        if entry.kind != MetadataKind::CommonTemplate
            || current.project().configuration().project_type() != ProjectType::Configuration
        {
            return Err(ObjectError::Unsupported(entry.kind));
        }
        let descriptor = current
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?
            .path;
        let root_descriptor = current.source.descriptor().to_owned();
        let owner = descriptor.with_extension("");
        let root = current.project().source().to_owned();
        let mut inputs = Inputs::default();
        let root_xml = inputs.required(&root, &root_descriptor)?;
        let descriptor_xml = inputs.required(&root, &descriptor)?;
        verify_descriptor(&root_xml, &descriptor_xml, &entry.name, target)?;
        if !inputs.directory(&root, &owner)? {
            return Err(invalid(target.field(), "unsupported_layout"));
        }
        let inventory = Inventory::read(&root.join(&owner), &[]).map_err(EditError::Io)?;
        let manifest = match target {
            Target::Text => {
                if inventory.files != [PathBuf::from(PAYLOAD)]
                    || inventory.directories.len() != 1
                    || !inventory.directories.contains(Path::new("Ext"))
                {
                    return Err(invalid("text", "unsupported_layout"));
                }
                None
            }
            Target::Html(_) => {
                let manifest = owner.join(HTML_MANIFEST);
                let bytes = inputs
                    .read_with_limit(&root, &manifest, 64 * 1024)?
                    .ok_or_else(|| invalid("html", "unsupported_layout"))?;
                let languages = html_languages(&bytes)?;
                let mut expected = Vec::with_capacity(languages.len() + 1);
                expected.push(PathBuf::from(HTML_MANIFEST));
                expected.extend(languages.iter().map(|lang| html_path(lang)));
                expected.sort();
                if inventory.files != expected
                    || inventory.directories.len() != 2
                    || !inventory.directories.contains(Path::new("Ext"))
                    || !inventory.directories.contains(Path::new(HTML_PAGES))
                {
                    return Err(invalid("html", "unsupported_layout"));
                }
                Some((manifest, languages))
            }
        };
        inputs.observe_inventory(&owner, &[], &inventory);
        Ok(TemplateLayout {
            current,
            root,
            owner,
            root_descriptor,
            descriptor,
            inputs,
            manifest,
        })
    }

    fn template_source(&self, id: &ObjectId, target: Target<'_>) -> Result<Source, ObjectError> {
        let TemplateLayout {
            mut current,
            root,
            owner,
            root_descriptor,
            descriptor,
            mut inputs,
            manifest,
        } = self.template_layout(id, target)?;
        let path = match target {
            Target::Text => owner.join(PAYLOAD),
            Target::Html(language) => {
                if !manifest
                    .as_ref()
                    .is_some_and(|(_, languages)| languages.iter().any(|entry| entry == language))
                {
                    return Err(invalid("language", "undeclared_language"));
                }
                owner.join(html_path(language))
            }
        };
        let bytes = inputs
            .read_with_limit(&root, &path, MAX_COMMON_TEMPLATE_TEXT_BYTES as u64)?
            .ok_or(EditError::Conflict)?;
        let text = TemplateText::validate(&bytes)?;
        let writable = [&descriptor, &path]
            .into_iter()
            .try_fold(true, |writable, relative| {
                Ok::<_, ObjectError>(
                    writable
                        && current.can_edit(id, relative)?
                        && !fs::metadata(root.join(relative))
                            .map_err(EditError::Io)?
                            .permissions()
                            .readonly(),
                )
            })?;
        let snapshot = inputs.snapshot(&(target.key(), id))?;
        let state = CommonTextTemplateState {
            snapshot,
            writable,
            text,
            source_paths: [root_descriptor, descriptor, path.clone()],
            path,
        };
        Ok(Source {
            state,
            inputs,
            bytes,
            manifest,
        })
    }
}

fn verify_descriptor(
    root: &[u8],
    descriptor: &[u8],
    name: &str,
    target: Target<'_>,
) -> Result<(), ObjectError> {
    let root = xml::document(std::str::from_utf8(root).map_err(|_| EditError::InvalidXml)?)?;
    let descriptor =
        xml::document(std::str::from_utf8(descriptor).map_err(|_| EditError::InvalidXml)?)?;
    let version = root.root_element().attribute("version");
    let body = descriptor.root_element();
    let supported = match target {
        Target::Text => matches!(version, Some("2.20" | "2.22")),
        Target::Html(_) => version == Some("2.20"),
    };
    if !supported || body.attribute("version") != version {
        return Err(invalid(target.field(), "unsupported_version"));
    }
    let mut declared = root
        .root_element()
        .children()
        .filter(|node| node.has_tag_name((MD, "Configuration")))
        .flat_map(|node| {
            node.children()
                .filter(|node| node.has_tag_name((MD, "ChildObjects")))
        })
        .flat_map(|node| {
            node.children()
                .filter(|node| node.has_tag_name((MD, "CommonTemplate")))
        })
        .filter(|node| node.text().map(str::trim) == Some(name));
    if declared.next().is_none() || declared.next().is_some() {
        return Err(EditError::Conflict.into());
    }
    let mut objects = body.children().filter(roxmltree::Node::is_element);
    let object = objects
        .next()
        .filter(|node| node.has_tag_name((MD, "CommonTemplate")))
        .ok_or(EditError::InvalidXml)?;
    if objects.next().is_some() {
        return Err(EditError::InvalidXml.into());
    }
    let mut properties = object
        .children()
        .filter(|node| node.has_tag_name((MD, "Properties")));
    let props = properties.next().ok_or(EditError::InvalidXml)?;
    if properties.next().is_some() {
        return Err(EditError::InvalidXml.into());
    }
    let field = |key, value| {
        let mut fields = props.children().filter(|node| node.has_tag_name((MD, key)));
        fields.next().and_then(|node| node.text()).map(str::trim) == Some(value)
            && fields.next().is_none()
    };
    if !field("TemplateType", target.kind()) || !field("Name", name) {
        return Err(invalid(target.field(), "unsupported_type"));
    }
    if object.descendants().any(|node| {
        node.has_tag_name((MD, "ObjectBelonging")) && node.text().map(str::trim) == Some("Adopted")
    }) {
        return Err(EditError::ReadOnly.into());
    }
    Ok(())
}

pub(super) fn html_path(language: &str) -> PathBuf {
    Path::new(HTML_PAGES).join(format!("{language}.html"))
}

fn html_languages(bytes: &[u8]) -> Result<Vec<String>, ObjectError> {
    let bad = || invalid("html", "unsupported_layout");
    let source = std::str::from_utf8(bytes).map_err(|_| bad())?;
    let document = xml::document(source).map_err(|_| bad())?;
    let root = document.root_element();
    if !root.has_tag_name((EXTRNPROPS, "Help"))
        || root.attribute("version") != Some("2.20")
        || root.attributes().len() != 1
    {
        return Err(bad());
    }
    let mut languages = Vec::new();
    let mut normalized = BTreeSet::new();
    for entry in root.children() {
        if entry.is_comment()
            || entry.is_text() && entry.text().is_some_and(|text| text.trim().is_empty())
        {
            continue;
        }
        if !entry.has_tag_name((EXTRNPROPS, "Page"))
            || entry.attributes().len() != 0
            || entry.children().count() != 1
            || languages.len() == 32
        {
            return Err(bad());
        }
        let language = entry.text().ok_or_else(bad)?;
        if !portable_language(language) || !normalized.insert(language.to_ascii_lowercase()) {
            return Err(bad());
        }
        languages.push(language.to_owned());
    }
    if languages.is_empty() {
        return Err(bad());
    }
    Ok(languages)
}

// The first slice accepts portable stems only, not a path and not a locale
// inferred from the host UI. Preserve the exact case of accepted codes.
pub(super) fn portable_language(language: &str) -> bool {
    if language.len() > 32 {
        return false;
    }
    let mut parts = language.split(['-', '_']);
    let Some(primary) = parts.next() else {
        return false;
    };
    (2..=3).contains(&primary.len())
        && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
        && !matches!(
            language.to_ascii_lowercase().as_str(),
            "con" | "prn" | "aux" | "nul"
        )
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}
