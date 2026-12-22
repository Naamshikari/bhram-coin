//! Backup file: every block with its certificate, in order.
//!
//! No keys and no derived state are in it. Restoring means verifying
//! and replaying every block, so a tampered backup cannot change a
//! balance; at worst it is refused.
use crate::{FinalBlock, Hash, Result, Store, StoreError, StoredBlock, MAX_RECORD};
use sha3::{Digest, Sha3_256};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"BHRAMBK1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveHeader {
    pub network: String,
    pub genesis: Hash,
    pub blocks: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveSummary {
    pub blocks: u64,
    pub digest: Hash,
}

struct Hashing<T> {
    inner: T,
    hash: Sha3_256,
}
impl<T: Write> Hashing<T> {
    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        self.hash.update(bytes);
        self.inner.write_all(bytes).map_err(io)
    }
    fn put_sized(&mut self, bytes: &[u8]) -> Result<()> {
        self.put(&(bytes.len() as u64).to_le_bytes())?;
        self.put(bytes)
    }
}
impl<T: Read> Hashing<T> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut b = [0u8; N];
        self.inner.read_exact(&mut b).map_err(cut_short)?;
        self.hash.update(b);
        Ok(b)
    }
    fn take_sized(&mut self, max: usize) -> Result<Vec<u8>> {
        let len = u64::from_le_bytes(self.take()?);
        let len = usize::try_from(len)
            .ok()
            .filter(|n| *n <= max)
            .ok_or_else(|| StoreError::BadArchive("a record is too large".into()))?;
        // Read through `take` so a false length cannot reserve memory.
        let mut out = Vec::new();
        let got = (&mut self.inner)
            .take(len as u64)
            .read_to_end(&mut out)
            .map_err(cut_short)?;
        if got != len {
            return Err(StoreError::BadArchive("the file is cut short".into()));
        }
        self.hash.update(&out);
        Ok(out)
    }
}
fn io(e: std::io::Error) -> StoreError {
    if crate::is_disk_full(&e) {
        StoreError::DiskFull
    } else {
        StoreError::Io(e.to_string())
    }
}
fn cut_short(e: std::io::Error) -> StoreError {
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        StoreError::BadArchive("the file is cut short".into())
    } else {
        io(e)
    }
}

/// Writes a backup block by block. The file appears under its real name
/// only once it is complete and on disk.
pub struct ArchiveWriter {
    out: Hashing<BufWriter<File>>,
    part: PathBuf,
    path: PathBuf,
    blocks: u64,
    next: u64,
}
impl ArchiveWriter {
    pub fn create(path: &Path, network: &str, genesis: &Hash, blocks: u64) -> Result<Self> {
        let part = path.with_extension("part");
        let file = File::create(&part).map_err(io)?;
        let mut w = Self {
            out: Hashing {
                inner: BufWriter::new(file),
                hash: Sha3_256::new(),
            },
            part,
            path: path.to_path_buf(),
            blocks,
            next: 1,
        };
        w.out.put(MAGIC)?;
        w.out.put_sized(network.as_bytes())?;
        w.out.put(genesis)?;
        w.out.put(&blocks.to_le_bytes())?;
        Ok(w)
    }
    pub fn push(&mut self, b: &StoredBlock) -> Result<()> {
        if b.height != self.next || b.height > self.blocks {
            return Err(StoreError::NotNext {
                expected: self.next,
                got: b.height,
            });
        }
        self.out.put(&b.height.to_le_bytes())?;
        self.out.put(&b.hash)?;
        self.out.put_sized(&b.block)?;
        self.out.put_sized(&b.commit)?;
        self.next = self.next.saturating_add(1);
        Ok(())
    }
    pub fn finish(mut self) -> Result<ArchiveSummary> {
        if self.next != self.blocks.saturating_add(1) {
            return Err(StoreError::BadArchive("blocks are missing".into()));
        }
        let digest: Hash = self.out.hash.clone().finalize().into();
        self.out.inner.write_all(&digest).map_err(io)?;
        self.out.inner.flush().map_err(io)?;
        self.out.inner.get_ref().sync_all().map_err(io)?;
        fs::rename(&self.part, &self.path).map_err(io)?;
        Ok(ArchiveSummary {
            blocks: self.blocks,
            digest,
        })
    }
}
impl Drop for ArchiveWriter {
    fn drop(&mut self) {
        // Gone already after a successful `finish`.
        let _ = fs::remove_file(&self.part);
    }
}

