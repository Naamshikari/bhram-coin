//! The state and the block transition.

use crate::checking::Checking;
use crate::duty::{proofs_item, Challenge, EpochRecord, Lane, Record};
use crate::emergency::Emergency;
use crate::error::{Error, Result};
use crate::genesis::Genesis;
use crate::light::{BlockProof, ModuleProof, NoteProof};
use crate::module::{Module, ModuleId, ModuleState};
use crate::outside::{outside_day, Source, Tally};
use crate::params::*;
use crate::recovery::RecoveryRecord;
use crate::rules::{Rules, RulesRecord};
use crate::table::Table;
use crate::validators::ValidatorSet;
use bhram_core::chain::{CHAIN_LEN, CHAIN_MAX_GAP};
use bhram_core::encoding::{put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_path, merkle_root};
use bhram_core::{
    Amount, Block, BlockHash, BlockHeader, ChainPoint, CommitSigs, CoreError, Decode, Encode,
    GenesisHash, Hash32, LeaderChain, Lock, Note, NoteId, OutsideValue, OwnerCommit, ParentCommit,
    PublicKeys, Reader, Tx, TxHash,
};
use bhram_pieces::{cut, load, Sealer};
use rpds::RedBlackTreeMapSync as Map;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub(crate) const STATE_TREE: &str = "state";
pub(crate) const NOTES_SECTION: usize = 0;
pub(crate) const MODULES_SECTION: usize = 1;
pub(crate) const EPOCHS_SECTION: usize = 12;
pub(crate) const RECOVERIES_SECTION: usize = 13;
pub(crate) const LOCK_SECTION: usize = 15;
pub(crate) const RULES_SECTION: usize = 16;
pub(crate) const MODULES_TREE: &str = "state-modules";
pub(crate) fn module_leaf(id: ModuleId, bucket: u64, table: &Hash32) -> [u8; 32] {
    tagged_hash(
        "state-module",
        &[&[id as u8], &bucket.to_le_bytes(), &table.0],
    )
}

// ---- records ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoteRec {
    pub value: Amount,
    pub owner: OwnerCommit,
    pub lock: Option<Lock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unbonding {
    pub id: Hash32,
    pub amount: u64,
    pub ready_epoch: u64,
    pub ready_ms: u64,
}

/// A registered leader chain and how far it has been shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Leads {
    pub chain: LeaderChain,
    pub known: ChainPoint,
    /// First epoch it counts in.
    pub from_epoch: u64,
}
impl Leads {
    pub fn new(chain: LeaderChain, from_epoch: u64) -> Self {
        Self {
            chain,
            known: chain.start(),
            from_epoch,
        }
    }
    pub fn leads(&self, height: u64, epoch: u64) -> bool {
        epoch >= self.from_epoch && self.chain.position(height).is_some()
    }
    /// Hashes between the last element shown and the one for `height`;
    /// `None` if that one is not new.
    pub fn gap(&self, height: u64) -> Option<u32> {
        let p = self.chain.position(height)?;
        p.checked_sub(self.known.position).filter(|g| *g > 0)
    }
}
impl Encode for Leads {
    fn encode(&self, o: &mut Vec<u8>) {
        self.chain.encode(o);
        self.known.encode(o);
        self.from_epoch.encode(o);
    }
}
impl Decode for Leads {
    const MAX_BYTES: usize = LeaderChain::MAX_BYTES + ChainPoint::MAX_BYTES + 8;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            chain: Decode::decode(r)?,
            known: Decode::decode(r)?,
            from_epoch: r.u64()?,
        })
    }
}
impl Validator {
    /// The chain that counts at `height`, and whether it is the next one.
    pub fn leads_at(&self, height: u64, epoch: u64) -> Option<(&Leads, bool)> {
        let now = [(Some(&self.chain), false), (self.next_chain.as_ref(), true)];
        now.into_iter()
            .filter_map(|(c, next)| Some((c?, next)))
            .find(|(c, _)| c.leads(height, epoch))
    }
    pub fn chain_at(&self, height: u64, epoch: u64) -> bool {
        self.chain.leads(height, epoch) || self.next_chain.is_some_and(|c| c.leads(height, epoch))
    }
}

