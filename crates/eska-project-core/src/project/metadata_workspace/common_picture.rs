//! Safe first authoring lane for own, static PNG common pictures.

use std::{fs, io::Cursor, path::PathBuf};

use serde::Serialize;

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_edit::{EditError, snapshot_bytes},
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, invalid,
        inventory::{InputChecks, Inputs, target_directories},
        xml,
    },
    metadata_rename::{inventory::Inventory, transaction::Guard},
    metadata_write::{DirectoryChange, FileChange},
    source_lock::SourceLease,
};

pub const MAX_COMMON_PNG_BYTES: usize = 4 * 1024 * 1024;
const MAX_DECODE_BYTES: usize = 32 * 1024 * 1024;
const WRAPPER: &str = "Ext/Picture.xml";
const PNG: &str = "Ext/Picture/Picture.png";
const EXTERNAL: &str = "http://v8.1c.ru/8.3/xcf/extrnprops";

#[derive(Clone, Copy, Debug, Serialize)]
pub struct CommonPng {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonPictureState {
    pub snapshot: String,
    pub writable: bool,
    pub image: Option<CommonPng>,
    #[serde(skip)]
    pub source_paths: [PathBuf; 4],
    #[serde(skip)]
    pub original_png: Option<Vec<u8>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonPictureEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub changed: bool,
    pub before: Option<CommonPng>,
    pub after: CommonPng,
    pub paths: Vec<PathBuf>,
}

struct Source {
    inputs: Inputs,
    paths: [PathBuf; 4],
    version: String,
    bytes: Option<Vec<u8>>,
    state: CommonPictureState,
}

struct Plan {
    summary: CommonPictureEdit,
    files: Vec<FileChange>,
    directories: Vec<DirectoryChange>,
    checks: InputChecks,
    dependencies: Vec<PathBuf>,
}

impl ProjectSession {
    /// Read the exact state of a declared empty or static PNG common picture.
    ///
    /// # Errors
    /// Rejects other resource layouts, malformed or unsupported pictures and undeclared objects.
    pub fn common_picture_state(&self, id: &ObjectId) -> Result<CommonPictureState, ObjectError> {
        let Source {
            paths,
            bytes,
            mut state,
            ..
        } = self.common_png_source(id)?;
        state.source_paths = paths;
        state.original_png = bytes;
        Ok(state)
    }

