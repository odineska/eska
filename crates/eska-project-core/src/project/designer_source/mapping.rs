use std::{
    borrow::Cow,
    fs,
    path::{Path, PathBuf},
};

use super::{DesignerSource, PictureError, PicturePreview, SourceError};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataKind, ModuleRole, ObjectId},
};

/// Logical position inside an owning descriptor, before parser-specific byte coordinates exist.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicalLocation {
    pub kind: MetadataKind,
    pub name: String,
}

/// Distinguish the descriptor, module and form/template payload of an object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceRole {
    Descriptor,
    Module(ModuleRole),
    Payload,
}

/// An existing source file and optional logical ancestry inside its XML descriptor.
///
/// `inline` records a logical lookup, not a verified text range. The parser must
/// validate that lookup before exposing editor coordinates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceLocation {
    pub path: PathBuf,
    pub role: SourceRole,
    pub inline: Vec<LogicalLocation>,
}

impl SourceLocation {
    pub(crate) fn descriptor_id(&self, id: &ObjectId) -> Option<ObjectId> {
        self.inline
            .iter()
            .try_fold(id.clone(), |owner, _| owner.parent())
    }
}

const MODULE_FILES: &[(ModuleRole, &str)] = &[
    (ModuleRole::Module, "Module.bsl"),
    (ModuleRole::Object, "ObjectModule.bsl"),
    (ModuleRole::Manager, "ManagerModule.bsl"),
    (ModuleRole::RecordSet, "RecordSetModule.bsl"),
    (ModuleRole::ValueManager, "ValueManagerModule.bsl"),
    (
        ModuleRole::ManagedApplication,
        "ManagedApplicationModule.bsl",
    ),
    (
        ModuleRole::OrdinaryApplication,
        "OrdinaryApplicationModule.bsl",
    ),
    (ModuleRole::Session, "SessionModule.bsl"),
    (
        ModuleRole::ExternalConnection,
        "ExternalConnectionModule.bsl",
    ),
    (ModuleRole::Command, "CommandModule.bsl"),
];

struct Locations {
    descriptors: Vec<PathBuf>,
    inline: Vec<LogicalLocation>,
    kind: MetadataKind,
    root: bool,
    command_bases: Option<Vec<PathBuf>>,
}

impl DesignerSource {
    /// Resolve fixed module destinations using the same layout rules as source navigation.
    pub(crate) fn module_candidates(
        &self,
        owner: &ObjectId,
        role: ModuleRole,
    ) -> Result<Vec<PathBuf>, SourceError> {
        let locations = self.locations(owner)?;
        if !locations.inline.is_empty() && locations.command_bases.is_none() {
            return Err(SourceError::UnsupportedModule { role });
        }
        let Some(descriptor) = self.unique_existing(&locations.descriptors)? else {
            return Ok(Vec::new());
        };
        let file = MODULE_FILES
            .iter()
            .find_map(|&(candidate, file)| (candidate == role).then_some(file))
            .ok_or(SourceError::UnsupportedModule { role })?;
        let bases = locations
            .command_bases
            .unwrap_or_else(|| self.artifact_bases(&descriptor, locations.root));
        Ok(module_paths(&bases, locations.kind, role, file))
    }
    /// Read a common picture without allowing preview failures to hide its properties.
    #[must_use]
    pub fn picture_preview(&self, id: &ObjectId) -> PicturePreview {
        let Ok(locations) = self.locations(id) else {
            return PicturePreview::Failed(PictureError::Unavailable);
        };
        if locations.kind != MetadataKind::CommonPicture {
            return PicturePreview::Failed(PictureError::Unsupported);
        }
        match self.unique_existing(&locations.descriptors) {
            Ok(Some(descriptor)) => super::picture::read(self, &descriptor),
            Ok(None) => PicturePreview::Failed(PictureError::Missing),
            Err(_) => PicturePreview::Failed(PictureError::Unavailable),
        }
    }

