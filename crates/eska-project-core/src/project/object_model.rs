//! Logical objects discovered from a Designer XML source tree.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use bstr::ByteSlice;

use super::{
    Project, metadata,
    metadata_model::{MetadataKind, MetadataObject},
};

pub use super::metadata_model::ObjectId;

const MD_NAMESPACE: &str = "http://v8.1c.ru/8.3/MDClasses";
const MAX_DESCRIPTOR_BYTES: u64 = 64 * 1024 * 1024;

/// One Designer metadata object and all source paths owned by it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicalObject {
    metadata: MetadataObject,
    descriptor_path: PathBuf,
    paths: BTreeSet<PathBuf>,
    module_paths: BTreeSet<PathBuf>,
    form_paths: BTreeSet<PathBuf>,
}

impl LogicalObject {
    /// Return metadata without exposing filesystem paths or an XML representation.
    #[must_use]
    pub const fn metadata(&self) -> &MetadataObject {
        &self.metadata
    }

    /// Return the stable Designer object identifier.
    #[must_use]
    pub const fn id(&self) -> &ObjectId {
        &self.metadata.id
    }

    /// Return the stable machine-facing metadata type.
    #[must_use]
    pub const fn metadata_type(&self) -> &'static str {
        self.metadata.kind.as_str()
    }

    /// Return the metadata name stored in the descriptor.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.metadata.name
    }

    /// Return the Designer UUID as auxiliary, non-unique metadata.
    #[must_use]
    pub fn uuid(&self) -> &str {
        &self.metadata.uuid
    }

    /// Return the containing metadata object, if this is a nested object.
    #[must_use]
    pub const fn parent(&self) -> Option<&ObjectId> {
        self.metadata.parent.as_ref()
    }

    /// Return the descriptor path relative to the project source directory.
    #[must_use]
    pub fn descriptor_path(&self) -> &Path {
        &self.descriptor_path
    }

    /// Return every source path that stores or implements this logical object.
    pub fn paths(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.paths.iter().map(PathBuf::as_path)
    }

    /// Return implementation module paths directly owned by this object.
    pub fn module_paths(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.module_paths.iter().map(PathBuf::as_path)
    }

    /// Return descriptor paths of forms directly contained by this object.
    pub fn form_paths(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.form_paths.iter().map(PathBuf::as_path)
    }
}

/// Read-only bidirectional index of Designer XML objects and source paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectModel {
    project_type: super::ProjectType,
    objects: BTreeMap<ObjectId, LogicalObject>,
    by_logical_path: BTreeMap<metadata::MetadataPath, ObjectId>,
    by_source_path: BTreeMap<PathBuf, BTreeSet<ObjectId>>,
}

/// Partial object index built only for owners of changed source paths.
#[derive(Debug)]
pub struct AffectedObjectModel {
    model: ObjectModel,
    descriptors_read: usize,
    issues: Vec<ObjectModelError>,
}

impl AffectedObjectModel {
    /// Return the partial model used by semantic ownership analysis.
    #[must_use]
    pub const fn model(&self) -> &ObjectModel {
        &self.model
    }

    /// Return how many descriptor files were opened while building this index.
    #[must_use]
    pub const fn descriptors_read(&self) -> usize {
        self.descriptors_read
    }

    /// Return descriptor-specific failures retained for explicit fallback reporting.
    #[must_use]
    pub fn issues(&self) -> &[ObjectModelError] {
        &self.issues
    }
}

impl ObjectModel {
    /// Return discovered objects in deterministic `ObjectId` order.
    pub fn objects(&self) -> impl ExactSizeIterator<Item = &LogicalObject> {
        self.objects.values()
    }

    /// Find one object by its stable identifier.
    #[must_use]
    pub fn object(&self, id: &ObjectId) -> Option<&LogicalObject> {
        self.objects.get(id)
    }

    /// Map a source-relative changed path to its nearest logical object owners.
    #[must_use]
    pub fn objects_for_changed_path(&self, path: &Path) -> Vec<&LogicalObject> {
        if let Some(ids) = self.by_source_path.get(path) {
            return ids.iter().filter_map(|id| self.objects.get(id)).collect();
        }
        let Some(mut logical) = logical_path_for_source(self.project_type, path) else {
            return Vec::new();
        };
        loop {
            if let Some(id) = self.by_logical_path.get(&logical) {
                return self.objects.get(id).into_iter().collect();
            }
            if logical.parts.pop().is_none() {
                return Vec::new();
            }
        }
    }