    /// Preview or publish a local PNG without changing descriptor or consumer references.
    ///
    /// # Errors
    /// Rejects invalid PNGs, read-only sources, additional resources, and stale preview tokens.
    pub fn common_picture_png(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonPictureEdit, ObjectError> {
        let photo = validate_png(bytes)?;
        if let Some(output) = output {
            let guard = Guard::acquire(self.project().root())?;
            guard.check_clear(self.project().source())?;
            let plan = self.plan_common_png(id, expected, bytes, photo)?;
            if plan.summary.output_snapshot != output {
                return Err(EditError::Conflict.into());
            }
            if plan.summary.changed {
                let root = self.project().source();
                let paths: Vec<_> = plan
                    .dependencies
                    .iter()
                    .map(|path| root.join(path))
                    .collect();
                let _lease =
                    SourceLease::acquire_batch(self.project().root(), &paths).map_err(|error| {
                        if error.kind() == std::io::ErrorKind::WouldBlock {
                            EditError::Busy
                        } else {
                            EditError::Io(error)
                        }
                    })?;
                plan.checks.verify(root)?;
                self.generation
                    .checked_add(1)
                    .ok_or(WorkspaceError::GenerationExhausted)?;
                guard.publish_files(root, &plan.files, &plan.directories)?;
                self.changed_paths(&plan.summary.paths)
                    .map_err(|error| ObjectError::Committed(Box::new(error)))?;
            }
            Ok(plan.summary)
        } else {
            Ok(self.plan_common_png(id, expected, bytes, photo)?.summary)
        }
    }

    fn plan_common_png(
        &self,
        id: &ObjectId,
        expected: &str,
        image: &[u8],
        photo: CommonPng,
    ) -> Result<Plan, ObjectError> {
        let Source {
            mut inputs,
            paths,
            version,
            bytes,
            state,
        } = self.common_png_source(id)?;
        if state.snapshot != expected {
            return Err(EditError::Conflict.into());
        }
        if !state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let [_, _, wrapper, png] = paths;
        let mut files = Vec::new();
        if bytes.is_none() {
            files.push(FileChange {
                path: wrapper,
                before: None,
                after: Some(initial_wrapper(&version).into_bytes()),
            });
        }
        if bytes.as_deref() != Some(image) {
            files.push(FileChange {
                path: png,
                before: bytes,
                after: Some(image.to_vec()),
            });
        }
        let directories =
            target_directories(self.project().source(), &mut inputs, &files, Vec::new())?;
        let checks = InputChecks::capture(&inputs)?;
        // A lease hashes existing physical identities. Absent targets remain pinned by InputChecks.
        let dependencies = inputs
            .files
            .iter()
            .filter(|(_, bytes)| bytes.is_some())
            .map(|(path, _)| path.clone())
            .collect();
        let paths = files.iter().map(|file| file.path.clone()).collect();
        let outputs: Vec<_> = files
            .iter()
            .map(|file| (&file.path, file.after.as_deref().map(snapshot_bytes)))
            .collect();
        let hash = serde_json::to_vec(&(expected, snapshot_bytes(image), &outputs, &directories))
            .map_err(|_| EditError::InvalidValue)?;
        let summary = CommonPictureEdit {
            snapshot: state.snapshot,
            output_snapshot: snapshot_bytes(&hash),
            changed: !files.is_empty(),
            before: state.image,
            after: photo,
            paths,
        };
        Ok(Plan {
            summary,
            files,
            directories,
            checks,
            dependencies,
        })
    }

    fn common_png_source(&self, id: &ObjectId) -> Result<Source, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        let entry = current.reveal_declared_object(id)?;
        let project_type = current.project().configuration().project_type();
        let extension = project_type == ProjectType::Extension;
        if entry.kind != MetadataKind::CommonPicture
            || !matches!(
                project_type,
                ProjectType::Configuration | ProjectType::Extension
            )
        {
            return Err(ObjectError::Unsupported(entry.kind));
        }
        let descriptor = current
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?
            .path;
        let root_desc = current.source.descriptor().to_owned();
        let owner = descriptor.with_extension("");
        let wrapper = owner.join(WRAPPER);
        let png = owner.join(PNG);
        let root = current.project().source().to_owned();
        let mut inputs = Inputs::default();
        if extension && !current.own_extension_picture_220(id, &mut inputs)? {
            return Err(EditError::ReadOnly.into());
        }
        let _ = inputs.required(&root, &root_desc)?;
        let version = descriptor_version(&inputs.required(&root, &descriptor)?)?;
        let bytes = checked_bundle(
            &root,
            &owner,
            &wrapper,
            &png,
            &mut inputs,
            extension.then_some("2.20"),
        )?;
        let image = bytes.as_deref().map(validate_png).transpose()?;
        let snapshot = inputs.snapshot(id)?;
        let writable = writable(
            &mut current,
            id,
            [&descriptor, &wrapper, &png],
            &root,
            bytes.is_some(),
        )?;
        Ok(Source {
            inputs,
            paths: [root_desc, descriptor, wrapper, png],
            version,
            bytes,
            state: CommonPictureState {
                snapshot,
                writable,
                image,
                source_paths: Default::default(),
                original_png: None,
            },
        })
    }
}

fn checked_bundle(
    root: &std::path::Path,
    owner: &std::path::Path,
    wrapper: &std::path::Path,
    png: &std::path::Path,
    inputs: &mut Inputs,
    required_version: Option<&str>,
) -> Result<Option<Vec<u8>>, ObjectError> {
    let inventory = if inputs.directory(root, owner)? {
        let inventory = Inventory::read(&root.join(owner), &[]).map_err(EditError::Io)?;
        inputs.observe_inventory(owner, &[], &inventory);
        Some(inventory)
    } else {
        None
    };
    if inventory
        .as_ref()
        .is_none_or(|value| value.files.is_empty() && value.directories.is_empty())
    {
        // Admit an initially empty own object only; partial/alternative forms stay distinguishable.
        if inputs.read(root, wrapper)?.is_some() || inputs.read(root, png)?.is_some() {
            return Err(EditError::Conflict.into());
        }
        return Ok(None);
    }
    let inventory = inventory.ok_or(EditError::Conflict)?;
    if inventory.files.len() != 2
        || !inventory.files.contains(&PathBuf::from(WRAPPER))
        || !inventory.files.contains(&PathBuf::from(PNG))
        || inventory.directories.len() != 2
        || !inventory.directories.contains(&PathBuf::from("Ext"))
        || !inventory
            .directories
            .contains(&PathBuf::from("Ext/Picture"))
    {
        return Err(invalid("picture", "unsupported_layout"));
    }
    verify_wrapper(&inputs.required(root, wrapper)?, required_version)?;
    Ok(Some(inputs.required(root, png)?))
}

fn writable(
    current: &mut ProjectSession,
    id: &ObjectId,
    paths: [&PathBuf; 3],
    root: &std::path::Path,
    has_picture: bool,
) -> Result<bool, ObjectError> {
    for (index, path) in paths.into_iter().enumerate() {
        if !current.can_edit(id, path)?
            || (has_picture || index == 0)
                && fs::metadata(root.join(path))
                    .map_err(EditError::Io)?
                    .permissions()
                    .readonly()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn descriptor_version(bytes: &[u8]) -> Result<String, ObjectError> {
    let input = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let document = xml::document(input)?;
    let version = document
        .root_element()
        .attribute("version")
        .unwrap_or("2.20");
    if !version.strip_prefix("2.").is_some_and(|part| {
        (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
    }) {
        return Err(EditError::InvalidXml.into());
    }
    Ok(version.to_owned())
}

fn verify_wrapper(input: &[u8], required_version: Option<&str>) -> Result<(), ObjectError> {
    if input.len() > 64 * 1024 {
        return Err(EditError::InvalidXml.into());
    }
    let text = std::str::from_utf8(input).map_err(|_| EditError::InvalidXml)?;
    let doc = xml::document(text)?;
    let root = doc.root_element();
    if required_version.is_some_and(|version| root.attribute("version") != Some(version)) {
        return Err(invalid("picture", "unsupported_layout"));
    }
    let mut values = root.children().filter(roxmltree::Node::is_element);
    let value = values
        .next()
        .filter(|n| n.has_tag_name((EXTERNAL, "Picture")))
        .ok_or(EditError::InvalidXml)?;
    if !root.has_tag_name((EXTERNAL, "ExtPicture")) || values.next().is_some() {
        return Err(EditError::InvalidXml.into());
    }
    let mut abs = value
        .children()
        .filter(|n| n.has_tag_name((xml::XR, "Abs")));
    let name = abs.next().and_then(|n| n.text()).map(str::trim);
    if name != Some("Picture.png") || abs.next().is_some() {
        return Err(invalid("picture", "unsupported_layout"));
    }
    Ok(())
}

fn initial_wrapper(version: &str) -> String {
    format!(
        concat!(
            "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n",
            "<ExtPicture xmlns=\"http://v8.1c.ru/8.3/xcf/extrnprops\" xmlns:xr=\"http://v8.1c.ru/8.3/xcf/readable\" ",
            "xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" version=\"{}\">\r\n",
            "\t<Picture>\r\n\t\t<xr:Abs>Picture.png</xr:Abs>\r\n\t\t<xr:LoadTransparent>false</xr:LoadTransparent>\r\n",
            "\t</Picture>\r\n</ExtPicture>"
        ),
        version
    )
}

pub(super) fn validate_png(bytes: &[u8]) -> Result<CommonPng, ObjectError> {
    let invalid_png = |_| invalid("picture", "invalid_png");
    if bytes.len() > MAX_COMMON_PNG_BYTES || !bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82") {
        return Err(invalid("picture", "invalid_png"));
    }
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: MAX_DECODE_BYTES,
        },
    );
    let head = decoder.read_header_info().map_err(invalid_png)?;
    let photo = CommonPng {
        width: head.width,
        height: head.height,
    };
    if photo.width > 4096
        || photo.height > 4096
        || u64::from(photo.width) * u64::from(photo.height) > 4_194_304
    {
        return Err(invalid("picture", "image_too_large"));
    }
    let mut reader = decoder.read_info().map_err(invalid_png)?;
    if reader.info().animation_control.is_some() {
        return Err(invalid("picture", "animated_png"));
    }
    let size = reader
        .output_buffer_size()
        .filter(|size| *size <= MAX_DECODE_BYTES)
        .ok_or_else(|| invalid("picture", "image_too_large"))?;
    reader.next_frame(&mut vec![0; size]).map_err(invalid_png)?;
    reader.finish().map_err(invalid_png)?;
    Ok(photo)
}
