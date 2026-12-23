//! The commitment to an epoch's columns and the proof of one cell.
//!
//! - a column is cut into cells of 256 bytes, only its last may be shorter
//! - cell hash: `tagged_hash("piece-cell", [cell])`
//! - column root: the BHRAM Merkle tree "piece-column" over its cells
//! - seal: `tagged_hash("piece-seal", [column length as u64, root of the
//!   tree "piece-columns" over the 96 column roots])`
//!
//! Who keeps a column needs nothing else to answer for it but the
//! six or seven hashes beside its root.

use crate::code::COLUMNS;
use crate::error::{Error, Result};
use bhram_core::encoding::{put_bytes, put_list};
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_path, merkle_root, merkle_root_from_path, MerkleFrontier};
use bhram_core::{CoreError, Decode, Encode, Hash32, Reader};

pub const CELL_BYTES: usize = 256;
const COLUMN_TREE: &str = "piece-column";
const COLUMNS_TREE: &str = "piece-columns";
/// 2^32 cells are a terabyte in one column.
const MAX_INSIDE: usize = 32;
const MAX_AMONG: usize = 7;

fn cell_hash(cell: &[u8]) -> [u8; 32] {
    tagged_hash("piece-cell", &[cell])
}
fn seal_root(len: u64, columns: &Hash32) -> Hash32 {
    Hash32(tagged_hash(
        "piece-seal",
        &[&len.to_le_bytes(), &columns.0],
    ))
}
fn raw(h: &[Hash32]) -> Vec<[u8; 32]> {
    h.iter().map(|h| h.0).collect()
}

/// The cell hashes of one column, read a part at a time: 32 bytes of
/// memory for every 256 of the column.
#[derive(Debug, Clone, Default)]
pub struct Cells {
    open: Vec<u8>,
    hashes: Vec<[u8; 32]>,
    len: u64,
}
impl Cells {
    pub fn of(column: &[u8]) -> Self {
        let mut c = Self::default();
        c.push(column);
        c
    }
    pub fn push(&mut self, mut part: &[u8]) {
        self.len = self.len.saturating_add(part.len() as u64);
        if !self.open.is_empty() {
            let missing = CELL_BYTES.saturating_sub(self.open.len());
            let (first, rest) = part.split_at(missing.min(part.len()));
            self.open.extend_from_slice(first);
            part = rest;
            if self.open.len() < CELL_BYTES {
                return;
            }
            self.hashes.push(cell_hash(&self.open));
            self.open.clear();
        }
        let whole = part.chunks_exact(CELL_BYTES);
        self.open.extend_from_slice(whole.remainder());
        self.hashes.extend(whole.map(cell_hash));
    }
    fn all(&self) -> Vec<[u8; 32]> {
        let mut all = self.hashes.clone();
        if !self.open.is_empty() {
            all.push(cell_hash(&self.open));
        }
        all
    }
    pub fn root(&self) -> Hash32 {
        merkle_root(COLUMN_TREE, &self.all())
    }
}

pub fn column_root(column: &[u8]) -> Hash32 {
    Cells::of(column).root()
}
pub fn column_roots(columns: &[Vec<u8>]) -> Vec<Hash32> {
    columns.iter().map(|c| column_root(c)).collect()
}

/// What the chain remembers of 96 columns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seal {
    /// Zero while there is nothing.
    pub root: Hash32,
    /// Bytes in each column.
    pub len: u64,
}
impl Seal {
    fn new(len: u64, roots: &[Hash32]) -> Self {
        if len == 0 {
            return Self::default();
        }
        let root = seal_root(len, &merkle_root(COLUMNS_TREE, &raw(roots)));
        Self { root, len }
    }
    /// Of 96 whole columns.
    pub fn of(columns: &[Vec<u8>]) -> Result<Self> {
        let len = columns.first().ok_or(Error::NoSuchColumn)?.len();
        if columns.len() != COLUMNS || columns.iter().any(|c| c.len() != len) {
            return Err(Error::NoSuchColumn);
        }
        Ok(Self::new(len as u64, &column_roots(columns)))
    }
    pub fn cells(&self) -> u64 {
        self.len.div_ceil(CELL_BYTES as u64)
    }
    /// The hashes beside column `at`, from all 96 roots; what its keeper
    /// stores next to it.
    pub fn beside(roots: &[Hash32], at: u8) -> Result<Vec<Hash32>> {
        if roots.len() != COLUMNS {
            return Err(Error::NoSuchColumn);
        }
        merkle_path(&raw(roots), usize::from(at)).map_err(|_| Error::NoSuchColumn)
    }
    fn holds_root(&self, at: u8, root: &Hash32, beside: &[Hash32]) -> Result<()> {
        let all = merkle_root_from_path(
            COLUMNS_TREE,
            COLUMNS as u64,
            u64::from(at),
            &root.0,
            beside,
        )
        .map_err(|_| Error::BadProof)?;
        if self.len > 0 && seal_root(self.len, &all) == self.root {
            Ok(())
        } else {
            Err(Error::BadProof)
        }
    }
    /// Is this whole column what was sealed? Asked of everything that
    /// comes from somebody else, before it is kept or used.
    pub fn check_column(&self, at: u8, column: &[u8], beside: &[Hash32]) -> Result<()> {
        self.check_cells(at, &Cells::of(column), beside)
    }
    /// The same for a column read in parts.
    pub fn check_cells(&self, at: u8, column: &Cells, beside: &[Hash32]) -> Result<()> {
        if column.len != self.len {
            return Err(Error::BadProof);
        }
        self.holds_root(at, &column.root(), beside)
    }
}
impl Encode for Seal {
    fn encode(&self, o: &mut Vec<u8>) {
        self.root.encode(o);
        self.len.encode(o);
    }
}
impl Decode for Seal {
    const MAX_BYTES: usize = 40;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            root: Hash32::decode(r)?,
            len: r.u64()?,
        })
    }
}

