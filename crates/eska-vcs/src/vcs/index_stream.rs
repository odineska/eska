//! Bounded-memory, checksum-verified reading of ordinary Git index layouts.

use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek},
    path::Path,
    time::SystemTime,
};

pub(super) struct Reader {
    input: BufReader<io::Take<File>>,
    version: u32,
    content_len: u64,
    remaining: u32,
    entry_count: u32,
    hash_len: usize,
    timestamp: SystemTime,
    checksum: gix::hash::ObjectId,
}

#[derive(Default)]
pub(super) struct Record {
    bytes: Vec<u8>,
    path_start: usize,
    path_end: usize,
}

impl Record {
    pub fn path(&self) -> &[u8] {
        &self.bytes[self.path_start..self.path_end]
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl Reader {
    /// Unsupported versions and a missing index select the existing capability fallback.
    pub fn open(path: &Path, kind: gix::hash::Kind) -> io::Result<Option<Self>> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let metadata = file.metadata()?;
        let hash_len = kind.len_in_bytes();
        let content_len = metadata
            .len()
            .checked_sub(hash_len as u64)
            .ok_or_else(|| io::Error::other("truncated index"))?;
        let checksum = verify_checksum(&mut file, content_len, kind)?;
        file.rewind()?;
        let mut reader = BufReader::new(file.take(content_len));
        let mut header = [0u8; 12];
        reader.read_exact(&mut header)?;
        if &header[..4] != b"DIRC" {
            return Err(io::Error::other("invalid index header"));
        }
        let version = number(&header[4..8])?;
        if !(2..=3).contains(&version) {
            return Ok(None);
        }
        let entry_count = number(&header[8..12])?;
        if u64::from(entry_count) > content_len / (42 + hash_len) as u64 {
            return Err(io::Error::other("invalid index entry count"));
        }
        Ok(Some(Self {
            input: reader,
            version,
            content_len,
            remaining: entry_count,
            entry_count,
            hash_len,
            timestamp: metadata.modified()?,
            checksum,
        }))
    }

    /// Restart entry iteration on the same verified inode without rehashing it.
    pub fn rewind_entries(&mut self) -> io::Result<()> {
        let buffered = self.input.buffer().len();
        self.input.consume(buffered);
        self.input
            .get_mut()
            .get_mut()
            .seek(io::SeekFrom::Start(12))?;
        self.input.get_mut().set_limit(self.content_len - 12);
        self.remaining = self.entry_count;
        Ok(())
    }

    pub const fn timestamp(&self) -> SystemTime {
        self.timestamp
    }
    pub const fn checksum(&self) -> gix::hash::ObjectId {
        self.checksum
    }
    pub const fn version(&self) -> u32 {
        self.version
    }
    pub const fn entry_count(&self) -> u32 {
        self.entry_count
    }

    pub fn next_entry(&mut self, record: &mut Record) -> io::Result<bool> {
        if self.remaining == 0 {
            return Ok(false);
        }
        record.bytes.clear();
        record.bytes.resize(42 + self.hash_len, 0);
        self.input.read_exact(&mut record.bytes)?;
        let flags = u16::from_be_bytes([
            record.bytes[40 + self.hash_len],
            record.bytes[41 + self.hash_len],
        ]);
        if flags & 0x4000 != 0 {
            if self.version != 3 {
                return Err(io::Error::other("extended flags in v2 index"));
            }
            let mut flags = [0; 2];
            self.input.read_exact(&mut flags)?;
            record.bytes.extend_from_slice(&flags);
        }
        record.path_start = record.bytes.len();
        self.input
            .by_ref()
            .take(1_048_577)
            .read_until(0, &mut record.bytes)?;
        if record.bytes.last() != Some(&0) || record.bytes.len() - record.path_start > 1_048_576 {
            return Err(io::Error::other("invalid index path"));
        }
        record.path_end = record.bytes.len() - 1;
        let padding = (8 - record.bytes.len() % 8) % 8;
        let mut bytes = [0u8; 7];
        self.input.read_exact(&mut bytes[..padding])?;
        if bytes[..padding].iter().any(|byte| *byte != 0) {
            return Err(io::Error::other("invalid index padding"));
        }
        record.bytes.extend_from_slice(&bytes[..padding]);
        self.remaining -= 1;
        Ok(true)
    }

    pub fn next_extension_header(&mut self) -> io::Result<Option<([u8; 4], u32)>> {
        if self.remaining != 0 {
            return Err(io::Error::other("index entries remain"));
        }
        let mut header = [0u8; 8];
        if self.input.read(&mut header[..1])? == 0 {
            return Ok(None);
        }
        self.input.read_exact(&mut header[1..])?;
        Ok(Some((
            header[..4].try_into().map_err(io::Error::other)?,
            number(&header[4..])?,
        )))
    }

    pub fn extension_bytes(&mut self, size: u32) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        let copied = io::copy(&mut self.input.by_ref().take(u64::from(size)), &mut data)?;
        if copied != u64::from(size) {
            return Err(io::Error::other("truncated index extension"));
        }
        Ok(data)
    }