    /// Read a common picture for the form profile using the effective external-property XML.
    #[must_use]
    pub fn picture_preview_xml(&self, id: &ObjectId, xml: &str) -> PicturePreview {
        match self.object_descriptor(id) {
            Ok(Some(location))
                if self
                    .locations(id)
                    .is_ok_and(|locations| locations.kind == MetadataKind::CommonPicture) =>
            {
                super::picture::read_for_form(self, &location.path, xml)
            }
            Ok(None) => PicturePreview::Failed(PictureError::Missing),
            _ => PicturePreview::Failed(PictureError::Unavailable),
        }
    }

    /// Resolve lexical descriptor ownership even after a source file was removed.
    pub(crate) fn descriptor_candidates(
        &self,
        id: &ObjectId,
    ) -> Result<(ObjectId, Vec<PathBuf>), SourceError> {
        let locations = self.locations(id)?;
        let mut owner = id.clone();
        for _ in locations.inline {
            owner = owner.parent().ok_or_else(|| SourceError::InvalidIdentity {
                value: id.to_string(),
            })?;
        }
        Ok((owner, locations.descriptors))
    }

    /// Resolve only the owning descriptor and inline ancestry, without probing modules/payloads.
    ///
    /// # Errors
    /// Returns malformed identity, ambiguous layout or a source containment failure.
    pub fn object_descriptor(&self, id: &ObjectId) -> Result<Option<SourceLocation>, SourceError> {
        let locations = self.locations(id)?;
        Ok(self
            .unique_existing(&locations.descriptors)?
            .map(|path| SourceLocation {
                path,
                role: SourceRole::Descriptor,
                inline: locations.inline,
            }))
    }
    /// Look up the exact managed form XML without probing unrelated modules or payloads.
    pub(crate) fn managed_form_payload(
        &self,
        id: &ObjectId,
    ) -> Result<Option<PathBuf>, SourceError> {
        let locations = self.locations(id)?;
        if !locations.inline.is_empty()
            || !matches!(
                locations.kind,
                MetadataKind::Form | MetadataKind::CommonForm
            )
        {
            return Ok(None);
        }
        let Some(descriptor) = self.unique_existing(&locations.descriptors)? else {
            return Ok(None);
        };
        let candidates = self
            .artifact_bases(&descriptor, locations.root)
            .into_iter()
            .map(|base| base.join("Ext").join("Form.xml"))
            .collect::<Vec<_>>();
        self.unique_existing(&candidates)
    }

    /// Resolve an object's existing descriptor, modules and primary payloads without reading BSL.
    ///
    /// # Errors
    /// Returns invalid identity, ambiguous layout, containment or filesystem failures.
    pub fn sources(&self, id: &ObjectId) -> Result<Vec<SourceLocation>, SourceError> {
        let locations = self.locations(id)?;
        let Some(descriptor) = self.unique_existing(&locations.descriptors)? else {
            return Ok(Vec::new());
        };
        let mut sources = vec![SourceLocation {
            path: descriptor.clone(),
            role: SourceRole::Descriptor,
            inline: locations.inline.clone(),
        }];
        if !locations.inline.is_empty() && locations.command_bases.is_none() {
            return Ok(sources);
        }
        let bases = locations
            .command_bases
            .unwrap_or_else(|| self.artifact_bases(&descriptor, locations.root));
        for &(role, file) in MODULE_FILES {
            if let Some(path) = self.module_path(&bases, locations.kind, role, file)? {
                sources.push(SourceLocation {
                    path,
                    role: SourceRole::Module(role),
                    inline: Vec::new(),
                });
            }
        }
        sources.extend(self.payloads(&bases, locations.kind)?);
        Ok(sources)
    }

