//! Columns on disk, a part of a megabyte at a time, in one file.
//!
//! A column counts as kept only once all its parts are written and were
//! checked against the seal; one left half done by a crash is removed at
//! the next start.

use bhram_core::encoding::put_list;
use bhram_core::{BlockHeader, CoreError, Decode, Encode, Hash32, Reader};
use bhram_ledger::duty::Lane;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::path::Path;

type ColumnKey = (u8, u64, u8);
const HEADS: TableDefinition<ColumnKey, &[u8]> = TableDefinition::new("heads");
const PARTS: TableDefinition<(u8, u64, u8, u32), &[u8]> = TableDefinition::new("parts");
/// Columns begun and not finished.
const OPEN: TableDefinition<ColumnKey, ()> = TableDefinition::new("open");
/// The last header of each epoch, which is in no record of that epoch.
const LAST: TableDefinition<u64, &[u8]> = TableDefinition::new("last_headers");
/// Epochs whose pieces others have shown, so that their blocks may go.
const CONFIRMED: TableDefinition<u64, ()> = TableDefinition::new("confirmed");
const MEMBERS: TableDefinition<&[u8; 32], ()> = TableDefinition::new("members");
const META: TableDefinition<&str, &[u8]> = TableDefinition::new("meta");

#[derive(Debug)]
pub enum ShelfError {
    Disk(String),
    OtherNetwork,
    Damaged,
}
impl std::fmt::Display for ShelfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disk(e) => write!(f, "pieces of history: {e}"),
            Self::OtherNetwork => f.write_str("these pieces belong to another network"),
            Self::Damaged => f.write_str("the file of pieces is damaged"),
        }
    }
}
impl std::error::Error for ShelfError {}
macro_rules! from_redb {
    ($($t:ident),*) => {$(
        impl From<redb::$t> for ShelfError {
            fn from(e: redb::$t) -> Self {
                Self::Disk(e.to_string())
            }
        }
    )*};
}
from_redb!(DatabaseError, TransactionError, TableError, StorageError, CommitError);
impl From<CoreError> for ShelfError {
    fn from(_: CoreError) -> Self {
        Self::Damaged
    }
}
pub(crate) type Result<T> = std::result::Result<T, ShelfError>;

/// Which column: lane, first height of its epoch, number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub lane: Lane,
    pub epoch: u64,
    pub column: u8,
}
impl Place {
    fn key(&self) -> ColumnKey {
        (self.lane as u8, self.epoch, self.column)
    }
}

/// What stands beside a kept column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub tops: Vec<Hash32>,
    pub beside: Vec<Hash32>,
}
impl Encode for Head {
    fn encode(&self, o: &mut Vec<u8>) {
        put_list(o, &self.tops);
        put_list(o, &self.beside);
    }
}
impl Decode for Head {
    const MAX_BYTES: usize = 1 << 24;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            tops: r.list(1 << 18, "parts")?,
            beside: r.list(8, "path")?,
        })
    }
}

pub struct Shelf {
    db: Database,
}

impl Shelf {
    pub fn open(file: &Path, genesis: &Hash32) -> Result<Self> {
        let db = Database::builder()
            .set_cache_size(16 << 20)
            .create(file)?;
        let w = db.begin_write()?;
        {
            let mut meta = w.open_table(META)?;
            let known = meta
                .get("genesis")?
                .map(|g| g.value() == genesis.0.as_slice());
            match known {
                Some(false) => return Err(ShelfError::OtherNetwork),
                Some(true) => {}
                None => {
                    meta.insert("genesis", genesis.0.as_slice())?;
                }
            }
            w.open_table(HEADS)?;
            w.open_table(LAST)?;
            w.open_table(MEMBERS)?;
            w.open_table(CONFIRMED)?;
            let mut open = w.open_table(OPEN)?;
            let mut parts = w.open_table(PARTS)?;
            loop {
                let Some(key) = open.pop_first()?.map(|(k, _)| k.value()) else {
                    break;
                };
                parts.retain_in(all_parts(key), |_, _| false)?;
            }
        }
        w.commit()?;
        Ok(Self { db })
    }

    /// Bit `n`: column `n` is kept.
    pub(crate) fn mask(&self, lane: Lane, epoch: u64) -> Result<u128> {
        let r = self.db.begin_read()?;
        let heads = r.open_table(HEADS)?;
        let mut mask = 0u128;
        for h in heads.range((lane as u8, epoch, 0)..=(lane as u8, epoch, u8::MAX))? {
            mask |= bit(h?.0.value().2);
        }
        Ok(mask)
    }
    pub(crate) fn head(&self, p: &Place) -> Result<Option<Head>> {
        let r = self.db.begin_read()?;
        let head = r.open_table(HEADS)?.get(p.key())?;
        Ok(head.map(|h| Head::from_bytes(h.value())).transpose()?)
    }
    pub(crate) fn part(&self, p: &Place, n: u32) -> Result<Option<Vec<u8>>> {
        let (lane, epoch, column) = p.key();
        let r = self.db.begin_read()?;
        let part = r.open_table(PARTS)?.get((lane, epoch, column, n))?;
        Ok(part.map(|b| b.value().to_vec()))
    }

