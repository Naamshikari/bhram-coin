//! Crash-safe block store.
//!
//! What is stored is bytes: blocks, their quorum certificates, indexes
//! and periodic ledger checkpoints. This crate does not know what a
//! payment is, so it cannot get one wrong; the caller verifies, the
//! store keeps.
//!
//! The rules it does enforce:
//! * A block, its certificate and its indexes become durable together
//!   or not at all (one fsynced transaction).
//! * Heights are contiguous and a stored height is never replaced.
//! * Every record is covered by a digest chain that is checked at start.
//! * The first write error (disk full included) stops all further
//!   writes until restart. Reading keeps working.
#![forbid(unsafe_code)]

mod archive;
pub use archive::{read_archive, ArchiveHeader, ArchiveSummary, ArchiveWriter};

use redb::{
    Database, ReadableDatabase, ReadableTable, ReadableTableMetadata, StorageBackend,
    TableDefinition,
};
use sha3::{Digest, Sha3_256};
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Hash = [u8; 32];

const META: TableDefinition<&str, &[u8]> = TableDefinition::new("meta");
const BLOCKS: TableDefinition<u64, &[u8]> = TableDefinition::new("blocks");
const COMMITS: TableDefinition<u64, &[u8]> = TableDefinition::new("commits");
/// Digests of the certificates that were dropped.
const DROPPED: TableDefinition<u64, &[u8; 32]> = TableDefinition::new("dropped_commits");
const HASHES: TableDefinition<u64, &[u8; 32]> = TableDefinition::new("hashes");
const DIGESTS: TableDefinition<u64, &[u8; 32]> = TableDefinition::new("digests");
const TXS: TableDefinition<&[u8; 32], (u64, u32)> = TableDefinition::new("txs");
/// What each item of a block did, for display: (height, index).
const ITEMS: TableDefinition<(u64, u32), &[u8]> = TableDefinition::new("items");
const HISTORY: TableDefinition<(&[u8; 32], u64, u32), &[u8; 32]> = TableDefinition::new("history");
/// Unspent notes by owner: (owner, note).
const OWNED: TableDefinition<(&[u8; 32], &[u8; 32]), ()> = TableDefinition::new("owned");
/// Validator sets by the first height they decide.
const SETS: TableDefinition<u64, &[u8]> = TableDefinition::new("sets");
/// Small facts the node looks up by prefix. Opaque to the store.
const INDEX: TableDefinition<&[u8], &[u8]> = TableDefinition::new("index");
/// Checkpoint pieces: (height, piece number).
const CHECKPOINTS: TableDefinition<(u64, u32), &[u8]> = TableDefinition::new("checkpoints");

const SCHEMA: u32 = 2;
/// Of old certificates one in this many stays, so that a run of blocks
/// between two of them fits one answer to a peer.
pub const COMMIT_EVERY: u64 = 32;
const PIECE: usize = 256 * 1024;
/// Largest single block or certificate the store accepts.
pub const MAX_RECORD: usize = 16 * 1024 * 1024;
/// Largest ledger checkpoint (guards memory when reading one back).
pub const MAX_CHECKPOINT: usize = 2 * 1024 * 1024 * 1024;
/// Checkpoints kept, newest first.
const KEEP_CHECKPOINTS: usize = 2;
/// Writes are refused below this much free space, so the disk is never
/// filled to the last byte by this program.
pub const DEFAULT_RESERVE: u64 = 256 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("the disk is full or nearly full; free some space and restart (nothing was lost)")]
    DiskFull,
    #[error("a write failed earlier, so this store is read-only until the program restarts")]
    ReadOnly,
    #[error("another running program is using this data folder")]
    InUse,
    #[error("this data belongs to another network or another genesis")]
    WrongNetwork,
    #[error("this data was written by a newer version (schema {0})")]
    NewerSchema(u32),
    #[error("this data was written by an older test version; start with a new folder")]
    OlderSchema,
    #[error("expected block {expected}, got {got}")]
    NotNext { expected: u64, got: u64 },
    #[error("record is too large ({0} bytes)")]
    TooLarge(usize),
    #[error("stored data is damaged: {0}")]
    Corrupt(String),
    #[error("backup file is not valid: {0}")]
    BadArchive(String),
    #[error("block {height} was refused: {why}")]
    Refused { height: u64, why: String },
    #[error("storage: {0}")]
    Io(String),
}
pub type Result<T> = std::result::Result<T, StoreError>;