    /// Resolve one existing BSL module directly; a binary-only module is absent.
    ///
    /// # Errors
    /// Returns malformed identity, ambiguous layout or a source containment failure.
    pub fn module(
        &self,
        owner: &ObjectId,
        role: ModuleRole,
    ) -> Result<Option<SourceLocation>, SourceError> {
        let locations = self.locations(owner)?;
        if !locations.inline.is_empty() && locations.command_bases.is_none() {
            return Err(SourceError::UnsupportedModule { role });
        }
        let Some(descriptor) = self.unique_existing(&locations.descriptors)? else {
            return Ok(None);
        };
        let file = MODULE_FILES
            .iter()
            .find_map(|&(candidate, file)| (candidate == role).then_some(file))
            .ok_or(SourceError::UnsupportedModule { role })?;
        let bases = locations
            .command_bases
            .unwrap_or_else(|| self.artifact_bases(&descriptor, locations.root));
        Ok(self
            .module_path(&bases, locations.kind, role, file)?
            .map(|path| SourceLocation {
                path,
                role: SourceRole::Module(role),
                inline: Vec::new(),
            }))
    }

    /// Translate logical ancestry to candidate descriptors without scanning object collections.
    fn locations(&self, id: &ObjectId) -> Result<Locations, SourceError> {
        let (first, children) = split_location(id)?;
        let (root_part, _) = split_location(self.root.id())?;
        let external = matches!(
            self.project.configuration().project_type(),
            ProjectType::Processing | ProjectType::Report
        );
        let root = first == root_part;
        if external && !root {
            return Err(SourceError::UnsupportedLocation {
                value: id.to_string(),
            });
        }
        let mut descriptors =
            if root {
                vec![self.descriptor.clone()]
            } else {
                let folder = first.kind.collection_folder().ok_or_else(|| {
                    SourceError::UnsupportedLocation {
                        value: id.to_string(),
                    }
                })?;
                let mut path = PathBuf::with_capacity(folder.len() + 1 + first.name.len() + 4);
                path.push(folder);
                path.push(first.name.as_ref());
                path.as_mut_os_string().push(".xml");
                vec![path]
            };
        let mut kind = first.kind;
        let mut inline = Vec::new();
        let mut command_bases = None;
        let at_root = root && children.is_empty();
        for child in children {
            let child_kind = child.kind;
            if child_kind == MetadataKind::PredefinedItem {
                if inline.is_empty() {
                    descriptors = descriptors
                        .iter()
                        .map(|path| path.with_extension("").join("Ext/Predefined.xml"))
                        .collect();
                } else if inline
                    .iter()
                    .any(|part: &LogicalLocation| part.kind != MetadataKind::PredefinedItem)
                {
                    return Err(SourceError::UnsupportedLocation {
                        value: id.to_string(),
                    });
                }
                inline.push(child.into_owned());
                kind = child_kind;
                continue;
            }
            if let Some(folder) = child_folder(kind, child_kind, id)? {
                if !inline.is_empty() {
                    return Err(SourceError::UnsupportedLocation {
                        value: id.to_string(),
                    });
                }
                let candidates = self.child_descriptors(
                    &descriptors,
                    root && kind == first.kind,
                    folder,
                    &child.name,
                );
                if child_kind == MetadataKind::Command
                    && self.unique_existing(&candidates)?.is_none()
                {
                    // Commands in ordinary Designer exports are inline; their BSL still has its own directory.
                    command_bases = Some(
                        candidates
                            .iter()
                            .map(|path| path.with_extension(""))
                            .collect(),
                    );
                    inline.push(child.into_owned());
                } else {
                    descriptors = candidates;
                }
            } else {
                inline.push(child.into_owned());
            }
            kind = child_kind;
        }
        Ok(Locations {
            descriptors,
            inline,
            kind,
            root: at_root,
            command_bases,
        })
    }

