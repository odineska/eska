//! Disposable private cache format; no serialized value is a public IDE protocol.
mod pack;

use super::Project;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

// Resolved QName content and xsi:type annotations must be reparsed from older text-only caches.
const VERSION: &str = concat!("metadata-5-", env!("CARGO_PKG_VERSION"));
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Cache failures are observable but never prevent reading source metadata.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiskCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub writes: u64,
    pub failures: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
}

#[derive(Debug)]
pub struct DiskCache {
    root: PathBuf,
    source: PathBuf,
    stats: Cell<DiskCacheStats>,
    index: Option<pack::Index>,
    pending: pack::Pending,
}

#[derive(Serialize, Deserialize)]
struct Envelope<'a> {
    version: String,
    source_hash: [u8; 32],
    payload_hash: [u8; 32],
    #[serde(borrow)]
    payload: &'a serde_json::value::RawValue,
}

impl DiskCache {
    /// Bind storage to the selected project and canonical source directory.
    pub(crate) fn new(project: &Project) -> Self {
        Self {
            root: project.root().to_owned(),
            source: project.source().to_owned(),
            stats: Cell::default(),
            index: None,
            pending: pack::Pending::default(),
        }
    }

    /// Return counters for this open session, including root discovery.
    pub(crate) const fn stats(&self) -> DiskCacheStats {
        self.stats.get()
    }

    /// Decode only a versioned, bounded entry matching the current source bytes.
    pub(crate) fn get<T: DeserializeOwned>(&self, key: &str, hash: [u8; 32]) -> Option<T> {
        self.count(self.read(key, hash))
    }

    pub(crate) fn get_summary<T: DeserializeOwned>(
        &mut self,
        key: &str,
        hash: [u8; 32],
    ) -> Option<T> {
        let result = self.read_summary(key, hash);
        self.count(result)
    }

