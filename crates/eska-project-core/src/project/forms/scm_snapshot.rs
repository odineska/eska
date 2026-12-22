//! Read a form from a bounded repository side, not from the active workspace.

use std::{
    fs, io,
    path::{Component, Path},
    sync::Arc,
};

use crate::{
    application,
    config::{FILE_NAME, ManifestConfig, WorkspaceConfig},
    project::{
        Project, ProjectType, SourceFormat,
        designer_source::{self, DesignerSource, SnapshotFiles},
        discovery::discover_context_within,
        metadata_model::{MetadataKind, ObjectId, ProjectScope},
        metadata_parser::{self, ParseIssue, PropertiesMode},
        object_model::logical_path_for_source,
    },
};

use super::{FormContextError, FormPreview, FormPreviewInput, context::load_with_snapshot};

/// A project-owned application resolved from the provided immutable input set.
pub struct ScmFormSnapshot {
    pub preview: FormPreview,
    pub platform_854: bool,
    pub automatic_commands_omitted: bool,
}

/// Reuse the normal form loader, fetching its point inputs from the selected repository side.
///
/// Only standalone configurations or unambiguous single-application workspaces with a
/// repository-owned base are resolved. Other layouts use an explicit XML-only fallback.
///
/// # Errors
/// Returns an error when the side cannot supply a valid repository-owned context and exact managed form.
pub fn scm_snapshot(
    path: &Path,
    fetch: impl FnMut(&Path) -> io::Result<Option<Vec<u8>>> + Send + 'static,
) -> Result<ScmFormSnapshot, io::Error> {
    let invalid = || io::Error::other("form snapshot context unavailable");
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
    let mut workspace = None;
    for root in path.parent().ok_or_else(invalid)?.ancestors() {
        let candidate = files.root().join(root).join(FILE_NAME);
        let Some(manifest) = manifest(&files, &candidate)? else {
            continue;
        };
        match manifest {
            ManifestConfig::Project(config) if selected.is_none() && workspace.is_none() => {
                selected = Some(
                    config
                        .into_project(files.root().join(root))
                        .map_err(|_| invalid())?,
                );
            }
            ManifestConfig::Workspace(config) if workspace.is_none() => {
                workspace = Some((files.root().join(root), config));
            }
            ManifestConfig::Workspace(_) => return Err(invalid()),
            ManifestConfig::Project(_) => {}
        }
    }
    let project = selected.ok_or_else(invalid)?;
    let relative = absolute
        .strip_prefix(project.source())
        .map_err(|_| invalid())?;
    let context = if let Some((root, workspace)) = workspace {
        prepare_workspace(&files, &root, &workspace)?;
        let discovery = discover_context_within(project.root(), files.root())
            .map_err(|_| invalid())?
            .ok_or_else(invalid)?;
        application::repository_snapshot(discovery).map_err(|_| invalid())?
    } else {
        if project.configuration().project_type() != ProjectType::Configuration {
            return Err(invalid());
        }
        prepare_project(&files, &project)?;
        application::standalone_snapshot(&project).map_err(|_| invalid())?
    };
    let selected = context
        .context
        .sources()
        .iter()
        .find(|source| source.project().source() == project.source())
        .ok_or_else(invalid)?;
    let project = selected.project();
    let scope = selected.member().map_or(ProjectScope::Standalone, |name| {
        ProjectScope::Member(name.clone())
    });
    let platform_854 = project
        .configuration()
        .build_settings()
        .platform_version()
        .is_some_and(|version| version.series_components() == [8, 5, 4]);
    let designer = designer_source::open_snapshot_project(project.clone(), scope, files.clone())
        .map_err(|_| invalid())?;
    let owner = form_identity(&designer, relative).ok_or_else(invalid)?;
    if !declared_form(&designer, &owner).map_err(|_| invalid())?
        || designer
            .managed_form_payload(&owner)
            .map_err(|_| invalid())?
            .as_deref()
            != Some(relative)
    {
        return Err(invalid());
    }
    let (preview, automatic_commands_omitted) = load_with_snapshot(
        &context,
        project.source(),
        &owner,
        FormPreviewInput::default(),
        Some(files),
    )
    .map_err(|_| invalid())?;
    Ok(ScmFormSnapshot {
        preview,
        platform_854,
        automatic_commands_omitted,
    })
}