fn is_disk_full(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
    )
}
fn from_redb(e: redb::Error) -> StoreError {
    match e {
        redb::Error::Io(e) if is_disk_full(&e) => StoreError::DiskFull,
        redb::Error::DatabaseAlreadyOpen => StoreError::InUse,
        redb::Error::PreviousIo => StoreError::ReadOnly,
        redb::Error::Corrupted(m) => StoreError::Corrupt(m),
        other => StoreError::Io(other.to_string()),
    }
}
macro_rules! from_redb_kinds { ($($t:ty),*) => { $(
    impl From<$t> for StoreError {
        fn from(e: $t) -> Self { from_redb(e.into()) }
    } )* } }
from_redb_kinds!(
    redb::StorageError,
    redb::TableError,
    redb::TransactionError,
    redb::CommitError,
    redb::DatabaseError
);

/// One final block, ready to be stored. All of it lands or none of it.
#[derive(Clone, Debug, Default)]
pub struct FinalBlock {
    pub height: u64,
    pub hash: Hash,
    pub block: Vec<u8>,
    /// `None` when copied from someone who had dropped it.
    pub commit: Option<Vec<u8>>,
    /// Transactions in block order, then other events (rewards).
    pub items: Vec<Item>,
    /// (owner, item index) pairs for address history.
    pub touched: Vec<(Hash, u32)>,
    /// Changes to the set of unspent notes: (owner, note).
    pub notes_spent: Vec<(Hash, Hash)>,
    pub notes_created: Vec<(Hash, Hash)>,
    /// Key and value; an existing key keeps its first value.
    pub index: Vec<(Vec<u8>, Vec<u8>)>,
    /// The set deciding the next height, if this block changed it.
    pub next_set: Option<Vec<u8>>,
    /// Complete ledger state after this block, when one is due.
    pub checkpoint: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub id: Hash,
    /// Indexed by [`Store::find_tx`]; may appear only once ever.
    pub is_tx: bool,
    /// Opaque to the store.
    pub detail: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredBlock {
    pub height: u64,
    pub hash: Hash,
    pub block: Vec<u8>,
    /// `None` if it was dropped: a later one that is still here proves
    /// this block through the hashes between them.
    pub commit: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tip {
    pub height: u64,
    pub hash: Hash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryItem {
    pub height: u64,
    pub index: u32,
    pub id: Hash,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    pub blocks: u64,
    pub commits: u64,
    pub checkpoints: u64,
    pub indexes: u64,
    /// The whole file, with the room it keeps for growing.
    pub file: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub cache_bytes: usize,
    pub reserve_bytes: u64,
    /// How many of the newest blocks are re-read and checked at start.
    pub check_last: u64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            cache_bytes: 64 * 1024 * 1024,
            reserve_bytes: DEFAULT_RESERVE,
            check_last: 1024,
        }
    }
}

pub struct Store {
    db: Database,
    dir: Option<PathBuf>,
    opts: Options,
    network: String,
    genesis: Hash,
    failed: AtomicBool,
}

/// Digest of one record, chained to the one before it, so a changed,
/// swapped or missing record is noticed.
fn record_digest(prev: &Hash, height: u64, hash: &Hash, block: &[u8], commit: &Hash) -> Hash {
    let mut h = Sha3_256::new();
    h.update(b"bhram-store/record/2");
    h.update(prev);
    h.update(height.to_le_bytes());
    h.update(hash);
    h.update((block.len() as u64).to_le_bytes());
    h.update(block);
    h.update(commit);
    h.finalize().into()
}
/// A certificate enters the chain of digests by its own digest, which
/// stays when the certificate is dropped.
fn commit_digest(commit: &[u8]) -> Hash {
    let mut h = Sha3_256::new();
    h.update(b"bhram-store/commit/1");
    h.update(commit);
    h.finalize().into()
}
fn refused(height: u64, why: &str) -> StoreError {
    StoreError::Refused {
        height,
        why: why.to_owned(),
    }
}
fn blob_digest(height: u64, bytes: &[u8]) -> Hash {
    let mut h = Sha3_256::new();
    h.update(b"bhram-store/checkpoint/1");
    h.update(height.to_le_bytes());
    h.update(bytes);
    h.finalize().into()
}
fn read_u64(bytes: &[u8], what: &str) -> Result<u64> {
    bytes
        .try_into()
        .map(u64::from_le_bytes)
        .map_err(|_| StoreError::Corrupt(format!("{what} is not a number")))
}

impl Store {
    pub const FILE: &'static str = "blocks.redb";

