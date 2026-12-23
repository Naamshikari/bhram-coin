//! Paid checking: members check old proofs again and are found out if they
//! only say so. Rules and reasons: docs/PIECES.md, `bhram_pieces::check`.
//!
//! It works for the proofs of every module that names its statements
//! ([`crate::Module::statement`]) and sleeps while none does.

use crate::duty::EpochRecord;
use crate::error::{Error, Result};
use crate::module::ModuleId;
use crate::state::Ledger;
use crate::table::Table;
use bhram_core::encoding::{put_bytes, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_path, merkle_root_from_path, MerkleFrontier};
use bhram_core::params::{MAX_MODULE_PROOF_BYTES, MAX_STATEMENT_BYTES};
use bhram_core::{Decode, Encode, Hash32, ModuleProof, Payload, Reader, Tx};
use bhram_pieces::check::{claim, judge, key, papers, picked, proof_of, Task, Trace};
use std::collections::BTreeMap;
use std::sync::Arc;

pub use bhram_pieces::check::PENALTY_EPOCHS;

/// Checks repeated in one block: a fifth of a second at 25 ms each.
pub const CHECKS_PER_BLOCK: usize = 8;
const TREE: &str = "epoch-proofs";

/// The proofs of one closed epoch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Proofs {
    pub root: Hash32,
    pub count: u64,
    /// Proofs in all epochs before.
    pub before: u64,
}
impl Proofs {
    pub fn after(&self) -> u64 {
        self.before.saturating_add(self.count)
    }
}
impl Encode for Proofs {
    fn encode(&self, o: &mut Vec<u8>) {
        self.root.encode(o);
        self.count.encode(o);
        self.before.encode(o);
    }
}
impl Decode for Proofs {
    const MAX_BYTES: usize = 48;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            root: Decode::decode(r)?,
            count: r.u64()?,
            before: r.u64()?,
        })
    }
}

/// The papers of one epoch: which proofs, for how many members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sitting {
    seed: Hash32,
    /// The proofs drawn from, counted over all epochs.
    from: u64,
    to: u64,
    papers: u16,
    /// Picked and not shown yet.
    picked: Vec<u16>,
}
impl Encode for Sitting {
    fn encode(&self, o: &mut Vec<u8>) {
        self.seed.encode(o);
        self.from.encode(o);
        self.to.encode(o);
        self.papers.encode(o);
        put_list(o, &self.picked);
    }
}
impl Decode for Sitting {
    const MAX_BYTES: usize = 1024;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            seed: Decode::decode(r)?,
            from: r.u64()?,
            to: r.u64()?,
            papers: r.u16()?,
            picked: r.list(256, "papers")?,
        })
    }
}

/// A shown paper and how far its checks have been repeated.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    paper: u16,
    module: u8,
    statement: Vec<u8>,
    proof: Vec<u8>,
    after: Option<Hash32>,
}
impl Encode for Shown {
    fn encode(&self, o: &mut Vec<u8>) {
        self.paper.encode(o);
        o.push(self.module);
        put_bytes(o, &self.statement);
        put_bytes(o, &self.proof);
        put_option(o, &self.after);
    }
}
impl Decode for Shown {
    const MAX_BYTES: usize = 64 + MAX_STATEMENT_BYTES + MAX_MODULE_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            paper: r.u16()?,
            module: r.u8()?,
            statement: r.bytes(MAX_STATEMENT_BYTES, "statement")?,
            proof: r.bytes(MAX_MODULE_PROOF_BYTES, "proof")?,
            after: r.option()?,
        })
    }
}

#[derive(Clone)]
pub(crate) struct Checking {
    /// Proofs of the running epoch.
    pub items: MerkleFrontier,
    now: Option<Sitting>,
    before: Option<Sitting>,
    /// Shared: a copy of the ledger must not copy whole proofs.
    shown: Arc<Vec<Shown>>,
    /// By module number: how often a sound proof was refused or a damaged
    /// one accepted.
    alarms: BTreeMap<u8, u64>,
    /// Stake to claim, of this epoch and of the last.
    pub claims: Table<Hash32, Hash32>,
    pub old: Table<Hash32, Hash32>,
}
impl Checking {
    pub fn new() -> Self {
        Self {
            items: MerkleFrontier::default(),
            now: None,
            before: None,
            shown: Arc::default(),
            alarms: BTreeMap::new(),
            claims: Table::new(),
            old: Table::new(),
        }
    }
    /// Everything but the tables.
    pub fn encode_head(&self, o: &mut Vec<u8>) {
        self.items.encode(o);
        put_option(o, &self.now);
        put_option(o, &self.before);
        put_list(o, &self.shown);
        (self.alarms.len() as u32).encode(o);
        for (module, n) in &self.alarms {
            o.push(*module);
            n.encode(o);
        }
    }
    pub fn read_head(r: &mut Reader<'_>) -> Result<Self> {
        let mut c = Self {
            items: Decode::decode(r)?,
            now: r.option()?,
            before: r.option()?,
            shown: Arc::new(r.list(256, "papers")?),
            ..Self::new()
        };
        for _ in 0..r.length(256, "alarms")? {
            c.alarms.insert(r.u8()?, r.u64()?);
        }
        Ok(c)
    }
}