    /// Return paths that store or implement one stable object identifier.
    #[must_use]
    pub fn paths_for_object(&self, id: &ObjectId) -> Option<Vec<&Path>> {
        self.objects.get(id).map(|object| object.paths().collect())
    }
}

/// Structured failures produced while indexing a Designer XML source tree.
#[derive(Debug)]
pub enum ObjectModelError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    PathOutsideSource {
        path: PathBuf,
    },
    DescriptorTooLarge {
        path: PathBuf,
    },
    InvalidXml {
        path: PathBuf,
        source: roxmltree::Error,
    },
    InvalidDescriptor {
        path: PathBuf,
        reason: &'static str,
    },
    DuplicateObjectId {
        id: ObjectId,
        path: PathBuf,
    },
    DuplicateLogicalPath {
        path: PathBuf,
    },
}

impl fmt::Display for ObjectModelError {
    /// Render a locale-independent diagnostic for library callers.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(formatter, "{}: {source}", path.display()),
            Self::PathOutsideSource { path } => {
                write!(formatter, "path escapes source: {}", path.display())
            }
            Self::DescriptorTooLarge { path } => {
                write!(formatter, "descriptor is too large: {}", path.display())
            }
            Self::InvalidXml { path, source } => {
                write!(formatter, "invalid XML {}: {source}", path.display())
            }
            Self::InvalidDescriptor { path, reason } => {
                write!(formatter, "invalid descriptor {}: {reason}", path.display())
            }
            Self::DuplicateObjectId { id, path } => {
                write!(formatter, "duplicate object {id} in {}", path.display())
            }
            Self::DuplicateLogicalPath { path } => {
                write!(
                    formatter,
                    "duplicate logical object path: {}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for ObjectModelError {
    /// Preserve parser and filesystem causes for diagnostic chains.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::InvalidXml { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Discover logical objects without changing the source tree or creating a cache.
///
/// # Errors
/// Returns a structured error for unreadable paths, unsafe symlinks, malformed
/// descriptors, missing identity fields or duplicate stable identities.
pub fn discover(project: &Project) -> Result<ObjectModel, ObjectModelError> {
    discover_from_source(project.source(), project.configuration().project_type())
}

/// Index a Designer XML source directory whose export type is already known.
///
/// # Errors
/// Returns the same source-tree and descriptor errors as [`discover`].
pub fn discover_from_source(
    source: &Path,
    project_type: super::ProjectType,
) -> Result<ObjectModel, ObjectModelError> {
    let files = collect_source_files(source)?;
    let mut objects: BTreeMap<ObjectId, LogicalObject> = BTreeMap::new();
    let mut by_logical_path = BTreeMap::new();
    let mut by_source_path: BTreeMap<PathBuf, BTreeSet<ObjectId>> = BTreeMap::new();

    for file in &files {
        index_descriptor(
            project_type,
            file,
            &mut objects,
            &mut by_logical_path,
            &mut by_source_path,
        )?;
    }

    assign_source_paths(
        project_type,
        files.iter().map(|file| file.relative.as_path()),
        &by_logical_path,
        &mut by_source_path,
        &mut objects,
    );
    assign_form_paths(&mut objects);

    Ok(ObjectModel {
        project_type,
        objects,
        by_logical_path,
        by_source_path,
    })
}

/// Discover only descriptors needed to own the supplied source-relative paths.
///
/// Malformed affected descriptors are retained as issues so other independent
/// objects remain analyzable. Source-root failures still abort the operation.
///
/// # Errors
/// Returns an error when the source root itself cannot be resolved or enumerated.
pub fn discover_affected(
    project: &Project,
    source_paths: &[PathBuf],
) -> Result<AffectedObjectModel, ObjectModelError> {
    discover_affected_from_source(
        project.source(),
        project.configuration().project_type(),
        source_paths,
    )
}

/// Resolve changed path ownership in an explicit Designer XML source snapshot.
///
/// # Errors
/// Returns an error when the source root itself cannot be resolved or enumerated.
pub fn discover_affected_from_source(
    source: &Path,
    project_type: super::ProjectType,
    source_paths: &[PathBuf],
) -> Result<AffectedObjectModel, ObjectModelError> {
    let source = fs::canonicalize(source).map_err(|source_error| ObjectModelError::Io {
        path: source.to_owned(),
        source: source_error,
    })?;
    let mut candidates: Vec<_> = affected_descriptor_paths(project_type, &source, source_paths)?
        .into_iter()
        .collect();
    // Path ordering compares components, placing `Owner/Child.xml` before `Owner.xml`.
    // Index ancestors first so independently exported children keep their full identity.
    candidates.sort_by(|left, right| {
        left.components()
            .count()
            .cmp(&right.components().count())
            .then_with(|| left.cmp(right))
    });
    let mut objects = BTreeMap::new();
    let mut by_logical_path = BTreeMap::new();
    let mut by_source_path = BTreeMap::new();
    let mut descriptors_read = 0;
    let mut issues = Vec::new();

    for relative in candidates {
        let file = match resolve_source_file(&source, &relative) {
            Ok(Some(file)) => file,
            Ok(None) => continue,
            Err(error) => {
                issues.push(error);
                continue;
            }
        };
        descriptors_read += 1;
        if let Err(error) = index_descriptor(
            project_type,
            &file,
            &mut objects,
            &mut by_logical_path,
            &mut by_source_path,
        ) {
            issues.push(error);
        }
    }
    assign_source_paths(
        project_type,
        source_paths.iter().map(PathBuf::as_path),
        &by_logical_path,
        &mut by_source_path,
        &mut objects,
    );
    assign_form_paths(&mut objects);
    Ok(AffectedObjectModel {
        model: ObjectModel {
            project_type,
            objects,
            by_logical_path,
            by_source_path,
        },
        descriptors_read,
        issues,
    })
}

/// Resolve the minimal descriptor ancestry needed to identify changed paths.
fn affected_descriptor_paths(
    project_type: super::ProjectType,
    source: &Path,
    source_paths: &[PathBuf],
) -> Result<BTreeSet<PathBuf>, ObjectModelError> {
    let mut descriptors = BTreeSet::new();
    let external_root = matches!(
        project_type,
        super::ProjectType::Processing | super::ProjectType::Report
    )
    .then(|| external_root_descriptors(project_type, source))
    .transpose()?;
    for path in source_paths {
        let Ok(path_bytes) = gix_path::into_bstr(path) else {
            continue;
        };
        let path_bytes = gix_path::to_unix_separators_on_windows(path_bytes);
        let Ok(path_text) = path_bytes.to_str() else {
            continue;
        };
        let components = path_text.split('/').collect::<Vec<_>>();
        match project_type {
            super::ProjectType::Configuration | super::ProjectType::Extension => {
                if metadata::from_path(project_type, path_bytes.as_ref()).is_some() {
                    configuration_descriptor_ancestry(&components, &mut descriptors);
                }
            }
            super::ProjectType::Processing | super::ProjectType::Report => {
                descriptors.extend(external_root.iter().flatten().cloned());
                external_descriptor_ancestry(&components, &mut descriptors);
            }
        }
    }
    Ok(descriptors)
}

/// Add root and nested descriptors for one configuration source path.
fn configuration_descriptor_ancestry(components: &[&str], output: &mut BTreeSet<PathBuf>) {
    let Some(first) = components.first() else {
        return;
    };
    if matches!(*first, "Configuration.xml" | "Ext") {
        output.insert(PathBuf::from("Configuration.xml"));
        return;
    }
    let Some(owner) = components.get(1) else {
        return;
    };
    let owner = owner.strip_suffix(".xml").unwrap_or(owner);
    let mut base = PathBuf::from(first).join(owner);
    output.insert(base.with_extension("xml"));
    nested_descriptor_ancestry(&mut base, &components[2..], output);
}

/// Add the nested descriptor chain for separately exported metadata objects.
fn nested_descriptor_ancestry(
    base: &mut PathBuf,
    components: &[&str],
    output: &mut BTreeSet<PathBuf>,
) {
    let mut index = usize::from(components.first() == Some(&"Ext"));
    while let (Some(collection), Some(item)) = (components.get(index), components.get(index + 1)) {
        if !matches!(
            *collection,
            "Forms"
                | "Templates"
                | "Commands"
                | "Subsystems"
                | "Recalculations"
                | "Tables"
                | "Cubes"
                | "DimensionTables"
        ) {
            break;
        }
        let item = item.strip_suffix(".xml").unwrap_or(item);
        *base = base.join(collection).join(item);
        output.insert(base.with_extension("xml"));
        index += 2;
        if components.get(index) == Some(&"Ext") {
            index += 1;
        }
    }
}

/// Add nested descriptors below the single root object of an external project.
fn external_descriptor_ancestry(components: &[&str], output: &mut BTreeSet<PathBuf>) {
    let Some(first) = components.first() else {
        return;
    };
    let offset = usize::from(!matches!(*first, "Forms" | "Templates" | "Commands"));
    let Some(collection) = components.get(offset) else {
        return;
    };
    if !matches!(*collection, "Forms" | "Templates" | "Commands") {
        return;
    }
    let mut base = if offset == 0 {
        PathBuf::new()
    } else {
        PathBuf::from(first)
    };
    nested_descriptor_ancestry(&mut base, &components[offset..], output);
}

/// Enumerate only immediate root descriptor candidates for an external project.
fn external_root_descriptors(
    project_type: super::ProjectType,
    source: &Path,
) -> Result<BTreeSet<PathBuf>, ObjectModelError> {
    let entries = fs::read_dir(source).map_err(|source_error| ObjectModelError::Io {
        path: source.to_owned(),
        source: source_error,
    })?;
    let mut descriptors = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|source_error| ObjectModelError::Io {
            path: source.to_owned(),
            source: source_error,
        })?;
        let relative = PathBuf::from(entry.file_name());
        let Some(value) = relative.to_str() else {
            continue;
        };
        if metadata::is_object_descriptor(project_type, value.as_bytes().as_bstr()) {
            descriptors.insert(relative);
        }
    }
    Ok(descriptors)
}

/// Resolve one existing descriptor without following a source-tree escape.
fn resolve_source_file(
    source: &Path,
    relative: &Path,
) -> Result<Option<SourceFile>, ObjectModelError> {
    let path = source.join(relative);
    let resolved = match fs::canonicalize(&path) {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source_error) => {
            return Err(ObjectModelError::Io {
                path: relative.to_owned(),
                source: source_error,
            });
        }
    };
    if !resolved.starts_with(source) {
        return Err(ObjectModelError::PathOutsideSource {
            path: relative.to_owned(),
        });
    }
    Ok(resolved.is_file().then(|| SourceFile {
        relative: relative.to_owned(),
        physical: resolved,
    }))
}

