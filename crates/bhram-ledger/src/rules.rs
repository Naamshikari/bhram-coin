//! New rules by vote, the stop of a module, its trap, and the way back.
//! What a change can say is fixed in `bhram_law::rules`; why it is built
//! this way is in docs/LAW-KERNEL.md.

use crate::error::{Error, Result};
use crate::light::section_root;
use crate::module::{held_and_waiting, Module, ModuleId, ModuleState};
use crate::params::*;
use crate::state::{sub, Ledger, RULES_SECTION};
use bhram_core::encoding::{put_length, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, Decode, Encode, Hash32, Note, NoteId, OwnerCommit};
use bhram_core::{Reader, TrapClaim, TxHash};
use bhram_law::rules::{enough, COOLING_MS, LAPSE_MS, KERNEL_BLOCKS, KERNEL_GAP_MS, RETRY_MS, TRIAL_MS};
use bhram_law::{Books, BucketBook, Change, Holding, ModuleRule, Records, Release, RuleChange};
use std::collections::BTreeMap;
use std::sync::Arc;

type Dec<T> = std::result::Result<T, CoreError>;

/// Changes waiting for votes at one time. A new one takes the place of the
/// oldest nobody voted for.
pub const MAX_PROPOSALS: usize = 8;
/// Without support it is forgotten after this.
pub const PROPOSAL_MS: u64 = 60 * DAY_MS;
/// Who opens a module's trap is paid one part in this many of the
/// insurance pool.
pub const TRAP_REWARD_PART: u64 = 4;
/// Thrown-out changes the state remembers.
const MAX_THROWN: usize = 16;

/// Why a module stands still.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Why {
    /// Somebody proved that it can be broken.
    Trap = 1,
    /// Its own work at the start of a block failed.
    Failed = 2,
    /// Its records did not match its bucket.
    Count = 3,
    /// It asked for it, like the pool whose two verifiers disagree.
    Itself = 4,
}
impl Why {
    /// May its work at the start of blocks go on? Refunds are part of it.
    fn works_on(self) -> bool {
        matches!(self, Self::Trap | Self::Itself)
    }
}

/// Nothing goes in and only exits work, at the usual rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    pub why: Why,
    pub height: u64,
}
impl Encode for Stop {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(self.why as u8);
        self.height.encode(o);
    }
}
impl Decode for Stop {
    const MAX_BYTES: usize = 9;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            why: match r.u8()? {
                1 => Why::Trap,
                2 => Why::Failed,
                3 => Why::Count,
                4 => Why::Itself,
                _ => return Err(CoreError::Invalid("stop")),
            },
            height: r.u64()?,
        })
    }
}

/// A change that had its support: rules X from time T.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dated {
    pub change: Hash32,
    pub repair: bool,
    /// It comes with the first epoch that opens at or after this, if more
    /// than two thirds are ready then.
    pub from_ms: u64,
    /// Asked next.
    pub ask_ms: u64,
}
impl Encode for Dated {
    fn encode(&self, o: &mut Vec<u8>) {
        self.change.encode(o);
        o.push(u8::from(self.repair));
        self.from_ms.encode(o);
        self.ask_ms.encode(o);
    }
}
impl Decode for Dated {
    const MAX_BYTES: usize = 49;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            change: Decode::decode(r)?,
            repair: r.bool()?,
            from_ms: r.u64()?,
            ask_ms: r.u64()?,
        })
    }
}

/// The way back from the last change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trial {
    pub change: Hash32,
    pub ends_ms: u64,
    /// The rules before it, of the modules it changed; `None` for one that
    /// was new.
    pub back: BTreeMap<u8, Option<ModuleRule>>,
    /// Stops that a repair ended. Going back brings them back.
    pub stops: BTreeMap<u8, Stop>,
    /// Kernel blocks in a row up to now.
    pub empty: u32,
}
impl Encode for Trial {
    fn encode(&self, o: &mut Vec<u8>) {
        self.change.encode(o);
        self.ends_ms.encode(o);
        put_length(o, self.back.len());
        for (id, rule) in &self.back {
            o.push(*id);
            put_option(o, rule);
        }
        put_length(o, self.stops.len());
        for (id, stop) in &self.stops {
            o.push(*id);
            stop.encode(o);
        }
        self.empty.encode(o);
    }
}
impl Decode for Trial {
    const MAX_BYTES: usize = 52 + 8 * (3 + ModuleRule::MAX_BYTES + Stop::MAX_BYTES);
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            change: Decode::decode(r)?,
            ends_ms: r.u64()?,
            back: map(r, 8, |r| r.option())?,
            stops: map(r, 8, Stop::decode)?,
            empty: r.u32()?,
        })
    }
}