    /// Open or create the store in `dir`. Fails if another process has
    /// it open, if it belongs to a different genesis, or if the newest
    /// records do not check out.
    pub fn open(dir: &Path, network: &str, genesis: Hash, opts: Options) -> Result<Self> {
        std::fs::create_dir_all(dir).map_err(|e| StoreError::Io(e.to_string()))?;
        let db = Database::builder()
            .set_cache_size(opts.cache_bytes)
            .create(dir.join(Self::FILE))?;
        Self::init(db, Some(dir.to_path_buf()), network, genesis, opts)
    }

    /// Same store over a caller-supplied backend (fault injection).
    pub fn open_with_backend(
        backend: impl StorageBackend,
        network: &str,
        genesis: Hash,
        opts: Options,
    ) -> Result<Self> {
        let db = Database::builder()
            .set_cache_size(opts.cache_bytes)
            .create_with_backend(backend)?;
        Self::init(db, None, network, genesis, opts)
    }

    fn init(
        db: Database,
        dir: Option<PathBuf>,
        network: &str,
        genesis: Hash,
        opts: Options,
    ) -> Result<Self> {
        let w = db.begin_write()?;
        {
            let mut meta = w.open_table(META)?;
            let schema = meta.get("schema")?.map(|v| v.value().to_vec());
            match schema {
                None => {
                    if !meta.is_empty()? {
                        return Err(StoreError::Corrupt("schema is missing".into()));
                    }
                    meta.insert("schema", SCHEMA.to_le_bytes().as_slice())?;
                    meta.insert("network", network.as_bytes())?;
                    meta.insert("genesis", genesis.as_slice())?;
                }
                Some(v) => {
                    let found = v
                        .as_slice()
                        .try_into()
                        .map(u32::from_le_bytes)
                        .map_err(|_| StoreError::Corrupt("schema is not a number".into()))?;
                    if found > SCHEMA {
                        return Err(StoreError::NewerSchema(found));
                    }
                    let same = |key: &str, want: &[u8]| -> Result<bool> {
                        Ok(meta.get(key)?.is_some_and(|v| v.value() == want))
                    };
                    if found < SCHEMA {
                        return Err(StoreError::OlderSchema);
                    }
                    if !same("network", network.as_bytes())? || !same("genesis", &genesis)? {
                        return Err(StoreError::WrongNetwork);
                    }
                }
            }
            w.open_table(BLOCKS)?;
            w.open_table(COMMITS)?;
            w.open_table(DROPPED)?;
            w.open_table(HASHES)?;
            w.open_table(DIGESTS)?;
            w.open_table(TXS)?;
            w.open_table(HISTORY)?;
            w.open_table(ITEMS)?;
            w.open_table(OWNED)?;
            w.open_table(SETS)?;
            w.open_table(CHECKPOINTS)?;
            w.open_table(INDEX)?;
        }
        w.commit()?;
        let store = Self {
            db,
            dir,
            opts,
            network: network.to_owned(),
            genesis,
            failed: AtomicBool::new(false),
        };
        store.verify(Some(opts.check_last))?;
        Ok(store)
    }

    pub fn network(&self) -> &str {
        &self.network
    }
    pub fn genesis(&self) -> Hash {
        self.genesis
    }
    /// False once a write has failed; the node must stop signing.
    pub fn writable(&self) -> bool {
        !self.failed.load(Ordering::Acquire)
    }