    pub fn skip_extension(&mut self, size: u32) -> io::Result<()> {
        let copied = io::copy(
            &mut self.input.by_ref().take(u64::from(size)),
            &mut io::sink(),
        )?;
        if copied != u64::from(size) {
            return Err(io::Error::other("truncated index extension"));
        }
        Ok(())
    }
}

fn number(bytes: &[u8]) -> io::Result<u32> {
    Ok(u32::from_be_bytes(
        bytes.try_into().map_err(io::Error::other)?,
    ))
}

fn verify_checksum(
    file: &mut File,
    content_len: u64,
    kind: gix::hash::Kind,
) -> io::Result<gix::hash::ObjectId> {
    let mut hasher = gix::hash::hasher(kind);
    let mut scratch = vec![0; 65536];
    {
        let mut content = Read::by_ref(file).take(content_len);
        loop {
            let count = content.read(&mut scratch)?;
            if count == 0 {
                break;
            }
            hasher.update(&scratch[..count]);
        }
    }
    let mut expected = vec![0; kind.len_in_bytes()];
    file.read_exact(&mut expected)?;
    let actual = hasher.try_finalize().map_err(io::Error::other)?;
    if expected.iter().any(|byte| *byte != 0) && actual.as_bytes() != expected {
        return Err(io::Error::other("index checksum mismatch"));
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::{Reader, Record};
    use gix::bstr::ByteSlice;

    #[test]
    fn rewind_reuses_verified_inode_after_partial_and_complete_reads() {
        let root = crate::test_support::TestDir::new();
        let path = root.0.join("index");
        let mut state = gix::index::State::new(gix::hash::Kind::Sha1);
        let long = [b"b/".as_slice(), vec![b'x'; 12000].as_slice()].concat();
        for key in [b"a".as_slice(), long.as_slice()] {
            state.dangerously_push_entry(
                gix::index::entry::Stat::default(),
                gix::hash::ObjectId::null(gix::hash::Kind::Sha1),
                gix::index::entry::Flags::empty(),
                gix::index::entry::Mode::FILE,
                key.as_bstr(),
            );
        }
        let mut bytes = Vec::new();
        gix::index::File::from_state(state, &path)
            .write_to(&mut bytes, gix::index::write::Options::default())
            .unwrap();
        std::fs::write(&path, bytes).unwrap();
        let mut input = Reader::open(&path, gix::hash::Kind::Sha1).unwrap().unwrap();
        let checksum = input.checksum();
        let mut record = Record::default();
        assert!(input.next_entry(&mut record).unwrap());
        assert_eq!(record.path(), b"a");
        input.rewind_entries().unwrap();
        for _ in 0..2 {
            assert!(input.next_entry(&mut record).unwrap());
            assert_eq!(record.path(), b"a");
            assert!(input.next_entry(&mut record).unwrap());
            assert_eq!(record.path(), long);
            assert!(!input.next_entry(&mut record).unwrap());
            while let Some((_, size)) = input.next_extension_header().unwrap() {
                input.skip_extension(size).unwrap();
            }
            assert_eq!(input.checksum(), checksum);
            input.rewind_entries().unwrap();
        }
    }
}
