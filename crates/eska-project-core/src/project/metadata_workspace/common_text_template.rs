//! Byte-preserving replacement of declared Designer text template payloads.

use std::{fs, path::PathBuf};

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

struct Source {
    state: CommonTextTemplateState,
    inputs: Inputs,
    bytes: Vec<u8>,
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
        Ok(self.common_text_source(id)?.state)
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
        } = self.common_text_source(id)?;
        if expected != state.snapshot {
            return Err(EditError::Conflict.into());
        }
        if !state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let changed = previous != bytes;
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&(
                "common-text-template",
                expected,
                &state.path,
                &after.snapshot,
            ))
            .map_err(|_| EditError::InvalidValue)?,
        );
        if let Some(output) = output
            && output != reviewed
        {
            return Err(EditError::Conflict.into());
        }
        let result_snapshot = if changed {
            inputs.snapshot_replacing(&("common-text-template", id), &state.path, bytes)?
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

    fn common_text_source(&self, id: &ObjectId) -> Result<Source, ObjectError> {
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
        let path = owner.join(PAYLOAD);
        let root = current.project().source().to_owned();
        let mut inputs = Inputs::default();
        let root_xml = inputs.required(&root, &root_descriptor)?;
        let descriptor_xml = inputs.required(&root, &descriptor)?;
        verify_descriptor(&root_xml, &descriptor_xml, &entry.name)?;
        if !inputs.directory(&root, &owner)? {
            return Err(invalid("text", "unsupported_layout"));
        }
        let inventory = Inventory::read(&root.join(&owner), &[]).map_err(EditError::Io)?;
        if inventory.files != [PathBuf::from(PAYLOAD)]
            || inventory.directories.len() != 1
            || !inventory.directories.contains(&PathBuf::from("Ext"))
        {
            return Err(invalid("text", "unsupported_layout"));
        }
        inputs.observe_inventory(&owner, &[], &inventory);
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
        let snapshot = inputs.snapshot(&("common-text-template", id))?;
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
        })
    }
}

fn verify_descriptor(root: &[u8], descriptor: &[u8], name: &str) -> Result<(), ObjectError> {
    let root = xml::document(std::str::from_utf8(root).map_err(|_| EditError::InvalidXml)?)?;
    let descriptor =
        xml::document(std::str::from_utf8(descriptor).map_err(|_| EditError::InvalidXml)?)?;
    let version = root.root_element().attribute("version");
    let body = descriptor.root_element();
    if !matches!(version, Some("2.20" | "2.22")) || body.attribute("version") != version {
        return Err(invalid("text", "unsupported_version"));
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
    if !field("TemplateType", "TextDocument") || !field("Name", name) {
        return Err(invalid("text", "unsupported_type"));
    }
    if object.descendants().any(|node| {
        node.has_tag_name((MD, "ObjectBelonging")) && node.text().map(str::trim) == Some("Adopted")
    }) {
        return Err(EditError::ReadOnly.into());
    }
    Ok(())
}