    pub fn has_space(&self) -> bool {
        self.check_space().is_ok()
    }
    /// The vote log may use up to three quarters of the reserve: it is
    /// emptied with every block, and a vote must not wait for space.
    pub fn has_space_for_votes(&self) -> bool {
        self.free_above(self.opts.reserve_bytes / 4)
    }
    fn check_space(&self) -> Result<()> {
        if self.free_above(self.opts.reserve_bytes) {
            Ok(())
        } else {
            Err(StoreError::DiskFull)
        }
    }
    fn free_above(&self, bytes: u64) -> bool {
        let Some(dir) = &self.dir else { return true };
        // If the platform cannot tell, the write itself will.
        fs4::available_space(dir).map_or(true, |free| free >= bytes)
    }

    /// Store the next final block. On success it has reached the disk.
    pub fn append(&self, b: &FinalBlock) -> Result<()> {
        if !self.writable() {
            return Err(StoreError::ReadOnly);
        }
        for bytes in [Some(&b.block), b.commit.as_ref()].into_iter().flatten() {
            if bytes.len() > MAX_RECORD {
                return Err(StoreError::TooLarge(bytes.len()));
            }
        }
        if let Some(c) = &b.checkpoint {
            if c.len() > MAX_CHECKPOINT {
                return Err(StoreError::TooLarge(c.len()));
            }
        }
        let expected = self.tip()?.map_or(1, |t| t.height.saturating_add(1));
        if b.height != expected {
            return Err(StoreError::NotNext {
                expected,
                got: b.height,
            });
        }
        // Nothing has been written yet, so a low disk is not a failure
        // that poisons the store: it recovers as soon as space returns.
        self.check_space()?;
        self.write(|w| {
            let prev = match b.height.checked_sub(1) {
                Some(p) if p > 0 => *w
                    .open_table(DIGESTS)?
                    .get(p)?
                    .ok_or_else(|| StoreError::Corrupt(format!("digest {p} is missing")))?
                    .value(),
                _ => self.genesis,
            };
            let commit = commit_digest(b.commit.as_deref().unwrap_or(&[]));
            let digest = record_digest(&prev, b.height, &b.hash, &b.block, &commit);
            w.open_table(DIGESTS)?.insert(b.height, &digest)?;
            w.open_table(BLOCKS)?.insert(b.height, b.block.as_slice())?;
            match &b.commit {
                Some(c) => {
                    w.open_table(COMMITS)?.insert(b.height, c.as_slice())?;
                }
                None => {
                    w.open_table(DROPPED)?.insert(b.height, &commit)?;
                }
            }
            w.open_table(HASHES)?.insert(b.height, &b.hash)?;
            {
                let mut txs = w.open_table(TXS)?;
                let mut items = w.open_table(ITEMS)?;
                for (i, item) in b.items.iter().enumerate() {
                    let i = u32::try_from(i).map_err(|_| StoreError::TooLarge(i))?;
                    items.insert((b.height, i), item.detail.as_slice())?;
                    if item.is_tx && txs.insert(&item.id, (b.height, i))?.is_some() {
                        return Err(refused(b.height, "a transaction in it is already final"));
                    }
                }
                let mut history = w.open_table(HISTORY)?;
                for (owner, i) in &b.touched {
                    let item = usize::try_from(*i)
                        .ok()
                        .and_then(|i| b.items.get(i))
                        .ok_or_else(|| refused(b.height, "history points outside the block"))?;
                    history.insert((owner, b.height, *i), &item.id)?;
                }
                let mut owned = w.open_table(OWNED)?;
                for (owner, note) in &b.notes_created {
                    owned.insert((owner, note), ())?;
                }
                // Created first: a note may be made and spent in one block.
                for (owner, note) in &b.notes_spent {
                    if owned.remove((owner, note))?.is_none() {
                        return Err(refused(b.height, "it spends a note we do not have"));
                    }
                }
            }
            if !b.index.is_empty() {
                let mut t = w.open_table(INDEX)?;
                for (k, v) in &b.index {
                    if t.get(k.as_slice())?.is_none() {
                        t.insert(k.as_slice(), v.as_slice())?;
                    }
                }
            }
            if let Some(set) = &b.next_set {
                w.open_table(SETS)?
                    .insert(b.height.saturating_add(1), set.as_slice())?;
            }
            if let Some(state) = &b.checkpoint {
                put_checkpoint(w, b.height, state)?;
            }
            Ok(())
        })
    }

