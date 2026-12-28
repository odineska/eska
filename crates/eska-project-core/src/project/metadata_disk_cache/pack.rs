//! A pack is published by one rename. Its name checks the complete offset
//! table against accidental corruption. No sidecar can get out of sync with it.
#[cfg(test)]
mod tests;

use super::{DiskCache, hex};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};

const ENTRIES: usize = 2048;
const DATA: usize = 4 * 1024 * 1024;
// Limit header scanning and the session lookup table independently of pack size.
const MAX_INDEX: usize = 262_144;
const PACKS: usize = 1024;
const PREFIX: &str = concat!("summary-1-", env!("CARGO_PKG_VERSION"), "-");
// SHA-256 of (cache key, XML fingerprint), SHA-256 of envelope, byte length.
const ROW: usize = 32 + 32 + 4;
const MAX_FILE: u64 = (4 + ENTRIES * ROW + DATA) as u64;
type Id = [u8; 32];

pub(super) fn id(key: Id, source: Id) -> Id {
    Sha256::new()
        .chain_update(key)
        .chain_update(source)
        .finalize()
        .into()
}

#[derive(Debug)]
struct Location {
    file: Arc<str>,
    digest: Id,
    offset: u64,
    length: u32,
}

#[derive(Debug, Default)]
pub(super) struct Index {
    entries: HashMap<Id, Location>,
    files: usize,
}

impl Index {
    /// Scan only pack headers, once on first summary demand. An old directory
    /// can also contain many loose JSON files. Never open them during discovery.
    pub(super) fn open(cache: &DiskCache, directory: &Path) -> io::Result<Self> {
        let mut index = Self::default();
        for item in fs::read_dir(directory)?.take(MAX_INDEX) {
            let name = item?.file_name();
            let Some(name) = name
                .to_str()
                .filter(|n| n.len() == PREFIX.len() + 64 && n.starts_with(PREFIX))
            else {
                continue;
            };
            if index.files == PACKS {
                break;
            }
            index.files += 1;
            if index.load_header(cache, directory, name).is_err() {
                cache.failure();
            }
        }
        Ok(index)
    }

    fn load_header(&mut self, cache: &DiskCache, directory: &Path, name: &str) -> io::Result<()> {
        let mut file = open_file(&directory.join(name))?;
        let mut count = [0; 4];
        file.read_exact(&mut count)?;
        let count = u32::from_le_bytes(count) as usize;
        if !(1..=ENTRIES).contains(&count) || self.entries.len() + count > MAX_INDEX {
            return Err(io::Error::other("invalid pack count"));
        }
        let mut table = vec![0; count * ROW];
        file.read_exact(&mut table)?;
        cache.bytes_read(4 + table.len());
        if filename(&table) != name {
            return Err(io::Error::other("invalid pack index"));
        }
        self.insert(name, &table, file.metadata()?.len())
    }

    fn insert(&mut self, name: &str, table: &[u8], size: u64) -> io::Result<()> {
        let start = 4 + table.len() as u64;
        let mut offset = start;
        let name: Arc<str> = name.into();
        let mut records = Vec::with_capacity(table.len() / ROW);
        for row in table.as_chunks::<ROW>().0 {
            let mut key = [0; 32];
            let mut digest = [0; 32];
            let mut length = [0; 4];
            key.copy_from_slice(&row[..32]);
            digest.copy_from_slice(&row[32..64]);
            length.copy_from_slice(&row[64..]);
            let length = u32::from_le_bytes(length);
            records.push((
                key,
                Location {
                    file: name.clone(),
                    digest,
                    offset,
                    length,
                },
            ));
            offset += u64::from(length);
            if length == 0 || offset - start > DATA as u64 {
                return Err(io::Error::other("invalid pack extent"));
            }
        }
        if offset != size {
            return Err(io::Error::other("invalid pack size"));
        }
        self.entries.extend(records);
        Ok(())
    }

    pub(super) fn read<T: serde::de::DeserializeOwned>(
        &self,
        cache: &DiskCache,
        directory: &Path,
        id: Id,
        hash: Id,
    ) -> io::Result<Option<T>> {
        let Some(location) = self.entries.get(&id) else {
            return Ok(None);
        };
        let mut file = open_file(&directory.join(&*location.file))?;
        file.seek(SeekFrom::Start(location.offset))?;
        let mut bytes = vec![0; location.length as usize];
        file.read_exact(&mut bytes)?;
        if Id::from(Sha256::digest(&bytes)) != location.digest {
            return Err(io::Error::other("invalid packed entry"));
        }
        cache.decode(&bytes, hash)
    }
}

fn open_file(path: &Path) -> io::Result<fs::File> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(io::Error::other("invalid pack file"));
    }
    fs::File::open(path)
}

fn filename(table: &[u8]) -> String {
    format!("{PREFIX}{}", hex(Sha256::digest(table).into()))
}

#[derive(Debug, Default)]
pub(super) struct Pending {
    records: Vec<(Id, Id, Box<[u8]>)>,
    bytes: usize,
}

impl DiskCache {
    /// Cooperative indexing can yield after every descriptor. Keep at most one
    /// bounded group between steps, without leaving a temporary file open.
    pub(crate) fn queue_summary(&mut self, key: &str, hash: Id, value: &impl serde::Serialize) {
        let Ok(bytes) = Self::encode(hash, value) else {
            self.failure();
            return;
        };
        let key = self.key(key);
        if bytes.len() > DATA {
            self.write_single(key, &bytes);
            return;
        }
        if self.pending.bytes + bytes.len() > DATA {
            self.flush();
        }
        self.pending.bytes += bytes.len();
        self.pending
            .records
            .push((key, id(key, hash), bytes.into_boxed_slice()));
        if self.pending.records.len() == ENTRIES {
            self.flush();
        }
    }

    pub(crate) fn flush(&mut self) {
        if self.pending.records.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        // A rare edit replaces its own small loose file, never a whole pack.
        if pending.records.len() <= 8 {
            for (key, _, bytes) in pending.records {
                self.write_single(key, &bytes);
            }
            return;
        }
        if self.publish_pack(&pending).is_err() {
            self.failure();
        }
    }

    fn publish_pack(&mut self, pending: &Pending) -> io::Result<()> {
        if self.index.as_ref().is_some_and(|index| {
            index.files >= PACKS || index.entries.len() + pending.records.len() > MAX_INDEX
        }) {
            return Err(io::Error::other("cache pack limit reached"));
        }
        let count = u32::try_from(pending.records.len()).map_err(io::Error::other)?;
        let mut table = Vec::with_capacity(pending.records.len() * ROW);
        for (_, key, bytes) in &pending.records {
            table.extend_from_slice(key);
            table.extend_from_slice(&Sha256::digest(bytes));
            let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
            table.extend_from_slice(&length.to_le_bytes());
        }
        let name = filename(&table);
        let mut pack = Vec::with_capacity(4 + table.len() + pending.bytes);
        pack.extend_from_slice(&count.to_le_bytes());
        pack.extend_from_slice(&table);
        for (_, _, bytes) in &pending.records {
            pack.extend_from_slice(bytes);
        }
        self.publish(&name, &pack, pending.records.len())?;
        // The next read must see the publication, even after LRU eviction.
        let index = self.index.get_or_insert_default();
        index.files += 1;
        index.insert(&name, &table, pack.len() as u64)
    }
}