#[derive(Debug)]
struct SourceFile {
    relative: PathBuf,
    physical: PathBuf,
}

/// Collect files deterministically while preventing symlink escapes and cycles.
fn collect_source_files(source: &Path) -> Result<Vec<SourceFile>, ObjectModelError> {
    let source = fs::canonicalize(source).map_err(|source_error| ObjectModelError::Io {
        path: source.to_path_buf(),
        source: source_error,
    })?;
    let mut files = Vec::new();
    let mut visited = BTreeSet::new();
    collect_directory(&source, Path::new(""), &source, &mut visited, &mut files)?;
    files.sort_by(|left, right| {
        left.relative
            .components()
            .count()
            .cmp(&right.relative.components().count())
            .then_with(|| left.relative.cmp(&right.relative))
    });
    Ok(files)
}

/// Walk one physical directory while retaining its logical source-relative prefix.
fn collect_directory(
    directory: &Path,
    logical_prefix: &Path,
    source: &Path,
    visited: &mut BTreeSet<PathBuf>,
    files: &mut Vec<SourceFile>,
) -> Result<(), ObjectModelError> {
    let canonical = fs::canonicalize(directory).map_err(|source_error| ObjectModelError::Io {
        path: directory.to_path_buf(),
        source: source_error,
    })?;
    if !canonical.starts_with(source) {
        return Err(ObjectModelError::PathOutsideSource {
            path: directory.to_path_buf(),
        });
    }
    if !visited.insert(canonical.clone()) {
        return Ok(());
    }
    let entries = fs::read_dir(&canonical).map_err(|source_error| ObjectModelError::Io {
        path: canonical.clone(),
        source: source_error,
    })?;
    let mut entries = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source_error| ObjectModelError::Io {
            path: canonical.clone(),
            source: source_error,
        })?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let logical = logical_prefix.join(entry.file_name());
        let physical = entry.path();
        let resolved =
            fs::canonicalize(&physical).map_err(|source_error| ObjectModelError::Io {
                path: physical.clone(),
                source: source_error,
            })?;
        if !resolved.starts_with(source) {
            return Err(ObjectModelError::PathOutsideSource { path: physical });
        }
        if resolved.is_dir() {
            collect_directory(&resolved, &logical, source, visited, files)?;
        } else if resolved.is_file() {
            files.push(SourceFile {
                relative: logical,
                physical: resolved,
            });
        }
    }
    Ok(())
}