/// One encoding for one map: keys strictly ascending.
fn map<K: Ord + Decode, V>(
    r: &mut Reader<'_>,
    most: usize,
    value: impl Fn(&mut Reader<'_>) -> Dec<V>,
) -> Dec<BTreeMap<K, V>> {
    let mut m = BTreeMap::new();
    for _ in 0..r.length(most, "rules")? {
        let k = K::decode(r)?;
        if m.last_key_value().is_some_and(|(last, _)| *last >= k) {
            return Err(CoreError::Invalid("rules"));
        }
        let v = value(r)?;
        m.insert(k, v);
    }
    Ok(m)
}

/// The rules in force and those that are coming. A section of the state
/// root of its own, so a wallet can be shown it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RulesRecord {
    pub now: BTreeMap<u8, ModuleRule>,
    pub stopped: BTreeMap<u8, Stop>,
    /// At most one for each of the two lanes.
    pub coming: Vec<Dated>,
    pub trial: Option<Trial>,
    /// Changes that threw themselves out, the last ones.
    pub thrown: Vec<Hash32>,
    /// No support for a normal change counts before this.
    pub cooling_until_ms: u64,
}
impl RulesRecord {
    pub(crate) fn leaf(&self) -> [u8; 32] {
        tagged_hash("state-rules", &[&self.to_bytes()])
    }
}
impl Encode for RulesRecord {
    fn encode(&self, o: &mut Vec<u8>) {
        put_length(o, self.now.len());
        for (id, rule) in &self.now {
            o.push(*id);
            rule.encode(o);
        }
        put_length(o, self.stopped.len());
        for (id, stop) in &self.stopped {
            o.push(*id);
            stop.encode(o);
        }
        put_list(o, &self.coming);
        put_option(o, &self.trial);
        put_list(o, &self.thrown);
        self.cooling_until_ms.encode(o);
    }
}
const MOST_MODULES: usize = 64;
impl Decode for RulesRecord {
    const MAX_BYTES: usize = 28
        + MOST_MODULES * (1 + ModuleRule::MAX_BYTES)
        + MOST_MODULES * (1 + Stop::MAX_BYTES)
        + 2 * Dated::MAX_BYTES
        + 1
        + Trial::MAX_BYTES
        + MAX_THROWN * 32;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            now: map(r, MOST_MODULES, ModuleRule::decode)?,
            stopped: map(r, MOST_MODULES, Stop::decode)?,
            coming: r.list(2, "dated rules")?,
            trial: r.option()?,
            thrown: r.list(MAX_THROWN, "thrown rules")?,
            cooling_until_ms: r.u64()?,
        })
    }
}

/// The rules as the ledger has them, for wallets that hold only a header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesProof {
    pub rules: RulesRecord,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}
impl RulesProof {
    /// `state_root` from a header whose commit was verified. The answer is
    /// as fresh as that header.
    pub fn verify(&self, state_root: &Hash32) -> Result<&RulesRecord> {
        let leaf = Hash32(self.rules.leaf());
        if section_root(self.sections, RULES_SECTION, &leaf, &self.path)? != *state_root {
            return Err(Error::StateRootMismatch);
        }
        Ok(&self.rules)
    }
}
impl Encode for RulesProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.rules.encode(o);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for RulesProof {
    const MAX_BYTES: usize = RulesRecord::MAX_BYTES + 16 + 16 * 32;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            rules: Decode::decode(r)?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}