    fn write(&self, f: impl FnOnce(&redb::WriteTransaction) -> Result<()>) -> Result<()> {
        let out = (|| {
            let w = self.db.begin_write()?;
            f(&w)?;
            w.commit()?;
            Ok(())
        })();
        if let Err(e) = &out {
            // A refusal is the caller's data; anything else means the
            // medium cannot be trusted with another write.
            if !matches!(e, StoreError::Refused { .. } | StoreError::TooLarge(_)) {
                self.failed.store(true, Ordering::Release);
            }
        }
        out
    }

    pub fn tip(&self) -> Result<Option<Tip>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(HASHES)?;
        let last = t.last()?;
        Ok(last.map(|(h, v)| Tip {
            height: h.value(),
            hash: *v.value(),
        }))
    }
    pub fn block(&self, height: u64) -> Result<Option<StoredBlock>> {
        let r = self.db.begin_read()?;
        let commit = r.open_table(COMMITS)?.get(height)?.map(|v| v.value().to_vec());
        let (Some(block), Some(hash)) = (
            r.open_table(BLOCKS)?.get(height)?.map(|v| v.value().to_vec()),
            r.open_table(HASHES)?.get(height)?.map(|v| *v.value()),
        ) else {
            return Ok(None);
        };
        Ok(Some(StoredBlock {
            height,
            hash,
            block,
            commit,
        }))
    }
    pub fn block_hash(&self, height: u64) -> Result<Option<Hash>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(HASHES)?;
        let v = t.get(height)?;
        Ok(v.map(|v| *v.value()))
    }
    /// Where a transaction became final.
    pub fn find_tx(&self, tx: &Hash) -> Result<Option<(u64, u32)>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(TXS)?;
        let v = t.get(tx)?;
        Ok(v.map(|v| v.value()))
    }
    pub fn item(&self, height: u64, index: u32) -> Result<Option<Vec<u8>>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(ITEMS)?;
        let v = t.get((height, index))?;
        Ok(v.map(|v| v.value().to_vec()))
    }
    /// The changed validator set in force at `height`; `None` while it
    /// is still the genesis set.
    pub fn set_at(&self, height: u64) -> Result<Option<Vec<u8>>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(SETS)?;
        let row = t.range(0..=height)?.next_back().transpose()?;
        Ok(row.map(|(_, v)| v.value().to_vec()))
    }
    /// Unspent notes of an owner, in note order, after `after`.
    pub fn owned(&self, owner: &Hash, after: Option<Hash>, limit: usize) -> Result<Vec<Hash>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(OWNED)?;
        let from = after.unwrap_or([0; 32]);
        let mut out = Vec::new();
        for row in t.range((owner, &from)..=(owner, &[0xff; 32]))? {
            let note = *row?.0.value().1;
            if after == Some(note) {
                continue;
            }
            if out.len() >= limit {
                break;
            }
            out.push(note);
        }
        Ok(out)
    }
    /// Hashes of `count` blocks from `from` on; fewer if there are fewer.
    pub fn hashes(&self, from: u64, count: u64) -> Result<Vec<Hash>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(HASHES)?;
        let out = t
            .range(from..from.saturating_add(count))?
            .map(|row| Ok(*row?.1.value()))
            .collect();
        out
    }
    /// Index entries whose key starts with `prefix`, in key order, after
    /// `after`. Keys come back without the prefix.
    pub fn index_after(
        &self,
        prefix: &[u8],
        after: Option<&[u8]>,
        limit: usize,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(INDEX)?;
        let from = [prefix, after.unwrap_or(&[])].concat();
        let start = match after {
            Some(_) => Bound::Excluded(from.as_slice()),
            None => Bound::Included(from.as_slice()),
        };
        let mut out = Vec::new();
        for row in t.range((start, Bound::<&[u8]>::Unbounded))?.take(limit) {
            let (k, v) = row?;
            let Some(k) = k.value().strip_prefix(prefix) else {
                break;
            };
            out.push((k.to_vec(), v.value().to_vec()));
        }
        Ok(out)
    }
    /// The last ones, last first.
    pub fn index_last(&self, prefix: &[u8], limit: usize) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(INDEX)?;
        // Keys go on for less than this after a prefix.
        let end = [prefix, &[0xff; 64]].concat();
        let mut out = Vec::new();
        for row in t.range(prefix..=end.as_slice())?.rev().take(limit) {
            let (k, v) = row?;
            let Some(k) = k.value().strip_prefix(prefix) else {
                break;
            };
            out.push((k.to_vec(), v.value().to_vec()));
        }
        Ok(out)
    }
    /// Newest first, strictly before `before` = (height, index).
    pub fn history(
        &self,
        owner: &Hash,
        before: Option<(u64, u32)>,
        limit: usize,
    ) -> Result<Vec<HistoryItem>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(HISTORY)?;
        let mut out = Vec::new();
        let mut push = |k: (&Hash, u64, u32), tx: Hash| {
            out.push(HistoryItem {
                height: k.1,
                index: k.2,
                id: tx,
            })
        };
        match before {
            Some((h, i)) => {
                for row in t.range((owner, 0, 0)..(owner, h, i))?.rev().take(limit) {
                    let (k, v) = row?;
                    push(k.value(), *v.value());
                }
            }
            None => {
                let all = (owner, 0, 0)..=(owner, u64::MAX, u32::MAX);
                for row in t.range(all)?.rev().take(limit) {
                    let (k, v) = row?;
                    push(k.value(), *v.value());
                }
            }
        }
        Ok(out)
    }

    /// Save the state after the newest block, for a quick next start.
    pub fn save_checkpoint(&self, height: u64, state: &[u8]) -> Result<()> {
        if !self.writable() {
            return Err(StoreError::ReadOnly);
        }
        if state.len() > MAX_CHECKPOINT {
            return Err(StoreError::TooLarge(state.len()));
        }
        if self.tip()?.map(|t| t.height) != Some(height) {
            return Err(refused(height, "a checkpoint belongs to the newest block"));
        }
        self.check_space()?;
        self.write(|w| put_checkpoint(w, height, state))
    }
    /// Newest ledger checkpoint that reads back intact, with its height.
    pub fn checkpoint(&self) -> Result<Option<(u64, Vec<u8>)>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(CHECKPOINTS)?;
        let mut upto = u64::MAX;
        loop {
            // Piece 0 holds digest and length; the data follows.
            let Some(row) = t.range((0, 0)..=(upto, 0))?.next_back() else {
                return Ok(None);
            };
            let height = row?.0.value().0;
            if let Some(state) = read_checkpoint(&t, height)? {
                return Ok(Some((height, state)));
            }
            let Some(next) = height.checked_sub(1) else {
                return Ok(None);
            };
            upto = next;
        }
    }

    /// Lowest height whose block body is still held.
    pub fn first_height(&self) -> Result<Option<u64>> {
        let r = self.db.begin_read()?;
        let t = r.open_table(BLOCKS)?;
        let v = t.first()?;
        Ok(v.map(|(h, _)| h.value()))
    }

    /// Drop block bodies below `keep_from`. Hashes, digests and the
    /// transaction index stay, so a pruned node still knows what is
    /// final; it can no longer serve or replay the dropped blocks, so
    /// pruning never passes the older kept checkpoint.
    pub fn prune(&self, keep_from: u64) -> Result<u64> {
        if !self.writable() {
            return Err(StoreError::ReadOnly);
        }
        let limit = {
            let r = self.db.begin_read()?;
            let t = r.open_table(CHECKPOINTS)?;
            let oldest = t.first()?.map(|(k, _)| k.value().0);
            match oldest {
                Some(h) if self.checkpoint()?.is_some() => keep_from.min(h.saturating_add(1)),
                _ => return Ok(0),
            }
        };
        let mut dropped = 0u64;
        // Small transactions: pruning a long history must not hold a
        // block commit back or need the whole range in memory.
        while let Some(first) = self.first_height()? {
            if first >= limit {
                break;
            }
            let end = first.saturating_add(1000).min(limit);
            self.write(|w| {
                let mut b = w.open_table(BLOCKS)?;
                let mut c = w.open_table(COMMITS)?;
                let mut d = w.open_table(DROPPED)?;
                for h in first..end {
                    b.remove(h)?;
                    c.remove(h)?;
                    d.remove(h)?;
                }
                Ok(())
            })?;
            dropped = dropped.saturating_add(end.saturating_sub(first));
        }
        Ok(dropped)
    }

    /// Drop the certificates of blocks below `below` that nobody needs
    /// any more. These stay: the last one of every validator set, one in
    /// [`COMMIT_EVERY`], and one after every `max_run` bytes of blocks.
    /// Returns how many were dropped and their size.
    pub fn prune_commits(&self, below: u64, max_run: usize) -> Result<(u64, u64)> {
        if !self.writable() {
            return Err(StoreError::ReadOnly);
        }
        let tip = self.tip()?.map_or(0, |t| t.height);
        let below = below.min(tip);
        let from = {
            let r = self.db.begin_read()?;
            let meta = r.open_table(META)?;
            let done = meta.get("commits_to")?.map(|v| read_u64(v.value(), "commits_to"));
            done.transpose()?.unwrap_or(1)
        };
        let (mut count, mut size) = (0u64, 0u64);
        let mut run = 0usize;
        let mut at = from;
        // Only whole stretches, so that a run is always counted from its
        // beginning.
        while let Some(end) = at.checked_add(COMMIT_EVERY).filter(|e| *e <= below) {
            self.write(|w| {
                let blocks = w.open_table(BLOCKS)?;
                let sets = w.open_table(SETS)?;
                let mut commits = w.open_table(COMMITS)?;
                let mut dropped = w.open_table(DROPPED)?;
                for h in at..end {
                    run = run.saturating_add(blocks.get(h)?.map_or(0, |b| b.value().len()));
                    let next = blocks.get(h.saturating_add(1))?.map_or(0, |b| b.value().len());
                    let last_of_set = sets.get(h.saturating_add(1))?.is_some();
                    let full = run.saturating_add(next) > max_run;
                    if last_of_set || full || h.saturating_add(1) == end {
                        run = 0;
                        continue;
                    }
                    let Some(digest) = commits.get(h)?.map(|c| {
                        size = size.saturating_add(c.value().len() as u64);
                        commit_digest(c.value())
                    }) else {
                        continue;
                    };
                    dropped.insert(h, &digest)?;
                    commits.remove(h)?;
                    count = count.saturating_add(1);
                }
                w.open_table(META)?.insert("commits_to", end.to_le_bytes().as_slice())?;
                Ok(())
            })?;
            at = end;
        }
        Ok((count, size))
    }

    /// Bytes stored for each kind of record, for whoever plans a disk.
    pub fn sizes(&self) -> Result<Sizes> {
        let r = self.db.begin_read()?;
        let of = |s: redb::TableStats| s.stored_bytes();
        let mut all = Sizes {
            blocks: of(r.open_table(BLOCKS)?.stats()?),
            commits: of(r.open_table(COMMITS)?.stats()?),
            checkpoints: of(r.open_table(CHECKPOINTS)?.stats()?),
            indexes: of(r.open_table(ITEMS)?.stats()?),
            file: 0,
        };
        for n in [
            of(r.open_table(HASHES)?.stats()?),
            of(r.open_table(DIGESTS)?.stats()?),
            of(r.open_table(DROPPED)?.stats()?),
            of(r.open_table(TXS)?.stats()?),
            of(r.open_table(HISTORY)?.stats()?),
            of(r.open_table(OWNED)?.stats()?),
            of(r.open_table(SETS)?.stats()?),
            of(r.open_table(INDEX)?.stats()?),
        ] {
            all.indexes = all.indexes.saturating_add(n);
        }
        if let Some(dir) = &self.dir {
            all.file = std::fs::metadata(dir.join(Self::FILE)).map_or(0, |m| m.len());
        }
        Ok(all)
    }

    /// Re-read the newest `last` blocks (or all of them) and check the
    /// digest chain. Returns how many were checked.
    pub fn verify(&self, last: Option<u64>) -> Result<u64> {
        let r = self.db.begin_read()?;
        let blocks = r.open_table(BLOCKS)?;
        let commits = r.open_table(COMMITS)?;
        let dropped = r.open_table(DROPPED)?;
        let hashes = r.open_table(HASHES)?;
        let digests = r.open_table(DIGESTS)?;
        let Some(tip) = hashes.last()?.map(|(h, _)| h.value()) else {
            return if blocks.is_empty()? && digests.is_empty()? {
                Ok(0)
            } else {
                Err(StoreError::Corrupt("blocks without hashes".into()))
            };
        };
        if hashes.len()? != tip || digests.len()? != tip {
            return Err(StoreError::Corrupt("a height is missing".into()));
        }
        if blocks.last()?.map(|(h, _)| h.value()) != Some(tip) {
            return Err(StoreError::Corrupt("the newest block is missing".into()));
        }
        let bodies_from = blocks.first()?.map_or(1, |(h, _)| h.value());
        let from = last
            .map_or(1, |n| tip.saturating_sub(n).saturating_add(1))
            .max(bodies_from);
        let mut checked = 0u64;
        for h in from..=tip {
            let prev = match h.checked_sub(1) {
                Some(p) if p > 0 => *digests
                    .get(p)?
                    .ok_or_else(|| StoreError::Corrupt(format!("digest {p} is missing")))?
                    .value(),
                _ => self.genesis,
            };
            let commit = match commits.get(h)? {
                Some(c) => Some(commit_digest(c.value())),
                None => dropped.get(h)?.map(|d| *d.value()),
            };
            let ok = match (blocks.get(h)?, commit, hashes.get(h)?, digests.get(h)?) {
                (Some(b), Some(c), Some(hash), Some(d)) => {
                    record_digest(&prev, h, hash.value(), b.value(), &c) == *d.value()
                }
                _ => false,
            };
            if !ok {
                return Err(StoreError::Corrupt(format!("block {h} does not check out")));
            }
            checked = checked.saturating_add(1);
        }
        Ok(checked)
    }
}

