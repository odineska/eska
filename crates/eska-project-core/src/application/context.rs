//! Resolve one application from checked manifests; only selected root descriptors are read.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::config::global::{self, GlobalConfigError};
use crate::project::{
    Project, ProjectConfiguration, ProjectName, ProjectType, SourceFormat, Workspace,
    WorkspaceMember,
    designer_source::{self, SourceError},
    discovery::{self, ContextDiscoveryError, DiscoveryContext},
    metadata_model::ProjectScope,
};

use super::{
    AnalysisSettings, AnalyzerPolicy, Application, CheckPolicy, ConfigurationReference,
    ExtensionScope, SettingsError, TargetPlatformVersion, graph,
};

/// The selected global entry is retained for freshness checks and editor observation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibrarySelection {
    pub name: String,
    pub config: PathBuf,
    pub source: PathBuf,
}

/// The explicit role of one selected source directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceRole {
    Configuration,
    Extension,
    ExternalObject,
}

impl SourceRole {
    /// Return the manifest project types that can occupy this role.
    #[must_use]
    pub const fn project_types(self) -> &'static [ProjectType] {
        match self {
            Self::Configuration => &[ProjectType::Configuration],
            Self::Extension => &[ProjectType::Extension],
            Self::ExternalObject => &[ProjectType::Processing, ProjectType::Report],
        }
    }
}

/// Resolved metadata identity and source settings, without BSL text or a language index.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextSource {
    reference: bool,
    library: Option<LibrarySelection>,
    member: Option<ProjectName>,
    role: SourceRole,
    project: Project,
    descriptor: PathBuf,
    metadata_name: String,
    uuid: String,
    compatibility_mode: Option<String>,
    extension_scope: Option<ExtensionScope>,
}

impl ContextSource {
    /// Identify the selected catalog entry without including unrelated global settings.
    #[must_use]
    pub const fn library(&self) -> Option<&LibrarySelection> {
        self.library.as_ref()
    }

    /// Extensions carry their effective deployment scope; other source roles have none.
    #[must_use]
    pub const fn extension_scope(&self) -> Option<ExtensionScope> {
        self.extension_scope
    }

    /// Reference XML supplies analysis context without a member manifest or writable project.
    #[must_use]
    pub const fn is_reference(&self) -> bool {
        self.reference
    }

    /// Return the workspace member identity, when this is not a standalone project.
    #[must_use]
    pub const fn member(&self) -> Option<&ProjectName> {
        self.member.as_ref()
    }

    /// Return the validated source role in this context.
    #[must_use]
    pub const fn role(&self) -> SourceRole {
        self.role
    }

    /// Return the project with canonical roots and effective inherited build settings.
    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.project
    }

    /// Return the actual root descriptor relative to project.source, including EPF/ERF names.
    #[must_use]
    pub fn descriptor(&self) -> &Path {
        &self.descriptor
    }

    /// Return the Designer name, which is independent of the member and directory names.
    #[must_use]
    pub fn metadata_name(&self) -> &str {
        &self.metadata_name
    }

    /// Return the descriptor's identity without deriving it from its filename.
    #[must_use]
    pub fn uuid(&self) -> &str {
        &self.uuid
    }

    /// Preserve the XML compatibility mode; an absent mode remains unknown.
    #[must_use]
    pub fn compatibility_mode(&self) -> Option<&str> {
        self.compatibility_mode.as_deref()
    }
}

/// One selected context shared by CLI, configuration generation and the editor backend.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnalysisContext {
    root: PathBuf,
    name: Option<ProjectName>,
    sources: Vec<ContextSource>,
    extension_dependencies: BTreeMap<ProjectName, Vec<ProjectName>>,
    target_platform_version: Option<TargetPlatformVersion>,
    analyzer_policy: AnalyzerPolicy,
    check_policy: CheckPolicy,
    excluded_sources: Vec<PathBuf>,
}

impl AnalysisContext {
    /// Explicit IDE omissions prevent the analyzer from rediscovering inactive or foreign members.
    #[must_use]
    pub fn excluded_sources(&self) -> &[PathBuf] {
        &self.excluded_sources
    }

