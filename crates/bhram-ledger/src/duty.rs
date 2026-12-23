//! The storage duty: history is cut into 96 coded columns an epoch, every
//! staker keeps some of them, and once an epoch it shows the cells it is
//! asked for. Design and limits: docs/PIECES.md.
//!
//! - What is cut and its seal are worked out by every node from the
//!   blocks, so a false seal is a false state root.
//! - Which cells are asked for comes from the beacon after the opening
//!   block's leader has added its value: nobody can pick a block to suit
//!   its own question.
//! - An answer is checked against state alone, so replay stays pure and
//!   nobody has to read old blocks to apply a new one.
//!
//! What it proves: the staker had access to those cells during the epoch.
//! It does not prove a separate stored copy: a cell may have been fetched
//! from another node, and one disk can serve many stakes.

use crate::checking::{CheckTask, Proofs};
use crate::error::{Error, Result};
use bhram_core::encoding::{put_bytes, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::params::MAX_BLOCK_TXS;
use bhram_core::{
    Block, BlockHeader, CoreError, Decode, Encode, Hash32, ModuleProof, ParentCommit, Reader, Tx,
};
use bhram_pieces::ask::Ask;
use bhram_pieces::{column_roots, columns_of, cut, CellProof, Seal, COLUMNS};

/// Two histories, cut apart because one is kept for good and the other
/// only for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// Headers, parent commits and transactions. Raw proofs are hashes here,
    /// but for those a module keeps for good (`Module::keeps_proof`).
    Records,
    /// All other raw proofs, for [`crate::params::PROOFS_KEPT_MS`].
    Proofs,
}
impl Lane {
    pub const ALL: [Self; 2] = [Self::Records, Self::Proofs];
    fn name(self) -> &'static str {
        match self {
            Self::Records => "records",
            Self::Proofs => "proofs",
        }
    }
}

/// One epoch of one lane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sealed {
    pub seal: Seal,
    /// Cells of a column in all epochs before.
    pub before: u64,
}
impl Sealed {
    pub fn after(&self) -> u64 {
        self.before.saturating_add(self.seal.cells())
    }
}

/// The sealed blocks of one closed epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpochRecord {
    pub epoch: u64,
    pub first_height: u64,
    /// Time of its first block.
    pub opened_ms: u64,
    pub blocks: u64,
    pub records: Sealed,
    pub proofs: Sealed,
    /// The same proofs, one by one, for paid checking.
    pub proofs_checked: Proofs,
    /// Merkle root over the blocks' own hashes, see [`crate::BlockProof`].
    pub hashes: Hash32,
}
impl EpochRecord {
    /// Its key in the ledger's table of epochs.
    pub(crate) fn key(&self) -> Hash32 {
        Hash32(tagged_hash("epoch-record", &[&self.epoch.to_le_bytes()]))
    }
    pub fn lane(&self, lane: Lane) -> &Sealed {
        match lane {
            Lane::Records => &self.records,
            Lane::Proofs => &self.proofs,
        }
    }
    /// The columns of this epoch a stake keeps, when it keeps `count` of
    /// each. The same ones in both lanes.
    pub fn columns_of(&self, stake: &Hash32, count: usize) -> Vec<u8> {
        columns_of(stake, &self.hashes, count)
    }
}
impl Encode for Sealed {
    fn encode(&self, o: &mut Vec<u8>) {
        self.seal.encode(o);
        self.before.encode(o);
    }
}
impl Decode for Sealed {
    const MAX_BYTES: usize = Seal::MAX_BYTES + 8;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            seal: Seal::decode(r)?,
            before: r.u64()?,
        })
    }
}
impl Encode for EpochRecord {
    fn encode(&self, o: &mut Vec<u8>) {
        self.epoch.encode(o);
        self.first_height.encode(o);
        self.opened_ms.encode(o);
        self.blocks.encode(o);
        self.records.encode(o);
        self.proofs.encode(o);
        self.proofs_checked.encode(o);
        self.hashes.encode(o);
    }
}
impl Decode for EpochRecord {
    const MAX_BYTES: usize = 64 + 2 * Sealed::MAX_BYTES + Proofs::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            epoch: r.u64()?,
            first_height: r.u64()?,
            opened_ms: r.u64()?,
            blocks: r.u64()?,
            records: Decode::decode(r)?,
            proofs: Decode::decode(r)?,
            proofs_checked: Decode::decode(r)?,
            hashes: Hash32::decode(r)?,
        })
    }
}