type CheckpointKey = (u64, u32);
fn put_checkpoint(w: &redb::WriteTransaction, height: u64, state: &[u8]) -> Result<()> {
    let mut t = w.open_table(CHECKPOINTS)?;
    let mut head = blob_digest(height, state).to_vec();
    head.extend_from_slice(&(state.len() as u64).to_le_bytes());
    t.insert((height, 0), head.as_slice())?;
    for (i, piece) in state.chunks(PIECE).enumerate() {
        let i = u32::try_from(i)
            .ok()
            .and_then(|i| i.checked_add(1))
            .ok_or(StoreError::TooLarge(state.len()))?;
        t.insert((height, i), piece)?;
    }
    let mut heights: Vec<u64> = Vec::new();
    for row in t.iter()? {
        let (h, i) = row?.0.value();
        if i == 0 {
            heights.push(h);
        }
    }
    let drop = heights.len().saturating_sub(KEEP_CHECKPOINTS);
    for h in heights.into_iter().take(drop) {
        t.retain_in((h, 0)..=(h, u32::MAX), |_, _| false)?;
    }
    Ok(())
}
fn read_checkpoint(
    t: &impl ReadableTable<CheckpointKey, &'static [u8]>,
    height: u64,
) -> Result<Option<Vec<u8>>> {
    let Some(head) = t.get((height, 0))?.map(|v| v.value().to_vec()) else {
        return Ok(None);
    };
    let (Some(digest), Some(len)) = (head.get(..32), head.get(32..)) else {
        return Ok(None);
    };
    let Ok(len) = read_u64(len, "checkpoint length").and_then(|n| {
        usize::try_from(n).map_err(|_| StoreError::Corrupt("checkpoint length".into()))
    }) else {
        return Ok(None);
    };
    if len > MAX_CHECKPOINT {
        return Ok(None);
    }
    let mut state = Vec::new();
    for row in t.range((height, 1)..=(height, u32::MAX))? {
        state.extend_from_slice(row?.1.value());
        if state.len() > len {
            return Ok(None);
        }
    }
    let ok = state.len() == len && blob_digest(height, &state).as_slice() == digest;
    Ok(ok.then_some(state))
}