/// What a stake must check in this epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckTask {
    seed: Hash32,
    stake: Hash32,
    task: Task,
    /// The epoch the proof is from, and its place among that epoch's.
    pub record: EpochRecord,
    pub at: u64,
}
impl CheckTask {
    /// The bytes to check, damaged if this stake's draw says so.
    pub fn plant(&self, proof: &[u8]) -> Vec<u8> {
        self.task.plant(proof)
    }
    /// What the trace must begin with.
    pub fn key(&self) -> Hash32 {
        key(&self.seed, &self.stake)
    }
    pub fn claim(&self, t: &Trace) -> Hash32 {
        claim(&self.seed, &self.stake, t)
    }
}
/// A picked paper nobody has shown yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DueShow {
    pub paper: u16,
    pub record: EpochRecord,
    pub at: u64,
}
/// One proof as its epoch's tree holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckItem {
    pub module: ModuleId,
    pub statement: Vec<u8>,
    pub proof: ModuleProof,
}
impl CheckItem {
    fn leaf(module: u8, statement: &[u8], proof: &ModuleProof) -> Option<[u8; 32]> {
        let proof = proof.commitment()?;
        Some(tagged_hash("check-item", &[&[module], statement, &proof.0]))
    }
}
impl DueShow {
    /// The transaction that shows it, from all of its epoch's items.
    pub fn payload(&self, items: &[CheckItem]) -> Option<(Payload, ModuleProof)> {
        let leaves: Option<Vec<[u8; 32]>> = items
            .iter()
            .map(|i| CheckItem::leaf(i.module as u8, &i.statement, &i.proof))
            .collect();
        let at = usize::try_from(self.at).ok()?;
        let i = items.get(at)?;
        let payload = Payload::ShowProof {
            paper: self.paper,
            module: i.module as u8,
            statement: i.statement.clone(),
            path: merkle_path(&leaves?, at).ok()?,
        };
        Some((payload, i.proof.clone()))
    }
}

impl Ledger {
    /// The proof beside a transaction, if it is one members check again.
    pub fn check_item(&self, tx: &Tx) -> Option<CheckItem> {
        let Payload::Module { kind, .. } = &tx.payload else {
            return None;
        };
        let m = self.running.iter().find(|m| m.kinds().contains(kind))?;
        Some(CheckItem {
            module: m.id(),
            statement: m
                .statement(tx)
                .filter(|s| s.len() <= MAX_STATEMENT_BYTES && tx.proof != ModuleProof::None)?,
            proof: tx.proof.clone(),
        })
    }
    /// Run a module's check on an item, as repeated by every node.
    pub fn trace(&self, i: &CheckItem, key: &Hash32, proof: &[u8]) -> Option<Trace> {
        let m = self.running.iter().find(|m| m.id() == i.module)?;
        m.trace(key, &i.statement, proof)
    }
    pub(crate) fn note_proofs(&mut self, txs: &[Tx]) {
        for i in txs.iter().filter_map(|tx| self.check_item(tx)).collect::<Vec<_>>() {
            if let Some(leaf) = CheckItem::leaf(i.module as u8, &i.statement, &i.proof) {
                self.checking.items.push(&leaf);
            }
        }
    }
    pub(crate) fn close_proofs(&mut self, before: u64) -> Proofs {
        let items = std::mem::take(&mut self.checking.items);
        match items.count() {
            0 => Proofs {
                before,
                ..Proofs::default()
            },
            count => Proofs {
                root: items.root(TREE),
                count,
                before,
            },
        }
    }

    /// New papers for the epoch just opened, picks among the last ones.
    pub(crate) fn open_checking(&mut self, seed: &Hash32, members: u64) {
        let window = self.check_window();
        let c = &mut self.checking;
        c.before = c.now.take().map(|mut s| {
            s.picked = picked(seed, s.papers);
            s
        });
        c.old = std::mem::replace(&mut c.claims, Table::new());
        c.shown = Arc::default();
        c.now = window.map(|(from, to)| Sitting {
            seed: *seed,
            from,
            to,
            papers: papers(members),
            picked: Vec::new(),
        });
    }
    /// The proofs of the epochs whose blocks every node still has: those
    /// evidence is taken for, less two epochs, since a paper drawn now may
    /// have to be shown in the next epoch.
    fn check_window(&self) -> Option<(u64, u64)> {
        let mut first = self.record_at(self.oldest_evidence())?;
        for _ in 0..2 {
            let next = first.first_height.checked_add(first.blocks)?;
            first = self.epoch_of(next)?;
        }
        let (_, last) = self.epochs.iter().next_back()?;
        let (from, to) = (first.proofs_checked.before, last.proofs_checked.after());
        (from < to).then_some((from, to))
    }
    fn paper(&self, s: &Sitting, paper: u16) -> Option<(EpochRecord, u64)> {
        let n = s.from.checked_add(proof_of(&s.seed, paper, s.to.checked_sub(s.from)?)?)?;
        let record = self.record_where(|r| r.proofs_checked.before, n)?;
        Some((record, n.checked_sub(record.proofs_checked.before)?))
    }
    pub(crate) fn check_task(&self, stake: &Hash32) -> Option<CheckTask> {
        let s = self.checking.now.as_ref()?;
        let task = Task::draw(&s.seed, stake, s.papers)?;
        let (record, at) = self.paper(s, task.paper)?;
        Some(CheckTask {
            seed: s.seed,
            stake: *stake,
            task,
            record,
            at,
        })
    }

