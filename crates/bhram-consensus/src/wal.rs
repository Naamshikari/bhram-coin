//! The write-ahead log of the height being decided.
//!
//! Everything that influenced this node's votes is written here before
//! any of those votes leaves the machine, so a restart repeats exactly
//! the same votes instead of making up new ones.
//!
//! Record: length (u32), checksum (8 bytes), payload. The checksum is a
//! hash over the height, the record's position and the payload, so a
//! half-written, moved or left-over record is not mistaken for a real
//! one. What follows the last whole record is a torn write: it was never
//! acknowledged, so nothing based on it was sent, and it is cut off.
//! Damage in the middle is different: records that had been acknowledged
//! are gone. The log then reports [`Read::Damaged`] and the engine
//! treats the node like one restored from an old backup.

use bhram_core::hash::tagged_hash;
use bhram_core::{Decode, Encode, GenesisHash};
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

/// Where the log lives. `append` may be lost in a crash until `sync`
/// returns; `replace` is all or nothing and durable when it returns.
pub trait WalStore {
    fn read(&mut self) -> io::Result<Vec<u8>>;
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn sync(&mut self) -> io::Result<()>;
    fn replace(&mut self, bytes: &[u8]) -> io::Result<()>;
}

const FRAME: usize = 12;
const MAX_RECORD: usize = 8 * 1024 * 1024 + bhram_ledger::MAX_RECORD_BYTES;

fn checksum(genesis: &GenesisHash, height: u64, index: u64, payload: &[u8]) -> [u8; 8] {
    let h = tagged_hash(
        "wal",
        &[
            &genesis.0,
            &height.to_le_bytes(),
            &index.to_le_bytes(),
            payload,
        ],
    );
    let mut out = [0; 8];
    out.iter_mut().zip(h).for_each(|(a, b)| *a = b);
    out
}

pub struct Wal<S> {
    store: S,
    genesis: GenesisHash,
    height: u64,
    next: u64,
    dirty: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    /// Nothing for this height.
    Empty,
    /// Every acknowledged record, in order.
    Records(Vec<Vec<u8>>),
    /// Acknowledged records are missing.
    Damaged,
}

impl<S: WalStore> Wal<S> {
    /// Open the log for `height`; records of an earlier height are
    /// dropped, because that height is already decided and stored.
    pub fn open(mut store: S, genesis: GenesisHash, height: u64) -> io::Result<(Self, Read)> {
        let bytes = store.read()?;
        let mut wal = Self {
            store,
            genesis,
            height,
            next: 1,
            dirty: false,
        };
        let result = wal.parse(&bytes);
        match &result {
            Read::Records(r) => {
                wal.next = r.len() as u64 + 1;
                let used: usize = FRAME + 8 + r.iter().map(|x| x.len() + FRAME).sum::<usize>();
                if used < bytes.len() {
                    wal.store.replace(bytes.get(..used).unwrap_or(&bytes))?;
                }
            }
            Read::Empty | Read::Damaged => wal.reset(height)?,
        }
        Ok((wal, result))
    }