/// How the signatures under a block's parent are known to be good.
#[derive(Debug, Clone, Copy)]
pub enum Parent<'a> {
    /// Here they are; `None` for block 1. For a block that is only
    /// proposed.
    Signed(Option<&'a CommitSigs>),
    /// The block itself, or a later one, is final: a quorum has checked
    /// them. The caller has verified that commit and the hashes between.
    Proven,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Validator {
    pub owner: OwnerCommit,
    pub keys: PublicKeys,
    pub chain: Leads,
    /// Continues `chain` without a gap, or replaces one that ran out.
    pub next_chain: Option<Leads>,
    pub next_keys: Option<(PublicKeys, Leads)>,
    /// Earlier keys and the last height each was used at.
    pub old_keys: Vec<(u64, PublicKeys)>,
    pub bond: u64,
    /// The weight it was due when the running epoch began: what the next
    /// draw goes by, so nobody can shift it once the randomness shows.
    pub settled: u64,
    pub unbonding: Vec<Unbonding>,
    /// Listed in the genesis file.
    pub founding: bool,
    /// Epochs in a row without one counted vote.
    pub silent_epochs: u8,
    /// Silent for too long; out of the set until it bonds again.
    pub dormant: bool,
    /// Caught signing two different votes. Permanent.
    pub banned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stake {
    pub owner: OwnerCommit,
    pub amount: u64,
    /// First epoch it can answer for.
    pub from_epoch: u64,
    /// Epoch and time, set once the owner asked for it back.
    pub ready: Option<(u64, u64)>,
    /// The key that answers for it; zero for none.
    pub duty: OwnerCommit,
    /// No pay before this epoch: it claimed a check it had not made.
    pub unpaid_until: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FaucetUse {
    pub drawn: u64,
    pub count: u64,
}

/// Who signed a transaction, and which of them somebody asked for.
/// Signatures are outside the transaction id, so whoever passes a payment
/// on could add his own; one that nothing needs refuses it.
#[derive(Default)]
pub(crate) struct Signers {
    all: Vec<OwnerCommit>,
    asked: RefCell<BTreeSet<OwnerCommit>>,
}
impl Signers {
    pub fn new(all: Vec<OwnerCommit>) -> Self {
        Self {
            all,
            asked: RefCell::default(),
        }
    }
    /// Did exactly this key sign?
    pub fn has(&self, who: &OwnerCommit) -> bool {
        let signed = self.all.contains(who);
        if signed {
            self.asked.borrow_mut().insert(*who);
        }
        signed
    }
    pub fn all_asked(&self) -> bool {
        let asked = self.asked.borrow();
        self.all.iter().all(|s| asked.contains(s))
    }
}

/// Money totals. `issued` equals the sum of every other bucket after
/// every block (`Totals::held`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Totals {
    pub issued: u64,
    /// Issued by the emission alone, without test coins.
    pub minted: u64,
    pub burned: u64,
    pub insurance: u64,
    pub fees: u64,
    /// In notes.
    pub notes: u64,
    /// In bonds, those on their way out included.
    pub bonded: u64,
    /// In duty stakes, those on their way out included.
    pub staked: u64,
    pub carry: u128,
}

impl Totals {
    /// Every bucket an issued unit can be in, except the modules'.
    fn held(&self) -> u128 {
        [
            self.notes,
            self.bonded,
            self.staked,
            self.fees,
            self.insurance,
            self.burned,
        ]
        .iter()
        .map(|x| *x as u128)
        .sum()
    }
}

#[derive(Clone)]
pub struct Ledger {
    pub(crate) genesis: Arc<Genesis>,
    pub(crate) genesis_hash: GenesisHash,
    pub(crate) height: u64,
    pub(crate) tip: BlockHash,
    /// Header of the last block, for the next record. Like `tip` not part
    /// of the state root, which it contains.
    pub(crate) tip_header: Option<BlockHeader>,
    pub(crate) time_ms: u64,
    /// Counts epochs that really had blocks: a network that stood still
    /// for a week resumes in the next epoch, so waiting periods are
    /// never skipped.
    pub(crate) epoch: u64,
    pub(crate) epoch_ends_ms: u64,
    pub(crate) epoch_first: u64,
    pub(crate) epoch_opened_ms: u64,
    /// The minimum bond of this epoch, the one that still counts for those
    /// who had it before a rise, and since when enough have the new one.
    pub(crate) min_bond: u64,
    pub(crate) old_min_bond: u64,
    pub(crate) reached_ms: Option<u64>,
    /// Where this epoch's duty questions come from; none in the first.
    pub(crate) seed: Option<Hash32>,
    /// Stake on duty when this epoch opened: it divides the pay.
    pub(crate) duty_stake: u64,
    /// What loads are measured by ([`bhram_pieces::base`]) from the next
    /// epoch on, and in this one: everybody has an epoch to fetch more.
    pub(crate) load_base_next: u64,
    pub(crate) load_base: u64,
    /// First height of the oldest epoch whose raw proofs are still kept.
    pub(crate) proofs_from: u64,
    pub(crate) totals: Totals,
    pub(crate) notes: Table<NoteId, NoteRec>,
    /// Named by the commitment of their first key, for good.
    pub(crate) validators: Table<OwnerCommit, Validator>,
    /// Every key a validator ever used, to that name.
    pub(crate) key_owner: Table<OwnerCommit, OwnerCommit>,
    pub(crate) unbond_of: Table<Hash32, OwnerCommit>,
    pub(crate) stakes: Table<Hash32, Stake>,
    /// Stakes that answered this epoch, with their weight.
    pub(crate) answered: Table<Hash32, u64>,
    pub(crate) faucet: Table<OwnerCommit, FaucetUse>,
    pub(crate) faucet_block: u64,
    pub(crate) evidence_block: u32,
    /// Precommits counted this epoch.
    pub(crate) signed: BTreeMap<OwnerCommit, u64>,
    /// The beacon: every block's leader has added its value.
    pub(crate) mix: Hash32,
    /// Seats from the last draw; empty while everybody votes.
    pub(crate) drawn: BTreeMap<OwnerCommit, u64>,
    pub(crate) drawn_day: u64,
    pub(crate) recoveries: Table<OwnerCommit, RecoveryRecord>,
    pub(crate) heir_depth: Table<OwnerCommit, u64>,
    pub(crate) chains_block: u32,
    pub(crate) emergency: Emergency,
    pub(crate) emergency_block: u32,
    pub(crate) tally: Tally,
    /// Set that decided the last block, and the set for the next one.
    pub(crate) last_set: Arc<ValidatorSet>,
    pub(crate) next_set: Arc<ValidatorSet>,
    /// The running epoch in columns, see [`crate::duty`].
    pub(crate) records: Arc<Sealer>,
    pub(crate) proofs: Arc<Sealer>,
    pub(crate) checking: Checking,
    /// Hashes of the epoch's blocks. The last block is missing: its hash
    /// contains the state root.
    pub(crate) epoch_hashes: Arc<Vec<Hash32>>,
    pub(crate) epochs: Map<u64, EpochRecord>,
    /// The same records, for proofs.
    pub(crate) epoch_table: Table<Hash32, EpochRecord>,
    pub(crate) modules: BTreeMap<ModuleId, ModuleState>,
    pub(crate) running: Arc<Vec<Arc<dyn Module>>>,
    /// Everything this program can run, the running ones included.
    pub(crate) library: Arc<Vec<Arc<dyn Module>>>,
    pub(crate) rules: Rules,
    /// Of this block only, for the law kernel: notes the rules made
    /// themselves, and transactions whose outputs are paid later.
    pub(crate) made: Vec<Note>,
    pub(crate) later: BTreeSet<TxHash>,
    pub(crate) flows: bhram_law::Flows,
    pub(crate) module_notes: u32,
    pub(crate) free_module_txs: u32,
    pub(crate) verify_units: u32,
    pub(crate) root: Hash32,
}

// ---- answers ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxReceipt {
    pub hash: TxHash,
    pub spent: Vec<Note>,
    pub created: Vec<Note>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutReason {
    Votes,
    Duty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payout {
    pub note: Note,
    pub reason: PayoutReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpochSummary {
    pub closed: u64,
    pub pool: u64,
    pub issued: u64,
    pub fees_burned: u64,
    pub fees_insurance: u64,
    pub payouts: Vec<Payout>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub height: u64,
    pub block: BlockHash,
    pub state_root: Hash32,
    pub txs: Vec<TxReceipt>,
    pub epoch: Option<EpochSummary>,
    /// Notes modules made on their own, outside any transaction.
    pub module_notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Supply {
    pub cap: u64,
    pub issued: u64,
    /// Of that by the emission, not by the test faucet.
    pub minted: u64,
    pub burned: u64,
    /// Not issued yet.
    pub remaining: u64,
    pub in_notes: u64,
    pub bonded: u64,
    pub staked: u64,
    /// What each module holds.
    pub modules: Vec<(ModuleId, u64)>,
    pub insurance: u64,
    pub fees_this_epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatorInfo {
    /// Permanent name: the commitment of the first key.
    pub id: OwnerCommit,
    /// The key it votes with now.
    pub key: OwnerCommit,
    pub owner: OwnerCommit,
    pub bond: u64,
    pub weight: u64,
    pub votes_this_epoch: u64,
    pub founding: bool,
    pub dormant: bool,
    pub banned: bool,
    /// The leader chain in use or, before that, the first one.
    pub chain: LeaderChain,
    pub unbonding: Vec<ReleaseInfo>,
}

/// Part of a bond on its way out. It can leave once both have passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub id: Hash32,
    pub amount: u64,
    pub ready_epoch: u64,
    pub ready_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StakeInfo {
    pub id: Hash32,
    pub owner: OwnerCommit,
    pub amount: u64,
    pub from_epoch: u64,
    /// Epoch and time from which it can be withdrawn.
    pub ready: Option<(u64, u64)>,
    pub answered: bool,
    /// The key that answers for it, if one was named.
    pub duty: Option<OwnerCommit>,
    /// First epoch it is paid for again, after a false claim; 0 for never
    /// caught.
    pub unpaid_until: u64,
}

pub(crate) fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(Error::Overflow)
}
pub(crate) fn sub(a: u64, b: u64, what: &'static str) -> Result<u64> {
    a.checked_sub(b).ok_or(Error::Supply(what))
}

impl Ledger {
    /// A network without modules.
    pub fn genesis(g: &Genesis) -> Result<Self> {
        Self::genesis_with(g, Vec::new())
    }

    /// `modules` must have those the genesis file lists, and may have other
    /// versions of them for later.
    pub fn genesis_with(g: &Genesis, modules: Vec<Arc<dyn Module>>) -> Result<Self> {
        g.validate()?;
        let library = Arc::new(modules);
        let running = check_modules(g, &library)?;
        let mut validators = Table::new();
        let mut key_owner = Table::new();
        for v in &g.validators {
            let id = v.keys.commit();
            validators.insert(
                id,
                Validator {
                    owner: v.owner,
                    keys: v.keys.clone(),
                    chain: Leads::new(v.chain, 0),
                    next_chain: None,
                    next_keys: None,
                    old_keys: Vec::new(),
                    bond: 0,
                    settled: 0,
                    unbonding: Vec::new(),
                    founding: true,
                    silent_epochs: 0,
                    dormant: false,
                    banned: false,
                },
            );
            key_owner.insert(v.keys.commit(), id);
        }
        let genesis_hash = g.hash();
        let set = Arc::new(g.first_set()?);
        let mix = *set.seed();
        let mut l = Self {
            genesis: Arc::new(g.clone()),
            genesis_hash,
            height: 0,
            tip: BlockHash(genesis_hash.0),
            tip_header: None,
            time_ms: g.time_ms,
            epoch: 0,
            epoch_ends_ms: add(g.time_ms, g.epoch_ms)?,
            epoch_first: 1,
            epoch_opened_ms: g.time_ms,
            min_bond: min_bond(0),
            old_min_bond: 0,
            reached_ms: None,
            seed: None,
            duty_stake: 0,
            load_base_next: 0,
            load_base: 0,
            proofs_from: 1,
            totals: Totals::default(),
            notes: Table::new(),
            validators,
            key_owner,
            unbond_of: Table::new(),
            stakes: Table::new(),
            answered: Table::new(),
            faucet: Table::new(),
            faucet_block: 0,
            evidence_block: 0,
            signed: BTreeMap::new(),
            mix,
            drawn: BTreeMap::new(),
            drawn_day: 0,
            recoveries: Table::new(),
            heir_depth: Table::new(),
            chains_block: 0,
            emergency: Emergency::default(),
            emergency_block: 0,
            tally: Tally::default(),
            last_set: set.clone(),
            next_set: set,
            records: Arc::default(),
            proofs: Arc::default(),
            checking: Checking::new(),
            epoch_hashes: Arc::new(Vec::new()),
            epochs: Map::new_sync(),
            epoch_table: Table::new(),
            modules: running
                .iter()
                .map(|m| (m.id(), ModuleState::new()))
                .collect(),
            rules: Rules {
                record: RulesRecord {
                    now: g.modules.iter().map(|m| (m.id as u8, m.rule())).collect(),
                    ..RulesRecord::default()
                },
                ..Rules::default()
            },
            running,
            library,
            made: Vec::new(),
            later: BTreeSet::new(),
            flows: Default::default(),
            module_notes: 0,
            free_module_txs: 0,
            verify_units: 0,
            root: Hash32::default(),
        };
        l.root = l.compute_root();
        Ok(l)
    }

    // ---- reading ----

    pub fn genesis_hash(&self) -> GenesisHash {
        self.genesis_hash
    }
    pub fn height(&self) -> u64 {
        self.height
    }
    pub fn tip(&self) -> BlockHash {
        self.tip
    }
    pub fn time_ms(&self) -> u64 {
        self.time_ms
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    /// The first block with this timestamp or later opens a new epoch.
    pub fn epoch_ends_ms(&self) -> u64 {
        self.epoch_ends_ms
    }
    pub fn state_root(&self) -> Hash32 {
        self.root
    }
    /// The set that decides `height`: known for the next block and for
    /// the last one.
    pub fn validators_at(&self, height: u64) -> Option<Arc<ValidatorSet>> {
        if height == self.height.checked_add(1)? {
            Some(self.next_set.clone())
        } else if height == self.height {
            Some(self.last_set.clone())
        } else {
            None
        }
    }
    pub fn supply(&self) -> Supply {
        let t = &self.totals;
        Supply {
            cap: SUPPLY_CAP_MICRO,
            issued: t.issued,
            minted: self.totals.minted,
            burned: t.burned,
            remaining: SUPPLY_CAP_MICRO.saturating_sub(t.issued),
            in_notes: t.notes,
            bonded: t.bonded,
            staked: t.staked,
            modules: self.modules.iter().map(|(id, m)| (*id, m.bucket)).collect(),
            insurance: t.insurance,
            fees_this_epoch: t.fees,
        }
    }
    pub fn note(&self, id: &NoteId) -> Option<Note> {
        self.notes.get(id).map(|n| to_note(id, n))
    }
    pub fn note_count(&self) -> usize {
        self.notes.len()
    }
    /// Walks every note: nodes keep their own index by owner.
    pub fn notes_of(&self, owner: &OwnerCommit) -> Vec<Note> {
        self.notes
            .iter()
            .filter(|(_, n)| n.owner == *owner)
            .map(|(id, n)| to_note(id, n))
            .collect()
    }
    pub fn validator_info(&self) -> Vec<ValidatorInfo> {
        self.validators
            .iter()
            .map(|(id, v)| ValidatorInfo {
                id: *id,
                key: v.keys.commit(),
                owner: v.owner,
                bond: v.bond,
                weight: self.next_set.get(&v.keys.commit()).map_or(0, |m| m.weight),
                votes_this_epoch: self.signed.get(id).copied().unwrap_or(0),
                founding: v.founding,
                dormant: v.dormant,
                banned: v.banned,
                chain: v.chain.chain,
                unbonding: v
                    .unbonding
                    .iter()
                    .map(|u| ReleaseInfo {
                        id: u.id,
                        amount: u.amount,
                        ready_epoch: u.ready_epoch,
                        ready_ms: u.ready_ms,
                    })
                    .collect(),
            })
            .collect()
    }
    pub fn stake_info(&self) -> Vec<StakeInfo> {
        self.stakes
            .iter()
            .map(|(id, s)| StakeInfo {
                id: *id,
                owner: s.owner,
                amount: s.amount,
                from_epoch: s.from_epoch,
                ready: s.ready,
                answered: self.answered.contains(id),
                duty: (!s.duty.is_zero()).then_some(s.duty),
                unpaid_until: s.unpaid_until,
            })
            .collect()
    }
    pub fn faucet_count(&self, owner: &OwnerCommit) -> u64 {
        self.faucet.get(owner).map_or(0, |f| f.count)
    }

    /// This epoch's question for a stake, or `None` when there is
    /// nothing to answer (not active yet, leaving, or no closed epoch).
    pub fn challenge(&self, stake: &Hash32) -> Option<Challenge> {
        let s = self.stakes.get(stake)?;
        if s.from_epoch > self.epoch || s.ready.is_some() {
            return None;
        }
        let (_, last) = self.epochs.iter().next_back()?;
        let oldest = self.record_at(self.proofs_from)?;
        let spans = [
            (Lane::Records, 0, last.records.after()),
            (Lane::Proofs, oldest.proofs.before, last.proofs.after()),
        ];
        let count = self.duty_load(stake)?;
        let mut c = Challenge::draw(&self.seed?, *stake, self.epoch, count, spans, |lane, at| {
            self.record_where(|r| r.lane(lane).before, at)
        })?;
        c.check = self.check_task(stake);
        Some(c)
    }

    /// Columns of every epoch a stake must keep now: which ones,
    /// [`EpochRecord::columns_of`] says. `None` for an unknown stake.
    pub fn duty_load(&self, stake: &Hash32) -> Option<usize> {
        let s = self.stakes.get(stake)?;
        Some(load(s.amount, self.load_base))
    }
    /// The first height whose raw proofs members still keep.
    pub fn proofs_kept_from(&self) -> u64 {
        self.proofs_from
    }
    pub(crate) fn record_at(&self, height: u64) -> Option<EpochRecord> {
        self.epochs.range(..=height).next_back().map(|(_, r)| *r)
    }
    /// The closed epoch in which number `at` of something counted over all
    /// epochs lies: the last one with no more than `at` `before` it.
    pub(crate) fn record_where(
        &self,
        before: impl Fn(&EpochRecord) -> u64,
        at: u64,
    ) -> Option<EpochRecord> {
        let (mut low, mut high) = (1, self.epoch_first.checked_sub(1)?);
        while low < high {
            let middle = high.checked_sub((high - low) / 2)?;
            let r = self.record_at(middle)?;
            if before(&r) <= at {
                low = middle;
            } else {
                high = r.first_height.checked_sub(1)?;
            }
        }
        self.record_at(low)
    }

    // ---- blocks ----

    /// Would this transaction be valid in a block right after the tip?
    pub fn check_tx(&self, tx: &Tx) -> Result<()> {
        let mut l = self.clone();
        l.height = add(l.height, 1)?;
        l.new_block_limits();
        l.apply_tx(tx).map(|_| ())
    }

    pub(crate) fn new_block_limits(&mut self) {
        self.faucet_block = 0;
        self.evidence_block = 0;
        self.module_notes = 0;
        self.free_module_txs = 0;
        self.verify_units = 0;
        self.chains_block = 0;
        self.emergency_block = 0;
        self.made.clear();
        self.later.clear();
        self.flows = Default::default();
    }

    fn check_time(&self, time_ms: u64, empty: bool) -> Result<()> {
        let gap = if empty { HEARTBEAT_MS } else { MIN_BLOCK_MS };
        if time_ms < add(self.time_ms, gap)? || time_ms > MAX_TIME_MS {
            return Err(Error::Block("timestamp out of bounds"));
        }
        Ok(())
    }

    /// Is this how the parent became final?
    fn check_parent(&self, block: &Block, parent: Parent<'_>) -> Result<()> {
        let Some(kept) = &block.parent_commit else {
            return match (self.height, parent) {
                (0, Parent::Proven | Parent::Signed(None)) => Ok(()),
                _ => Err(Error::Commit("missing or unexpected")),
            };
        };
        if self.height == 0 {
            return Err(Error::Commit("missing or unexpected"));
        }
        if kept.height != self.height || kept.block != self.tip {
            return Err(Error::Commit("not for the parent"));
        }
        match parent {
            Parent::Signed(Some(sigs)) => {
                let full = block.check_parent_sigs(sigs)?;
                self.last_set.verify_commit(&self.genesis_hash, &full)
            }
            Parent::Signed(None) => Err(Error::Commit("missing or unexpected")),
            Parent::Proven => self.last_set.check_signers(kept.signers.iter()),
        }
    }

    /// The leader's element, and the outside value if one counts now.
    fn mix_in(
        &mut self,
        time_ms: u64,
        proposer: &OwnerCommit,
        reveal: &Hash32,
        outside: &Option<OutsideValue>,
    ) -> Result<()> {
        if self.next_set.get(proposer).is_none() {
            return Err(Error::Block("proposer is not a validator"));
        }
        let height = add(self.height, 1)?;
        let name = *self
            .key_owner
            .get(proposer)
            .ok_or(Error::UnknownValidator)?;
        let mut v = self
            .validators
            .get(&name)
            .cloned()
            .ok_or(Error::UnknownValidator)?;
        if !v.chain.leads(height, self.epoch) {
            let next = v.next_chain.take();
            v.chain = next
                .filter(|c| c.leads(height, self.epoch))
                .ok_or(Error::Block("no leader chain for this height"))?;
        }
        let c = v.chain;
        v.chain.known = c
            .chain
            .verify(proposer, &c.known, height, reveal)
            .map_err(|_| Error::Block("leader chain element"))?;
        self.validators.insert(name, v);
        self.mix = Hash32(tagged_hash("beacon", &[&self.mix.0, &reveal.0]));

        let Some(o) = outside else { return Ok(()) };
        let day = self
            .outside_round(time_ms)
            .filter(|(source, round, _)| (*source as u8, *round) == (o.source, o.round))
            .map(|(_, _, day)| day)
            .ok_or(Error::Block("outside value"))?;
        let set = self.next_set.clone();
        if let Some(value) = self.tally.state(*proposer, o.value, day, &set)? {
            self.mix = Hash32(tagged_hash(
                "beacon-outside",
                &[&self.mix.0, &[o.source], &o.round.to_le_bytes(), &value.0],
            ));
        }
        Ok(())
    }

    /// The outside value a leader may state in a block of this time:
    /// source, round and the day of the draw it is for.
    pub fn outside_round(&self, time_ms: u64) -> Option<(Source, u64, u64)> {
        let source = Source::from_u8(self.genesis.outside)?;
        let day = outside_day(time_ms, self.genesis.epoch_ms)?;
        Some((source, source.round_for(day)?, day))
    }

    /// Everything a block does before its transactions.
    fn open_block(
        &mut self,
        time_ms: u64,
        signers: &[OwnerCommit],
        kernel: bool,
    ) -> Result<(Option<EpochSummary>, Vec<Note>)> {
        for s in signers {
            let id = self.key_owner.get(s).ok_or(Error::UnknownValidator)?;
            let n = self.signed.entry(*id).or_insert(0);
            *n = add(*n, 1)?;
        }
        if self.height > 0 {
            Arc::make_mut(&mut self.epoch_hashes).push(Hash32(self.tip.0));
        }
        self.height = add(self.height, 1)?;
        let parent_ms = self.time_ms;
        self.time_ms = time_ms;
        self.new_block_limits();
        self.last_set = self.next_set.clone();
        // The parent's time decides. A leader that knows its own value
        // could otherwise pick a timestamp on this or that side of the
        // boundary, whichever draw it likes better, and nobody would see.
        if parent_ms >= self.epoch_ends_ms {
            let g = &self.genesis;
            let whole = parent_ms
                .checked_sub(g.time_ms)
                .and_then(|t| t.checked_div(g.epoch_ms))
                .ok_or(Error::Block("timestamp out of bounds"))?;
            self.epoch_ends_ms = whole
                .checked_add(1)
                .and_then(|n| n.checked_mul(g.epoch_ms))
                .and_then(|n| n.checked_add(g.time_ms))
                .ok_or(Error::Overflow)?;
            let summary = self.close_epoch()?;
            self.turn_rules()?;
            self.roll_meters();
            let mut notes = self.pay_due()?;
            if !kernel {
                notes.extend(self.modules_on_epoch()?);
                notes.extend(self.modules_on_block()?);
                self.repeat_checks()?;
            }
            return Ok((Some(summary), notes));
        }
        self.roll_meters();
        let mut notes = self.pay_due()?;
        if !kernel {
            notes.extend(self.modules_on_block()?);
            self.repeat_checks()?;
        }
        Ok((None, notes))
    }

    /// Everything after its transactions, up to the state root. The last
    /// word is the law kernel's, for whoever builds a block and for whoever
    /// checks one.
    fn close_block(
        &mut self,
        parent_commit: &Option<ParentCommit>,
        before: &Ledger,
        parent: BlockHash,
        txs: &[Tx],
    ) -> Result<()> {
        let record = Record::new(self.tip_header.clone(), parent_commit, txs, |tx| {
            self.keeps_proof(tx)
        });
        Arc::make_mut(&mut self.records).push(&cut(&record.to_bytes()))?;
        if let Some(proofs) = proofs_item(self.height, txs, |tx| self.keeps_proof(tx)) {
            Arc::make_mut(&mut self.proofs).push(&cut(&proofs))?;
        }
        self.note_proofs(txs);
        self.check_supply()?;
        self.check_law(before, parent, txs)?;
        self.root = self.compute_root();
        Ok(())
    }

    /// Apply a block completely, or return an error and change nothing.
    pub fn apply_block(&mut self, block: &Block, parent: Parent<'_>) -> Result<Receipt> {
        let (next, receipt) = self.after_block(block, parent)?;
        *self = next;
        Ok(receipt)
    }

    /// The state after a block, without moving to it.
    pub fn after_block(&self, block: &Block, parent: Parent<'_>) -> Result<(Ledger, Receipt)> {
        let h = &block.header;
        if h.genesis != self.genesis_hash {
            return Err(Error::Block("other network"));
        }
        if Some(h.height) != self.height.checked_add(1) || h.parent != self.tip {
            return Err(Error::Block("does not follow the tip"));
        }
        if block.to_bytes().len() > MAX_BLOCK_BYTES {
            return Err(Error::Block("too large"));
        }
        block.check_shape()?;
        self.check_time(h.time_ms, block.txs.is_empty())?;
        self.check_parent(block, parent)?;
        let mut l = self.clone();
        let kernel = l.is_kernel_block(h.time_ms);
        if kernel && !block.txs.is_empty() {
            return Err(Error::Block("a kernel block carries nothing"));
        }
        l.count_kernel_block(kernel)?;
        l.mix_in(h.time_ms, &h.proposer, &h.reveal, &h.outside)?;
        let signers = block.parent_commit.as_ref().map(|c| c.signers.as_slice());
        let (epoch, module_notes) = l.open_block(h.time_ms, signers.unwrap_or_default(), kernel)?;
        let mut txs = Vec::with_capacity(block.txs.len());
        for tx in &block.txs {
            txs.push(l.apply_tx(tx)?);
        }
        l.close_block(&block.parent_commit, self, h.parent, &block.txs)?;
        if l.root != h.state_root {
            return Err(Error::StateRootMismatch);
        }
        if l.next_set.hash() != h.next_validators {
            return Err(Error::Block("next validator set"));
        }
        l.tip = block.hash();
        l.tip_header = Some(h.clone());
        let receipt = Receipt {
            height: l.height,
            block: l.tip,
            state_root: l.root,
            txs,
            epoch,
            module_notes,
        };
        Ok((l, receipt))
    }

    /// Build the next block. Candidates that do not apply are left out
    /// and, unless they may still become valid, named, so a mempool can
    /// drop them. `Ok(None)`: nothing to
    /// put in and too early for a heartbeat.
    #[allow(clippy::type_complexity)]
    pub fn build_block(
        &self,
        time_ms: u64,
        proposer: OwnerCommit,
        reveal: Hash32,
        outside: Option<OutsideValue>,
        parent_commit: Option<ParentCommit>,
        candidates: &[Tx],
    ) -> Result<(Option<Block>, Vec<(TxHash, Error)>)> {
        let mut l = self.clone();
        let mut refused = Vec::new();
        self.check_time(time_ms, false)?;
        let kernel = l.is_kernel_block(time_ms);
        l.count_kernel_block(kernel)?;
        let candidates = if kernel { &[] } else { candidates };
        l.mix_in(time_ms, &proposer, &reveal, &outside)?;
        let signers = parent_commit.as_ref().map(|c| c.signers.as_slice());
        l.open_block(time_ms, signers.unwrap_or_default(), kernel)?;
        let mut size = Block::body_bytes(&parent_commit, &[])
            .len()
            .saturating_add(BlockHeader::MAX_BYTES);
        let mut txs = Vec::new();
        // Work spent on module transactions that were then refused. They
        // pay nothing, so without a limit they could stall a proposer.
        // This is about choosing, not about which blocks are valid.
        let mut wasted = 0u32;
        // Who caused it, by key and note: the rest of theirs waits for
        // another block before anybody else's does.
        let mut stuck: BTreeSet<[u8; 32]> = BTreeSet::new();
        for tx in candidates {
            let module = matches!(tx.payload, bhram_core::Payload::Module { .. });
            let mut from = tx.signer_commits().into_iter().map(|s| s.0);
            let late = from.any(|s| stuck.contains(&s))
                || tx.inputs.iter().any(|i| stuck.contains(&i.note.0));
            if module && (late || wasted > crate::module::MAX_VERIFY_UNITS) {
                continue;
            }
            let len = tx.to_bytes().len();
            if size.saturating_add(len) > MAX_BLOCK_BYTES || txs.len() >= MAX_BLOCK_TXS {
                break;
            }
            let mut trial = l.clone();
            match trial.apply_tx(tx) {
                Ok(_) => {
                    l = trial;
                    size += len;
                    txs.push(tx.clone());
                }
                Err(e) => {
                    // A full block is noticed before the work is done.
                    if !matches!(e, Error::BlockFull(_)) {
                        let units = trial.verify_units.saturating_sub(l.verify_units);
                        wasted = wasted.saturating_add(units);
                        if units > 0 {
                            stuck.extend(tx.signer_commits().iter().map(|s| s.0));
                            stuck.extend(tx.inputs.iter().map(|i| i.note.0));
                        }
                    }
                    // A temporary one stays in the pool; perhaps the
                    // next block has room.
                    if !e.is_temporary() {
                        refused.push((tx.hash(), e));
                    }
                }
            }
        }
        if self.check_time(time_ms, txs.is_empty()).is_err() {
            return Ok((None, refused));
        }
        let body = Block::body_hash(&parent_commit, &txs);
        l.close_block(&parent_commit, self, self.tip, &txs)?;
        let header = BlockHeader {
            genesis: self.genesis_hash,
            height: l.height,
            parent: self.tip,
            time_ms,
            proposer,
            body,
            tx_root: Block::tx_root(&txs),
            state_root: l.root,
            next_validators: l.next_set.hash(),
            reveal,
            outside,
        };
        Ok((
            Some(Block {
                header,
                parent_commit,
                txs,
            }),
            refused,
        ))
    }

    // ---- money ----

    /// A note the rules make themselves: pay, a reward, a module's payment.
    pub(crate) fn create_note(
        &mut self,
        id: NoteId,
        value: Amount,
        owner: OwnerCommit,
        lock: Option<Lock>,
    ) -> Result<Note> {
        let note = self.put_note(id, value, owner, lock)?;
        self.made.push(note.clone());
        Ok(note)
    }
    /// Any note, outputs of transactions included.
    pub(crate) fn put_note(
        &mut self,
        id: NoteId,
        value: Amount,
        owner: OwnerCommit,
        lock: Option<Lock>,
    ) -> Result<Note> {
        if self.notes.contains(&id) {
            return Err(Error::Supply("note exists"));
        }
        self.totals.notes = add(self.totals.notes, value.micro())?;
        let rec = NoteRec { value, owner, lock };
        let note = to_note(&id, &rec);
        self.notes.insert(id, rec);
        Ok(note)
    }

    /// The supply equation. Cheap; runs after every block.
    pub(crate) fn check_supply(&self) -> Result<()> {
        let t = &self.totals;
        let in_modules: u128 = self.modules.values().map(|m| u128::from(m.bucket)).sum();
        if t.held() + in_modules != u128::from(t.issued) {
            return Err(Error::Supply("issued != held + burned"));
        }
        if t.issued > SUPPLY_CAP_MICRO {
            return Err(Error::Supply("above the cap"));
        }
        Ok(())
    }

    /// Recount every bucket from the records themselves. Linear; runs
    /// at every epoch close and when a snapshot is loaded.
    pub fn audit(&self) -> Result<()> {
        let sum = |it: &mut dyn Iterator<Item = u64>| it.map(|x| x as u128).sum::<u128>();
        if sum(&mut self.notes.iter().map(|(_, n)| n.value.micro())) != self.totals.notes as u128 {
            return Err(Error::Supply("recount of notes"));
        }
        let bonds = sum(&mut self.validators.iter().flat_map(|(_, v)| {
            std::iter::once(v.bond).chain(v.unbonding.iter().map(|u| u.amount))
        }));
        if bonds != self.totals.bonded as u128 {
            return Err(Error::Supply("recount of bonds"));
        }
        if sum(&mut self.stakes.iter().map(|(_, s)| s.amount)) != self.totals.staked as u128 {
            return Err(Error::Supply("recount of stakes"));
        }
        self.audit_modules()?;
        self.check_supply()
    }

    /// Commitment to every field except the last block's hash and header,
    /// which contain it.
    pub(crate) fn compute_root(&self) -> Hash32 {
        merkle_root(STATE_TREE, &self.sections())
    }

    /// The state in named parts; notes and modules come first because
    /// they are proved to wallets.
    fn sections(&self) -> Vec<[u8; 32]> {
        let mut head = Vec::new();
        self.encode_head(&mut head);
        let mut running = Vec::new();
        self.records.encode(&mut running);
        self.proofs.encode(&mut running);
        put_list(&mut running, &self.epoch_hashes);
        vec![
            self.notes.root().0,
            merkle_root(MODULES_TREE, &self.module_leaves()).0,
            tagged_hash("state-head", &[&self.genesis_hash.0, &head]),
            self.validators.root().0,
            self.key_owner.root().0,
            self.unbond_of.root().0,
            self.stakes.root().0,
            self.answered.root().0,
            self.faucet.root().0,
            self.last_set.hash().0,
            self.next_set.hash().0,
            tagged_hash("state-running", &[&running]),
            self.epoch_table.root().0,
            self.recoveries.root().0,
            self.heir_depth.root().0,
            self.emergency.lock.leaf(),
            self.rules.record.leaf(),
            self.guards_leaf(),
            self.checking.claims.root().0,
            self.checking.old.root().0,
        ]
    }

    /// Votes on rules, and each module's day and waiting payments.
    fn guards_leaf(&self) -> [u8; 32] {
        let mut open = Vec::new();
        self.rules.encode_open(&mut open);
        let guards: Vec<[u8; 32]> = self.modules.iter().map(|(id, m)| m.guard(*id)).collect();
        tagged_hash(
            "state-guards",
            &[&open, &merkle_root("module-guards", &guards).0],
        )
    }

    fn module_leaves(&self) -> Vec<[u8; 32]> {
        self.modules
            .iter()
            .map(|(id, m)| module_leaf(*id, m.bucket, &m.store.0.root()))
            .collect()
    }

    /// Path from a section of the state to its root, and how many there
    /// are.
    pub(crate) fn section_path(&self, index: usize) -> Option<(Vec<Hash32>, u64)> {
        let sections = self.sections();
        let path = merkle_path(&sections, index).ok()?;
        Some((path, sections.len() as u64))
    }

    /// Proof, against the state root in the header of the last block,
    /// that a module's table has this record.
    pub fn prove_module(&self, id: ModuleId, key: &Hash32) -> Option<ModuleProof> {
        let m = self.modules.get(&id)?;
        let value = m.store.get(key)?.to_vec();
        let entry = m.store.0.prove(key)?;
        let leaves = self.module_leaves();
        let index = self.modules.keys().position(|k| *k == id)?;
        let sections = self.sections();
        Some(ModuleProof {
            module: id,
            key: *key,
            value,
            bucket: m.bucket,
            entry,
            modules: leaves.len() as u64,
            index: index as u64,
            among_modules: merkle_path(&leaves, index).ok()?,
            sections: sections.len() as u64,
            path: merkle_path(&sections, MODULES_SECTION).ok()?,
        })
    }

    /// The chain from which a validator, by its voting key, shows an
    /// element if it leads the next block.
    pub fn leader_chain(&self, key: &OwnerCommit) -> Option<LeaderChain> {
        let height = self.height.checked_add(1)?;
        let v = self.validators.get(self.key_owner.get(key)?)?;
        let (c, _) = v.leads_at(height, self.epoch)?;
        // Too long silent: no block of its own until it caught up.
        c.gap(height)
            .is_some_and(|g| g <= CHAIN_MAX_GAP)
            .then_some(c.chain)
    }

    /// The chain and height a validator should show an element for now
    /// (`Payload::ChainCatchUp`), before the gap since its last one grows
    /// too large to check. `None` while there is no need.
    pub fn catch_up_due(&self, key: &OwnerCommit) -> Option<(LeaderChain, u64)> {
        let v = self.validators.get(self.key_owner.get(key)?)?;
        let (c, _) = v.leads_at(self.height, self.epoch)?;
        let gap = c.gap(self.height)?;
        if v.banned || gap <= CHAIN_MAX_GAP / 2 {
            return None;
        }
        let too_far = gap.saturating_sub(CHAIN_MAX_GAP);
        Some((c.chain, self.height.checked_sub(u64::from(too_far))?))
    }

    /// The chain a validator should register now: number and first
    /// height. `None` while there is plenty left or one is waiting.
    pub fn chain_due(&self, key: &OwnerCommit) -> Option<(u32, u64)> {
        let v = self.validators.get(self.key_owner.get(key)?)?;
        let soon = self.height.checked_add(CHAIN_LEAD_HEIGHTS + 1)?;
        let left = v.chain.chain.last_height().checked_sub(self.height);
        if v.banned || v.next_chain.is_some() || left.is_some_and(|l| l > u64::from(CHAIN_LEN) / 2)
        {
            return None;
        }
        let first = v.chain.chain.last_height().checked_add(1)?.max(soon);
        Some((v.chain.chain.number.checked_add(1)?, first))
    }

    /// The least a new validator must bond now.
    pub fn min_bond(&self) -> u64 {
        self.min_bond.max(START_BOND)
    }

    /// First height a double vote is still punished for. Full commits
    /// below it are needed only where an epoch opened.
    pub fn oldest_evidence_height(&self) -> u64 {
        self.oldest_evidence()
    }

    /// The closed epoch a height lies in; `None` in the running one.
    pub fn epoch_of(&self, height: u64) -> Option<EpochRecord> {
        let (_, e) = self.epochs.range(..=height).next_back()?;
        (height.checked_sub(e.first_height)? < e.blocks).then_some(*e)
    }

    /// Proof, against the state root in the header of the last block,
    /// that the chain contains a block of a closed epoch. `hashes` are
    /// those of all blocks of that epoch, in order, from storage.
    pub fn prove_block(&self, height: u64, hashes: &[BlockHash]) -> Option<BlockProof> {
        let record = self.epoch_of(height)?;
        let at = usize::try_from(height.checked_sub(record.first_height)?).ok()?;
        let leaves: Vec<[u8; 32]> = hashes.iter().map(|h| h.0).collect();
        let entry = self.epoch_table.prove(&record.key())?;
        let sections = self.sections();
        let proof = BlockProof {
            height,
            hash: *hashes.get(at)?,
            record,
            inside: merkle_path(&leaves, at).ok()?,
            entry,
            sections: sections.len() as u64,
            path: merkle_path(&sections, EPOCHS_SECTION).ok()?,
        };
        proof.verify(&self.root).ok()?;
        Some(proof)
    }

    /// Proof, against the state root in the header of the last block,
    /// that a note exists and has not been spent.
    pub fn prove_note(&self, id: &NoteId) -> Option<NoteProof> {
        let note = self.note(id)?;
        let entry = self.notes.prove(id)?;
        let sections = self.sections();
        Some(NoteProof {
            note,
            entry,
            sections: sections.len() as u64,
            path: merkle_path(&sections, NOTES_SECTION).ok()?,
        })
    }

    pub(crate) fn encode_head(&self, o: &mut Vec<u8>) {
        self.height.encode(o);
        self.time_ms.encode(o);
        self.epoch.encode(o);
        self.epoch_ends_ms.encode(o);
        self.epoch_first.encode(o);
        self.epoch_opened_ms.encode(o);
        self.min_bond.encode(o);
        self.old_min_bond.encode(o);
        put_option(o, &self.reached_ms);
        put_option(o, &self.seed);
        self.duty_stake.encode(o);
        self.load_base_next.encode(o);
        self.load_base.encode(o);
        self.proofs_from.encode(o);
        self.faucet_block.encode(o);
        self.evidence_block.encode(o);
        self.module_notes.encode(o);
        self.free_module_txs.encode(o);
        self.verify_units.encode(o);
        self.totals.encode(o);
        (self.signed.len() as u32).encode(o);
        for (id, n) in &self.signed {
            id.encode(o);
            n.encode(o);
        }
        self.mix.encode(o);
        self.chains_block.encode(o);
        self.emergency.encode(o);
        self.emergency_block.encode(o);
        self.tally.encode(o);
        self.drawn_day.encode(o);
        (self.drawn.len() as u32).encode(o);
        for (id, n) in &self.drawn {
            id.encode(o);
            n.encode(o);
        }
        self.checking.encode_head(o);
    }
}

pub(crate) fn check_modules(
    g: &Genesis,
    library: &[Arc<dyn Module>],
) -> Result<Arc<Vec<Arc<dyn Module>>>> {
    let other = Error::Genesis("this program has other modules, versions or settings");
    let known = |m: &Arc<dyn Module>| g.modules.iter().any(|v| v.id == m.id());
    let running: Vec<_> = g
        .modules
        .iter()
        .filter_map(|v| {
            library
                .iter()
                .find(|m| crate::module::ModuleVersion::of(m.as_ref()) == *v)
                .cloned()
        })
        .collect();
    if running.len() != g.modules.len() || !library.iter().all(known) {
        return Err(other);
    }
    check_kinds(&running)?;
    Ok(Arc::new(running))
}
/// No transaction kind belongs to two modules, or to the ledger.
pub(crate) fn check_kinds(modules: &[Arc<dyn Module>]) -> Result<()> {
    let mut kinds: Vec<u8> = modules.iter().flat_map(|m| m.kinds().to_vec()).collect();
    let count = kinds.len();
    kinds.sort_unstable();
    kinds.dedup();
    if kinds.len() != count
        || kinds
            .iter()
            .any(|k| !bhram_core::params::MODULE_KINDS.contains(k))
    {
        return Err(Error::Genesis("module transaction kinds"));
    }
    Ok(())
}

pub(crate) fn to_note(id: &NoteId, n: &NoteRec) -> Note {
    Note {
        id: *id,
        value: n.value,
        owner: n.owner,
        lock: n.lock.clone(),
    }
}

// ---- record bytes ----

type Dec<T> = std::result::Result<T, CoreError>;
/// Records are only ever read out of a snapshot, whose size the caller
/// bounds.
const RECORD: usize = 1 << 20;

impl Encode for NoteRec {
    fn encode(&self, o: &mut Vec<u8>) {
        self.value.encode(o);
        self.owner.encode(o);
        put_option(o, &self.lock);
    }
}
impl Decode for NoteRec {
    const MAX_BYTES: usize = RECORD;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            value: Decode::decode(r)?,
            owner: Decode::decode(r)?,
            lock: r.option()?,
        })
    }
}
impl Encode for Unbonding {
    fn encode(&self, o: &mut Vec<u8>) {
        self.id.encode(o);
        self.amount.encode(o);
        self.ready_epoch.encode(o);
        self.ready_ms.encode(o);
    }
}
impl Decode for Unbonding {
    const MAX_BYTES: usize = 56;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            id: Decode::decode(r)?,
            amount: r.u64()?,
            ready_epoch: r.u64()?,
            ready_ms: r.u64()?,
        })
    }
}
impl Encode for Stake {
    fn encode(&self, o: &mut Vec<u8>) {
        self.owner.encode(o);
        self.amount.encode(o);
        self.from_epoch.encode(o);
        put_option(o, &self.ready.map(|x| x.0));
        put_option(o, &self.ready.map(|x| x.1));
        self.duty.encode(o);
        self.unpaid_until.encode(o);
    }
}
impl Decode for Stake {
    const MAX_BYTES: usize = 112;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            owner: Decode::decode(r)?,
            amount: r.u64()?,
            from_epoch: r.u64()?,
            ready: match (r.option()?, r.option()?) {
                (Some(epoch), Some(ms)) => Some((epoch, ms)),
                (None, None) => None,
                _ => return Err(CoreError::Invalid("release")),
            },
            duty: Decode::decode(r)?,
            unpaid_until: r.u64()?,
        })
    }
}
impl Encode for FaucetUse {
    fn encode(&self, o: &mut Vec<u8>) {
        self.drawn.encode(o);
        self.count.encode(o);
    }
}
impl Decode for FaucetUse {
    const MAX_BYTES: usize = 16;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            drawn: r.u64()?,
            count: r.u64()?,
        })
    }
}
impl Encode for Totals {
    fn encode(&self, o: &mut Vec<u8>) {
        for n in [
            self.issued,
            self.minted,
            self.burned,
            self.insurance,
            self.fees,
            self.notes,
            self.bonded,
            self.staked,
        ] {
            n.encode(o);
        }
        o.extend_from_slice(&self.carry.to_le_bytes());
    }
}
impl Decode for Totals {
    const MAX_BYTES: usize = 80;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            issued: r.u64()?,
            minted: r.u64()?,
            burned: r.u64()?,
            insurance: r.u64()?,
            fees: r.u64()?,
            notes: r.u64()?,
            bonded: r.u64()?,
            staked: r.u64()?,
            carry: u128::from_le_bytes(r.array()?),
        })
    }
}