    /// Parts of one or more columns not yet finished.
    pub(crate) fn write(&self, parts: &[(Place, u32, Vec<u8>)]) -> Result<()> {
        let w = self.db.begin_write()?;
        {
            let mut open = w.open_table(OPEN)?;
            let mut table = w.open_table(PARTS)?;
            for (p, n, bytes) in parts {
                let (lane, epoch, column) = p.key();
                open.insert(p.key(), ())?;
                table.insert((lane, epoch, column, *n), bytes.as_slice())?;
            }
        }
        w.commit()?;
        Ok(())
    }
    /// These are whole and were checked against the seal.
    pub(crate) fn finish(&self, columns: &[(Place, Head)]) -> Result<()> {
        let w = self.db.begin_write()?;
        {
            let mut open = w.open_table(OPEN)?;
            let mut heads = w.open_table(HEADS)?;
            for (p, head) in columns {
                open.remove(p.key())?;
                heads.insert(p.key(), head.to_bytes().as_slice())?;
            }
        }
        w.commit()?;
        Ok(())
    }
    /// Kept or half done, the columns in `mask` go.
    pub(crate) fn remove(&self, lane: Lane, epoch: u64, mask: u128) -> Result<()> {
        if mask == 0 {
            return Ok(());
        }
        let w = self.db.begin_write()?;
        {
            let mut open = w.open_table(OPEN)?;
            let mut heads = w.open_table(HEADS)?;
            let mut parts = w.open_table(PARTS)?;
            for column in columns_in(mask) {
                let key = (lane as u8, epoch, column);
                open.remove(key)?;
                heads.remove(key)?;
                parts.retain_in(all_parts(key), |_, _| false)?;
            }
        }
        w.commit()?;
        Ok(())
    }
    /// Everything of a lane in epochs that began before `epoch`.
    pub(crate) fn remove_before(&self, lane: Lane, epoch: u64) -> Result<()> {
        let lane = lane as u8;
        {
            let r = self.db.begin_read()?;
            let heads = r.open_table(HEADS)?;
            if heads.range((lane, 0, 0)..(lane, epoch, 0))?.next().is_none() {
                return Ok(());
            }
        }
        let w = self.db.begin_write()?;
        {
            let mut heads = w.open_table(HEADS)?;
            heads.retain_in((lane, 0, 0)..(lane, epoch, 0), |_, _| false)?;
            let mut parts = w.open_table(PARTS)?;
            parts.retain_in((lane, 0, 0, 0)..(lane, epoch, 0, 0), |_, _| false)?;
        }
        w.commit()?;
        Ok(())
    }

    pub(crate) fn set_last(&self, epoch: u64, header: &BlockHeader) -> Result<()> {
        let w = self.db.begin_write()?;
        w.open_table(LAST)?
            .insert(epoch, header.to_bytes().as_slice())?;
        w.commit()?;
        Ok(())
    }
    pub(crate) fn last(&self, epoch: u64) -> Result<Option<BlockHeader>> {
        let r = self.db.begin_read()?;
        let h = r.open_table(LAST)?.get(epoch)?;
        Ok(h.map(|h| BlockHeader::from_bytes(h.value())).transpose()?)
    }
    pub(crate) fn confirm(&self, epoch: u64) -> Result<()> {
        let w = self.db.begin_write()?;
        w.open_table(CONFIRMED)?.insert(epoch, ())?;
        w.commit()?;
        Ok(())
    }
    pub(crate) fn confirmed(&self, epoch: u64) -> Result<bool> {
        let r = self.db.begin_read()?;
        Ok(r.open_table(CONFIRMED)?.get(epoch)?.is_some())
    }

    /// Stakes this node keeps pieces for.
    pub(crate) fn members(&self) -> Result<Vec<Hash32>> {
        let r = self.db.begin_read()?;
        let mut out = Vec::new();
        for m in r.open_table(MEMBERS)?.iter()? {
            out.push(Hash32(*m?.0.value()));
        }
        Ok(out)
    }
    pub(crate) fn set_members(&self, add: &[Hash32], remove: &[Hash32]) -> Result<()> {
        let w = self.db.begin_write()?;
        {
            let mut t = w.open_table(MEMBERS)?;
            for m in add {
                t.insert(&m.0, ())?;
            }
            for m in remove {
                t.remove(&m.0)?;
            }
        }
        w.commit()?;
        Ok(())
    }
}

fn all_parts((lane, epoch, column): ColumnKey) -> std::ops::RangeInclusive<(u8, u64, u8, u32)> {
    (lane, epoch, column, 0)..=(lane, epoch, column, u32::MAX)
}
pub(crate) fn bit(column: u8) -> u128 {
    1u128.checked_shl(u32::from(column)).unwrap_or(0)
}
pub(crate) fn columns_in(mask: u128) -> impl Iterator<Item = u8> {
    (0..bhram_pieces::COLUMNS as u8).filter(move |c| mask & bit(*c) != 0)
}
