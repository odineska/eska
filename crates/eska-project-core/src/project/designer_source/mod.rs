//! Read-only Designer source resolution, separated from logical metadata values.

mod mapping;
mod opening;
mod picture;
mod snapshot;

use super::metadata_disk_cache::DiskCache;
use std::{cell::Cell, io, path::PathBuf};

use super::{
    Project,
    discovery::ContextDiscoveryError,
    metadata_model::{MetadataObject, MetadataProjectError, ModuleRole, ProjectScope},
    object_model::{AffectedObjectModel, ObjectModelError},
    selection::SelectionError,
};

pub(crate) use mapping::decode as identity_parts;
pub use mapping::{LogicalLocation, SourceLocation, SourceRole};
pub(crate) use opening::existing_file;
pub use opening::open_projects;
pub(crate) use opening::open_projects_cached;
pub(crate) use opening::{open_analysis_project, open_snapshot_project};
pub(crate) use opening::{
    open_form_properties_project, open_project, open_role_root, select_scoped_project,
};
pub use picture::{Picture, PictureError, PictureInput, PicturePreview};
pub(crate) use snapshot::SnapshotFiles;

/// One manifest-backed project and its checked root descriptor, without a full object index.
#[derive(Debug)]
pub struct DesignerSource {
    project: Project,
    scope: ProjectScope,
    root: MetadataObject,
    descriptor: PathBuf,
    pub(crate) disk_cache: Option<DiskCache>,
    io_stats: Cell<SourceIoStats>,
    files: Option<std::sync::Arc<SnapshotFiles>>,
    // Only a one-shot scoped operation may supply captured XML. Interactive sessions
    // and publication checks must continue to read live files.
    scoped_xml: Option<std::collections::BTreeMap<PathBuf, String>>,
}

/// Source operations only; cache-file IO is reported separately.
#[derive(Clone, Copy, Debug, Default)]
pub struct SourceIoStats {
    pub xml_reads: u64,
    pub xml_bytes: u64,
    pub xml_read_nanos: u128,
    pub root_hash_nanos: u128,
    pub path_checks: u64,
    pub metadata_checks: u64,
    pub directory_reads: u64,
    pub root_parses: u64,
}

impl DesignerSource {
    /// Observe actual descriptor reads and resolver probes, without filesystem IO.
    #[must_use]
    pub const fn io_stats(&self) -> SourceIoStats {
        self.io_stats.get()
    }

    /// Count containment/existence probes at the shared resolver boundary.
    pub(crate) fn checked_file(
        &self,
        relative: &std::path::Path,
    ) -> Result<Option<PathBuf>, SourceError> {
        if let Some(files) = &self.files {
            files.hydrate(&self.project.source().join(relative))?;
        }
        let mut stats = self.io_stats.get();
        let result = opening::existing_file(self.project.source(), relative, &mut stats);
        self.io_stats.set(stats);
        result
    }

    /// Return the selected project with validated manifest settings.
    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.project
    }

    /// Return the logical scope within this discovery context.
    #[must_use]
    pub const fn scope(&self) -> &ProjectScope {
        &self.scope
    }

    /// Return root metadata parsed from the checked root descriptor.
    #[must_use]
    pub const fn root(&self) -> &MetadataObject {
        &self.root
    }

    /// Return the root descriptor relative to the configured source directory.
    #[must_use]
    pub fn descriptor(&self) -> &std::path::Path {
        &self.descriptor
    }

    /// Keep navigation, support checks and the operation on the same captured inputs.
    /// Unlisted descriptors are unavailable until the operation drops this snapshot.
    pub(crate) fn set_scoped_xml(
        &mut self,
        snapshot: Option<std::collections::BTreeMap<PathBuf, String>>,
    ) {
        self.scoped_xml = snapshot;
    }

    /// Read one bounded descriptor after checking containment again at the read boundary.
    pub(crate) fn read_xml(
        &self,
        relative: &std::path::Path,
    ) -> Result<Option<String>, SourceError> {
        self.read_xml_file(relative, false)
    }

    /// A dependency pinned to a declared path cannot be supplied by a different
    /// file through an alias, even when the alias stays inside the source root.
    pub(crate) fn read_exact_xml(
        &self,
        relative: &std::path::Path,
    ) -> Result<Option<String>, SourceError> {
        self.read_xml_file(relative, true)
    }

    fn read_xml_file(
        &self,
        relative: &std::path::Path,
        exact: bool,
    ) -> Result<Option<String>, SourceError> {
        let mut input = String::new();
        Ok(self
            .read_xml_into(relative, exact, &mut input)?
            .then_some(input))
    }

    /// Reuse storage for a batch of bounded reads. A missing file never leaves old input.
    pub(crate) fn read_xml_into(
        &self,
        relative: &std::path::Path,
        exact: bool,
        input: &mut String,
    ) -> Result<bool, SourceError> {
        input.clear();
        let Some(path) = self.checked_file(relative)? else {
            return Ok(false);
        };
        if exact && path.strip_prefix(self.project.source()).ok() != Some(relative) {
            return Ok(false);
        }
        if let Some(snapshot) = &self.scoped_xml {
            let Some(text) = snapshot.get(relative) else {
                return Ok(false);
            };
            input.push_str(text);
            return Ok(true);
        }
        let mut stats = self.io_stats.get();
        stats.xml_reads += 1;
        self.io_stats.set(stats);
        let started = std::time::Instant::now();
        opening::read_descriptor_into(&path, input)?;
        let mut stats = self.io_stats.get();
        stats.xml_bytes += input.len() as u64;
        stats.xml_read_nanos += started.elapsed().as_nanos();
        self.io_stats.set(stats);
        Ok(true)
    }

    /// Reuse changed-path ownership discovery, including partial failures and read counters.
    ///
    /// # Errors
    /// Returns a filesystem or ownership error without expanding unrelated source branches.
    pub fn changed_owners(
        &self,
        paths: &[PathBuf],
    ) -> Result<AffectedObjectModel, ObjectModelError> {
        super::object_model::discover_affected(&self.project, paths)
    }
}

/// Resolution failures retain structured context for the future IDE presentation layer.
#[derive(Debug)]
pub enum SourceError {
    Discovery(ContextDiscoveryError),
    Selection(SelectionError),
    Io {
        path: PathBuf,
        source: io::Error,
    },
    OutsideSource {
        path: PathBuf,
    },
    NotFile {
        path: PathBuf,
    },
    DescriptorTooLarge {
        path: PathBuf,
    },
    InvalidRoot {
        path: PathBuf,
        source: MetadataProjectError,
    },
    InvalidMetadata {
        path: PathBuf,
        reason: &'static str,
    },
    Parse {
        path: PathBuf,
        source: super::metadata_parser::ParseError,
    },
    MissingRoot,
    AmbiguousRoot {
        paths: Vec<PathBuf>,
    },
    InvalidIdentity {
        value: String,
    },
    UnsupportedLocation {
        value: String,
    },
    AmbiguousLocation {
        paths: Vec<PathBuf>,
    },
    UnsupportedModule {
        role: ModuleRole,
    },
}