// ---- what is cut ----

/// One block of the lane of records.
///
/// A block's own header holds the state root, and that the seal, so each
/// block brings the header of the one before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub header_before: Option<BlockHeader>,
    pub parent_commit: Option<ParentCommit>,
    /// Raw proofs replaced by their hashes, but for those kept for good.
    pub txs: Vec<Tx>,
}
impl Record {
    pub(crate) fn new(
        header_before: Option<BlockHeader>,
        parent_commit: &Option<ParentCommit>,
        txs: &[Tx],
        keeps: impl Fn(&Tx) -> bool,
    ) -> Self {
        let bare = |tx: &Tx| {
            let mut tx = tx.clone();
            if !keeps(&tx) {
                tx.proof = tx.proof.pruned();
            }
            tx
        };
        Self {
            header_before,
            parent_commit: parent_commit.clone(),
            txs: txs.iter().map(bare).collect(),
        }
    }
    /// The block itself, with its header from the record after it.
    pub fn block(self, header: BlockHeader) -> Result<Block> {
        let block = Block {
            header,
            parent_commit: self.parent_commit,
            txs: self.txs,
        };
        block.check_shape()?;
        Ok(block)
    }
}
impl Encode for Record {
    fn encode(&self, o: &mut Vec<u8>) {
        put_option(o, &self.header_before);
        put_option(o, &self.parent_commit);
        put_list(o, &self.txs);
    }
}
impl Decode for Record {
    /// A whole block and one more header.
    const MAX_BYTES: usize = BlockHeader::MAX_BYTES + Block::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            header_before: r.option()?,
            parent_commit: r.option()?,
            txs: r.list(MAX_BLOCK_TXS, "transactions")?,
        })
    }
}

/// A block's raw proofs behind its height, less those in its record; `None`
/// if none are left.
pub(crate) fn proofs_item(
    height: u64,
    txs: &[Tx],
    keeps: impl Fn(&Tx) -> bool,
) -> Option<Vec<u8>> {
    let mut out = height.to_bytes();
    let start = out.len();
    for tx in txs.iter().filter(|tx| !keeps(tx)) {
        if let ModuleProof::Raw(proof) = &tx.proof {
            put_bytes(&mut out, proof);
        }
    }
    (out.len() > start).then_some(out)
}

/// What one block adds to a lane, and nothing if it has no raw proof.
/// `before` is the header of the block before, `keeps` is
/// [`crate::Ledger::keeps_proof`].
pub fn item(
    lane: Lane,
    before: Option<BlockHeader>,
    b: &Block,
    keeps: impl Fn(&Tx) -> bool,
) -> Option<Vec<u8>> {
    match lane {
        Lane::Records => Some(Record::new(before, &b.parent_commit, &b.txs, keeps).to_bytes()),
        Lane::Proofs => proofs_item(b.header.height, &b.txs, keeps),
    }
}