/// A revision comparison needs the declaration chain, not the metadata tree.
/// Expanding the tree also probes modules of unrelated leaf objects.
fn form_identity(source: &DesignerSource, path: &Path) -> Option<ObjectId> {
    let logical = logical_path_for_source(source.project().configuration().project_type(), path)?;
    let mut owner = None;
    for part in logical.parts {
        let Some(kind) = MetadataKind::ALL
            .iter()
            .find(|kind| kind.as_str() == part.kind)
        else {
            break;
        };
        owner = Some(ObjectId::from_parts(
            owner.as_ref(),
            kind.as_str(),
            part.name.as_deref()?,
        ));
    }
    owner
}

/// Check each layer independently: physical files can outlive their declarations.
/// Missing declarations exclude a layer; ambiguous declarations invalidate the context.
pub(super) fn declared_form(
    source: &DesignerSource,
    owner: &ObjectId,
) -> Result<bool, FormContextError> {
    let invalid = || FormContextError::InvalidMetadata {
        source: owner.to_string(),
    };
    let chain = std::iter::successors(Some(owner.clone()), ObjectId::parent).collect::<Vec<_>>();
    let mut parent = source.root().id().clone();
    let mut descriptor =
        metadata_parser::load(source, &parent, PropertiesMode::Summary).map_err(|_| invalid())?;
    for id in chain.into_iter().rev() {
        // The parser deduplicates references and retains the ambiguity only as a diagnostic.
        if descriptor.diagnostics.iter().any(|diagnostic| {
            matches!(&diagnostic.issue, ParseIssue::DuplicateIdentity(duplicate) if duplicate == &id)
        }) {
            return Err(invalid());
        }
        if !descriptor
            .references
            .iter()
            .any(|item| item.owner == parent && item.id == id)
        {
            return Ok(false);
        }
        descriptor =
            metadata_parser::load(source, &id, PropertiesMode::Summary).map_err(|_| invalid())?;
        parent = id;
    }
    Ok(descriptor.objects.first().is_some_and(|object| {
        object.metadata.id() == owner
            && matches!(
                object.metadata.kind(),
                MetadataKind::Form | MetadataKind::CommonForm
            )
    }))
}

fn manifest(files: &SnapshotFiles, path: &Path) -> io::Result<Option<ManifestConfig>> {
    files
        .hydrate(path)
        .map_err(|_| io::Error::other("manifest unavailable"))?;
    let value = match fs::read_to_string(path) {
        Ok(value) => value,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    ManifestConfig::from_toml(value.trim_start_matches('\u{feff}'))
        .map(Some)
        .map_err(|_| io::Error::other("invalid snapshot manifest"))
}

fn prepare_project(files: &SnapshotFiles, project: &Project) -> io::Result<()> {
    if !matches!(
        project.configuration().project_type(),
        ProjectType::Configuration | ProjectType::Extension
    ) || project.configuration().source_format() != SourceFormat::DesignerXml
    {
        return Err(io::Error::other("non-Designer configuration or extension"));
    }
    let descriptor = project.source().join("Configuration.xml");
    files
        .hydrate(&descriptor)
        .map_err(|_| io::Error::other("root descriptor unavailable"))?;
    if descriptor.is_file() {
        Ok(())
    } else {
        Err(io::Error::other("root descriptor missing"))
    }
}

fn prepare_workspace(
    files: &SnapshotFiles,
    root: &Path,
    workspace: &WorkspaceConfig,
) -> io::Result<()> {
    for member in workspace.members() {
        let root = root.join(member);
        let Some(ManifestConfig::Project(config)) = manifest(files, &root.join(FILE_NAME))? else {
            return Err(io::Error::other("member manifest unavailable"));
        };
        let project = config
            .into_project(root)
            .map_err(|_| io::Error::other("invalid snapshot member"))?;
        prepare_project(files, &project)?;
    }
    Ok(())
}
