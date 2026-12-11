//! Read a form from a bounded repository side, not from the active workspace.

use std::{
    fs, io,
    path::{Component, Path},
    sync::Arc,
};

use crate::{
    application,
    config::{FILE_NAME, ManifestConfig},
    project::{
        ProjectType, SourceFormat,
        designer_source::{self, SnapshotFiles},
        metadata_model::{MetadataKind, NodeId, ObjectId, ProjectScope},
        metadata_workspace::ProjectSession,
    },
};

use super::{FormPreview, FormPreviewInput, context::load_with_snapshot};

/// A standalone configuration resolved from the provided immutable input set.
pub struct ScmFormSnapshot {
    pub preview: FormPreview,
    pub platform_854: bool,
}

/// Reuse the normal form loader, fetching its point inputs from the selected repository side.
///
/// A workspace, external configuration reference or non-Designer project needs more context
/// than this transport can supply. In that case callers can display an explicit XML-only fallback.
///
/// # Errors
/// Returns an error when the side cannot supply a valid standalone configuration and exact managed form.
pub fn scm_snapshot(
    path: &Path,
    fetch: impl FnMut(&Path) -> io::Result<Option<Vec<u8>>> + Send + 'static,
) -> Result<ScmFormSnapshot, io::Error> {
    let invalid = || io::Error::other("standalone form snapshot unavailable");
    if path.file_name().and_then(|name| name.to_str()) != Some("Form.xml")
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(invalid());
    }
    let files = Arc::new(SnapshotFiles::new(fetch)?);
    let absolute = files.root().join(path);
    let mut selected = None;
    for root in path.parent().ok_or_else(invalid)?.ancestors() {
        let candidate = files.root().join(root).join(FILE_NAME);
        files.hydrate(&candidate).map_err(|_| invalid())?;
        let manifest = match fs::read_to_string(candidate) {
            Ok(manifest) => manifest,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let manifest = ManifestConfig::from_toml(manifest.trim_start_matches('\u{feff}'))
            .map_err(|_| invalid())?;
        let ManifestConfig::Project(config) = manifest else {
            return Err(invalid());
        };
        // A parent workspace changes normal IDE selection and effective options. Refuse even
        // though the nearest member alone could be rendered from its bytes.
        if selected.is_none() {
            selected = Some(
                config
                    .into_project(files.root().join(root))
                    .map_err(|_| invalid())?,
            );
        }
    }
    let project = selected.ok_or_else(invalid)?;
    if project.configuration().project_type() != ProjectType::Configuration
        || project.configuration().source_format() != SourceFormat::DesignerXml
    {
        return Err(invalid());
    }
    let relative = absolute
        .strip_prefix(project.source())
        .map_err(|_| invalid())?;
    files
        .hydrate(&project.source().join("Configuration.xml"))
        .map_err(|_| invalid())?;
    let platform_854 = project
        .configuration()
        .build_settings()
        .platform_version()
        .is_some_and(|version| version.series_components() == [8, 5, 4]);
    let context = application::standalone_snapshot(&project).map_err(|_| invalid())?;
    let designer = designer_source::open_snapshot_project(
        project.clone(),
        ProjectScope::Standalone,
        files.clone(),
    )
    .map_err(|_| invalid())?;
    let mut session = ProjectSession::open(designer).map_err(|_| invalid())?;
    let navigation = session
        .reveal_source(relative)
        .map_err(|_| invalid())?
        .ok_or_else(invalid)?;
    let owner: &ObjectId = match navigation.ancestry.last() {
        Some(NodeId::Object(owner)) => owner,
        _ => return Err(invalid()),
    };
    let object = session.object(owner).map_err(|_| invalid())?;
    if !matches!(object.kind, MetadataKind::Form | MetadataKind::CommonForm) {
        return Err(invalid());
    }
    let preview = load_with_snapshot(
        &context,
        project.source(),
        owner,
        FormPreviewInput::default(),
        Some(files),
    )
    .map_err(|_| invalid())?;
    Ok(ScmFormSnapshot {
        preview,
        platform_854,
    })
}