    /// Derive nested artifact paths for wrapped and direct external exports alike.
    fn child_descriptors(
        &self,
        descriptors: &[PathBuf],
        root: bool,
        folder: &str,
        name: &str,
    ) -> Vec<PathBuf> {
        let bases = if root && descriptors == [self.descriptor.clone()] {
            self.artifact_bases(&self.descriptor, true)
        } else {
            descriptors
                .iter()
                .map(|path| path.with_extension(""))
                .collect()
        };
        bases
            .iter()
            .map(|base| base.join(folder).join(format!("{name}.xml")))
            .collect()
    }

    /// Resolve the optional predefined data payload without scanning or reading it.
    pub(crate) fn predefined_path(&self, owner: &ObjectId) -> Result<Option<PathBuf>, SourceError> {
        let locations = self.locations(owner)?;
        let paths: Vec<_> = locations
            .descriptors
            .iter()
            .map(|path| path.with_extension("").join("Ext/Predefined.xml"))
            .collect();
        self.unique_existing(&paths)
    }

    /// Root artifacts may be direct or wrapped; ordinary objects use their descriptor stem.
    fn artifact_bases(&self, descriptor: &Path, root: bool) -> Vec<PathBuf> {
        if !root {
            return vec![descriptor.with_extension("")];
        }
        match self.project.configuration().project_type() {
            ProjectType::Configuration | ProjectType::Extension => vec![PathBuf::new()],
            ProjectType::Processing | ProjectType::Report => {
                vec![PathBuf::new(), descriptor.with_extension("")]
            }
        }
    }

    /// Reject duplicate physical candidates instead of silently opening the wrong source.
    fn unique_existing(&self, candidates: &[PathBuf]) -> Result<Option<PathBuf>, SourceError> {
        let mut found = Vec::new();
        for path in candidates {
            if self.checked_file(path)?.is_some() {
                found.push(path.clone());
            }
        }
        if found.len() > 1 {
            return Err(SourceError::AmbiguousLocation { paths: found });
        }
        Ok(found.pop())
    }

    /// Managed form modules are below `Ext/Form`; other roles use the owner's `Ext`.
    fn module_path(
        &self,
        bases: &[PathBuf],
        kind: MetadataKind,
        role: ModuleRole,
        file: &str,
    ) -> Result<Option<PathBuf>, SourceError> {
        self.unique_existing(&module_paths(bases, kind, role, file))
    }

    /// Inspect only the selected owner's payload directory, never the entire source tree.
    fn payloads(
        &self,
        bases: &[PathBuf],
        kind: MetadataKind,
    ) -> Result<Vec<SourceLocation>, SourceError> {
        if !matches!(
            kind,
            MetadataKind::Form
                | MetadataKind::CommonForm
                | MetadataKind::Template
                | MetadataKind::CommonTemplate
        ) {
            return Ok(Vec::new());
        }
        let prefix = if matches!(kind, MetadataKind::Form | MetadataKind::CommonForm) {
            "Form."
        } else {
            "Template."
        };
        let mut payloads = Vec::new();
        for base in bases {
            let relative = base.join("Ext");
            let directory = self.project.source().join(&relative);
            let mut stats = self.io_stats.get();
            stats.path_checks += 1;
            self.io_stats.set(stats);
            let physical = match fs::canonicalize(&directory) {
                Ok(path) => path,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(source) => {
                    return Err(SourceError::Io {
                        path: relative,
                        source,
                    });
                }
            };
            if !physical.starts_with(self.project.source()) {
                return Err(SourceError::OutsideSource { path: relative });
            }
            let mut stats = self.io_stats.get();
            stats.directory_reads += 1;
            self.io_stats.set(stats);
            for entry in fs::read_dir(&physical).map_err(|source| SourceError::Io {
                path: relative.clone(),
                source,
            })? {
                let entry = entry.map_err(|source| SourceError::Io {
                    path: relative.clone(),
                    source,
                })?;
                if entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(prefix))
                {
                    let path = relative.join(entry.file_name());
                    if self.checked_file(&path)?.is_some() {
                        payloads.push(SourceLocation {
                            path,
                            role: SourceRole::Payload,
                            inline: Vec::new(),
                        });
                    }
                }
            }
        }
        payloads.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(payloads)
    }
}