/// Commits to columns as they grow, keeping only the open cells and some
/// hashes: under 100 kilobytes however long the epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealer {
    len: u64,
    open: Vec<Vec<u8>>,
    trees: Vec<MerkleFrontier>,
}
impl Default for Sealer {
    fn default() -> Self {
        Self {
            len: 0,
            open: vec![Vec::new(); COLUMNS],
            trees: vec![MerkleFrontier::default(); COLUMNS],
        }
    }
}
impl Sealer {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// The next strips, one for each column, from [`crate::cut`].
    pub fn push(&mut self, strips: &[Vec<u8>]) -> Result<()> {
        let len = strips.first().ok_or(Error::NoSuchColumn)?.len();
        if strips.len() != COLUMNS || strips.iter().any(|s| s.len() != len) {
            return Err(Error::NoSuchColumn);
        }
        for ((open, tree), strip) in self.open.iter_mut().zip(&mut self.trees).zip(strips) {
            open.extend_from_slice(strip);
            let whole = open.len() - open.len() % CELL_BYTES;
            for cell in open.drain(..whole).as_slice().chunks(CELL_BYTES) {
                tree.push(&cell_hash(cell));
            }
        }
        self.len = self.len.saturating_add(len as u64);
        Ok(())
    }
    pub fn seal(&self) -> Seal {
        Seal::new(self.len, &self.roots())
    }
    /// The roots of the 96 columns so far.
    pub fn roots(&self) -> Vec<Hash32> {
        self.open
            .iter()
            .zip(&self.trees)
            .map(|(open, tree)| {
                if open.is_empty() {
                    return tree.root(COLUMN_TREE);
                }
                let mut tree = tree.clone();
                tree.push(&cell_hash(open));
                tree.root(COLUMN_TREE)
            })
            .collect()
    }
}
impl Encode for Sealer {
    fn encode(&self, o: &mut Vec<u8>) {
        self.len.encode(o);
        for (open, tree) in self.open.iter().zip(&self.trees) {
            o.extend_from_slice(open);
            tree.encode(o);
        }
    }
}
impl Decode for Sealer {
    const MAX_BYTES: usize = 8 + COLUMNS * (CELL_BYTES + MerkleFrontier::MAX_BYTES);
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let len = r.u64()?;
        let cell = CELL_BYTES as u64;
        let (whole, rest) = (len / cell, (len % cell) as usize);
        let mut s = Self {
            len,
            open: Vec::new(),
            trees: Vec::new(),
        };
        for _ in 0..COLUMNS {
            s.open.push(r.take(rest)?.to_vec());
            let tree = MerkleFrontier::decode(r)?;
            if tree.count() != whole {
                return Err(CoreError::Invalid("piece tree"));
            }
            s.trees.push(tree);
        }
        Ok(s)
    }
}

/// One cell of one column, with the way up to the seal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellProof {
    pub cell: Vec<u8>,
    pub inside: Vec<Hash32>,
    pub beside: Vec<Hash32>,
}
impl CellProof {
    /// From a whole column and the hashes beside its root.
    pub fn build(column: &[u8], beside: &[Hash32], cell: u64) -> Result<Self> {
        let at = usize::try_from(cell).map_err(|_| Error::NoSuchCell)?;
        let bytes = column.chunks(CELL_BYTES).nth(at).ok_or(Error::NoSuchCell)?;
        Self::from_cells(&Cells::of(column), bytes.to_vec(), beside, cell)
    }
    /// From a column read in parts; `bytes` are those of the cell.
    pub fn from_cells(
        column: &Cells,
        bytes: Vec<u8>,
        beside: &[Hash32],
        cell: u64,
    ) -> Result<Self> {
        let at = usize::try_from(cell).map_err(|_| Error::NoSuchCell)?;
        Ok(Self {
            cell: bytes,
            inside: merkle_path(&column.all(), at).map_err(|_| Error::NoSuchCell)?,
            beside: beside.to_vec(),
        })
    }
    /// This is cell number `cell` of column `column` under `seal`.
    pub fn verify(&self, seal: &Seal, column: u8, cell: u64) -> Result<()> {
        let size = CELL_BYTES as u64;
        let expected = cell
            .checked_mul(size)
            .and_then(|before| seal.len.checked_sub(before))
            .map(|left| left.min(size));
        if self.cell.is_empty() || expected != Some(self.cell.len() as u64) {
            return Err(Error::BadProof);
        }
        let root = merkle_root_from_path(
            COLUMN_TREE,
            seal.cells(),
            cell,
            &cell_hash(&self.cell),
            &self.inside,
        )
        .map_err(|_| Error::BadProof)?;
        seal.holds_root(column, &root, &self.beside)
    }
}
impl Encode for CellProof {
    fn encode(&self, o: &mut Vec<u8>) {
        put_bytes(o, &self.cell);
        put_list(o, &self.inside);
        put_list(o, &self.beside);
    }
}
impl Decode for CellProof {
    const MAX_BYTES: usize = 12 + CELL_BYTES + 32 * (MAX_INSIDE + MAX_AMONG);
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            cell: r.bytes(CELL_BYTES, "piece")?,
            inside: r.list(MAX_INSIDE, "path")?,
            beside: r.list(MAX_AMONG, "path")?,
        })
    }
}