    fn read_summary<T: DeserializeOwned>(
        &mut self,
        key: &str,
        hash: [u8; 32],
    ) -> io::Result<Option<T>> {
        let directory = match self.directory(false) {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if self.index.is_none() {
            self.index = Some(pack::Index::open(self, &directory).unwrap_or_else(|_| {
                self.failure();
                pack::Index::default()
            }));
        }
        let key = self.key(key);
        if let Some(index) = &self.index {
            // A deleted or damaged pack must not mask a repaired loose entry.
            match index.read(self, &directory, pack::id(key, hash), hash) {
                Ok(Some(value)) => return Ok(Some(value)),
                Ok(None) => {}
                Err(_) => self.failure(),
            }
        }
        self.read_single(&directory, key, hash)
    }

    fn count<T>(&self, result: io::Result<Option<T>>) -> Option<T> {
        let mut stats = self.stats.get();
        match &result {
            Ok(Some(_)) => stats.hits += 1,
            Ok(None) => stats.misses += 1,
            Err(_) => {
                stats.misses += 1;
                stats.failures += 1;
            }
        }
        self.stats.set(stats);
        result.ok().flatten()
    }

    /// Persist via an exclusive sibling temporary file; errors leave the source usable.
    pub(crate) fn put<T: Serialize>(&self, key: &str, hash: [u8; 32], value: &T) {
        match Self::encode(hash, value) {
            Ok(bytes) => self.write_single(self.key(key), &bytes),
            Err(_) => self.failure(),
        }
    }

    fn failure(&self) {
        let mut stats = self.stats.get();
        stats.failures += 1;
        self.stats.set(stats);
    }

    fn bytes_read(&self, length: usize) {
        let mut stats = self.stats.get();
        stats.bytes_read += length as u64;
        self.stats.set(stats);
    }

    /// Inspect each managed directory without following a pre-existing symlink.
    fn directory(&self, create: bool) -> io::Result<PathBuf> {
        let mut path = self.root.clone();
        for component in [".eska", "cache", "metadata"] {
            path.push(component);
            if create {
                match fs::create_dir(&path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
            }
            if !fs::symlink_metadata(&path)?.file_type().is_dir() {
                return Err(io::Error::other("cache directory is not a plain directory"));
            }
        }
        if create {
            let ignore = path.join(".gitignore");
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&ignore)
            {
                Ok(mut file) => file.write_all(b"*\n")?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let metadata = fs::symlink_metadata(&ignore)?;
                    if !metadata.is_file() || metadata.len() != 2 || fs::read(&ignore)? != b"*\n" {
                        return Err(io::Error::other("cache ignore file differs"));
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok(path)
    }

    /// File names contain only a hash, never source-controlled path components.
    fn key(&self, key: &str) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(self.source.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(VERSION);
        hash.update([0]);
        hash.update(key);
        hash.finalize().into()
    }

    /// Treat absence or outdated contents as a normal cache miss.
    fn read<T: DeserializeOwned>(&self, key: &str, hash: [u8; 32]) -> io::Result<Option<T>> {
        let directory = match self.directory(false) {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        self.read_single(&directory, self.key(key), hash)
    }

    fn read_single<T: DeserializeOwned>(
        &self,
        directory: &Path,
        key: [u8; 32],
        hash: [u8; 32],
    ) -> io::Result<Option<T>> {
        let path = directory.join(format!("{}.json", hex(key)));
        let metadata = match fs::symlink_metadata(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !metadata.is_file() || metadata.len() > MAX_BYTES {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        self.decode(&bytes, hash)
    }

    fn decode<T: DeserializeOwned>(&self, bytes: &[u8], hash: [u8; 32]) -> io::Result<Option<T>> {
        self.bytes_read(bytes.len());
        if bytes.len() as u64 > MAX_BYTES {
            return Ok(None);
        }
        let envelope: Envelope = serde_json::from_slice(bytes)?;
        if envelope.version != VERSION || envelope.source_hash != hash {
            return Ok(None);
        }
        if <[u8; 32]>::from(Sha256::digest(envelope.payload.get().as_bytes()))
            != envelope.payload_hash
        {
            return Err(io::Error::other("cache checksum mismatch"));
        }
        Ok(Some(serde_json::from_str(envelope.payload.get())?))
    }

    fn encode(hash: [u8; 32], value: &impl Serialize) -> serde_json::Result<Vec<u8>> {
        let payload = serde_json::value::to_raw_value(value)?;
        let envelope = Envelope {
            version: VERSION.into(),
            source_hash: hash,
            payload_hash: Sha256::digest(payload.get().as_bytes()).into(),
            payload: &payload,
        };
        serde_json::to_vec(&envelope)
    }

    fn write_single(&self, key: [u8; 32], bytes: &[u8]) {
        if bytes.len() as u64 <= MAX_BYTES
            && self
                .publish(&format!("{}.json", hex(key)), bytes, 1)
                .is_err()
        {
            self.failure();
        }
    }

    /// Publish complete files; concurrent sessions may replace equivalent entries safely.
    fn publish(&self, name: &str, bytes: &[u8], entries: usize) -> io::Result<()> {
        let directory = self.directory(true)?;
        let path = directory.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_file() => return Err(io::Error::other("not a cache file")),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
        temporary.write_all(bytes)?;
        // Cache loss after a power failure is recoverable. Drop unlinks our
        // temporary on any failure before the atomic rename.
        temporary.persist(path).map_err(|error| error.error)?;
        let mut stats = self.stats.get();
        stats.writes += entries as u64;
        stats.bytes_written += bytes.len() as u64;
        self.stats.set(stats);
        Ok(())
    }
}

fn hex(hash: [u8; 32]) -> String {
    let alphabet = b"0123456789abcdef";
    hash.into_iter()
        .flat_map(|byte| {
            [
                char::from(alphabet[usize::from(byte >> 4)]),
                char::from(alphabet[usize::from(byte & 15)]),
            ]
        })
        .collect()
}