    /// Return CI limits from the same owning manifest as the analyzer policy and source set.
    #[must_use]
    pub const fn check_policy(&self) -> &CheckPolicy {
        &self.check_policy
    }
    /// Return the policy selected from the same owning manifest as the source composition.
    #[must_use]
    pub const fn analyzer_policy(&self) -> &AnalyzerPolicy {
        &self.analyzer_policy
    }
    /// Return the canonical root that owns the derived analyzer configuration.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Return the selected workspace application; standalone projects have no application name.
    #[must_use]
    pub const fn name(&self) -> Option<&ProjectName> {
        self.name.as_ref()
    }

    /// Return base first, dependency-ordered extensions next, then explicit external objects.
    #[must_use]
    pub fn sources(&self) -> &[ContextSource] {
        &self.sources
    }

    /// Return only explicitly declared extension edges for the selected application.
    #[must_use]
    pub const fn extension_dependencies(&self) -> &BTreeMap<ProjectName, Vec<ProjectName>> {
        &self.extension_dependencies
    }

    /// Distinguish a valid standalone extension/EPF/ERF from a context with a base configuration.
    #[must_use]
    pub fn limited_context(&self) -> bool {
        !self
            .sources
            .iter()
            .any(|source| source.role == SourceRole::Configuration)
    }

    /// Return the deliberate override or effective build version of the main source.
    #[must_use]
    pub const fn target_platform_version(&self) -> Option<&TargetPlatformVersion> {
        self.target_platform_version.as_ref()
    }
}

/// Context failures retain selections and source errors without claiming successful analysis.
#[derive(Debug)]
pub enum ContextError {
    LibraryConfiguration {
        name: String,
        source: Box<GlobalConfigError>,
    },
    LibrarySource {
        name: String,
        config: PathBuf,
        path: PathBuf,
        source: Box<Self>,
    },
    Discovery(Box<ContextDiscoveryError>),
    Source(Box<SourceError>),
    Settings(Box<SettingsError>),
    UnknownApplication {
        requested: String,
        available: Vec<ProjectName>,
    },
    AmbiguousApplication {
        available: Vec<ProjectName>,
    },
    EmptyWorkspace,
}

/// Resolve a context without writing files, running Git/platform tools or loading BSL modules.
///
/// # Errors
/// Rejects invalid manifests, ambiguous selection, mismatched members and invalid root XML.
pub fn resolve(start: &Path, requested: Option<&str>) -> Result<AnalysisContext, ContextError> {
    resolve_with_activity(start, requested, None)?.ok_or(ContextError::EmptyWorkspace)
}

/// Resolve a replacement root manifest in memory while reading real Designer sources.
///
/// # Errors
/// Rejects the same rules as `resolve`, including invalid source roots and selection.
pub fn resolve_candidate(
    root: &Path,
    requested: Option<&str>,
    input: &str,
) -> Result<AnalysisContext, ContextError> {
    let path = root.join(crate::config::FILE_NAME);
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let config = crate::config::ManifestConfig::from_toml(input).map_err(|error| {
        ContextError::Discovery(Box::new(ContextDiscoveryError::Manifest {
            path: path.clone(),
            source: Box::new(error),
        }))
    })?;
    let context = discovery::resolve_manifest(root, &path, config)
        .map_err(|error| ContextError::Discovery(Box::new(error)))?;
    resolve_discovered(context, requested, None)?.ok_or(ContextError::EmptyWorkspace)
}

/// Resolve the IDE source projection; no active consumer returns no analysis context.
///
/// # Errors
/// Preserves normal discovery, application, dependency and selected-source validation errors.
pub fn resolve_active(
    start: &Path,
    requested: Option<&str>,
    activity: &crate::project::activity::State,
) -> Result<Option<AnalysisContext>, ContextError> {
    resolve_with_activity(start, requested, Some(activity))
}

fn resolve_with_activity(
    start: &Path,
    requested: Option<&str>,
    activity: Option<&crate::project::activity::State>,
) -> Result<Option<AnalysisContext>, ContextError> {
    let context = discovery::discover_context(start)
        .map_err(|error| ContextError::Discovery(Box::new(error)))?;
    resolve_discovered(context, requested, activity)
}