    fn record<'a>(&self, height: u64, index: u64, at: &'a [u8]) -> Option<&'a [u8]> {
        let (len, rest) = at.split_first_chunk::<4>()?;
        let (sum, rest) = rest.split_first_chunk::<8>()?;
        let len = u32::from_le_bytes(*len) as usize;
        let payload = rest.get(..len).filter(|_| len <= MAX_RECORD)?;
        (checksum(&self.genesis, height, index, payload) == *sum).then_some(payload)
    }

    fn parse(&self, bytes: &[u8]) -> Read {
        // Record 0 names the height and is written by `replace`, so it
        // is there completely or the file is damaged.
        // A chain with blocks always has a log.
        if bytes.is_empty() {
            return if self.height <= 1 {
                Read::Empty
            } else {
                Read::Damaged
            };
        }
        let height = bytes
            .get(FRAME..FRAME + 8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_le_bytes);
        let Some(height) = height.filter(|h| self.record(*h, 0, bytes).is_some()) else {
            return Read::Damaged;
        };
        if height.checked_add(1) == Some(self.height) {
            // Stopped between storing a block and starting the next log.
            return Read::Empty;
        }
        if height != self.height {
            // Log and chain were not written by the same past.
            return Read::Damaged;
        }
        let mut rest = bytes.get(FRAME + 8..).unwrap_or_default();
        let mut out: Vec<Vec<u8>> = Vec::new();
        while let Some(p) = self.record(height, out.len() as u64 + 1, rest) {
            out.push(p.to_vec());
            rest = rest.get(FRAME + p.len()..).unwrap_or_default();
        }
        // A torn write leaves no whole record behind it.
        let lost = (1..rest.len()).any(|i| {
            let tail = rest.get(i..).unwrap_or_default();
            (1..64).any(|skip| {
                self.record(height, out.len() as u64 + 1 + skip, tail)
                    .is_some()
            })
        });
        if lost {
            return Read::Damaged;
        }
        Read::Records(out)
    }

    pub fn append(&mut self, payload: &[u8]) -> io::Result<()> {
        if payload.len() > MAX_RECORD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "record too large",
            ));
        }
        let bytes = self.frame(self.next, payload);
        self.store.append(&bytes)?;
        self.next += 1;
        self.dirty = true;
        Ok(())
    }
    fn frame(&self, index: u64, payload: &[u8]) -> Vec<u8> {
        let mut o = Vec::with_capacity(payload.len() + FRAME);
        o.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        o.extend_from_slice(&checksum(&self.genesis, self.height, index, payload));
        o.extend_from_slice(payload);
        o
    }
    /// Make every record so far durable.
    pub fn sync(&mut self) -> io::Result<()> {
        if self.dirty {
            self.store.sync()?;
            self.dirty = false;
        }
        Ok(())
    }
    /// Write the log anew with only the records `keep` wants, in one step.
    pub fn compact(&mut self, mut keep: impl FnMut(&[u8]) -> bool) -> io::Result<()> {
        let bytes = self.store.read()?;
        let Read::Records(all) = self.parse(&bytes) else {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the vote log cannot be read back"));
        };
        let mut out = self.frame(0, &self.height.to_le_bytes());
        let mut next = 1;
        for r in all.iter().filter(|r| keep(r)) {
            out.extend_from_slice(&self.frame(next, r));
            next += 1;
        }
        self.store.replace(&out)?;
        self.next = next;
        self.dirty = false;
        Ok(())
    }
    /// Start the log of a new height.
    pub fn reset(&mut self, height: u64) -> io::Result<()> {
        self.height = height;
        self.next = 1;
        self.dirty = false;
        let head = self.frame(0, &height.to_le_bytes());
        self.store.replace(&head)
    }
    pub fn into_store(self) -> S {
        self.store
    }
}

/// The log as a file. `replace` writes a second file, syncs it, renames
/// it over the first and syncs the directory.
pub struct FileWal {
    path: PathBuf,
    file: File,
}
impl FileWal {
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        sync_dir(&path)?;
        Ok(Self { path, file })
    }
}
fn sync_dir(path: &Path) -> io::Result<()> {
    // Directories cannot be opened for syncing on Windows; the rename
    // there is made durable by the file system's own journal.
    #[cfg(unix)]
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
impl WalStore for FileWal {
    fn read(&mut self) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        File::open(&self.path)?.read_to_end(&mut out)?;
        Ok(out)
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)
    }
    fn sync(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
    fn replace(&mut self, bytes: &[u8]) -> io::Result<()> {
        let tmp = self.path.with_extension("new");
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &self.path)?;
        sync_dir(&self.path)?;
        self.file = OpenOptions::new().append(true).open(&self.path)?;
        Ok(())
    }
}

/// In memory, for tests.
#[derive(Default, Clone)]
pub struct MemWal(pub Vec<u8>);
impl WalStore for MemWal {
    fn read(&mut self) -> io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
    fn append(&mut self, b: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(b);
        Ok(())
    }
    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn replace(&mut self, b: &[u8]) -> io::Result<()> {
        self.0 = b.to_vec();
        Ok(())
    }
}