/// All 96 columns of an epoch and their roots, from its blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpochColumns {
    pub columns: Vec<Vec<u8>>,
    pub roots: Vec<Hash32>,
}
impl EpochColumns {
    /// `before` is the header of the block before the first of `blocks`.
    pub fn build<'a>(
        lane: Lane,
        mut before: Option<BlockHeader>,
        blocks: impl IntoIterator<Item = &'a Block>,
        keeps: impl Fn(&Tx) -> bool,
    ) -> Self {
        let mut columns = vec![Vec::new(); COLUMNS];
        for b in blocks {
            let header = before.replace(b.header.clone());
            for strips in item(lane, header, b, &keeps).iter().map(|i| cut(i)) {
                for (column, strip) in columns.iter_mut().zip(strips) {
                    column.extend(strip);
                }
            }
        }
        let roots = column_roots(&columns);
        Self { columns, roots }
    }
    /// One column and the hashes beside it.
    pub fn column(&self, at: u8) -> Option<(&[u8], Vec<Hash32>)> {
        let column = self.columns.get(usize::from(at))?;
        Some((column, Seal::beside(&self.roots, at).ok()?))
    }
}

// ---- questions ----

/// One cell to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Question {
    pub lane: Lane,
    /// The closed epoch the cell lies in.
    pub record: EpochRecord,
    pub column: u8,
    pub cell: u64,
}

/// What a stake must show in this epoch: one cell of each lane that has
/// any history. All of it, or nothing is paid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub stake: Hash32,
    pub epoch: u64,
    pub questions: Vec<Question>,
    /// An old proof to check again, while any module takes part.
    pub check: Option<CheckTask>,
}

impl Challenge {
    /// `spans` are the cells asked about in each lane, `record_at` finds
    /// the epoch a cell lies in.
    pub(crate) fn draw(
        seed: &Hash32,
        stake: Hash32,
        epoch: u64,
        count: usize,
        spans: [(Lane, u64, u64); 2],
        record_at: impl Fn(Lane, u64) -> Option<EpochRecord>,
    ) -> Option<Self> {
        let mut questions = Vec::new();
        for (lane, from, to) in spans {
            let Some(ask) = Ask::draw(seed, &stake, lane.name(), from, to) else {
                continue;
            };
            let record = record_at(lane, ask.cell)?;
            questions.push(Question {
                lane,
                record,
                column: ask.column(&record.columns_of(&stake, count))?,
                cell: ask.cell.checked_sub(record.lane(lane).before)?,
            });
        }
        (!questions.is_empty()).then_some(Self {
            stake,
            epoch,
            questions,
            check: None,
        })
    }

    /// The answer; `show` proves the cell a question asks for, `claim` is
    /// [`CheckTask::claim`] of the check that was really made.
    pub fn answer(
        &self,
        show: impl FnMut(&Question) -> Option<CellProof>,
        claim: Option<Hash32>,
    ) -> Option<Vec<u8>> {
        let proofs: Vec<CellProof> = self.questions.iter().map(show).collect::<Option<_>>()?;
        let mut out = Vec::new();
        put_list(&mut out, &proofs);
        put_option(&mut out, &claim);
        self.check(&out).ok()?;
        Some(out)
    }

    /// Gives the claim, which nobody can judge yet.
    pub fn check(&self, answer: &[u8]) -> Result<Option<Hash32>> {
        let r = &mut Reader::new(answer);
        let proofs: Vec<CellProof> = r.list(Lane::ALL.len(), "duty answers")?;
        let claim: Option<Hash32> = r.option()?;
        if claim.is_some() != self.check.is_some() {
            return Err(Error::Duty("a check is missing or not wanted"));
        }
        if r.remaining() != 0 || proofs.len() != self.questions.len() {
            return Err(Error::Duty("answer does not match the questions"));
        }
        for (q, p) in self.questions.iter().zip(&proofs) {
            p.verify(&q.record.lane(q.lane).seal, q.column, q.cell)
                .map_err(|_| Error::Duty("answer does not match history"))?;
        }
        Ok(claim)
    }
}
const _: () = assert!(
    4 + 33 + Lane::ALL.len() * CellProof::MAX_BYTES <= bhram_core::params::MAX_DUTY_ANSWER_BYTES
);

impl From<bhram_pieces::Error> for Error {
    fn from(e: bhram_pieces::Error) -> Self {
        match e {
            bhram_pieces::Error::Core(e) => Self::Core(e),
            _ => Self::Core(CoreError::Rule("pieces of history")),
        }
    }
}