/// A published change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub change: RuleChange,
    pub published_ms: u64,
    /// More than two thirds have wanted it at every epoch's end since.
    pub since_ms: Option<u64>,
}
impl Encode for Proposal {
    fn encode(&self, o: &mut Vec<u8>) {
        self.change.encode(o);
        self.published_ms.encode(o);
        put_option(o, &self.since_ms);
    }
}
impl Decode for Proposal {
    const MAX_BYTES: usize = RuleChange::MAX_BYTES + 17;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            change: Decode::decode(r)?,
            published_ms: r.u64()?,
            since_ms: r.option()?,
        })
    }
}

/// One validator's vote in one lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RulesVote {
    pub change: Hash32,
    pub ready: bool,
    /// Votes are free, so one an epoch.
    pub epoch: u64,
}
impl Encode for RulesVote {
    fn encode(&self, o: &mut Vec<u8>) {
        self.change.encode(o);
        o.push(u8::from(self.ready));
        self.epoch.encode(o);
    }
}
impl Decode for RulesVote {
    const MAX_BYTES: usize = 41;
    fn decode(r: &mut Reader<'_>) -> Dec<Self> {
        Ok(Self {
            change: Decode::decode(r)?,
            ready: r.bool()?,
            epoch: r.u64()?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub record: RulesRecord,
    pub proposals: BTreeMap<Hash32, Proposal>,
    /// By validator, for the short lane and for the normal one.
    pub repair_votes: BTreeMap<OwnerCommit, RulesVote>,
    pub votes: BTreeMap<OwnerCommit, RulesVote>,
}
impl Rules {
    fn lane(&self, repair: bool) -> &BTreeMap<OwnerCommit, RulesVote> {
        if repair {
            &self.repair_votes
        } else {
            &self.votes
        }
    }
    /// For the state root: proposals by their names, which are hashes.
    pub(crate) fn encode_open(&self, o: &mut Vec<u8>) {
        put_length(o, self.proposals.len());
        for (hash, p) in &self.proposals {
            hash.encode(o);
            p.published_ms.encode(o);
            put_option(o, &p.since_ms);
        }
        self.encode_votes(o);
    }
    fn encode_votes(&self, o: &mut Vec<u8>) {
        for votes in [&self.repair_votes, &self.votes] {
            put_length(o, votes.len());
            for (who, v) in votes {
                who.encode(o);
                v.encode(o);
            }
        }
    }
    pub(crate) fn write(&self, o: &mut Vec<u8>) {
        self.record.encode(o);
        put_length(o, self.proposals.len());
        for p in self.proposals.values() {
            p.encode(o);
        }
        self.encode_votes(o);
    }
    /// From a snapshot, whose root proves it.
    pub(crate) fn read(r: &mut Reader<'_>) -> Dec<Self> {
        let record = Decode::decode(r)?;
        let mut proposals = BTreeMap::new();
        for _ in 0..r.length(MAX_PROPOSALS, "proposals")? {
            let p = Proposal::decode(r)?;
            proposals.insert(p.change.hash(), p);
        }
        Ok(Self {
            record,
            proposals,
            repair_votes: map(r, 1 << 20, RulesVote::decode)?,
            votes: map(r, 1 << 20, RulesVote::decode)?,
        })
    }
}

/// Bonded weight behind a change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Support {
    pub wants: u128,
    pub ready: u128,
    pub all: u128,
}

impl Ledger {
    pub fn rules(&self) -> &Rules {
        &self.rules
    }
    /// Why and since when a module stands still.
    pub fn stop_of(&self, id: ModuleId) -> Option<Stop> {
        self.rules.record.stopped.get(&(id as u8)).copied()
    }
    /// Proof of the rules in force and coming, against the state root of
    /// the last block.
    pub fn prove_rules(&self) -> Option<RulesProof> {
        let (path, sections) = self.section_path(RULES_SECTION)?;
        let proof = RulesProof {
            rules: self.rules.record.clone(),
            sections,
            path,
        };
        proof.verify(&self.root).ok()?;
        Some(proof)
    }

    /// More implementations than the genesis file needs: what this program
    /// can change to. Says nothing on the chain; `RulesVote` with `ready`
    /// does, after the owner's yes.
    pub fn learn(&mut self, more: Vec<Arc<dyn Module>>) {
        let library = Arc::make_mut(&mut self.library);
        library.extend(more);
    }
    /// Can this program run these rules?
    pub fn can_run(&self, change: &RuleChange) -> bool {
        change.steps.iter().all(|s| self.find(&s.to).is_some())
    }
    pub(crate) fn find(&self, rule: &ModuleRule) -> Option<Arc<dyn Module>> {
        let same = || {
            self.library
                .iter()
                .filter(|m| m.id() as u8 == rule.id && m.version() == rule.version)
        };
        same()
            .find(|m| m.params() == rule.settings)
            .cloned()
            .or_else(|| same().find_map(|m| m.tuned(&rule.settings)))
            .filter(|m| m.params() == rule.settings)
    }

    /// Who wants a change, over all bonds and not the day's seats.
    pub fn support(&self, change: &Hash32) -> Support {
        let mut s = Support::default();
        let repair = self
            .rules
            .proposals
            .get(change)
            .is_some_and(|p| p.change.repair);
        let votes = self.rules.lane(repair);
        for (name, v) in self.validators.iter().filter(|(_, v)| !v.banned) {
            let weight = u128::from(v.settled);
            s.all += weight;
            if let Some(vote) = votes.get(name).filter(|x| x.change == *change) {
                s.wants += weight;
                s.ready += if vote.ready { weight } else { 0 };
            }
        }
        s
    }

    // ---- transactions ----

    pub(crate) fn publish_rules(&mut self, bytes: &[u8]) -> Result<()> {
        let change = RuleChange::from_bytes(bytes)?;
        self.fits(&change).map_err(Error::Rules)?;
        let hash = change.hash();
        let open = &self.rules.proposals;
        if open.contains_key(&hash) {
            return Err(Error::Rules("published already"));
        }
        if self.rules.record.thrown.contains(&hash) {
            return Err(Error::Rules("these rules threw themselves out before"));
        }
        if open.len() >= MAX_PROPOSALS {
            let wanted = |h: &Hash32| self.support(h).wants > 0;
            let oldest = open
                .iter()
                .filter(|(h, _)| !wanted(h))
                .min_by_key(|(h, p)| (p.published_ms, **h))
                .map(|(h, _)| *h)
                .ok_or(Error::TooMany("changes waiting for votes"))?;
            self.rules.proposals.remove(&oldest);
        }
        let proposal = Proposal {
            change,
            published_ms: self.time_ms,
            since_ms: None,
        };
        self.rules.proposals.insert(hash, proposal);
        Ok(())
    }
    fn fits(&self, change: &RuleChange) -> std::result::Result<(), &'static str> {
        let r = &self.rules.record;
        change.check(|id| r.now.get(&id).cloned(), |id| r.stopped.contains_key(&id))
    }

    /// Everything cheap, before the signature. Returns the validator's
    /// name and the lane; no lane for taking a vote back.
    pub(crate) fn precheck_rules_vote(
        &self,
        key: &OwnerCommit,
        change: &Hash32,
    ) -> Result<(OwnerCommit, Option<bool>)> {
        self.room_for_emergency()?;
        let name = *self.key_owner.get(key).ok_or(Error::UnknownValidator)?;
        let v = self.validators.get(&name).ok_or(Error::UnknownValidator)?;
        if v.banned {
            return Err(Error::ValidatorBanned);
        }
        if v.keys.commit() != *key || v.settled == 0 {
            return Err(Error::Rules("only who has weight this epoch votes"));
        }
        let lane = if *change == Hash32::default() {
            None
        } else {
            let p = self.rules.proposals.get(change);
            Some(p.ok_or(Error::Rules("no such change"))?.change.repair)
        };
        let mine = |repair| self.rules.lane(repair).get(&name);
        let lanes: &[bool] = match lane {
            None => &[true, false],
            Some(true) => &[true],
            Some(false) => &[false],
        };
        if lanes.iter().any(|l| mine(*l).is_some_and(|v| v.epoch == self.epoch)) {
            return Err(Error::Rules("one vote an epoch"));
        }
        if lane.is_none() && mine(true).is_none() && mine(false).is_none() {
            return Err(Error::Rules("no vote to take back"));
        }
        Ok((name, lane))
    }
    pub(crate) fn rules_vote(
        &mut self,
        key: &OwnerCommit,
        change: Hash32,
        ready: bool,
    ) -> Result<()> {
        let (name, lane) = self.precheck_rules_vote(key, &change)?;
        self.emergency_block = self.emergency_block.saturating_add(1);
        let vote = RulesVote {
            change,
            ready,
            epoch: self.epoch,
        };
        let r = &mut self.rules;
        if lane != Some(false) && (lane.is_some() || r.repair_votes.contains_key(&name)) {
            r.repair_votes.insert(name, vote);
        }
        if lane != Some(true) && (lane.is_some() || r.votes.contains_key(&name)) {
            r.votes.insert(name, vote);
        }
        Ok(())
    }

    /// Somebody shows what the module's rules make impossible: it stops in
    /// this block and he is paid.
    pub(crate) fn trap_opened(&mut self, c: &TrapClaim, tx: &TxHash) -> Result<Option<Note>> {
        let module = self
            .running
            .iter()
            .find(|m| m.id() as u8 == c.module)
            .cloned()
            .ok_or(Error::Rules("no such module"))?;
        // One prize for one fault, and a known fault needs no second proof.
        if self.stop_of(module.id()).is_some() {
            return Err(Error::Rules("this module stands still already"));
        }
        let units = module
            .trap_units()
            .ok_or(Error::Rules("this module has no trap"))?;
        self.free_work(units)?;
        module.trap(&self.genesis_hash, &c.claimant, &c.proof)?;
        self.stop_module(module.id(), Why::Trap);
        let reward = self.totals.insurance / TRAP_REWARD_PART;
        if reward == 0 {
            return Ok(None);
        }
        self.totals.insurance = sub(self.totals.insurance, reward, "insurance")?;
        self.flows.rewards = crate::state::add(self.flows.rewards, reward)?;
        let amount = Amount::from_micro(reward)?;
        self.create_note(NoteId::from_tx(tx, 0), amount, c.claimant, None)
            .map(Some)
    }

    // ---- stopping ----

    pub(crate) fn stop_module(&mut self, id: ModuleId, why: Why) {
        let height = self.height;
        let stops = &mut self.rules.record.stopped;
        let stop = stops.entry(id as u8).or_insert(Stop { why, height });
        // A trap's module that then fails as well stops working for good.
        if !why.works_on() {
            stop.why = why;
        }
    }
    pub(crate) fn works(&self, id: ModuleId) -> bool {
        self.stop_of(id).is_none_or(|s| s.why.works_on())
    }
    /// A module failed at its own work. New rules that do that are thrown
    /// out; a module that does it under its old rules stops.
    pub(crate) fn module_failed(&mut self, id: ModuleId, why: Why) -> Result<()> {
        let new = self
            .rules
            .record
            .trial
            .as_ref()
            .is_some_and(|t| self.time_ms < t.ends_ms && t.back.contains_key(&(id as u8)));
        if new {
            self.go_back()?;
        } else {
            self.stop_module(id, why);
        }
        Ok(())
    }
    /// Records that do not match the bucket stop the module, not the
    /// network. Its bucket stays and pays exits at the usual rate.
    pub(crate) fn stop_miscounts(&mut self) -> Result<()> {
        for m in self.running.clone().iter() {
            let id = m.id();
            if self.stop_of(id).is_some() || self.counts(m.as_ref()) {
                continue;
            }
            self.module_failed(id, Why::Count)?;
            // The rules before may not make sense of them either.
            let old = self.running.iter().find(|m| m.id() == id).cloned();
            if self.stop_of(id).is_none() && !old.is_some_and(|m| self.counts(m.as_ref())) {
                self.stop_module(id, Why::Count);
            }
        }
        Ok(())
    }
    fn counts(&self, m: &dyn Module) -> bool {
        self.modules
            .get(&m.id())
            .is_some_and(|s| held_and_waiting(m, s).ok() == Some(u128::from(s.bucket)))
    }

    // ---- the change ----

    /// At the opening of every epoch, once the weights are settled.
    pub(crate) fn turn_rules(&mut self) -> Result<()> {
        if self.genesis.zone.is_some() {
            return Ok(());
        }
        let now = self.time_ms;
        if self.rules.record.trial.as_ref().is_some_and(|t| t.ends_ms <= now) {
            self.rules.record.trial = None;
        }
        for (hash, mut p) in self.rules.proposals.clone() {
            let s = self.support(&hash);
            let dated = self.rules.record.coming.iter().any(|d| d.change == hash);
            let old = now >= p.published_ms.saturating_add(PROPOSAL_MS);
            if self.fits(&p.change).is_err() || (old && s.wants == 0 && !dated) {
                self.forget(&hash);
                continue;
            }
            let cooling = !p.change.repair && now < self.rules.record.cooling_until_ms;
            p.since_ms = (!cooling && enough(s.wants, s.all)).then_some(p.since_ms.unwrap_or(now));
            let lane = p.change.lane();
            let coming = &mut self.rules.record.coming;
            let free = coming.iter().all(|d| d.repair != p.change.repair);
            let lasted = p
                .since_ms
                .is_some_and(|t| now.saturating_sub(t) >= lane.support_ms);
            if free && lasted {
                let from_ms = now.saturating_add(lane.notice_ms);
                coming.push(Dated {
                    change: hash,
                    repair: p.change.repair,
                    from_ms,
                    ask_ms: from_ms,
                });
            }
            self.rules.proposals.insert(hash, p);
        }
        for d in self.rules.record.coming.clone() {
            if now < d.ask_ms {
                continue;
            }
            let s = self.support(&d.change);
            if enough(s.ready, s.all) {
                self.change_rules(&d.change)?;
                self.forget(&d.change);
                // Another one may have been written for the rules before.
                break;
            }
            if now >= d.from_ms.saturating_add(LAPSE_MS) {
                self.forget(&d.change);
                continue;
            }
            for c in &mut self.rules.record.coming {
                if c.change == d.change {
                    c.ask_ms = now.saturating_add(RETRY_MS);
                }
            }
        }
        let r = &mut self.rules;
        let open = &r.proposals;
        r.votes.retain(|_, v| open.contains_key(&v.change));
        r.repair_votes.retain(|_, v| open.contains_key(&v.change));
        Ok(())
    }
    fn forget(&mut self, change: &Hash32) {
        self.rules.proposals.remove(change);
        self.rules.record.coming.retain(|d| d.change != *change);
    }

    fn change_rules(&mut self, hash: &Hash32) -> Result<()> {
        let Some(p) = self.rules.proposals.get(hash).cloned() else {
            return Ok(());
        };
        if !self.can_run(&p.change) {
            // Not a fault of the rules: this program lacks them, and the
            // network goes on without it.
            return Err(Error::OtherRules(*hash));
        }
        let before = self.clone();
        if self.carry_over(&p.change, *hash).is_err() {
            *self = before;
            self.throw_out(*hash);
        }
        Ok(())
    }
    fn throw_out(&mut self, hash: Hash32) {
        let thrown = &mut self.rules.record.thrown;
        if thrown.len() >= MAX_THROWN {
            thrown.remove(0);
        }
        thrown.push(hash);
        self.rules.record.cooling_until_ms = self.time_ms.saturating_add(COOLING_MS);
    }

    /// Any error throws the change out before it began.
    fn carry_over(&mut self, change: &RuleChange, hash: Hash32) -> Result<()> {
        self.fits(change).map_err(Error::Rules)?;
        let mut back = BTreeMap::new();
        let mut stops = BTreeMap::new();
        for step in &change.steps {
            let new = self.find(&step.to).ok_or(Error::OtherRules(hash))?;
            let id = new.id();
            let old_rule = self.rules.record.now.get(&step.to.id).cloned();
            let from = old_rule.as_ref().map(|r| r.version);
            if let Some(old) = self.running.iter().find(|m| m.id() == id) {
                if !old.exits().iter().all(|k| new.exits().contains(k)) {
                    return Err(Error::Rules("they close an exit"));
                }
            }
            self.put_module(new.clone(), &step.to)?;
            if change.repair {
                if let Some(stop) = self.rules.record.stopped.remove(&step.to.id) {
                    stops.insert(step.to.id, stop);
                }
            }
            if let Some(from) = from {
                self.take_over(new.as_ref(), from)?;
            }
            back.insert(step.to.id, old_rule);
        }
        self.rules.record.trial = Some(Trial {
            change: hash,
            ends_ms: self.time_ms.saturating_add(TRIAL_MS),
            back,
            stops,
            empty: 0,
        });
        Ok(())
    }
    /// The module reads the records of version `from`, moving no money.
    fn take_over(&mut self, m: &dyn Module, from: u16) -> Result<()> {
        let totals = self.totals;
        let bucket = self.modules.get(&m.id()).map(|s| s.bucket);
        let old = self.modules.get(&m.id()).map(|s| s.store.clone());
        self.with_module(m.id(), Vec::new(), &[], |cx| m.take_over(cx, from))?;
        // A record may be rewritten, not deleted: a spent mark that is gone
        // lets a coin be spent again, and no sum would show it.
        let kept = match (&old, self.modules.get(&m.id())) {
            (Some(old), Some(new)) => old.iter().all(|(k, _)| new.store.contains(k)),
            _ => false,
        };
        if !kept {
            return Err(Error::Rules("they forget records"));
        }
        let same = self.totals == totals
            && self.modules.get(&m.id()).map(|s| s.bucket) == bucket
            && self.counts(m);
        if same {
            Ok(())
        } else {
            Err(Error::Rules("they move money when they begin"))
        }
    }
    fn put_module(&mut self, m: Arc<dyn Module>, rule: &ModuleRule) -> Result<()> {
        let mut running: Vec<_> = self
            .running
            .iter()
            .filter(|x| x.id() != m.id())
            .cloned()
            .collect();
        self.modules.entry(m.id()).or_insert_with(ModuleState::new);
        running.push(m);
        running.sort_by_key(|m| m.id());
        crate::state::check_kinds(&running)?;
        self.running = Arc::new(running);
        self.rules.record.now.insert(rule.id, rule.clone());
        Ok(())
    }

    /// Back to the rules before the last change. Nothing that happened is
    /// undone: only what comes next follows the old rules. A module whose
    /// old version cannot read the new one's records stands still, with its
    /// money, until it is repaired.
    fn go_back(&mut self) -> Result<()> {
        let Some(t) = self.rules.record.trial.take() else {
            return Ok(());
        };
        for (id, old) in t.back {
            let Some(new) = self.rules.record.now.get(&id).cloned() else {
                continue;
            };
            let Some(old) = old else {
                // It was new: nothing goes in any more.
                let closed = ModuleRule { open: false, ..new };
                self.rules.record.now.insert(id, closed);
                if let Some(id) = ModuleId::from_u8(id) {
                    self.stop_module(id, Why::Failed);
                }
                continue;
            };
            let m = self.find(&old).ok_or(Error::OtherRules(old.hash()))?;
            let module = m.id();
            self.put_module(m.clone(), &old)?;
            let before = self.clone();
            if self.take_over(m.as_ref(), new.version).is_err() {
                *self = before;
                self.stop_module(module, Why::Failed);
            }
        }
        // What stopped a module before its repair is still wrong with it.
        self.rules.record.stopped.extend(t.stops);
        self.throw_out(t.change);
        Ok(())
    }
    /// Soon after a change, is a block of this time a kernel block? Its time
    /// decides, which every validator holds against its own clock before it
    /// votes.
    pub(crate) fn is_kernel_block(&self, time_ms: u64) -> bool {
        time_ms >= self.time_ms.saturating_add(KERNEL_GAP_MS)
            && self
                .rules
                .record
                .trial
                .as_ref()
                .is_some_and(|t| self.time_ms < t.ends_ms)
    }
    /// Counts kernel blocks in a row. The last one of them is the first
    /// block under the rules before.
    pub(crate) fn count_kernel_block(&mut self, kernel: bool) -> Result<()> {
        let Some(t) = &mut self.rules.record.trial else {
            return Ok(());
        };
        t.empty = if kernel { t.empty.saturating_add(1) } else { 0 };
        if t.empty >= KERNEL_BLOCKS {
            self.go_back()?;
        }
        Ok(())
    }

    // ---- the law ----

    /// While a change may still be undone, only the exits the rules before
    /// had too: going back must not close one.
    fn promised_exits(&self, id: ModuleId) -> Vec<u8> {
        let trial = self.rules.record.trial.as_ref();
        let old = trial
            .and_then(|t| t.back.get(&(id as u8))?.as_ref())
            .and_then(|r| self.find(r));
        let now = self.running.iter().find(|m| m.id() == id).cloned();
        old.or(now).map_or(Vec::new(), |m| m.exits().to_vec())
    }
    fn books(&self) -> Books {
        let t = &self.totals;
        Books {
            height: self.height,
            time_ms: self.time_ms,
            epoch: self.epoch,
            issued: t.issued,
            minted: t.minted,
            burned: t.burned,
            notes: t.notes,
            bonded: t.bonded,
            staked: t.staked,
            fees: t.fees,
            insurance: t.insurance,
            modules: self
                .modules
                .iter()
                .map(|(id, m)| BucketBook {
                    id: *id as u8,
                    bucket: m.bucket,
                    waiting: m.due.sum,
                    meter: m.meter,
                    exits: self.promised_exits(*id),
                })
                .collect(),
        }
    }
    /// Ask the law kernel about a block that led from `before` to this
    /// state. Before the state root is computed: the note table still knows
    /// which of its parts were touched.
    pub(crate) fn check_law(
        &self,
        before: &Ledger,
        parent: bhram_core::BlockHash,
        txs: &[bhram_core::Tx],
    ) -> Result<()> {
        let (gone, come) = self.notes.changes(&before.notes);
        let notes = |list: Vec<(NoteId, crate::state::NoteRec)>| -> Vec<Note> {
            list.iter().map(|(id, n)| crate::state::to_note(id, n)).collect()
        };
        let (v_old, v_new) = self.validators.changes(&before.validators);
        let (s_old, s_new) = self.stakes.changes(&before.stakes);
        bhram_law::check_block(&Change {
            held_before: &holdings(&v_old, &s_old),
            held_after: &holdings(&v_new, &s_new),
            before: &before.books(),
            after: &self.books(),
            records: before,
            tip: before.tip,
            parent,
            gone: &notes(gone),
            come: &notes(come),
            txs,
            made: &self.made,
            later: &self.later,
            flows: &self.flows,
            locks_at_ms: before.emergency.lock.locks_at_ms,
            epoch_ms: self.genesis.epoch_ms,
            zone: self.genesis.zone.is_some(),
        })
        .map_err(Error::Law)
    }
}

fn holdings(
    validators: &[(OwnerCommit, crate::state::Validator)],
    stakes: &[(Hash32, crate::state::Stake)],
) -> Vec<Holding> {
    let bonds = validators.iter().map(|(name, v)| Holding {
        id: Hash32(name.0),
        owner: v.owner,
        amount: v
            .unbonding
            .iter()
            .fold(v.bond, |sum, u| sum.saturating_add(u.amount)),
    });
    let stakes = stakes.iter().map(|(id, s)| Holding {
        id: *id,
        owner: s.owner,
        amount: s.amount,
    });
    bonds.chain(stakes).collect()
}

impl Records for Ledger {
    fn note(&self, id: &NoteId) -> Option<Note> {
        Ledger::note(self, id)
    }
    fn recovery(&self, owner: &OwnerCommit) -> Option<(OwnerCommit, u64)> {
        self.recoveries.get(owner).map(|r| (r.new_owner, r.at_ms))
    }
    fn validator(&self, key: &OwnerCommit) -> Option<OwnerCommit> {
        self.key_owner.get(key).copied()
    }
    fn release(&self, id: &Hash32) -> Option<Release> {
        if let Some(s) = self.stakes.get(id) {
            return s.ready.map(|_| Release {
                owner: s.owner,
                amount: s.amount,
            });
        }
        let v = self.validators.get(self.unbond_of.get(id)?)?;
        let u = v.unbonding.iter().find(|u| u.id == *id)?;
        Some(Release {
            owner: v.owner,
            amount: u.amount,
        })
    }
}
