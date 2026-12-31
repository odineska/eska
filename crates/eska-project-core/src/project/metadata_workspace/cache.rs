mod root_summaries;

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    metadata_model::{NodeId, ObjectId},
    metadata_parser::{self, LoadError, ParsedDescriptor, PropertiesMode},
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

/// Bounds retained parsed descriptors, not the lightweight visible navigation tree.
#[derive(Clone, Copy, Debug)]
pub struct CacheLimits {
    pub descriptors: usize,
    /// Budget in original XML bytes; decoded Rust allocations also have overhead.
    pub source_bytes: usize,
}

impl Default for CacheLimits {
    /// A modest session-local cache; oversized descriptors may be read but are not retained.
    fn default() -> Self {
        Self {
            descriptors: 32,
            source_bytes: 8 * 1024 * 1024,
        }
    }
}

/// Counters make actual parsing and eviction observable without retaining a growing event log.
#[derive(Clone, Debug, Default)]
pub struct CacheStats {
    pub parses: u64,
    pub hash_nanos: u128,
    pub hits: u64,
    pub evictions: u64,
    pub descriptors: usize,
    pub source_bytes: usize,
    pub last_parsed: Option<PathBuf>,
}

#[derive(Debug)]
struct Entry {
    parsed: Arc<ParsedDescriptor>,
    mode: PropertiesMode,
    bytes: usize,
    touched: u64,
    root_summaries: root_summaries::RootSummaries,
}

#[derive(Debug, Default)]
pub(super) struct DescriptorCache {
    entries: BTreeMap<PathBuf, Entry>,
    limits: CacheLimits,
    stats: CacheStats,
    clock: u64,
}

impl DescriptorCache {
    pub(super) fn shared(&self, path: &std::path::Path) -> Option<(Arc<ParsedDescriptor>, usize)> {
        let entry = self.entries.get(path)?;
        Some((Arc::clone(&entry.parsed), entry.bytes))
    }

    pub(super) fn peek(&self, path: &std::path::Path) -> Option<&ParsedDescriptor> {
        self.entries.get(path).map(|entry| entry.parsed.as_ref())
    }

    /// Reuse summaries from complete entries, but upgrade summary-only data for properties.
    fn get(&mut self, path: &PathBuf, mode: PropertiesMode) -> Option<Arc<ParsedDescriptor>> {
        let entry = self.entries.get_mut(path)?;
        if mode == PropertiesMode::All && entry.mode != PropertiesMode::All {
            return None;
        }
        self.clock = self.clock.saturating_add(1);
        entry.touched = self.clock;
        self.stats.hits += 1;
        Some(Arc::clone(&entry.parsed))
    }

    /// Drop one owning descriptor; unrelated entries preserve their recency.
    pub(super) fn remove(&mut self, path: &PathBuf) {
        if let Some(entry) = self.entries.remove(path) {
            self.stats.source_bytes -= entry.bytes;
            self.stats.descriptors -= 1;
        }
    }

    /// Clear retained parsed values while preserving limits and diagnostic counters.
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.stats.descriptors = 0;
        self.stats.source_bytes = 0;
    }

    /// Evict least-recently-used entries until both configured budgets are met.
    fn trim(&mut self) {
        while self.entries.len() > self.limits.descriptors
            || self.stats.source_bytes > self.limits.source_bytes
        {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(path, _)| path.clone());
            let Some(path) = oldest else { break };
            self.remove(&path);
            self.stats.evictions += 1;
        }
    }
}

impl ProjectSession {
    /// Preserve load's identity and live-byte guards for a root parsed by the source opener.
    pub(super) fn admit_opened_root(
        &mut self,
        parsed: ParsedDescriptor,
        input: &str,
    ) -> Result<Arc<ParsedDescriptor>, WorkspaceError> {
        let id = self.source.root().id().clone();
        let path = self.source.descriptor().to_path_buf();
        let location = self
            .source
            .object_descriptor(&id)
            .map_err(WorkspaceError::Source)?
            .ok_or_else(|| WorkspaceError::MissingSource(NodeId::Object(id.clone())))?;
        if location.path != path {
            return Err(WorkspaceError::SourceChanged(path));
        }
        self.admit_opened_descriptor(&id, path, parsed, input, PropertiesMode::All)
    }

    pub(super) fn admit_opened_descriptor(
        &mut self,
        id: &ObjectId,
        path: PathBuf,
        parsed: ParsedDescriptor,
        input: &str,
        mode: PropertiesMode,
    ) -> Result<Arc<ParsedDescriptor>, WorkspaceError> {
        self.cache.stats.parses += 1;
        self.cache.stats.last_parsed = Some(path.clone());
        let hash = self.hash_descriptor(input);
        self.admit_descriptor(path, input, hash, parsed, mode, Some(id))
    }

