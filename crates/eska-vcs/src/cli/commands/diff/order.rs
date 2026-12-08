//! Presentation-only ordering from the compared Designer descriptors.
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::PathBuf,
};

use crate::{
    project::{
        Project, ProjectType,
        configurator::{ConfiguratorSchema, metadata_group_rank},
        diff::{DisplayTarget, ProjectDiff, RevisionComparison, RevisionProjectDiff},
        metadata,
        metadata_model::MetadataKind,
        metadata_parser::{
            MAX_DESCRIPTOR_BYTES, PropertiesMode, configuration_collection_summary, parse,
        },
        semantic::{SemanticDiff, SemanticEvent, metadata_path_id},
    },
    vcs::repository::Repository,
};
use gix::bstr::{BStr, ByteSlice};

#[derive(Default)]
pub(super) struct TreeOrder {
    // Collection position, snapshot preference, declaration position.
    positions: BTreeMap<String, (usize, u8, usize)>,
}

impl TreeOrder {
    pub(super) fn workspace(project: &Project, repo: &Repository, diff: &ProjectDiff) -> Self {
        Self::read(
            project,
            repo,
            None,
            diff.files.iter().map(|f| f.path.as_bstr()),
            diff.display.iter().filter_map(|c| display_id(&c.target)),
        )
    }

    pub(super) fn revisions(
        project: &Project,
        repo: &Repository,
        diff: &RevisionProjectDiff,
    ) -> Self {
        Self::read(
            project,
            repo,
            Some(&diff.comparison),
            diff.files.iter().map(|f| f.path.as_bstr()),
            diff.display.iter().filter_map(|c| display_id(&c.target)),
        )
    }

    pub(super) fn semantic(
        project: &Project,
        repo: &Repository,
        comparison: Option<&RevisionComparison>,
        diff: &SemanticDiff,
    ) -> Self {
        Self::read(
            project,
            repo,
            comparison,
            diff.events().iter().map(SemanticEvent::path),
            diff.events().iter().map(|e| e.object().id()),
        )
    }

    /// Read configuration and affected ancestors only. Never enumerate a revision or source tree.
    fn read<'a>(
        project: &Project,
        repo: &Repository,
        comparison: Option<&RevisionComparison>,
        files: impl Iterator<Item = &'a BStr>,
        ids: impl Iterator<Item = impl AsRef<str>>,
    ) -> Self {
        let mut order = Self::default();
        let kind = project.configuration().project_type();
        let (owners, root_collections) = competing_owners(ids);
        if owners.is_empty() {
            return order;
        }
        let Ok(prefix) = project.source().strip_prefix(repo.work_dir()) else {
            return order;
        };
        let descriptors = descriptor_paths(project, files, &owners);
        let workspace = comparison
            .is_none()
            .then(|| repo.file_version_reader().ok())
            .flatten();
        let source = workspace
            .as_ref()
            .and_then(|_| project.source().canonicalize().ok());
        for (path, owner) in descriptors {
            let relative = prefix.join(&path);
            let mut contents = None;
            let snapshots = if let Some(rev) = comparison {
                let base = rev.merge_base_commit.unwrap_or(rev.from_commit);
                [
                    repo.regular_blob_at(rev.to_commit, &relative),
                    repo.regular_blob_at(base, &relative),
                ]
            } else if let Some(reader) = &workspace {
                contents = source
                    .as_ref()
                    .and_then(|root| read_working_descriptor(root, &path));
                if let Some(bytes) = &contents {
                    order.record(kind, &owner, 0, bytes, &root_collections);
                }
                reader.regular_blob_ids(&relative)
            } else {
                continue;
            };
            let mut previous = None;
            for (side, blob) in [1, 2].into_iter().zip(snapshots) {
                if let Some(blob) = blob
                    && previous != Some(blob)
                {
                    previous = Some(blob);
                    if let Ok(bytes) = repo.bounded_blob(blob, MAX_DESCRIPTOR_BYTES as u64)
                        && contents.as_ref() != Some(&bytes)
                    {
                        order.record(kind, &owner, side, &bytes, &root_collections);
                        contents = Some(bytes);
                    }
                }
            }
        }
        order
    }

    /// The tree groups children by schema and preserves `ParsedObject::children` inside a collection.
    fn record(
        &mut self,
        kind: ProjectType,
        owner: &str,
        side: u8,
        bytes: &[u8],
        root_collections: &BTreeSet<String>,
    ) {
        let Some(parsed) = std::str::from_utf8(bytes).ok().and_then(|s| {
            if owner == "configuration" {
                configuration_collection_summary(s, |kind| root_collections.contains(kind.as_str()))
            } else {
                parse(s, None, PropertiesMode::Summary)
            }
            .ok()
        }) else {
            return;
        };
        let Some(root) = parsed.objects.first() else {
            return;
        };
        let root_id = root.metadata.id();
        let project_root = owner == "configuration"
            || (!owner.contains('/')
                && matches!(kind, ProjectType::Processing | ProjectType::Report));
        let schema = ConfiguratorSchema::for_root(kind, project_root.then(|| root_id.clone()));
        let qualify = |id: &str| {
            id.strip_prefix(root_id.as_str())
                .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                .map_or_else(|| id.to_owned(), |rest| format!("{owner}{rest}"))
        };
        for object in &parsed.objects {
            let parent = object.metadata.id();
            let collections = schema.owner_collections(parent, object.metadata.kind());
            for (ordinal, child) in object.children.iter().enumerate() {
                let id = child.as_str();
                let segment = id.rsplit('/').next().unwrap_or(id);
                let class = segment.split(':').next().unwrap_or(segment);
                let collection = if object.metadata.kind() == MetadataKind::Configuration {
                    metadata_group_rank(class)
                } else {
                    collections
                        .iter()
                        .position(|k| k.as_str() == class)
                        .unwrap_or(usize::MAX)
                };
                self.positions
                    .entry(qualify(id))
                    .or_insert_with(|| (collection.saturating_add(1), side, ordinal));
            }
            for (i, role) in schema
                .modules(parent, object.metadata.kind())
                .iter()
                .enumerate()
            {
                let role = role.as_str();
                let suffix = if role == "module" {
                    role.to_owned()
                } else {
                    format!("{role}-module")
                };
                self.positions
                    .entry(format!("{}/{suffix}", qualify(parent.as_str())))
                    .or_insert((0, side, i));
            }
        }
    }

    /// Lexicographic ancestor keys keep each owner and its entire subtree contiguous.
    pub(super) fn key(&self, id: &str) -> Vec<((usize, u8, usize), String)> {
        let mut end = 0;
        id.split('/')
            .map(|part| {
                end += part.len();
                let rank = self.positions.get(&id[..end]).copied().unwrap_or((
                    usize::MAX,
                    u8::MAX,
                    usize::MAX,
                ));
                end += 1;
                (rank, part.to_owned())
            })
            .collect()
    }
}