/// External-table tags are valid only under the descriptor classes that own them.
fn child_folder(
    owner: MetadataKind,
    child: MetadataKind,
    id: &ObjectId,
) -> Result<Option<&'static str>, SourceError> {
    use MetadataKind as K;
    Ok(match (owner, child) {
        (K::ExternalDataSource, K::ExternalDataTable) => Some("Tables"),
        (K::ExternalDataSource, K::ExternalDataCube) => Some("Cubes"),
        (K::ExternalDataCube, K::ExternalDimensionTable) => Some("DimensionTables"),
        (K::ExternalDataSource, K::ExternalDataFunction)
        | (K::ExternalDataTable | K::ExternalDimensionTable, K::ExternalDataField) => None,
        (
            _,
            K::ExternalDataTable
            | K::ExternalDataField
            | K::ExternalDataCube
            | K::ExternalDimensionTable
            | K::ExternalDataFunction,
        ) => {
            return Err(SourceError::UnsupportedLocation {
                value: id.to_string(),
            });
        }
        (_, K::Form) => Some("Forms"),
        (_, K::Template) => Some("Templates"),
        (_, K::Command) => Some("Commands"),
        (_, K::Subsystem) => Some("Subsystems"),
        (_, K::Recalculation) => Some("Recalculations"),
        _ => None,
    })
}

/// Most descriptors have a single segment and need no owned logical ancestry.
#[derive(PartialEq)]
struct Segment<'a> {
    kind: MetadataKind,
    name: Cow<'a, str>,
}

impl Segment<'_> {
    fn into_owned(self) -> LogicalLocation {
        LogicalLocation {
            kind: self.kind,
            name: self.name.into_owned(),
        }
    }
}

/// Validate the entire hierarchy before resolving any path or probing command files.
fn split_location(id: &ObjectId) -> Result<(Segment<'_>, Vec<Segment<'_>>), SourceError> {
    let mut parts = segments(id);
    let first = parts
        .next()
        .transpose()?
        .ok_or_else(|| SourceError::InvalidIdentity {
            value: id.to_string(),
        })?;
    Ok((first, parts.collect::<Result<_, _>>()?))
}

pub fn decode(id: &ObjectId) -> Result<Vec<LogicalLocation>, SourceError> {
    segments(id)
        .map(|part| part.map(Segment::into_owned))
        .collect()
}

/// Decode only identifiers constructed by the metadata model; path separators remain invalid names.
fn segments(id: &ObjectId) -> impl Iterator<Item = Result<Segment<'_>, SourceError>> {
    id.as_str().split('/').map(|part| {
        let invalid = || SourceError::InvalidIdentity {
            value: id.to_string(),
        };
        let (key, name) = part.split_once(':').ok_or_else(invalid)?;
        let kind = MetadataKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.as_str() == key)
            .ok_or_else(invalid)?;
        let name = if name.contains('%') {
            Cow::Owned(
                name.replace("%3A", ":")
                    .replace("%2F", "/")
                    .replace("%25", "%"),
            )
        } else {
            Cow::Borrowed(name)
        };
        if name.is_empty()
            || matches!(name.as_ref(), "." | "..")
            || name.contains(['/', '\\', ':', '\0'])
        {
            return Err(SourceError::UnsupportedLocation {
                value: id.to_string(),
            });
        }
        Ok(Segment { kind, name })
    })
}

fn module_paths(
    bases: &[PathBuf],
    kind: MetadataKind,
    role: ModuleRole,
    file: &str,
) -> Vec<PathBuf> {
    bases
        .iter()
        .map(|base| {
            let ext = base.join("Ext");
            if role == ModuleRole::Module
                && matches!(kind, MetadataKind::Form | MetadataKind::CommonForm)
            {
                ext.join("Form").join(file)
            } else {
                ext.join(file)
            }
        })
        .collect()
}