impl Store {
    /// Write a backup of every final block to `path`.
    pub fn export(&self, path: &Path) -> Result<ArchiveSummary> {
        let blocks = self.tip()?.map_or(0, |t| t.height);
        if blocks > 0 && self.first_height()? != Some(1) {
            return Err(StoreError::BadArchive(
                "this node dropped old blocks (pruning); back up a node that kept them".into(),
            ));
        }
        self.verify(None)?;
        let mut w = ArchiveWriter::create(path, self.network(), &self.genesis(), blocks)?;
        for h in 1..=blocks {
            let b = self
                .block(h)?
                .ok_or_else(|| StoreError::Corrupt(format!("block {h} is missing")))?;
            w.push(&b)?;
        }
        w.finish()
    }
}

/// Read a backup. The whole file is checked against its digest before
/// `each` sees a block; `each` must verify the certificate and return
/// an error to refuse. Nothing here trusts the file's own claims.
pub fn read_archive(
    path: &Path,
    network: &str,
    genesis: Hash,
    mut each: impl FnMut(StoredBlock) -> Result<()>,
) -> Result<ArchiveSummary> {
    let summary = walk(path, network, genesis, &mut |_| Ok(()))?;
    let again = walk(path, network, genesis, &mut each)?;
    if again != summary {
        return Err(StoreError::BadArchive("the file changed while reading".into()));
    }
    Ok(summary)
}

fn walk(
    path: &Path,
    network: &str,
    genesis: Hash,
    each: &mut dyn FnMut(StoredBlock) -> Result<()>,
) -> Result<ArchiveSummary> {
    let mut r = Hashing {
        inner: BufReader::new(File::open(path).map_err(io)?),
        hash: Sha3_256::new(),
    };
    if &r.take::<8>()? != MAGIC {
        return Err(StoreError::BadArchive("not a BHRAM backup".into()));
    }
    let header = ArchiveHeader {
        network: String::from_utf8(r.take_sized(64)?)
            .map_err(|_| StoreError::BadArchive("network name".into()))?,
        genesis: r.take()?,
        blocks: u64::from_le_bytes(r.take()?),
    };
    if header.network != network || header.genesis != genesis {
        return Err(StoreError::WrongNetwork);
    }
    for height in 1..=header.blocks {
        if u64::from_le_bytes(r.take()?) != height {
            return Err(StoreError::BadArchive(format!("block {height} is out of order")));
        }
        let hash = r.take()?;
        let block = r.take_sized(MAX_RECORD)?;
        let commit = r.take_sized(MAX_RECORD)?;
        each(StoredBlock {
            height,
            hash,
            block,
            commit,
        })?;
    }
    let digest: Hash = r.hash.clone().finalize().into();
    let mut stored = [0u8; 32];
    r.inner.read_exact(&mut stored).map_err(cut_short)?;
    if stored != digest {
        return Err(StoreError::BadArchive("the digest does not match".into()));
    }
    if r.inner.read(&mut [0u8; 1]).map_err(io)? != 0 {
        return Err(StoreError::BadArchive("there is extra data at the end".into()));
    }
    Ok(ArchiveSummary {
        blocks: header.blocks,
        digest,
    })
}

impl From<StoredBlock> for FinalBlock {
    fn from(b: StoredBlock) -> Self {
        FinalBlock {
            height: b.height,
            hash: b.hash,
            block: b.block,
            commit: b.commit,
            ..Default::default()
        }
    }
}