/// Read one bounded UTF-8 metadata descriptor.
fn read_descriptor(file: &SourceFile) -> Result<String, ObjectModelError> {
    let mut contents = String::new();
    fs::File::open(&file.physical)
        .and_then(|input| {
            input
                .take(MAX_DESCRIPTOR_BYTES + 1)
                .read_to_string(&mut contents)
        })
        .map_err(|source| ObjectModelError::Io {
            path: file.relative.clone(),
            source,
        })?;
    if contents.len() as u64 > MAX_DESCRIPTOR_BYTES {
        return Err(ObjectModelError::DescriptorTooLarge {
            path: file.relative.clone(),
        });
    }
    Ok(contents)
}

/// Parse and merge one descriptor into an object index.
fn index_descriptor(
    project_type: super::ProjectType,
    file: &SourceFile,
    objects: &mut BTreeMap<ObjectId, LogicalObject>,
    by_logical_path: &mut BTreeMap<metadata::MetadataPath, ObjectId>,
    by_source_path: &mut BTreeMap<PathBuf, BTreeSet<ObjectId>>,
) -> Result<(), ObjectModelError> {
    let Ok(relative_bytes) = gix_path::into_bstr(&file.relative) else {
        return Ok(());
    };
    let relative_bytes = gix_path::to_unix_separators_on_windows(relative_bytes);
    let Ok(relative) = relative_bytes.to_str() else {
        return Ok(());
    };
    if !metadata::is_object_descriptor(project_type, relative.as_bytes().as_bstr()) {
        return Ok(());
    }
    let logical = logical_path_for_source(project_type, Path::new(relative)).ok_or_else(|| {
        ObjectModelError::InvalidDescriptor {
            path: file.relative.clone(),
            reason: "descriptor path has no logical owner",
        }
    })?;
    let contents = read_descriptor(file)?;
    let parent = nearest_logical_owner(&logical, by_logical_path).cloned();
    let drafts = parse_descriptor(&file.relative, &contents, &logical, parent)?;
    let mut pending_objects: BTreeMap<ObjectId, (metadata::MetadataPath, String)> = BTreeMap::new();
    let mut pending_logical = BTreeMap::new();
    for draft in &drafts {
        if let Some(existing) = objects.get(&draft.object.metadata.id) {
            if by_logical_path.get(&draft.logical_path) != Some(&draft.object.metadata.id)
                || existing.metadata.uuid != draft.object.metadata.uuid
            {
                return Err(ObjectModelError::DuplicateObjectId {
                    id: draft.object.metadata.id.clone(),
                    path: file.relative.clone(),
                });
            }
            continue;
        }
        if let Some((logical_path, uuid)) = pending_objects.get(&draft.object.metadata.id) {
            if logical_path != &draft.logical_path || uuid != &draft.object.metadata.uuid {
                return Err(ObjectModelError::DuplicateObjectId {
                    id: draft.object.metadata.id.clone(),
                    path: file.relative.clone(),
                });
            }
            continue;
        }
        if by_logical_path.contains_key(&draft.logical_path)
            || pending_logical
                .insert(draft.logical_path.clone(), draft.object.metadata.id.clone())
                .is_some()
        {
            return Err(ObjectModelError::DuplicateLogicalPath {
                path: file.relative.clone(),
            });
        }
        pending_objects.insert(
            draft.object.metadata.id.clone(),
            (
                draft.logical_path.clone(),
                draft.object.metadata.uuid.clone(),
            ),
        );
    }
    for draft in drafts {
        by_source_path
            .entry(file.relative.clone())
            .or_default()
            .insert(draft.object.metadata.id.clone());
        if let Some(existing) = objects.get_mut(&draft.object.metadata.id) {
            if by_logical_path.get(&draft.logical_path) != Some(&draft.object.metadata.id)
                || existing.metadata.uuid != draft.object.metadata.uuid
            {
                return Err(ObjectModelError::DuplicateObjectId {
                    id: draft.object.metadata.id,
                    path: file.relative.clone(),
                });
            }
            existing.paths.extend(draft.object.paths);
            if draft.standalone {
                existing.descriptor_path = draft.object.descriptor_path;
                existing.metadata.kind = draft.object.metadata.kind;
                existing.metadata.name = draft.object.metadata.name;
            }
            continue;
        }
        by_logical_path.insert(draft.logical_path.clone(), draft.object.metadata.id.clone());
        objects.insert(draft.object.metadata.id.clone(), draft.object);
    }
    Ok(())
}