struct OldKey(u64, PublicKeys);
impl Encode for OldKey {
    fn encode(&self, o: &mut Vec<u8>) {
        self.0.encode(o);
        self.1.encode(o);
    }
}
impl Decode for OldKey {
    const MAX_BYTES: usize = 8 + PublicKeys::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self(r.u64()?, Decode::decode(r)?))
    }
}
impl Encode for Validator {
    fn encode(&self, o: &mut Vec<u8>) {
        self.owner.encode(o);
        self.keys.encode(o);
        self.chain.encode(o);
        put_option(o, &self.next_chain);
        put_option(o, &self.next_keys.as_ref().map(|k| k.0.clone()));
        put_option(o, &self.next_keys.as_ref().map(|k| k.1));
        let old: Vec<OldKey> = self
            .old_keys
            .iter()
            .map(|(h, k)| OldKey(*h, k.clone()))
            .collect();
        put_list(o, &old);
        self.bond.encode(o);
        self.settled.encode(o);
        put_list(o, &self.unbonding);
        self.silent_epochs.encode(o);
        o.push(self.founding as u8 | (self.dormant as u8) << 1 | (self.banned as u8) << 2);
    }
}
impl Decode for Validator {
    const MAX_BYTES: usize = RECORD;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        let mut v = Self {
            owner: Decode::decode(r)?,
            keys: Decode::decode(r)?,
            chain: Decode::decode(r)?,
            next_chain: r.option()?,
            next_keys: match (r.option()?, r.option()?) {
                (Some(a), Some(b)) => Some((a, b)),
                (None, None) => None,
                _ => return Err(CoreError::Invalid("next keys")),
            },
            old_keys: r
                .list::<OldKey>(MAX_OLD_KEYS, "old keys")?
                .into_iter()
                .map(|k| (k.0, k.1))
                .collect(),
            bond: r.u64()?,
            settled: r.u64()?,
            unbonding: r.list(MAX_UNBONDS_PER_VALIDATOR, "unbondings")?,
            silent_epochs: r.u8()?,
            founding: false,
            dormant: false,
            banned: false,
        };
        let flags = r.u8()?;
        if flags > 7 {
            return Err(CoreError::Invalid("validator flags"));
        }
        v.founding = flags & 1 != 0;
        v.dormant = flags & 2 != 0;
        v.banned = flags & 4 != 0;
        Ok(v)
    }
}