fn resolve_discovered(
    context: DiscoveryContext,
    requested: Option<&str>,
    activity: Option<&crate::project::activity::State>,
) -> Result<Option<AnalysisContext>, ContextError> {
    match context {
        DiscoveryContext::Standalone(project) => {
            if let Some(requested) = requested {
                return Err(ContextError::UnknownApplication {
                    requested: requested.into(),
                    available: Vec::new(),
                });
            }
            single(
                project.root(),
                None,
                &project,
                project.configuration().analysis_settings(),
            )
            .map(Some)
        }
        DiscoveryContext::Workspace { workspace, .. } => {
            let settings = workspace.analysis_settings();
            if settings.applications().is_empty() {
                return Err(ContextError::EmptyWorkspace);
            }
            let (name, application) = choose_application(settings, requested)?;
            let Some(activity) = activity else {
                return application_context(&workspace, name, application).map(Some);
            };
            let projection = super::ActivityProjection::for_workspace(&workspace, activity)
                .map_err(|error| ContextError::Settings(Box::new(error)))?;
            let Some(members) = projection
                .applications
                .get(name)
                .filter(|members| !members.is_empty())
            else {
                return Ok(None);
            };
            let mut context =
                application_context(&workspace, name, &application.with_members(members))?;
            context.excluded_sources = workspace
                .members()
                .iter()
                .filter(|member| !members.contains(member.name()))
                .map(|member| member.project().source().to_path_buf())
                .collect();
            Ok(Some(context))
        }
    }
}

/// Resolve a standalone project with its optional explicit reference configuration.
pub fn standalone_snapshot(project: &Project) -> Result<super::ContextSnapshot, ContextError> {
    let context = single(
        project.root(),
        None,
        project,
        project.configuration().analysis_settings(),
    )?;
    // The SCM snapshot caller verifies and fingerprints the source bytes supplied per side.
    Ok(super::ContextSnapshot {
        context,
        fingerprint: String::new(),
    })
}

/// Resolve only a project-owned declaration from an already bounded snapshot.
pub fn repository_snapshot(
    discovery: DiscoveryContext,
) -> Result<super::ContextSnapshot, ContextError> {
    let DiscoveryContext::Workspace { workspace, .. } = &discovery else {
        return Err(ContextError::EmptyWorkspace);
    };
    let applications = workspace.analysis_settings().applications();
    // Never choose a different application from the user's open form. With multiple
    // declared applications the SCM comparison has no explicit selection yet.
    if applications.len() != 1
        || applications.values().any(|application| {
            application.configuration().is_none() || application.configuration_reference().is_some()
        })
    {
        return Err(ContextError::EmptyWorkspace);
    }
    let context = resolve_discovered(discovery, None, None)?.ok_or(ContextError::EmptyWorkspace)?;
    Ok(super::ContextSnapshot {
        context,
        fingerprint: String::new(),
    })
}

fn single(
    root: &Path,
    member: Option<&ProjectName>,
    project: &Project,
    settings: &AnalysisSettings,
) -> Result<AnalysisContext, ContextError> {
    let mut source = read_source(
        member,
        project,
        role(project.configuration().project_type()),
    )?;
    source.extension_scope = settings.options().extension_scope();
    if source.extension_scope.is_some() && source.role() != SourceRole::Extension {
        return Err(ContextError::Settings(Box::new(
            SettingsError::ExtensionScopeLocation,
        )));
    }
    if source.role() == SourceRole::Extension {
        source.extension_scope = Some(source.extension_scope.unwrap_or_default());
    }
    let mut sources = vec![source];
    if let Some(reference) = settings.options().configuration() {
        if project.configuration().project_type() == ProjectType::Configuration {
            return Err(ContextError::Settings(Box::new(
                SettingsError::ConfigurationReferenceScope,
            )));
        }
        let base = read_configuration_reference(root, reference)?;
        validate_selected_reference(&base, &sources)?;
        sources.insert(0, base);
    }
    Ok(AnalysisContext {
        excluded_sources: Vec::new(),
        root: root.into(),
        name: member.cloned(),
        sources,
        extension_dependencies: BTreeMap::new(),
        target_platform_version: target(settings.options().target_platform_version(), project),
        analyzer_policy: settings.tools().bsl_analyzer.clone(),
        check_policy: settings.tools().check.clone(),
    })
}