#[derive(Debug)]
struct DraftObject {
    logical_path: metadata::MetadataPath,
    object: LogicalObject,
    standalone: bool,
}

/// Parse one descriptor and every inline child object carrying its own UUID.
fn parse_descriptor(
    path: &Path,
    contents: &str,
    logical_path: &metadata::MetadataPath,
    parent: Option<ObjectId>,
) -> Result<Vec<DraftObject>, ObjectModelError> {
    let document = roxmltree::Document::parse_with_options(
        contents.trim_start_matches('\u{feff}'),
        roxmltree::ParsingOptions {
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )
    .map_err(|source| ObjectModelError::InvalidXml {
        path: path.to_path_buf(),
        source,
    })?;
    let root = document.root_element();
    if !root.has_tag_name((MD_NAMESPACE, "MetaDataObject")) {
        return Err(ObjectModelError::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "root is not MDClasses MetaDataObject",
        });
    }
    let mut roots = root.children().filter(roxmltree::Node::is_element);
    let object = roots
        .next()
        .ok_or_else(|| ObjectModelError::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "metadata object is missing",
        })?;
    if roots.next().is_some() || object.tag_name().namespace() != Some(MD_NAMESPACE) {
        return Err(ObjectModelError::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "descriptor must contain exactly one MDClasses object",
        });
    }
    let expected = logical_path
        .parts
        .last()
        .map(|part| part.kind)
        .ok_or_else(|| ObjectModelError::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "logical object path is empty",
        })?;
    if metadata::kind_from_tag(object.tag_name().name()) != Some(expected) {
        return Err(ObjectModelError::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "metadata type does not match descriptor path",
        });
    }
    let mut drafts = Vec::new();
    collect_descriptor_objects(path, object, logical_path, parent, true, &mut drafts)?;
    Ok(drafts)
}