    fn hash_descriptor(&mut self, input: &str) -> [u8; 32] {
        let started = std::time::Instant::now();
        let hash = Sha256::digest(input.as_bytes()).into();
        self.cache.stats.hash_nanos += started.elapsed().as_nanos();
        hash
    }

    /// Probe the bounded cache without loading another descriptor. Callers must
    /// check the requested identity and any freshness requirements themselves.
    pub(super) fn cached_descriptor_summary(
        &mut self,
        id: &ObjectId,
    ) -> Option<Arc<ParsedDescriptor>> {
        let (_, paths) = self.source.descriptor_candidates(id).ok()?;
        paths
            .into_iter()
            .find_map(|path| self.cache.get(&path, PropertiesMode::Summary))
    }

    /// Observe source IO separately from disk cache and parser counters.
    #[must_use]
    pub const fn source_io_stats(&self) -> crate::project::designer_source::SourceIoStats {
        self.source.io_stats()
    }

    /// Return persistent cache counters, or None for the strictly read-only opening mode.
    #[must_use]
    pub fn disk_cache_stats(&self) -> Option<super::DiskCacheStats> {
        self.source
            .disk_cache
            .as_ref()
            .map(crate::project::metadata_disk_cache::DiskCache::stats)
    }

    /// Adjust the session budget; zero disables parsed-descriptor retention.
    pub fn set_cache_limits(&mut self, limits: CacheLimits) {
        self.cache.limits = limits;
        self.cache.trim();
    }

    /// Inspect parser counters and retained-cache size without IO.
    #[must_use]
    pub fn cache_stats(&self) -> CacheStats {
        self.cache.stats.clone()
    }

    /// Read and validate a descriptor before admitting it to the session cache.
    pub(super) fn load(
        &mut self,
        id: &ObjectId,
        mode: PropertiesMode,
    ) -> Result<Arc<ParsedDescriptor>, WorkspaceError> {
        let (owner, candidates) = self
            .source
            .descriptor_candidates(id)
            .map_err(WorkspaceError::Source)?;
        for path in &candidates {
            if let Some(parsed) = self.cache.get(path, mode) {
                return Self::require_object(parsed, id);
            }
        }
        let location = self
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or_else(|| WorkspaceError::MissingSource(NodeId::Object(id.clone())))?;
        self.load_path(
            &owner,
            location.path,
            mode,
            Some(id),
            location.inline.first().is_some_and(|item| {
                item.kind == crate::project::metadata_model::MetadataKind::PredefinedItem
            }),
        )
    }

    /// Reuse the same bounded cache and race checks for lazily opened predefined payloads.
    pub(super) fn load_predefined(
        &mut self,
        owner: &ObjectId,
        mode: PropertiesMode,
    ) -> Result<Arc<ParsedDescriptor>, WorkspaceError> {
        let Some(path) = self
            .source
            .predefined_path(owner)
            .map_err(WorkspaceError::Source)?
        else {
            return Ok(Arc::new(ParsedDescriptor {
                version: None,
                objects: Vec::new(),
                references: Vec::new(),
                diagnostics: Vec::new(),
                noncanonical_ids: std::collections::BTreeSet::new(),
                choice_fixed_arrays: Vec::new(),
                configuration_is_own: None,
            }));
        };
        self.load_path(owner, path, mode, None, true)
    }