/// A sole declaration is unambiguous; more than one requires an explicit default or selection.
fn choose_application<'a>(
    settings: &'a AnalysisSettings,
    requested: Option<&str>,
) -> Result<(&'a ProjectName, &'a Application), ContextError> {
    let applications = settings.applications();
    let name = requested.or_else(|| {
        settings
            .options()
            .default_application()
            .map(ProjectName::as_str)
    });
    if let Some(name) = name {
        return ProjectName::parse(name.into())
            .ok()
            .and_then(|name| applications.get_key_value(&name))
            .ok_or_else(|| ContextError::UnknownApplication {
                requested: name.into(),
                available: applications.keys().cloned().collect(),
            });
    }
    if applications.len() == 1
        && let Some(application) = applications.first_key_value()
    {
        return Ok(application);
    }
    Err(ContextError::AmbiguousApplication {
        available: applications.keys().cloned().collect(),
    })
}

/// Build the selected application's source set without importing unrelated workspace members.
fn application_context(
    workspace: &Workspace,
    name: &ProjectName,
    application: &Application,
) -> Result<AnalysisContext, ContextError> {
    let base = application
        .configuration()
        .map(|base| member(workspace, name, base))
        .transpose()?;
    let mut sources = Vec::new();
    if let Some(base) = base {
        sources.push(read_source(
            Some(base.name()),
            base.project(),
            SourceRole::Configuration,
        )?);
    }
    for extension in graph::ordered_extensions(name, application)
        .map_err(|error| ContextError::Settings(Box::new(error)))?
    {
        let member = member(workspace, name, &extension)?;
        let mut source = read_source(Some(member.name()), member.project(), SourceRole::Extension)?;
        source.extension_scope = application.extension_scope(&extension);
        sources.push(source);
    }
    for external in application.external_objects() {
        let member = member(workspace, name, external)?;
        sources.push(read_source(
            Some(member.name()),
            member.project(),
            SourceRole::ExternalObject,
        )?);
    }
    if let Some(declaration) = application.configuration_reference() {
        let reference = read_configuration_reference(workspace.root(), declaration)?;
        validate_selected_reference(&reference, &sources)?;
        // Reference roots must also stay distinct from unselected, writable workspace members.
        if workspace
            .members()
            .iter()
            .any(|member| overlaps(reference.project().source(), member.root()))
        {
            return Err(library_source_error(
                &reference,
                ContextError::Settings(Box::new(SettingsError::ConfigurationReferenceScope)),
            ));
        }
        sources.insert(0, reference);
    }
    if sources.is_empty() {
        return Err(ContextError::EmptyWorkspace);
    }
    let build = base.map_or_else(
        || workspace.build_settings(),
        |member| member.project().configuration().build_settings(),
    );
    Ok(AnalysisContext {
        excluded_sources: Vec::new(),
        root: workspace.root().into(),
        name: Some(name.clone()),
        sources,
        extension_dependencies: application.extension_dependencies().clone(),
        target_platform_version: application
            .target_platform_version()
            .cloned()
            .or_else(|| build.platform_version().map(TargetPlatformVersion::from)),
        analyzer_policy: workspace.analysis_settings().tools().bsl_analyzer.clone(),
        check_policy: workspace.analysis_settings().tools().check.clone(),
    })
}

/// Retain a structured failure even when a caller passes a stale or manually assembled workspace.
fn member<'a>(
    workspace: &'a Workspace,
    application: &ProjectName,
    name: &ProjectName,
) -> Result<&'a WorkspaceMember, ContextError> {
    workspace.member(name).ok_or_else(|| {
        ContextError::Settings(Box::new(SettingsError::UnknownMember {
            application: application.clone(),
            member: name.clone(),
        }))
    })
}

/// Analysis overrides are independent of build selection and never replace XML compatibility.
fn target(
    override_version: Option<&TargetPlatformVersion>,
    project: &Project,
) -> Option<TargetPlatformVersion> {
    override_version.cloned().or_else(|| {
        project
            .configuration()
            .build_settings()
            .platform_version()
            .map(TargetPlatformVersion::from)
    })
}

/// Project type remains authoritative for standalone sources with limited context.
const fn role(project_type: ProjectType) -> SourceRole {
    match project_type {
        ProjectType::Configuration => SourceRole::Configuration,
        ProjectType::Extension => SourceRole::Extension,
        ProjectType::Processing | ProjectType::Report => SourceRole::ExternalObject,
    }
}