/// Add one XML object and recursively add supported inline child objects.
fn collect_descriptor_objects(
    descriptor: &Path,
    node: roxmltree::Node<'_, '_>,
    logical_path: &metadata::MetadataPath,
    parent: Option<ObjectId>,
    standalone: bool,
    drafts: &mut Vec<DraftObject>,
) -> Result<(), ObjectModelError> {
    let kind = MetadataKind::from_xml_tag(node.tag_name().name()).map_err(|_| {
        ObjectModelError::InvalidDescriptor {
            path: descriptor.to_path_buf(),
            reason: "unsupported metadata object type",
        }
    })?;
    let uuid = node
        .attribute("uuid")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ObjectModelError::InvalidDescriptor {
            path: descriptor.to_path_buf(),
            reason: "metadata object UUID is missing",
        })?;
    let properties = node
        .children()
        .find(|child| child.has_tag_name((MD_NAMESPACE, "Properties")))
        .ok_or_else(|| ObjectModelError::InvalidDescriptor {
            path: descriptor.to_path_buf(),
            reason: "metadata properties are missing",
        })?;
    let name = properties
        .children()
        .find(|child| child.has_tag_name((MD_NAMESPACE, "Name")))
        .and_then(|child| child.text())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ObjectModelError::InvalidDescriptor {
            path: descriptor.to_path_buf(),
            reason: "metadata name is missing",
        })?
        .to_owned();
    let metadata = MetadataObject::new(kind, name, uuid.to_owned(), parent).map_err(|_| {
        ObjectModelError::InvalidDescriptor {
            path: descriptor.to_path_buf(),
            reason: "metadata name is missing",
        }
    })?;
    let id = metadata.id().clone();
    let mut paths = BTreeSet::new();
    paths.insert(descriptor.to_path_buf());
    drafts.push(DraftObject {
        logical_path: logical_path.clone(),
        object: LogicalObject {
            metadata,
            descriptor_path: descriptor.to_path_buf(),
            paths,
            module_paths: BTreeSet::new(),
            form_paths: BTreeSet::new(),
        },
        standalone,
    });

    let Some(children) = node
        .children()
        .find(|child| child.has_tag_name((MD_NAMESPACE, "ChildObjects")))
    else {
        return Ok(());
    };
    for child in children.children().filter(roxmltree::Node::is_element) {
        let Some(kind) = metadata::kind_from_tag(child.tag_name().name()) else {
            continue;
        };
        let Some(child_name) = child
            .children()
            .find(|item| item.has_tag_name((MD_NAMESPACE, "Properties")))
            .and_then(|item| {
                item.children()
                    .find(|property| property.has_tag_name((MD_NAMESPACE, "Name")))
            })
            .and_then(|item| item.text())
        else {
            continue;
        };
        let suffix = metadata::MetadataPart {
            kind,
            name: Some(child_name.to_owned()),
        };
        collect_descriptor_objects(
            descriptor,
            child,
            &logical_path.with_suffix(&[suffix]),
            Some(id.clone()),
            false,
            drafts,
        )?;
    }
    Ok(())
}