    /// Cache by physical source; requested identity is checked separately from its file owner.
    fn load_path(
        &mut self,
        owner: &ObjectId,
        path: PathBuf,
        mode: PropertiesMode,
        requested: Option<&ObjectId>,
        predefined: bool,
    ) -> Result<Arc<ParsedDescriptor>, WorkspaceError> {
        if let Some(parsed) = self.cache.get(&path, mode) {
            return requested.map_or_else(
                || Ok(Arc::clone(&parsed)),
                |id| Self::require_object(Arc::clone(&parsed), id),
            );
        }
        let input = self
            .source
            .read_xml(&path)
            .map_err(WorkspaceError::Source)?
            .ok_or_else(|| WorkspaceError::MissingSource(NodeId::Object(owner.clone())))?;
        let hash = self.hash_descriptor(&input);
        if self
            .fingerprints
            .get(&path)
            .is_some_and(|previous| previous != &hash)
        {
            return Err(WorkspaceError::SourceChanged(path));
        }
        // Old full caches did not retain namespace proof for choice arrays.
        // Keep summary keys and predefined payload keys intact.
        let proof_schema = if mode == PropertiesMode::All && !predefined {
            // Only the full Configuration needs the new ownership proof;
            // keep the hot summary and other descriptor keys unchanged.
            if owner == self.source.root().id() {
                ":choice-array-1:configuration-ownership-1"
            } else {
                ":choice-array-1"
            }
        } else {
            ""
        };
        let key = format!(
            "descriptor:{:?}:{owner}:{mode:?}{proof_schema}",
            path.as_os_str().as_encoded_bytes()
        );
        let cached = self
            .source
            .disk_cache
            .as_mut()
            .and_then(|cache| match mode {
                PropertiesMode::Summary => cache.get_summary(&key, hash),
                PropertiesMode::All => cache.get(&key, hash),
            });
        let parsed = if let Some(parsed) = cached {
            parsed
        } else {
            self.cache.stats.parses += 1;
            self.cache.stats.last_parsed = Some(path.clone());
            let parsed = (if predefined {
                metadata_parser::parse_predefined(&input, owner, mode)
            } else {
                metadata_parser::parse(&input, owner.parent(), mode)
            })
            .map_err(|source| {
                WorkspaceError::Load(LoadError::Parse {
                    path: path.clone(),
                    source,
                })
            })?;
            if let Some(cache) = &mut self.source.disk_cache {
                if mode == PropertiesMode::Summary
                    && self.search_index.state == super::search::IndexState::Building
                {
                    cache.queue_summary(&key, hash, &parsed);
                } else {
                    cache.put(&key, hash, &parsed);
                }
            }
            parsed
        };
        self.admit_descriptor(path, &input, hash, parsed, mode, requested)
    }

    fn admit_descriptor(
        &mut self,
        path: PathBuf,
        input: &str,
        hash: [u8; 32],
        parsed: ParsedDescriptor,
        mode: PropertiesMode,
        requested: Option<&ObjectId>,
    ) -> Result<Arc<ParsedDescriptor>, WorkspaceError> {
        // Detect writers racing the read/parse; never admit partially superseded XML.
        if self
            .source
            .read_xml(&path)
            .map_err(WorkspaceError::Source)?
            .as_deref()
            != Some(input)
        {
            return Err(WorkspaceError::SourceChanged(path));
        }
        let parsed = Arc::new(parsed);
        if let Some(id) = requested {
            Self::require_object(Arc::clone(&parsed), id)?;
        }
        self.fingerprints.insert(path.clone(), hash);
        self.cache.remove(&path);
        self.cache.clock = self.cache.clock.saturating_add(1);
        self.cache.entries.insert(
            path,
            Entry {
                parsed: Arc::clone(&parsed),
                mode,
                bytes: input.len(),
                touched: self.cache.clock,
                root_summaries: root_summaries::RootSummaries::new(),
            },
        );
        self.cache.stats.descriptors += 1;
        self.cache.stats.source_bytes += input.len();
        self.cache.trim();
        Ok(parsed)
    }

    /// Check again after projection preparation, before publishing the branch.
    pub(super) fn verify_source(&mut self, id: &ObjectId) -> Result<(), WorkspaceError> {
        let location = self
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or_else(|| WorkspaceError::MissingSource(NodeId::Object(id.clone())))?;
        let current = self
            .source
            .read_xml(&location.path)
            .map_err(WorkspaceError::Source)?;
        let started = std::time::Instant::now();
        let hash = current
            .as_ref()
            .map(|text| <[u8; 32]>::from(Sha256::digest(text.as_bytes())));
        self.cache.stats.hash_nanos += started.elapsed().as_nanos();
        self.verify_fingerprint(&location.path, hash.as_ref())
    }

    fn verify_fingerprint(
        &mut self,
        path: &PathBuf,
        hash: Option<&[u8; 32]>,
    ) -> Result<(), WorkspaceError> {
        if hash != self.fingerprints.get(path) {
            self.cache.remove(path);
            // Only a root refresh can replace the declarations in the tree.
            // A second properties request must not rebind them to a newer root.
            if path != self.source.descriptor() {
                self.fingerprints.remove(path);
            }
            return Err(WorkspaceError::SourceChanged(path.clone()));
        }
        Ok(())
    }

    /// A cached descriptor may contain many inline objects, but not every requested identity.
    fn require_object(
        parsed: Arc<ParsedDescriptor>,
        id: &ObjectId,
    ) -> Result<Arc<ParsedDescriptor>, WorkspaceError> {
        if parsed
            .objects
            .iter()
            .any(|object| object.metadata.id() == id)
        {
            Ok(parsed)
        } else {
            Err(WorkspaceError::Load(LoadError::ObjectNotFound(id.clone())))
        }
    }
}