    /// Papers somebody should show now. Any node may; all build the same.
    pub fn due_shows(&self) -> Vec<DueShow> {
        let Some(s) = &self.checking.before else {
            return Vec::new();
        };
        let one = |p: &u16| {
            let (record, at) = self.paper(s, *p)?;
            Some(DueShow {
                paper: *p,
                record,
                at,
            })
        };
        s.picked.iter().filter_map(one).collect()
    }
    pub(crate) fn show_proof(&mut self, tx: &Tx) -> Result<()> {
        let no = Error::Duty("not a proof that was asked for");
        let Payload::ShowProof {
            paper,
            module,
            statement,
            path,
        } = &tx.payload
        else {
            return Err(no);
        };
        let place = self
            .checking
            .before
            .as_ref()
            .filter(|s| s.picked.contains(paper))
            .and_then(|s| self.paper(s, *paper));
        let (Some((record, at)), ModuleProof::Raw(proof)) = (place, &tx.proof) else {
            return Err(no);
        };
        let leaf = CheckItem::leaf(*module, statement, &tx.proof).ok_or(no.clone())?;
        let of = &record.proofs_checked;
        if merkle_root_from_path(TREE, of.count, at, &leaf, path)? != of.root {
            return Err(no);
        }
        if let Some(s) = &mut self.checking.before {
            s.picked.retain(|p| p != paper);
        }
        Arc::make_mut(&mut self.checking.shown).push(Shown {
            paper: *paper,
            module: *module,
            statement: statement.clone(),
            proof: proof.clone(),
            after: None,
        });
        Ok(())
    }

    /// Repeat a few checks of a shown paper. Runs in every block.
    pub(crate) fn repeat_checks(&mut self) -> Result<()> {
        let (Some(s), Some(shown)) = (&self.checking.before, self.checking.shown.first()) else {
            return Ok(());
        };
        let had_it = |stake: &Hash32| {
            Task::draw(&s.seed, stake, s.papers).filter(|t| t.paper == shown.paper)
        };
        let next: Vec<(Hash32, Hash32, Task)> = self
            .checking
            .old
            .iter()
            .filter(|(stake, _)| shown.after.is_none_or(|a| **stake > a))
            .filter_map(|(stake, claimed)| Some((*stake, *claimed, had_it(stake)?)))
            .take(CHECKS_PER_BLOCK)
            .collect();
        let by = self.running.iter().find(|m| m.id() as u8 == shown.module);
        let mut false_ones = Vec::new();
        let mut alarms = 0u64;
        for (stake, claimed, task) in &next {
            let mut known = true;
            let trace = |key: &Hash32, proof: &[u8]| {
                let t = by.and_then(|m| m.trace(key, &shown.statement, proof));
                known = t.is_some();
                t.unwrap_or(Trace {
                    accepted: false,
                    values: Hash32::ZERO,
                })
            };
            let j = judge(trace, &s.seed, stake, task, &shown.proof, claimed);
            if !known {
                // A module that cannot trace its own proofs must not stop
                // the chain, nor cost anybody anything.
                Arc::make_mut(&mut self.checking.shown).remove(0);
                return Ok(());
            }
            if !j.honest {
                false_ones.push(*stake);
            }
            alarms = alarms.saturating_add(u64::from(j.alarm));
        }
        let module = shown.module;
        let done = next.len() < CHECKS_PER_BLOCK;
        let last = next.last().map(|n| n.0);
        for id in false_ones {
            // Gone meanwhile: nothing left to withhold.
            if let Some(mut stake) = self.stakes.get(&id).cloned() {
                stake.unpaid_until = self.epoch.saturating_add(PENALTY_EPOCHS);
                self.stakes.insert(id, stake);
            }
        }
        if alarms > 0 {
            let n = self.checking.alarms.entry(module).or_insert(0);
            *n = n.saturating_add(alarms);
        }
        let shown = Arc::make_mut(&mut self.checking.shown);
        if done {
            shown.remove(0);
        } else if let Some(first) = shown.first_mut() {
            first.after = last;
        }
        Ok(())
    }

    /// How often a repeated check contradicted what must be: a sound proof
    /// refused or a damaged one accepted. Not a member's doing but a fault in
    /// the module's verifier.
    pub fn alarms(&self, module: ModuleId) -> u64 {
        let n = self.checking.alarms.get(&(module as u8));
        n.copied().unwrap_or(0)
    }
}