/// Find the nearest already discovered logical container of a descriptor.
fn nearest_logical_owner<'a>(
    logical: &metadata::MetadataPath,
    by_logical_path: &'a BTreeMap<metadata::MetadataPath, ObjectId>,
) -> Option<&'a ObjectId> {
    let mut parent_path = logical.clone();
    parent_path.parts.pop();
    while !parent_path.parts.is_empty() {
        if let Some(parent) = by_logical_path.get(&parent_path) {
            return Some(parent);
        }
        parent_path.parts.pop();
    }
    None
}

/// Associate every recognized source artifact with its nearest logical owner.
fn assign_source_paths<'a>(
    project_type: super::ProjectType,
    paths: impl IntoIterator<Item = &'a Path>,
    by_logical_path: &BTreeMap<metadata::MetadataPath, ObjectId>,
    by_source_path: &mut BTreeMap<PathBuf, BTreeSet<ObjectId>>,
    objects: &mut BTreeMap<ObjectId, LogicalObject>,
) {
    for path in paths {
        let Some(mut logical) = logical_path_for_source(project_type, path) else {
            continue;
        };
        let owner = loop {
            if let Some(id) = by_logical_path.get(&logical) {
                break Some(id.clone());
            }
            if logical.parts.pop().is_none() {
                break None;
            }
        };
        let Some(owner) = owner else {
            continue;
        };
        by_source_path
            .entry(path.to_owned())
            .or_default()
            .insert(owner.clone());
        if let Some(object) = objects.get_mut(&owner) {
            object.paths.insert(path.to_owned());
            if metadata::is_module_path(path) {
                object.module_paths.insert(path.to_owned());
            }
        }
    }
}

/// Resolve a path while normalizing the single root object of external projects.
pub(crate) fn logical_path_for_source(
    project_type: super::ProjectType,
    path: &Path,
) -> Option<metadata::MetadataPath> {
    let normalized = gix_path::to_unix_separators_on_windows(gix_path::into_bstr(path).ok()?);
    let path = normalized.to_str().ok()?;
    let mut logical = match project_type {
        super::ProjectType::Configuration | super::ProjectType::Extension => {
            metadata::from_path(project_type, path.as_bytes().as_bstr())?
        }
        super::ProjectType::Processing | super::ProjectType::Report => {
            let first = path.split('/').next()?;
            let normalized = if matches!(first, "Ext" | "Forms" | "Templates" | "Commands") {
                format!("Root/{path}")
            } else {
                path.to_owned()
            };
            metadata::from_path(project_type, normalized.as_bytes().as_bstr())?
        }
    };
    if matches!(
        project_type,
        super::ProjectType::Processing | super::ProjectType::Report
    ) && let Some(root) = logical.parts.first_mut()
    {
        root.name = None;
    }
    Some(logical)
}

/// Add each separately exported form descriptor to its direct parent's form paths.
fn assign_form_paths(objects: &mut BTreeMap<ObjectId, LogicalObject>) {
    let forms: Vec<_> = objects
        .values()
        .filter(|object| object.metadata.kind == MetadataKind::Form)
        .filter_map(|object| {
            object
                .metadata
                .parent
                .clone()
                .map(|parent| (parent, object.descriptor_path.clone()))
        })
        .collect();
    for (parent, path) in forms {
        if let Some(object) = objects.get_mut(&parent) {
            object.form_paths.insert(path);
        }
    }
}