/// Share containment/type/identity validation with ordinary Designer source opening.
fn read_source(
    name: Option<&ProjectName>,
    project: &Project,
    role: SourceRole,
) -> Result<ContextSource, ContextError> {
    let scope = name.map_or(ProjectScope::Standalone, |name| {
        ProjectScope::Member(name.clone())
    });
    let (source, compatibility_mode) =
        designer_source::open_analysis_project(project.clone(), scope)
            .map_err(|error| ContextError::Source(Box::new(error)))?;
    let path = source.descriptor().to_owned();
    Ok(ContextSource {
        extension_scope: None,
        reference: false,
        library: None,
        member: name.cloned(),
        role,
        project: project.clone(),
        descriptor: path,
        metadata_name: source.root().name().into(),
        uuid: source.root().uuid().into(),
        compatibility_mode,
    })
}

/// Resolve one explicitly declared reference; other catalog entries never become inputs.
pub(super) fn read_configuration_reference(
    root: &Path,
    reference: &ConfigurationReference,
) -> Result<ContextSource, ContextError> {
    let name = match reference {
        ConfigurationReference::Source(path) => return read_reference(root, path),
        ConfigurationReference::Library(name) => name,
    };
    let config_error = |source| ContextError::LibraryConfiguration {
        name: name.clone(),
        source: Box::new(source),
    };
    let config = global::config_path().map_err(config_error)?;
    let config = std::path::absolute(&config).map_err(|source| {
        config_error(GlobalConfigError::Io {
            path: config.clone(),
            source,
        })
    })?;
    let catalog = global::GlobalConfig::load(&config).map_err(config_error)?;
    let path = catalog.library_path(&config, name).map_err(config_error)?;
    let mut source = read_reference(root, &path).map_err(|source| ContextError::LibrarySource {
        name: name.clone(),
        config: config.clone(),
        path: path.clone(),
        source: Box::new(source),
    })?;
    source.library = Some(LibrarySelection {
        name: name.clone(),
        config,
        source: path,
    });
    Ok(source)
}

/// Add catalog coordinates to rejected aliases without weakening reference ownership rules.
pub(super) fn library_source_error(
    reference: &ContextSource,
    source: ContextError,
) -> ContextError {
    if let Some(library) = reference.library() {
        ContextError::LibrarySource {
            name: library.name.clone(),
            config: library.config.clone(),
            path: library.source.clone(),
            source: Box::new(source),
        }
    } else {
        source
    }
}

fn validate_selected_reference(
    reference: &ContextSource,
    sources: &[ContextSource],
) -> Result<(), ContextError> {
    validate_reference(reference, sources).map_err(|source| library_source_error(reference, source))
}

/// Resolve only the supplied XML directory; no neighboring manifest or Git is consulted.
fn read_reference(root: &Path, path: &Path) -> Result<ContextSource, ContextError> {
    let path = root.join(path);
    let source = std::fs::canonicalize(&path).map_err(|source| {
        ContextError::Source(Box::new(SourceError::Io {
            path: path.clone(),
            source,
        }))
    })?;
    let project = Project::new(
        source.clone(),
        source,
        ProjectConfiguration::new(ProjectType::Configuration, SourceFormat::DesignerXml),
    )
    .map_err(|source| {
        ContextError::Discovery(Box::new(ContextDiscoveryError::Project(
            discovery::DiscoveryError::Config {
                path,
                source: crate::config::ProjectConfigError::ProjectPath(source),
            },
        )))
    })?;
    let mut source = read_source(None, &project, SourceRole::Configuration)?;
    source.reference = true;
    Ok(source)
}

/// Aliases cannot make the same physical source both a reference and a writable project.
fn validate_reference(
    reference: &ContextSource,
    sources: &[ContextSource],
) -> Result<(), ContextError> {
    if sources
        .iter()
        .any(|source| overlaps(reference.project().source(), source.project().root()))
    {
        return Err(ContextError::Settings(Box::new(
            SettingsError::ConfigurationReferenceScope,
        )));
    }
    Ok(())
}

/// Compare component boundaries after canonical resolution, including identical roots.
pub(super) fn overlaps(first: &Path, second: &Path) -> bool {
    first.starts_with(second) || second.starts_with(first)
}