fn display_id(target: &DisplayTarget) -> Option<String> {
    match target {
        DisplayTarget::Metadata(path) => Some(metadata_path_id(path)),
        DisplayTarget::File(_) => None,
    }
}

/// Locate branching logical paths; a single chain needs no descriptor IO.
fn competing_owners(
    ids: impl Iterator<Item = impl AsRef<str>>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut owners = BTreeSet::new();
    let mut first = BTreeMap::new();
    for id in ids {
        let id = id.as_ref();
        let mut parent = "";
        for end in id
            .match_indices('/')
            .map(|(i, _)| i)
            .chain(std::iter::once(id.len()))
        {
            let segment = &id[..end];
            // Each top-level class is a separate section; only competing siblings need its declarations.
            let collection = if parent.is_empty() {
                segment.split(':').next().unwrap_or(segment)
            } else {
                ""
            };
            let sibling = first
                .entry((parent.to_owned(), collection.to_owned()))
                .or_insert_with(|| segment.to_owned());
            if sibling != segment {
                owners.insert(parent.to_owned());
            }
            parent = segment;
        }
    }
    let ancestors: BTreeSet<_> = owners
        .iter()
        .flat_map(|owner| owner.match_indices('/').map(|(i, _)| owner[..i].to_owned()))
        .collect();
    owners.extend(ancestors);

    let root_collections = first
        .into_keys()
        .filter_map(|(parent, collection)| parent.is_empty().then_some(collection))
        .collect();
    (owners, root_collections)
}

/// Resolve only ancestors represented by changed paths; a root-only request is a single lookup.
fn descriptor_paths<'a>(
    project: &Project,
    files: impl Iterator<Item = &'a BStr>,
    owners: &BTreeSet<String>,
) -> BTreeMap<PathBuf, String> {
    let kind = project.configuration().project_type();
    let mut descriptors = BTreeMap::new();
    if owners.contains("") && matches!(kind, ProjectType::Configuration | ProjectType::Extension) {
        descriptors.insert(
            PathBuf::from("Configuration.xml"),
            "configuration".to_owned(),
        );
    }
    if owners.iter().all(String::is_empty) {
        return descriptors;
    }
    for file in files {
        let Ok(path) = gix::path::from_bstr(file) else {
            continue;
        };
        let absolute = project.root().join(path);
        let Ok(relative) = absolute.strip_prefix(project.source()) else {
            continue;
        };
        for component in relative.ancestors().filter(|p| p.file_name().is_some()) {
            let mut xml = component.to_path_buf();
            // A directory may itself contain dots; only strip a real XML suffix.
            if xml.extension().is_none_or(|ext| ext != "xml") {
                xml.as_mut_os_string().push(".xml");
            }
            let Ok(path) = gix::path::into_bstr(&xml) else {
                continue;
            };
            let path = gix::path::to_unix_separators_on_windows(path);
            if metadata::is_object_descriptor(kind, path.as_bstr())
                && let Some(id) =
                    metadata::from_path(kind, path.as_bstr()).map(|p| metadata_path_id(&p))
                && owners.contains(&id)
            {
                descriptors.insert(xml, id);
            }
        }
    }

    descriptors
}

/// Untrusted workspace paths must stay inside the source and fit the descriptor parser's budget.
fn read_working_descriptor(source: &std::path::Path, path: &std::path::Path) -> Option<Vec<u8>> {
    let path = source.join(path).canonicalize().ok()?;
    if !path.starts_with(source) || !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_DESCRIPTOR_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_DESCRIPTOR_BYTES).then_some(bytes)
}