pub(crate) fn decode<T: Decode>(b: &[u8]) -> Option<T> {
    T::from_bytes(b).ok()
}
pub(crate) fn tagged<T: Encode>(tag: u8, v: &T) -> Vec<u8> {
    let mut o = vec![tag];
    v.encode(&mut o);
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    const G: GenesisHash = GenesisHash([7; 32]);

    fn filled(n: usize) -> (Vec<u8>, Vec<Vec<u8>>, Vec<usize>) {
        let (mut w, r) = Wal::open(MemWal::default(), G, 5).unwrap();
        assert_eq!(r, Read::Damaged, "a missing log is not a new one");
        let mut records = Vec::new();
        let mut ends = vec![w.store.0.len()];
        for i in 0..n {
            // Not 0 or 255: the garbage below must not complete a cut
            // record into the true one.
            let p = vec![i as u8 + 1; 1 + i * 3];
            w.append(&p).unwrap();
            records.push(p);
            ends.push(w.store.0.len());
        }
        w.sync().unwrap();
        (w.store.0, records, ends)
    }

    /// Cut the file at every byte: the whole records before the cut come
    /// back, and the log keeps working from there.
    #[test]
    fn a_torn_write_at_any_byte_loses_only_the_torn_record() {
        let (bytes, records, ends) = filled(9);
        for cut in ends[0]..=bytes.len() {
            let whole = ends.iter().filter(|e| **e <= cut).count() - 1;
            for garbage in [&[][..], &[0; 40][..], &[0xff; 9][..]] {
                let mut torn = bytes[..cut].to_vec();
                torn.extend_from_slice(garbage);
                let (mut w, r) = Wal::open(MemWal(torn), G, 5).unwrap();
                assert_eq!(r, Read::Records(records[..whole].to_vec()), "cut {cut}");
                w.append(b"next").unwrap();
                let (_, r) = Wal::open(w.into_store(), G, 5).unwrap();
                let mut want = records[..whole].to_vec();
                want.push(b"next".to_vec());
                assert_eq!(r, Read::Records(want));
            }
        }
    }

    /// Flip any byte of any record but the last: later records prove
    /// that something acknowledged was lost.
    #[test]
    fn damage_in_the_middle_is_reported() {
        let (bytes, records, ends) = filled(9);
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 0x10;
            let (_, r) = Wal::open(MemWal(bad), G, 5).unwrap();
            if i < ends[8] {
                assert_eq!(r, Read::Damaged, "byte {i}");
            } else {
                assert_eq!(r, Read::Records(records[..8].to_vec()));
            }
        }
    }

    #[test]
    fn other_heights_and_chains() {
        let (bytes, _, _) = filled(3);
        assert_eq!(
            Wal::open(MemWal(bytes.clone()), G, 6).unwrap().1,
            Read::Empty
        );
        assert_eq!(
            Wal::open(MemWal(bytes.clone()), G, 7).unwrap().1,
            Read::Damaged
        );
        assert_eq!(
            Wal::open(MemWal(bytes.clone()), G, 4).unwrap().1,
            Read::Damaged
        );
        assert_eq!(Wal::open(MemWal::default(), G, 1).unwrap().1, Read::Empty);
        assert_eq!(
            Wal::open(MemWal(bytes), GenesisHash([8; 32]), 5).unwrap().1,
            Read::Damaged
        );
    }

    #[test]
    fn the_file_version_behaves_the_same() {
        let dir = std::env::temp_dir().join(format!("bhram-wal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wal");
        let _ = std::fs::remove_file(&path);
        let (mut w, r) = Wal::open(FileWal::open(&path).unwrap(), G, 1).unwrap();
        assert_eq!(r, Read::Empty);
        w.append(b"one").unwrap();
        w.append(b"two").unwrap();
        w.sync().unwrap();
        drop(w);
        let mut torn = std::fs::read(&path).unwrap();
        torn.truncate(torn.len() - 1);
        std::fs::write(&path, &torn).unwrap();
        let (mut w, r) = Wal::open(FileWal::open(&path).unwrap(), G, 1).unwrap();
        assert_eq!(r, Read::Records(vec![b"one".to_vec()]));
        w.reset(2).unwrap();
        w.append(b"three").unwrap();
        drop(w);
        let (_, r) = Wal::open(FileWal::open(&path).unwrap(), G, 2).unwrap();
        assert_eq!(r, Read::Records(vec![b"three".to_vec()]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_compacted_log_reads_back_and_goes_on() {
        let (bytes, records, _) = filled(9);
        let (mut w, _) = Wal::open(MemWal(bytes), G, 5).unwrap();
        w.compact(|r| r.len() % 2 == 1).unwrap();
        w.append(b"next").unwrap();
        let mut want: Vec<_> = records.into_iter().filter(|r| r.len() % 2 == 1).collect();
        assert!(want.len() > 2 && want.len() < 9);
        want.push(b"next".to_vec());
        let (_, r) = Wal::open(w.into_store(), G, 5).unwrap();
        assert_eq!(r, Read::Records(want));
    }
}
