//! One node's consensus, driven from outside.
//!
//! Phases:
//! - Probing: a validator that just started asks the others what they
//!   last saw of it and catches up. It signs nothing.
//! - Waiting: the next height is known but there is nothing to decide:
//!   no transactions and no heartbeat due.
//! - Deciding: Malachite is running for this height.
//!
//! Final blocks from peers are checked against their commit and applied
//! in every phase.

use crate::app::{App, Signer, Stored, Tip};
use crate::ctx::*;
use crate::sync::{follows, verify_run};
use crate::wal::{decode, tagged, Read, Wal, WalStore};
use crate::wire::{same_target, Here, Msg, ProbeReply, Sealed, Trace, Votes, MAX_SYNC_BLOCKS};
use arc_malachitebft_core_consensus::{
    self as mcc, Effect, Input, LivenessMsg, LocallyProposedValue, Params, ProposedValue,
    RecordKind, Resumable, Resume, SignedConsensusMsg, State, ThresholdParams,
};
use arc_malachitebft_core_types as mc;
use bhram_core::encoding::put_option;
use bhram_core::params::{HEARTBEAT_MS, MAX_BLOCK_BYTES};
use bhram_core::{
    Block, BlockHash, Commit, CommitSig, Decode, Encode, GenesisHash, OwnerCommit, Reader,
    SigPurpose, Vote, VoteKind,
};
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_ledger::{Parent, RecordBody, ValidatorSet};
use mc::{LinearTimeouts, NilOrVal, Round, Timeout, TimeoutKind, Validity, ValueOrigin, VoteType};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// Pairs of contradicting messages out of one of Malachite's evidence
/// maps, in wire form.
macro_rules! pairs {
    ($map:expr, $wire:ident) => {
        $map.iter()
            .flat_map(|(_, list)| list.iter())
            .filter_map(|(a, b)| {
                Some((
                    $wire(&a.message, &a.signature)?,
                    $wire(&b.message, &b.signature)?,
                ))
            })
            .collect::<Vec<(Vote, Vote)>>()
    };
}

/// Name the transport gives a peer. Never trusted for anything but
/// where to send an answer.
pub type PeerId = [u8; 32];

/// `mono_ms` drives timers and never goes back; `wall_ms` is the
/// computer's idea of the date, used only for block timestamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub mono_ms: u64,
    pub wall_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub timeouts: LinearTimeouts,
    /// A new block may be stamped at most this far ahead of our clock…
    pub max_ahead_ms: u64,
    /// …and at most this far behind it, growing with every round.
    pub max_behind_ms: u64,
    pub status_ms: u64,
    pub probe_ms: u64,
    /// After a start a validator listens at least this long before it
    /// signs anything new: longer than a message can be on its way.
    pub listen_ms: u64,
}
impl Default for Config {
    fn default() -> Self {
        let ms = Duration::from_millis;
        Self {
            timeouts: LinearTimeouts {
                propose: ms(2_000),
                propose_delta: ms(500),
                prevote: ms(1_000),
                prevote_delta: ms(500),
                precommit: ms(1_000),
                precommit_delta: ms(500),
                rebroadcast: ms(1_500),
                max_timeout: ms(30_000),
            },
            max_ahead_ms: 2_000,
            max_behind_ms: 10_000,
            status_ms: 1_000,
            probe_ms: 500,
            listen_ms: 5_000,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Output {
    Broadcast(Arc<Msg>),
    Send(PeerId, Arc<Msg>),
    /// A block became final and is stored.
    Final {
        height: u64,
        hash: BlockHash,
    },
}

/// The node must stop. Nothing here is recoverable by retrying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fatal {
    Storage(String),
    /// Two different blocks carry a valid commit for one height: more
    /// than a third of the validators are cheating.
    TwoFinalBlocks {
        height: u64,
    },
    Engine(String),
}
impl fmt::Display for Fatal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Fatal {}
type Res<T = ()> = Result<T, Fatal>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Probing,
    Waiting,
    Deciding { round: u32 },
}

/// Rounds `pace` may leave within `STEPS_MS`. An honest network never runs
/// that fast. Validators with more than a third of the weight can claim to
/// stand in round four billion, and following them there in one go would
/// stop this node and fill its disk.
const STEPS: u32 = 32;
/// As many `Here`s of one validator go to the log in that time: each is a
/// signature of some kilobytes. An honest one says it again if it stays.
const STEPS_MS: u64 = 10_000;

/// So many replaced `Here`s may stay in the log, or four for each validator.
const STALE_HERES: usize = 64;

type Step = (u64, u32, VoteKind);

/// A height being decided and a round in it; `None`: not even round 0.
type Place = (u64, Option<u32>);

struct Probing {
    nonce: [u8; 32],
    /// Where each validator that answered says it stands. An answer
    /// counts once we have every block it has.
    replies: BTreeMap<OwnerCommit, Place>,
    first_tip: u64,
    /// Our votes from the log at the start. Kept here because syncing a
    /// block starts a new log.
    logged: BTreeMap<Step, Option<BlockHash>>,
    /// The furthest place our own log or a vote of ours shows us at.
    own: Place,
    /// Something of ours turned up that the log does not know, or the
    /// log is damaged: this disk is certainly not the latest one.
    old_disk: bool,
    since: u64,
    /// When the chain last grew without us.
    moved: u64,
    resend_at: u64,
}

pub struct Engine<A, S, W> {
    pub app: A,
    signer: Option<S>,
    me: OwnerCommit,
    wal: Wal<W>,
    cfg: Config,
    genesis: GenesisHash,
    now: Now,
    set: Arc<ValidatorSet>,

    probing: Option<Probing>,
    probed: bool,
    /// The furthest place anybody stood at when we asked. What follows
    /// from it for our own signature: see `may_sign`.
    mute: Place,
    /// Records read at start, replayed when the height starts.
    recovered: Vec<Vec<u8>>,

    core: Option<State<Ctx>>,
    replaying: bool,
    timers: Vec<(u64, Timeout)>,
    blocks: BTreeMap<BlockHash, Arc<Sealed>>,
    logged_blocks: BTreeSet<BlockHash>,
    want_proposal: Option<Round>,
    decided: Option<Commit>,
    double_votes: Vec<(Vote, Vote)>,
    /// Every step signed at this height, with what was signed.
    signed: BTreeMap<Step, Option<BlockHash>>,
    /// Verified messages for the next height, held while waiting.
    early: Vec<Msg>,
    /// Unverified messages for the height after the one being decided.
    later: BTreeMap<OwnerCommit, Vec<Msg>>,
    proposals_seen: BTreeSet<(u32, BlockHash)>,

    /// Latest vote seen of each validator: a restarting peer asks.
    last_votes: BTreeMap<OwnerCommit, Vote>,
    /// The latest round of this height each validator signed anything in.
    traces: BTreeMap<OwnerCommit, Trace>,
    /// The latest round each validator said it does not vote in.
    silent: BTreeMap<OwnerCommit, u32>,
    /// `Here`s logged of each validator: since when, and how many.
    heres: BTreeMap<OwnerCommit, (u64, u32)>,
    /// `Here`s in the log that a later one of the same validator replaced.
    stale_heres: usize,
    round_since: u64,
    here_at: u64,
    /// When we last began to count the rounds left by `pace`, and how many.
    steps: (u64, u32),
    served: BTreeMap<PeerId, (u64, u64)>,
    status_at: u64,
    out: Vec<Output>,
}

impl<A: App, S: Signer, W: WalStore> Engine<A, S, W> {
    /// `signer` is `None` for a node that only follows. `entropy` must
    /// be fresh random bytes on every start.
    pub fn new(
        app: A,
        signer: Option<S>,
        wal: W,
        cfg: Config,
        now: Now,
        entropy: [u8; 32],
    ) -> Res<Self> {
        let genesis = app.genesis_hash();
        let tip = app.tip();
        let next = tip.height + 1;
        let set = app
            .validators_at(next)
            .ok_or(Fatal::Engine("no validators for the next height".into()))?;
        let (wal, read) = Wal::open(wal, genesis, next).map_err(io)?;
        let me = signer.as_ref().map(Signer::id).unwrap_or_default();
        let mut e = Self {
            app,
            signer,
            me,
            wal,
            cfg,
            genesis,
            now,
            set,
            probing: None,
            probed: false,
            mute: (0, None),
            recovered: Vec::new(),
            core: None,
            replaying: false,
            timers: Vec::new(),
            blocks: BTreeMap::new(),
            logged_blocks: BTreeSet::new(),
            want_proposal: None,
            decided: None,
            double_votes: Vec::new(),
            signed: BTreeMap::new(),
            early: Vec::new(),
            later: BTreeMap::new(),
            proposals_seen: BTreeSet::new(),
            last_votes: BTreeMap::new(),
            traces: BTreeMap::new(),
            silent: BTreeMap::new(),
            heres: BTreeMap::new(),
            stale_heres: 0,
            round_since: now.mono_ms,
            here_at: now.mono_ms,
            steps: (now.mono_ms, 0),
            served: BTreeMap::new(),
            status_at: now.mono_ms,
            out: Vec::new(),
        };
        // Votes may be missing from a damaged log: same case as an old
        // backup.
        let damaged = read == Read::Damaged;
        if let Read::Records(r) = read {
            e.recovered = r;
        }
        // Remember our own recorded votes and what others said.
        for rec in &e.recovered.clone() {
            if let Some((0 | 1, v)) = rec.split_first().map(|(t, b)| (*t, b)) {
                let mut r = Reader::new(v);
                if let Ok(v) = Vote::decode(&mut r) {
                    if v.validator == me {
                        e.signed.insert((v.height, v.round, v.kind), v.block);
                    }
                    e.remember(&v);
                    e.trace(Trace::Vote(v));
                }
            } else if let Some((7, h)) = rec.split_first().map(|(t, b)| (*t, b)) {
                if let Some(h) = decode::<Here>(h) {
                    e.trace(Trace::Here(h));
                }
            }
        }
        for h in tip.height.saturating_sub(1)..=tip.height {
            if let Some(c) = e.app.stored(h).and_then(|s| s.commit) {
                e.remember_commit(&c);
            }
        }
        if e.active() {
            e.start_probe(entropy, damaged);
        } else {
            e.probed = e.signer.is_none();
        }
        e.advance()?;
        Ok(e)
    }

    pub fn status(&self) -> Status {
        if self.probing.is_some() {
            Status::Probing
        } else if let Some(c) = &self.core {
            Status::Deciding {
                round: c.round().as_u32().unwrap_or(0),
            }
        } else {
            Status::Waiting
        }
    }
    /// The place up to which this node holds back its signature.
    pub fn mute(&self) -> (u64, Option<u32>) {
        self.mute
    }
    pub fn into_parts(self) -> (A, W) {
        (self.app, self.wal.into_store())
    }

    fn active(&self) -> bool {
        self.signer.is_some() && self.set.get(&self.me).is_some()
    }

    // ---- what the outside calls ----

    pub fn handle(&mut self, now: Now, from: PeerId, msg: Msg) -> Res<Vec<Output>> {
        self.now = now;
        self.on_msg(from, msg)?;
        self.advance()?;
        Ok(std::mem::take(&mut self.out))
    }

    /// Call at `next_deadline`, and whenever transactions arrive.
    pub fn tick(&mut self, now: Now) -> Res<Vec<Output>> {
        self.now = now;
        while let Some(i) = self
            .timers
            .iter()
            .enumerate()
            .filter(|(_, t)| t.0 <= now.mono_ms)
            .min_by_key(|(_, t)| t.0)
            .map(|(i, _)| i)
        {
            let (_, t) = self.timers.remove(i);
            self.feed(Input::TimeoutElapsed(t))?;
            self.finish_height()?;
        }
        if now.mono_ms >= self.status_at {
            self.status_at = now.mono_ms + self.cfg.status_ms;
            self.broadcast(Msg::Status {
                height: self.app.tip().height,
            });
        }
        let ask = self.probing.as_mut().and_then(|p| {
            (now.mono_ms >= p.resend_at).then(|| {
                p.resend_at = now.mono_ms + self.cfg.probe_ms;
                p.nonce
            })
        });
        if let Some(nonce) = ask {
            self.broadcast(Msg::Probe {
                validator: self.me,
                nonce,
            });
        }
        self.advance()?;
        Ok(std::mem::take(&mut self.out))
    }

    /// Monotonic time of the next thing to do.
    pub fn next_deadline(&self) -> u64 {
        let mut at = self.status_at;
        if self.core.is_some() {
            let rest = self.steps.0.saturating_add(STEPS_MS);
            if self.steps.1 >= STEPS && self.now.mono_ms < rest {
                at = at.min(rest);
            } else if let Some(t) = self.pace_at() {
                at = at.min(t);
            }
            if self.muted_now().is_some() {
                at = at.min(self.here_at);
            }
        }
        for (t, _) in &self.timers {
            at = at.min(*t);
        }
        if let Some(p) = &self.probing {
            at = at.min(p.resend_at);
        } else if self.core.is_none() || self.want_proposal.is_some() {
            let tip = self.app.tip().time_ms;
            let wait = if self.app.has_work() {
                MIN_BLOCK_MS
            } else {
                HEARTBEAT_MS
            };
            let left = tip.saturating_add(wait).saturating_sub(self.now.wall_ms);
            at = at.min(self.now.mono_ms.saturating_add(left.max(20)));
        }
        at
    }

    // ---- moving between phases ----

    fn advance(&mut self) -> Res {
        loop {
            self.finish_height()?;
            self.end_probe();
            if self.probing.is_some() {
                return Ok(());
            }
            if self.core.is_none() {
                if self.active() && !self.probed {
                    // Joined the set while running: same questions as
                    // after a start. The nonce only has to be new.
                    let nonce = bhram_core::hash::tagged_hash(
                        "probe-nonce",
                        &[
                            &self.me.0,
                            &self.now.mono_ms.to_le_bytes(),
                            &self.now.wall_ms.to_le_bytes(),
                        ],
                    );
                    self.start_probe(nonce, false);
                    continue;
                }
                if !self.due() {
                    return Ok(());
                }
                self.start_height()?;
                continue;
            }
            self.pace()?;
            self.try_propose()?;
            if self.decided.is_none() {
                return Ok(());
            }
        }
    }

    /// Is there a reason to decide the next height now?
    fn due(&self) -> bool {
        let tip = self.app.tip().time_ms;
        let wall = self.now.wall_ms;
        if !self.recovered.is_empty()
            || wall >= tip.saturating_add(HEARTBEAT_MS)
            || (self.app.has_work() && wall >= tip.saturating_add(MIN_BLOCK_MS))
        {
            return true;
        }
        // Others started: a real proposal, or votes by more than a third.
        let mut weight = BTreeMap::new();
        for m in &self.early {
            match m {
                Msg::Proposal(..) | Msg::Polka(_) | Msg::Round { .. } => return true,
                Msg::Vote(Vote { validator, .. }) | Msg::Here(Here { validator, .. }) => {
                    let w = self.set.get(validator).map_or(0, |m| m.weight);
                    weight.insert(*validator, u128::from(w));
                }
                _ => {}
            }
        }
        weight.values().sum::<u128>() * 3 > u128::from(self.set.total())
    }

    fn start_height(&mut self) -> Res {
        let height = Height(self.app.tip().height + 1);
        let set = Set::new(self.set.clone());
        let params = Params {
            address: Addr(self.me),
            threshold_params: ThresholdParams::default(),
            value_payload: mcc::ValuePayload::ProposalAndParts,
            enabled: self.signer.is_some(),
        };
        let ctx = Ctx {
            genesis: self.genesis,
        };
        // A fresh state machine for every height; nothing is carried
        // over by accident. Its own queue for later heights is unused.
        self.core = Some(State::new(ctx, height, set.clone(), params, 1, 1));
        self.feed(Input::StartHeight(
            height,
            set,
            None,
            mc::VoteExtensionPolicy::Disabled,
        ))?;
        self.replay()?;
        for m in std::mem::take(&mut self.early) {
            self.consensus_msg(m)?;
        }
        Ok(())
    }

    fn finish_height(&mut self) -> Res {
        let Some(commit) = self.decided.take() else {
            return Ok(());
        };
        let block = self
            .blocks
            .get(&commit.block)
            .cloned()
            .ok_or(Fatal::Engine("decided a block it does not have".into()))?;
        // Everything that led here is on disk before the block is.
        self.wal.sync().map_err(io)?;
        self.apply_final(&block.block, Some(&commit))
    }

    /// The one way forward: store, move the ledger, start clean.
    fn apply_final(&mut self, block: &Block, commit: Option<&Commit>) -> Res {
        if let Some(c) = &mut self.core {
            let mut found = pairs!(c.driver.take_vote_evidence(), ballot_to_vote);
            found.extend(pairs!(c.driver.take_proposal_evidence(), proposal_to_vote));
            self.collect_evidence(found);
        }
        self.app.commit(block, commit).map_err(Fatal::Storage)?;
        let tip = self.app.tip();
        self.wal.reset(tip.height + 1).map_err(io)?;
        let set = self
            .app
            .validators_at(tip.height + 1)
            .ok_or(Fatal::Engine("no validators for the next height".into()))?;
        // The answers came from the old set. While we are still near the
        // place they spoke of, the new one has to be asked as well.
        let same = |a: &ValidatorSet, b: &ValidatorSet| {
            let row = |s: &ValidatorSet| -> Vec<_> {
                s.members().iter().map(|m| (m.id, m.weight)).collect()
            };
            row(a) == row(b)
        };
        if tip.height < self.mute.0.saturating_add(3) && !same(&set, &self.set) {
            self.probed = self.signer.is_none();
        }
        self.set = set;
        if let Some(c) = commit {
            self.remember_commit(c);
        }
        self.core = None;
        self.timers.clear();
        self.blocks.clear();
        self.logged_blocks.clear();
        self.signed.clear();
        self.early.clear();
        self.recovered.clear();
        self.proposals_seen.clear();
        self.traces.clear();
        self.silent.clear();
        self.stale_heres = 0;
        // Not started anew at every height, or fast blocks would undo it.
        self.heres.retain(|w, _| self.set.get(w).is_some());
        if let Some(p) = &mut self.probing {
            p.moved = self.now.mono_ms;
        }
        self.want_proposal = None;
        self.decided = None;
        for (a, b) in std::mem::take(&mut self.double_votes) {
            self.app.evidence(a, b);
        }
        for (_, list) in std::mem::take(&mut self.later) {
            for m in list {
                self.consensus_msg(m)?;
            }
        }
        self.out.push(Output::Final {
            height: tip.height,
            hash: tip.hash,
        });
        self.broadcast(Msg::Status { height: tip.height });
        Ok(())
    }

    // ---- starting from an unknown past ----
    //
    // A disk can be an old copy. The node cannot see that, and votes it
    // sent after the copy was made may be known to nobody who answers
    // now. So it does not ask what others remember of it, but where they
    // stand, and works out how far it can possibly have come:
    //
    // - It entered round R > 0 of a height only after a quorum had signed
    //   something in round R - 1 or later of that height (`pace`, and
    //   Tendermint's own rule), or after more than a third had in round
    //   R, and the first honest one of those needed the quorum.
    // - It entered a new height only after a quorum had signed for the
    //   height before.
    // - Everybody writes down where it signed before it signs. So among a
    //   quorum that answers there is an honest one with an intact log
    //   that knows a place at most one round, or one height, behind.
    //
    // It then signs nothing new up to one round past the furthest place
    // reported, nor in round 0 of the height after it. What is in the log
    // was signed before and may be repeated.
    //
    // A node that holds back says where it stands (`Here`). That counts
    // for moving on to the next round, never for a block, so any number
    // of nodes can start at once without stopping the network.

    fn may_sign(&self, height: u64, round: u32) -> bool {
        let (h, r) = self.mute;
        match height.checked_sub(h) {
            None => false,
            Some(0) => u64::from(round) > r.map_or(0, |r| u64::from(r) + 1),
            Some(1) => round > 0,
            Some(_) => true,
        }
    }

    fn start_probe(&mut self, nonce: [u8; 32], old_disk: bool) {
        let tip = self.app.tip().height;
        let logged = (tip + 1, self.my_round());
        // What the signer itself remembers, apart from this disk.
        let signed = self.signer.as_ref().and_then(Signer::last_signed);
        let signed: Place = signed.map_or((0, None), |(h, r)| (h, Some(r)));
        self.probing = Some(Probing {
            nonce,
            replies: BTreeMap::new(),
            first_tip: tip,
            logged: self.signed.clone(),
            own: logged.max(signed),
            old_disk: old_disk || signed > logged,
            since: self.now.mono_ms,
            moved: self.now.mono_ms,
            resend_at: self.now.mono_ms,
        });
    }

    /// The highest round of this height we signed anything in.
    fn my_round(&self) -> Option<u32> {
        self.traces.get(&self.me).map(|t| t.at().1)
    }

    fn end_probe(&mut self) {
        let Some(p) = &self.probing else { return };
        let tip = self.app.tip().height;
        let mut place = p.own.max(self.mute);
        if self.active() {
            let mut weight = 0u64;
            let mut all = true;
            for m in self.set.members() {
                let reply = p.replies.get(&m.id).filter(|r| r.0 <= tip + 1);
                if m.id == self.me || reply.is_some() {
                    weight = weight.saturating_add(m.weight);
                } else {
                    all = false;
                }
                place = place.max(reply.copied().unwrap_or_default());
            }
            let waited = self.now.mono_ms.saturating_sub(p.since);
            let still = self.now.mono_ms.saturating_sub(p.moved);
            // Whoever is missing may know more. So we wait for everybody,
            // or until the others have left that place behind without us.
            // Only if the chain stands still, perhaps for want of our
            // vote, does a quorum's answer do; never if we know that this
            // disk is an old one.
            let enough = all
                || tip >= place.0.saturating_add(2)
                || (!p.old_disk && still >= 4 * self.cfg.listen_ms);
            if weight < self.set.quorum() || waited < self.cfg.listen_ms || !enough {
                return;
            }
        }
        self.mute = place;
        self.probing = None;
        self.probed = true;
    }

    /// A vote of ours turned up. Do we remember it?
    fn own_vote_seen(&mut self, v: &Vote) {
        self.own_step_seen(v.height, v.round, v.kind, v.block);
    }
    fn own_step_seen(&mut self, height: u64, round: u32, kind: VoteKind, block: Option<BlockHash>) {
        let Some(p) = &mut self.probing else { return };
        let known = height <= p.first_tip
            || p.logged
                .get(&(height, round, kind))
                .is_some_and(|b| *b == block);
        if !known {
            p.old_disk = true;
            p.own = p.own.max((height, Some(round)));
        }
    }

    // ---- where everybody stands ----

    fn trace(&mut self, t: Trace) {
        let (height, round) = t.at();
        if height != self.app.tip().height + 1 {
            return;
        }
        if let Trace::Here(h) = &t {
            let r = self.silent.entry(h.validator).or_insert(round);
            *r = round.max(*r);
        }
        if self.traces.get(&t.who()).is_none_or(|o| o.at().1 < round) {
            self.traces.insert(t.who(), t);
        }
    }
    fn weight_of<'a>(&self, who: impl Iterator<Item = &'a OwnerCommit>) -> u64 {
        who.filter_map(|w| self.set.get(w)).map(|m| m.weight).sum()
    }
    /// Weight that signed something in this round or later.
    fn standing(&self, round: u32) -> u64 {
        let there = self.traces.iter().filter(|(_, t)| t.at().1 >= round);
        self.weight_of(there.map(|(w, _)| w))
    }
    /// Is that enough for someone to be in `round`?
    fn justified<'a>(&self, round: u32, by: impl Iterator<Item = &'a Trace> + Clone) -> bool {
        let Some(before) = round.checked_sub(1) else {
            return true;
        };
        let sum = |from: u32| {
            let who: BTreeSet<OwnerCommit> = by
                .clone()
                .filter(|t| t.at().1 >= from)
                .map(Trace::who)
                .collect();
            self.weight_of(who.iter())
        };
        sum(before) >= self.set.quorum()
            || u128::from(sum(round)) * 3 > u128::from(self.set.total())
    }
    fn proof_of(&self, round: Option<u32>) -> Vec<Trace> {
        let from = round.unwrap_or(0).saturating_sub(1);
        self.traces
            .values()
            .filter(|t| round.is_some_and(|r| r > 0) && t.at().1 >= from)
            .cloned()
            .collect()
    }
    fn genuine_trace(&self, t: &Trace) -> bool {
        match t {
            Trace::Vote(v) => self.set.verify_vote(&self.genesis, v).is_ok(),
            Trace::Here(h) => self.set.get(&h.validator).is_some_and(|m| {
                let d = Here::digest(&self.genesis, h.height, h.round);
                m.keys.verify(SigPurpose::Handshake, &d, &h.sig).is_ok()
            }),
        }
    }

    fn round_now(&self) -> Option<u32> {
        self.core.as_ref()?.round().as_u32()
    }
    /// The present round, if we may not sign in it.
    fn muted_now(&self) -> Option<u32> {
        let r = self.round_now()?;
        let next = self.app.tip().height + 1;
        (self.active() && !self.may_sign(next, r)).then_some(r)
    }
    /// When to give up on the present round, if a quorum stands in it.
    fn pace_at(&self) -> Option<u64> {
        let r = self.round_now()?;
        if self.standing(r) < self.set.quorum() {
            return None;
        }
        let silent = self.silent.iter().filter(|(_, at)| **at >= r);
        let silent = self.weight_of(silent.map(|(w, _)| w));
        if silent > self.set.total().saturating_sub(self.set.quorum()) {
            // Nothing can be decided here any more.
            return Some(self.now.mono_ms);
        }
        let at = round(r);
        let t = &self.cfg.timeouts;
        let long = [
            Timeout::propose(at),
            Timeout::prevote(at),
            Timeout::precommit(at),
        ]
        .map(|x| t.duration_for(x).as_millis() as u64)
        .iter()
        .sum::<u64>();
        Some(self.round_since.saturating_add(long))
    }

    /// Say where we stand while we may not vote, and move on to the next
    /// round when a quorum stands in this one but does not vote. That a
    /// round may be left early is safe: what Tendermint's safety needs
    /// are the locks and one vote per step, not how rounds begin.
    fn pace(&mut self) -> Res {
        loop {
            if self.replaying || self.decided.is_some() {
                return Ok(());
            }
            let Some(r) = self.round_now() else {
                return Ok(());
            };
            if self.muted_now().is_some()
                && (self.now.mono_ms >= self.here_at || self.silent.get(&self.me) < Some(&r))
            {
                self.here_at = self
                    .now
                    .mono_ms
                    .saturating_add(self.cfg.timeouts.rebroadcast.as_millis() as u64);
                self.say_here(r)?;
            }
            let ahead = self
                .traces
                .values()
                .map(|t| t.at().1)
                .filter(|x| *x > r)
                .any(|x| u128::from(self.standing(x)) * 3 > u128::from(self.set.total()));
            let late = self.pace_at().is_some_and(|t| self.now.mono_ms >= t);
            if !ahead && !late {
                return Ok(());
            }
            if self.now.mono_ms >= self.steps.0.saturating_add(STEPS_MS) {
                self.steps = (self.now.mono_ms, 0);
            }
            if self.steps.1 >= STEPS {
                return Ok(());
            }
            self.steps.1 += 1;
            // What justifies the step is on disk before we take it.
            self.wal.sync().map_err(io)?;
            self.feed(Input::TimeoutElapsed(Timeout::precommit(round(r))))?;
            if self.round_now() == Some(r) {
                return Ok(());
            }
        }
    }

    fn say_here(&mut self, round: u32) -> Res {
        let height = self.app.tip().height + 1;
        let digest = Here::digest(&self.genesis, height, round);
        let Some(sig) = self.signer.as_mut().and_then(|s| s.sign_probe(&digest)) else {
            return Ok(());
        };
        let h = Here {
            height,
            round,
            validator: self.me,
            sig,
        };
        if self.silent.get(&self.me) < Some(&round) {
            self.log_here(&h)?;
        }
        self.trace(Trace::Here(h.clone()));
        self.wal.sync().map_err(io)?;
        self.broadcast(Msg::Here(h));
        Ok(())
    }

    fn on_here(&mut self, h: Here) -> Res {
        let known = self.silent.get(&h.validator) >= Some(&h.round);
        let now = self.now.mono_ms;
        let (since, n) = self
            .heres
            .get(&h.validator)
            .copied()
            .filter(|(since, _)| now < since.saturating_add(STEPS_MS))
            .unwrap_or((now, 0));
        if known
            || n >= STEPS
            || h.validator == self.me
            || !self.genuine_trace(&Trace::Here(h.clone()))
        {
            return Ok(());
        }
        self.heres.insert(h.validator, (since, n + 1));
        self.log_here(&h)?;
        self.trace(Trace::Here(h));
        Ok(())
    }

    /// Only the furthest `Here` of each validator says anything. Earlier
    /// ones leave the log again, or a stop of hours would fill the disk.
    /// Not one by one: every time costs writing the whole log.
    fn log_here(&mut self, h: &Here) -> Res {
        self.wal.append(&tagged(7, h)).map_err(io)?;
        if !self.silent.contains_key(&h.validator) {
            return Ok(());
        }
        self.stale_heres += 1;
        if self.stale_heres < STALE_HERES.max(4 * self.set.members().len()) {
            return Ok(());
        }
        let mut last = self.silent.clone();
        last.insert(h.validator, h.round);
        self.stale_heres = 0;
        let keep = |rec: &[u8]| match rec.split_first() {
            Some((7, b)) => {
                decode::<Here>(b).is_none_or(|h| last.get(&h.validator).is_none_or(|r| h.round >= *r))
            }
            _ => true,
        };
        self.wal.compact(keep).map_err(io)
    }

    fn remember(&mut self, v: &Vote) {
        let newer = self
            .last_votes
            .get(&v.validator)
            .is_none_or(|o| (o.height, o.round, o.kind) < (v.height, v.round, v.kind));
        if newer {
            self.last_votes.insert(v.validator, v.clone());
        }
    }
    fn remember_commit(&mut self, c: &Commit) {
        for s in &c.sigs {
            self.remember(&Vote {
                kind: VoteKind::Precommit,
                height: c.height,
                round: c.round,
                block: Some(c.block),
                pol_round: None,
                validator: s.validator,
                sig: s.sig.clone(),
            });
        }
    }

    // ---- messages ----

    fn on_msg(&mut self, from: PeerId, msg: Msg) -> Res {
        let tip = self.app.tip();
        match msg {
            Msg::Status { height } if height < tip.height => self.serve(from, height, tip),
            Msg::Status { height } => {
                if height > tip.height {
                    self.send(from, Msg::Status { height: tip.height });
                }
            }
            Msg::Blocks {
                tip: theirs,
                blocks,
            } => {
                let before = tip.height;
                // The list is short and the message bounded (`wire.rs`),
                // so what is collected here is too.
                let mut run = Vec::new();
                for b in blocks {
                    let c = b.commit.clone();
                    run.push(b);
                    if let Some(c) = c {
                        self.on_final_run(std::mem::take(&mut run), &c)?;
                    }
                }
                let now = self.app.tip().height;
                if now > before && now < theirs {
                    self.send(from, Msg::Status { height: now });
                }
            }
            Msg::Probe { validator, nonce } => {
                if self.set.get(&validator).is_none() || validator == self.me {
                    return Ok(());
                }
                let seen = self.last_votes.get(&validator).cloned();
                let round = self.my_round();
                let g = &self.genesis;
                let digest = ProbeReply::digest(g, &nonce, &validator, tip.height, round, &seen);
                let signed = self
                    .active()
                    .then(|| self.signer.as_mut()?.sign_probe(&digest));
                if let Some(sig) = signed.flatten() {
                    let reply = ProbeReply {
                        nonce,
                        from: self.me,
                        height: tip.height,
                        round,
                        seen,
                        sig,
                        proof: self.proof_of(round),
                    };
                    self.send(from, Msg::ProbeReply(reply));
                } else if let Some(v) = seen {
                    // No voice of our own, but its own vote speaks for
                    // itself.
                    self.send(from, Msg::Yours(v));
                }
            }
            Msg::ProbeReply(r) => self.on_probe_reply(r),
            Msg::Yours(v) | Msg::Vote(v) if v.validator == self.me => {
                if self.probing.is_some() && self.set.verify_vote(&self.genesis, &v).is_ok() {
                    self.own_vote_seen(&v);
                }
            }
            other => self.consensus_msg(other)?,
        }
        Ok(())
    }

    fn on_probe_reply(&mut self, r: ProbeReply) {
        if self.probing.as_ref().is_none_or(|p| p.nonce != r.nonce) {
            return;
        }
        let Some(m) = self.set.get(&r.from) else {
            return;
        };
        // Who is ahead of us sends its blocks first and answers again.
        let tip = self.app.tip().height;
        if r.height > tip {
            return;
        }
        let digest = ProbeReply::digest(
            &self.genesis,
            &r.nonce,
            &self.me,
            r.height,
            r.round,
            &r.seen,
        );
        if m.keys
            .verify(SigPurpose::Handshake, &digest, &r.sig)
            .is_err()
        {
            return;
        }
        if let Some(v) = &r.seen {
            // Only our own signature counts; nobody can frame us.
            let ours = self.set.get(&self.me).map(|m| m.keys.clone());
            if v.validator == self.me && ours.is_some_and(|k| v.verify(&self.genesis, &k).is_ok()) {
                self.own_vote_seen(v);
            }
        }
        // A round only counts with proof, or one liar could silence us at
        // this height for good. For a height already behind us the round
        // makes no difference.
        if r.height == tip {
            let fits = |t: &Trace| t.at().0 == tip + 1 && self.genuine_trace(t);
            // Whose answer counts already is not checked again: a proof is a
            // hundred signatures. What it saw of us was looked at above.
            let counted = self.probing.as_ref().is_some_and(|p| p.replies.contains_key(&r.from));
            if counted {
                return;
            }
            if r.round.is_some_and(|x| x > 0) {
                let mut who = BTreeSet::new();
                let once = r.proof.iter().all(|t| who.insert(t.who()));
                let round = r.round.unwrap_or(0);
                if !once || !self.justified(round, r.proof.iter()) || !r.proof.iter().all(fits) {
                    return;
                }
            }
        }
        if let Some(p) = &mut self.probing {
            // The first answer is enough: it was given after we had
            // stopped. Later ones only show how the others move on.
            p.replies.entry(r.from).or_insert((r.height + 1, r.round));
        }
    }

    fn serve(&mut self, to: PeerId, have: u64, tip: Tip) {
        let now = self.now.mono_ms;
        if self
            .served
            .get(&to)
            .is_some_and(|(h, at)| *h == have && now < at + 400)
        {
            return;
        }
        if self.served.len() > 1_000 {
            self.served.clear();
        }
        self.served.insert(to, (have, now));
        let mut size = 0;
        let mut blocks = Vec::new();
        for h in have + 1..=tip.height {
            let Some(b) = self.app.stored(h) else {
                break;
            };
            size += b.to_bytes().len();
            if !blocks.is_empty() && (size > MAX_BLOCK_BYTES || blocks.len() >= MAX_SYNC_BLOCKS) {
                break;
            }
            blocks.push(b);
        }
        // What nothing here proves is of no use to the other side.
        while blocks.last().is_some_and(|b| b.commit.is_none()) {
            blocks.pop();
        }
        if !blocks.is_empty() {
            self.send(
                to,
                Msg::Blocks {
                    tip: tip.height,
                    blocks,
                },
            );
        }
    }

    /// Blocks somebody claims are final. Believed only for the commit of
    /// the last one, and all or none of them.
    fn on_final_run(&mut self, mut run: Vec<Stored>, c: &Commit) -> Res {
        let tip = self.app.tip();
        if c.height == tip.height && c.block != tip.hash {
            let set = self.app.validators_at(tip.height);
            if set.is_some_and(|s| s.verify_commit(&self.genesis, c).is_ok()) {
                return Err(Fatal::TwoFinalBlocks { height: tip.height });
            }
        }
        // Another peer, or our own vote, may have brought the first ones.
        run.retain(|b| b.block.header.height > tip.height);
        let headers: Vec<_> = run.iter().map(|b| b.block.header.clone()).collect();
        let Some(first) = headers.first() else {
            return Ok(());
        };
        if first.height != tip.height + 1
            || verify_run(&self.genesis, &self.set, c, &headers).is_err()
        {
            return Ok(());
        }
        if !follows(first, tip.height, tip.hash) {
            return Err(Fatal::TwoFinalBlocks { height: tip.height });
        }
        // Our own signatures among them, those named inside the run too.
        let me = self.me;
        let named = run.iter().filter_map(|b| b.block.parent_commit.as_ref());
        let own: Vec<_> = named
            .filter(|p| p.signers.contains(&me))
            .map(|p| (p.height, p.round, p.block))
            .chain(
                c.sigs
                    .iter()
                    .filter(|s| s.validator == me)
                    .map(|_| (c.height, c.round, c.block)),
            )
            .collect();
        for (height, round, block) in own {
            self.own_step_seen(height, round, VoteKind::Precommit, Some(block));
        }
        for Stored { block: b, body, .. } in &run {
            let h = b.header.height;
            // Going on from the block before may have decided this one.
            if h <= self.app.tip().height {
                continue;
            }
            if !self.app.check(b, Parent::Proven, body.clone()) {
                // Final for the others, impossible for us: our rules or
                // our state differ. Continuing would mean guessing.
                return Err(Fatal::Engine(format!(
                    "final block {h} does not apply here"
                )));
            }
            self.apply_final(b, (h == c.height).then_some(c))?;
        }
        Ok(())
    }

    /// Height of a consensus message and who must have made it.
    fn about(m: &Msg) -> Option<(u64, OwnerCommit)> {
        match m {
            Msg::Proposal(v, _) | Msg::Vote(v) => Some((v.height, v.validator)),
            Msg::Here(h) => Some((h.height, h.validator)),
            Msg::Polka(v) | Msg::Round { votes: v, .. } => {
                v.0.first().map(|v| (v.height, v.validator))
            }
            _ => None,
        }
    }

    /// Rounds nobody can have reached. The engine counts on from a round it
    /// is told of by enough votes, and must not come to the end of the
    /// numbers.
    fn too_far(m: &Msg) -> bool {
        const MOST: u32 = 1 << 30;
        match m {
            Msg::Proposal(v, _) | Msg::Vote(v) => v.round >= MOST,
            Msg::Here(h) => h.round >= MOST,
            Msg::Polka(v) | Msg::Round { votes: v, .. } => v.0.iter().any(|v| v.round >= MOST),
            _ => false,
        }
    }

    fn consensus_msg(&mut self, m: Msg) -> Res {
        let Some((height, who)) = Self::about(&m) else {
            return Ok(());
        };
        let next = self.app.tip().height + 1;
        if height < next || Self::too_far(&m) {
            return Ok(());
        }
        if height > next {
            // One height ahead is normal: a peer finished first. Further
            // ahead, block sync brings us there.
            if height == next + 1 && self.set.get(&who).is_some() {
                let limit = if matches!(m, Msg::Proposal(..)) { 1 } else { 6 };
                let list = self.later.entry(who).or_default();
                let same = |x: &Msg| std::mem::discriminant(x) == std::mem::discriminant(&m);
                if list.iter().filter(|x| same(x)).count() < limit && !list.contains(&m) {
                    list.push(m);
                }
            }
            return Ok(());
        }
        if self.core.is_none() {
            if self.early.len() < 4 * self.set.members().len() + 8
                && !self.early.contains(&m)
                && self.genuine(&m)
            {
                self.early.push(m);
            }
            return Ok(());
        }
        match m {
            Msg::Proposal(v, b) => self.on_proposal(v, b),
            Msg::Vote(v) => match vote_to_ballot(&v) {
                Some(b) => self.feed(Input::Vote(b)),
                None => Ok(()),
            },
            Msg::Here(h) => self.on_here(h),
            Msg::Polka(v) => {
                let Some((h, r, block)) = same_target(&v.0) else {
                    return Ok(());
                };
                let sigs = v.0.iter().filter(|v| v.kind == VoteKind::Prevote);
                self.feed(Input::PolkaCertificate(mc::PolkaCertificate {
                    height: Height(h),
                    round: round(r),
                    value_id: block,
                    polka_signatures: sigs
                        .map(|v| mc::PolkaSignature::new(Addr(v.validator), Sig(v.sig.clone())))
                        .collect(),
                }))
            }
            Msg::Round { precommits, votes } => {
                let Some(first) = votes.0.first() else {
                    return Ok(());
                };
                let at = (first.height, first.round);
                let ballots: Vec<_> = votes
                    .0
                    .iter()
                    .filter(|v| (v.height, v.round) == at)
                    .filter_map(vote_to_ballot)
                    .collect();
                let kind = if precommits {
                    mc::RoundCertificateType::Precommit
                } else {
                    mc::RoundCertificateType::Skip
                };
                // One by one first, so each vote is in our log: we may
                // have to show later why we were in the next round.
                for b in &ballots {
                    self.feed(Input::Vote(b.clone()))?;
                }
                self.feed(Input::RoundCertificate(
                    mc::RoundCertificate::new_from_votes(Height(at.0), round(at.1), kind, ballots),
                ))
            }
            _ => Ok(()),
        }
    }

    /// Signature check for messages kept while waiting.
    fn genuine(&self, m: &Msg) -> bool {
        let ok = |v: &Vote| self.set.verify_vote(&self.genesis, v).is_ok();
        match m {
            Msg::Proposal(v, _) => {
                self.set.proposer(&self.genesis, v.height, v.round).id == v.validator && ok(v)
            }
            Msg::Vote(v) => ok(v),
            Msg::Here(h) => self.genuine_trace(&Trace::Here(h.clone())),
            Msg::Polka(v) | Msg::Round { votes: v, .. } => {
                let mut who = BTreeSet::new();
                let weight: u128 =
                    v.0.iter()
                        .filter(|v| who.insert(v.validator))
                        .filter_map(|v| self.set.get(&v.validator))
                        .map(|m| u128::from(m.weight))
                        .sum();
                weight * 3 > u128::from(self.set.total()) && v.0.iter().all(ok)
            }
            _ => false,
        }
    }

    fn on_proposal(&mut self, v: Vote, block: Arc<Sealed>) -> Res {
        let id = block.hash();
        let round = v.round;
        let now = self.core.as_ref().map_or(Round::Nil, |c| c.round());
        if self.proposals_seen.contains(&(round, id))
            || i64::from(round) > now.as_i64() + 10
            // Two per round are enough to prove cheating.
            || self.proposals_seen.iter().filter(|(r, _)| *r == round).count() >= 2
            || v.block != Some(id)
            // Decoding refuses such a block too; a caller that skips it
            // must not get a block into the log that cannot be read back.
            || block.block.check_shape().is_err()
            || !block.fits()
            || !self.genuine(&Msg::Proposal(v.clone(), block.clone()))
        {
            return Ok(());
        }
        self.proposals_seen.insert((round, id));
        let fresh = v.pol_round.is_none();
        let body = &block.block;
        let valid = self.app.check(body, Parent::Signed(block.sigs.as_ref()), None)
            && (!fresh || (body.header.proposer == v.validator && self.timely(body, round)));
        self.blocks.insert(id, block.clone());
        let Some(p) = vote_to_proposal(&v, block.clone()) else {
            return Ok(());
        };
        self.feed(Input::Proposal(p))?;
        self.feed(Input::ProposedValue(
            ProposedValue {
                height: Height(v.height),
                round: crate::ctx::round(round),
                valid_round: opt_round(v.pol_round),
                proposer: Addr(v.validator),
                value: Value::new(block),
                validity: Validity::from_bool(valid),
            },
            ValueOrigin::Consensus,
        ))
    }

    /// The timestamp rule for a new block. A block proposed again was
    /// already found timely by a quorum and is not asked again.
    fn timely(&self, b: &Block, round: u32) -> bool {
        let (t, wall) = (b.header.time_ms, self.now.wall_ms);
        let behind = self
            .cfg
            .max_behind_ms
            .saturating_mul(u64::from(round).saturating_add(1));
        t <= wall.saturating_add(self.cfg.max_ahead_ms) && t.saturating_add(behind) >= wall
    }

    fn try_propose(&mut self) -> Res {
        let Some(r) = self.want_proposal else {
            return Ok(());
        };
        let current = self.core.as_ref().map(|c| (c.height(), c.round()));
        let Some((height, now)) = current else {
            return Ok(());
        };
        if now != r {
            self.want_proposal = None;
            return Ok(());
        }
        let tip = self.app.tip();
        let earliest = tip.time_ms.saturating_add(MIN_BLOCK_MS);
        let mine = r.as_u32().is_some_and(|r| self.may_sign(height.0, r));
        if !mine {
            self.want_proposal = None;
            return Ok(());
        }
        // Never sign a timestamp our own rule would call untimely.
        if earliest > self.now.wall_ms.saturating_add(self.cfg.max_ahead_ms) {
            return Ok(());
        }
        let time = self.now.wall_ms.max(earliest);
        let reveal = self
            .app
            .leader_chain(&self.me)
            .and_then(|c| self.signer.as_mut()?.reveal(&c, height.0));
        let Some(reveal) = reveal else {
            // No element, no proposal: the next leader's turn.
            self.want_proposal = None;
            return Ok(());
        };
        let built = self.app.propose(self.me, reveal, time);
        let Some(block) = built.map_err(Fatal::Engine)? else {
            return Ok(());
        };
        self.want_proposal = None;
        let parent = Parent::Signed(block.sigs.as_ref());
        if !self.app.check(&block.block, parent, None) {
            return Err(Fatal::Engine("built a block that does not apply".into()));
        }
        let block = Arc::new(block);
        self.blocks.insert(block.hash(), block.clone());
        self.feed(Input::Propose(LocallyProposedValue::new(
            height,
            r,
            Value::new(block),
        )))
    }

    // ---- Malachite ----

    fn feed(&mut self, input: Input<Ctx>) -> Res {
        let Some(mut core) = self.core.take() else {
            return Ok(());
        };
        let mut failed: Option<Fatal> = None;
        let result: Result<(), mcc::Error<Ctx>> = mcc::process!(
            input: input,
            state: &mut core,
            metrics: &(),
            with: effect => self.effect(effect, &mut failed)
        );
        self.core = Some(core);
        if let Some(f) = failed {
            return Err(f);
        }
        match result {
            Ok(()) => Ok(()),
            Err(e @ (mcc::Error::ReplayDivergence(..) | mcc::Error::WalCorrupted(_))) => {
                Err(Fatal::Engine(e.to_string()))
            }
            Err(e) => Err(Fatal::Engine(format!("state machine: {e}"))),
        }
    }

    fn effect(
        &mut self,
        e: Effect<Ctx>,
        failed: &mut Option<Fatal>,
    ) -> Result<Resume<Ctx>, fmt::Error> {
        let mut check = |r: std::io::Result<()>| {
            if let Err(e) = r {
                *failed = Some(io(e));
            }
        };
        Ok(match e {
            Effect::CancelAllTimeouts(r) => {
                self.timers.clear();
                r.resume_with(())
            }
            Effect::CancelTimeout(t, r) => {
                self.timers.retain(|(_, x)| *x != t);
                r.resume_with(())
            }
            Effect::ScheduleTimeout(t, r) => {
                self.timers.retain(|(_, x)| *x != t);
                let d = self.cfg.timeouts.duration_for(t).as_millis() as u64;
                self.timers.push((self.now.mono_ms.saturating_add(d), t));
                r.resume_with(())
            }
            Effect::StartRound(_, _, _, _, _, r) => {
                self.want_proposal = None;
                self.round_since = self.now.mono_ms;
                check(self.wal.sync());
                r.resume_with(())
            }
            // Nothing leaves before the log that explains it is on disk.
            Effect::PublishConsensusMsg(m, r) => {
                check(self.wal.sync());
                if failed.is_none() {
                    self.publish(m);
                }
                r.resume_with(())
            }
            Effect::PublishLivenessMsg(m, r) => {
                check(self.wal.sync());
                match m {
                    _ if failed.is_some() => {}
                    LivenessMsg::Vote(v) => self.publish(SignedConsensusMsg::Vote(v)),
                    LivenessMsg::PolkaCertificate(c) => {
                        let ctx = Ctx {
                            genesis: self.genesis,
                        };
                        let votes = c
                            .votes(&ctx)
                            .filter_map(|v| ballot_to_vote(&v.message, &v.signature));
                        let votes = Votes(votes.collect());
                        self.broadcast(Msg::Polka(votes));
                    }
                    LivenessMsg::SkipRoundCertificate(c) => self.publish_round(&c),
                }
                r.resume_with(())
            }
            Effect::RepublishVote(v, r) => {
                check(self.wal.sync());
                if failed.is_none() {
                    self.publish(SignedConsensusMsg::Vote(v));
                }
                r.resume_with(())
            }
            Effect::RepublishRoundCertificate(c, r) => {
                check(self.wal.sync());
                if failed.is_none() {
                    self.publish_round(&c);
                }
                r.resume_with(())
            }
            Effect::GetValue(_, round, _, r) => {
                self.want_proposal = Some(round);
                r.resume_with(())
            }
            // Our proposal message already carries the whole block.
            Effect::RestreamProposal(.., r) => r.resume_with(()),
            // Sync goes through `on_final_block`, never through here.
            Effect::CertVerifiedSyncValue(_, _, r) => r.resume_with(()),
            Effect::CertRejectedSyncValue(_, _, _, r) => r.resume_with(()),
            Effect::Decide(c, _, r) => {
                let mut sigs: Vec<CommitSig> = c
                    .commit_signatures
                    .into_iter()
                    .map(|s| CommitSig {
                        validator: s.address.0,
                        sig: s.signature.0,
                    })
                    .collect();
                sigs.sort_by_key(|s| s.validator);
                self.decided = Some(Commit {
                    height: c.height.0,
                    round: c.round.as_u32().unwrap_or(0),
                    block: c.value_id,
                    sigs,
                });
                r.resume_with(())
            }
            Effect::Finalize(_, _, ev, r) => {
                self.collect_evidence(pairs!(ev.votes, ballot_to_vote));
                self.collect_evidence(pairs!(ev.proposals, proposal_to_vote));
                r.resume_with(())
            }
            Effect::SignVote(b, r) => {
                let kind = match b.kind {
                    VoteType::Prevote => VoteKind::Prevote,
                    VoteType::Precommit => VoteKind::Precommit,
                };
                let block = match b.value {
                    NilOrVal::Nil => None,
                    NilOrVal::Val(v) => Some(v),
                };
                let v = self.sign(kind, b.height.0, b.round, block, Round::Nil);
                r.resume_with(v.map(|v| mc::SignedMessage::new(b, Sig(v.sig))))
            }
            Effect::SignProposal(p, r) => {
                let v = self.sign(
                    VoteKind::Proposal,
                    p.height.0,
                    p.round,
                    Some(p.value.id),
                    p.pol_round,
                );
                r.resume_with(v.map(|v| mc::SignedMessage::new(p, Sig(v.sig))))
            }
            Effect::VerifySignature(m, key, r) => {
                let v = match &m.message {
                    mcc::ConsensusMsg::Vote(b) => ballot_to_vote(b, &m.signature),
                    mcc::ConsensusMsg::Proposal(p) => proposal_to_vote(p, &m.signature),
                };
                let ok = v.filter(|v| v.verify(&self.genesis, &key.0).is_ok());
                if let Some(v) = &ok {
                    self.remember(v);
                    self.trace(Trace::Vote(v.clone()));
                }
                r.resume_with(ok.is_some())
            }
            Effect::VerifyCommitCertificate(c, set, t, r) => {
                let ctx = Ctx {
                    genesis: self.genesis,
                };
                let votes: Vec<_> = c.votes(&ctx).collect();
                r.resume_with(self.quorum_of(&votes, &set, &t.quorum))
            }
            Effect::VerifyExtendedCommitCertificate(_, _, _, _, r) => {
                r.resume_with(Err(mc::CertificateError::VerificationError(None)))
            }
            Effect::VerifyPolkaCertificate(c, set, t, r) => {
                let ctx = Ctx {
                    genesis: self.genesis,
                };
                let votes: Vec<_> = c.votes(&ctx).collect();
                r.resume_with(self.quorum_of(&votes, &set, &t.quorum))
            }
            Effect::VerifyRoundCertificate(c, set, t, r) => {
                let ctx = Ctx {
                    genesis: self.genesis,
                };
                let votes: Vec<_> = c.votes(&ctx).collect();
                let precommits = c.cert_type == mc::RoundCertificateType::Precommit;
                let wrong = votes
                    .iter()
                    .find(|v| precommits && v.message.kind == VoteType::Prevote);
                let need = if precommits { &t.quorum } else { &t.honest };
                r.resume_with(match wrong {
                    Some(v) => Err(mc::CertificateError::InvalidVoteType(v.message.from)),
                    None => self.quorum_of(&votes, &set, need),
                })
            }
            Effect::WalAppend(_, input, r) => {
                if !self.replaying {
                    for rec in self.records(&input) {
                        check(self.wal.append(&rec));
                    }
                }
                r.resume_with(())
            }
            Effect::ExtendVote(.., r) => r.resume_with(None),
            Effect::VerifyVoteExtension(.., r) => {
                r.resume_with(Err(mcc::VoteExtensionError::InvalidVoteExtension))
            }
        })
    }

    /// Distinct members, genuine signatures, enough weight.
    // The error type is Malachite's.
    #[allow(clippy::result_large_err)]
    fn quorum_of(
        &self,
        votes: &[mc::SignedVote<Ctx>],
        set: &Set,
        need: &mc::ThresholdParam,
    ) -> Result<(), mc::CertificateError<Ctx>> {
        let mut seen = BTreeSet::new();
        let mut weight = 0u64;
        for v in votes {
            let who = v.message.from;
            if !seen.insert(who) {
                return Err(mc::CertificateError::DuplicateVote(who));
            }
            let m = set
                .inner
                .get(&who.0)
                .ok_or(mc::CertificateError::UnknownValidator(who))?;
            weight = weight.saturating_add(m.weight);
        }
        // Weight first: junk costs no signature work.
        if !need.is_met(weight, set.inner.total()) {
            return Err(mc::CertificateError::NotEnoughVotingPower {
                signed: weight,
                total: set.inner.total(),
                expected: need.min_expected(set.inner.total()),
            });
        }
        let genuine = votes.iter().all(|v| {
            ballot_to_vote(&v.message, &v.signature)
                .is_some_and(|v| set.inner.verify_vote(&self.genesis, &v).is_ok())
        });
        if genuine {
            Ok(())
        } else {
            Err(mc::CertificateError::VerificationError(None))
        }
    }

    /// The last guard before a key is used. Malachite already never asks
    /// for two different votes of one step; this makes sure of it even
    /// if that were wrong, and enforces silence after a restore.
    fn sign(
        &mut self,
        kind: VoteKind,
        height: u64,
        round: Round,
        block: Option<BlockHash>,
        pol: Round,
    ) -> Option<Vote> {
        if self.probing.is_some() || !self.probed {
            return None;
        }
        let round = round.as_u32()?;
        let step = (height, round, kind);
        match self.signed.get(&step) {
            Some(b) if *b != block => return None,
            None if !self.may_sign(height, round) => return None,
            _ => {}
        }
        let pol = pol.as_u32();
        if !self.signer.as_mut()?.will_sign(height, round) {
            return None;
        }
        let v = self
            .signer
            .as_mut()?
            .sign_vote(&self.genesis, kind, height, round, block, pol)?;
        self.signed.insert(step, block);
        self.remember(&v);
        self.trace(Trace::Vote(v.clone()));
        Some(v)
    }

    fn collect_evidence(&mut self, found: Vec<(Vote, Vote)>) {
        for (a, b) in found {
            if a.block != b.block && self.double_votes.len() < 100 {
                self.double_votes.push((a, b));
            }
        }
    }

    // ---- the log ----
    //
    // 0 proposal: vote, block hash      1 vote
    // 2 timeout: kind, round            3 abstained: kind, round
    // 4 proposed value: block hash, round, valid round, proposer, valid
    // 5 polka: votes                    6 block bytes, before first use
    // 7 somebody's `Here`

    fn records(&mut self, i: &Input<Ctx>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut block = |out: &mut Vec<Vec<u8>>, v: &Value| {
            if self.logged_blocks.insert(v.id) {
                out.push(tagged(6, &*v.block));
            }
        };
        match i {
            Input::Proposal(p) => {
                if let Some(v) = proposal_to_vote(&p.message, &p.signature) {
                    block(&mut out, &p.message.value);
                    out.push(tagged(0, &v));
                }
            }
            Input::Vote(b) => {
                if let Some(v) = ballot_to_vote(&b.message, &b.signature) {
                    out.push(tagged(1, &v));
                }
            }
            Input::TimeoutElapsed(t) => {
                let k = match t.kind {
                    TimeoutKind::Propose => 0u8,
                    TimeoutKind::Prevote => 1,
                    TimeoutKind::Precommit => 2,
                    // Never logged by Malachite.
                    TimeoutKind::Rebroadcast | TimeoutKind::FinalizeHeight(_) => return out,
                };
                let mut o = vec![2, k];
                t.round.as_u32().unwrap_or(0).encode(&mut o);
                out.push(o);
            }
            Input::Abstained(k, r) => {
                let k = match k {
                    RecordKind::Prevote => 0u8,
                    RecordKind::Precommit => 1,
                    RecordKind::Proposal => 2,
                };
                let mut o = vec![3, k];
                r.as_u32().unwrap_or(0).encode(&mut o);
                out.push(o);
            }
            Input::ProposedValue(p, _) => {
                block(&mut out, &p.value);
                let mut o = tagged(4, &p.value.id);
                p.round.as_u32().unwrap_or(0).encode(&mut o);
                put_option(&mut o, &p.valid_round.as_u32());
                p.proposer.0.encode(&mut o);
                o.push(u8::from(p.validity.is_valid()));
                // The reports it was checked with are gone after a restart.
                let body = self.app.body(&p.value.id);
                o.push(u8::from(body.is_some()));
                if let Some(b) = body {
                    b.encode(&mut o);
                }
                out.push(o);
            }
            Input::PolkaCertificate(c) => {
                let ctx = Ctx {
                    genesis: self.genesis,
                };
                let votes = c
                    .votes(&ctx)
                    .filter_map(|v| ballot_to_vote(&v.message, &v.signature));
                out.push(tagged(5, &Votes(votes.collect())));
            }
            Input::StartHeight(..)
            | Input::Propose(..)
            | Input::RoundCertificate(..)
            | Input::SyncValueResponse(..) => {}
        }
        out
    }

    fn read_record(&mut self, rec: &[u8]) -> Option<Option<Input<Ctx>>> {
        let (tag, body) = rec.split_first()?;
        let r = &mut Reader::new(body);
        let input = match tag {
            0 => {
                let v: Vote = decode(body)?;
                let b = self.blocks.get(&v.block?)?.clone();
                Input::Proposal(vote_to_proposal(&v, b)?)
            }
            1 => Input::Vote(vote_to_ballot(&decode(body)?)?),
            2 => {
                let k = r.u8().ok()?;
                let at = round(r.u32().ok()?);
                Input::TimeoutElapsed(match k {
                    0 => Timeout::propose(at),
                    1 => Timeout::prevote(at),
                    2 => Timeout::precommit(at),
                    _ => return None,
                })
            }
            3 => {
                let k = match r.u8().ok()? {
                    0 => RecordKind::Prevote,
                    1 => RecordKind::Precommit,
                    2 => RecordKind::Proposal,
                    _ => return None,
                };
                Input::Abstained(k, round(r.u32().ok()?))
            }
            4 => {
                let block = self.blocks.get(&BlockHash::decode(r).ok()?)?.clone();
                let at = round(r.u32().ok()?);
                let valid_round = opt_round(r.option().ok()?);
                let proposer = Addr(OwnerCommit::decode(r).ok()?);
                let valid = r.bool().ok()?;
                // The block was valid before the crash and the state is
                // the same, so it is valid now; run it to have its state.
                let known = r.option::<RecordBody>().ok()?.map(Arc::new);
                if valid && !self.app.check(&block.block, Parent::Proven, known) {
                    return None;
                }
                Input::ProposedValue(
                    ProposedValue {
                        // Not the height inside the block: a cheater's block may
                        // say anything there, and it was logged all the same.
                        height: Height(self.app.tip().height + 1),
                        round: at,
                        valid_round,
                        proposer,
                        value: Value::new(block),
                        validity: Validity::from_bool(valid),
                    },
                    ValueOrigin::Consensus,
                )
            }
            5 => {
                let v: Votes = decode(body)?;
                let (h, at, block) = same_target(&v.0)?;
                Input::PolkaCertificate(mc::PolkaCertificate {
                    height: Height(h),
                    round: round(at),
                    value_id: block,
                    polka_signatures: v
                        .0
                        .iter()
                        .map(|v| mc::PolkaSignature::new(Addr(v.validator), Sig(v.sig.clone())))
                        .collect(),
                })
            }
            6 => {
                let b: Sealed = decode(body)?;
                self.logged_blocks.insert(b.hash());
                self.blocks.insert(b.hash(), Arc::new(b));
                return Some(None);
            }
            // Read at the start.
            7 => return decode::<Here>(body).map(|_| None),
            _ => return None,
        };
        Some(Some(input))
    }

    fn replay(&mut self) -> Res {
        let records = std::mem::take(&mut self.recovered);
        if records.is_empty() {
            return Ok(());
        }
        let mut inputs = Vec::new();
        for rec in &records {
            match self.read_record(rec) {
                Some(Some(i)) => inputs.push(i),
                Some(None) => {}
                None => {
                    return Err(Fatal::Storage(format!(
                        "unreadable log record: kind {:?}, {} bytes",
                        rec.first(),
                        rec.len()
                    )))
                }
            }
        }
        if let Some(c) = &mut self.core {
            c.index_wal_entries(inputs.iter());
        }
        self.replaying = true;
        for i in inputs {
            if let Input::Proposal(p) = &i {
                if let Some(r) = p.message.round.as_u32() {
                    self.proposals_seen.insert((r, p.message.value.id));
                }
            }
            self.feed(i)?;
        }
        self.replaying = false;
        if let Some(c) = &mut self.core {
            c.reset_entries_index();
        }
        // If we proposed in this round before the crash, that stands.
        if let Some(r) = self.want_proposal.and_then(|r| r.as_u32()) {
            let h = self.app.tip().height + 1;
            if self.signed.contains_key(&(h, r, VoteKind::Proposal)) {
                self.want_proposal = None;
            }
        }
        Ok(())
    }

    // ---- sending ----

    fn publish(&mut self, m: SignedConsensusMsg<Ctx>) {
        let msg = match &m {
            SignedConsensusMsg::Vote(v) => ballot_to_vote(&v.message, &v.signature).map(Msg::Vote),
            SignedConsensusMsg::Proposal(p) => proposal_to_vote(&p.message, &p.signature)
                .map(|v| Msg::Proposal(v, p.message.value.block.clone())),
        };
        if let Some(m) = msg {
            self.broadcast(m);
        }
    }
    fn publish_round(&mut self, c: &mc::RoundCertificate<Ctx>) {
        let ctx = Ctx {
            genesis: self.genesis,
        };
        let votes = c
            .votes(&ctx)
            .filter_map(|v| ballot_to_vote(&v.message, &v.signature))
            .collect();
        self.broadcast(Msg::Round {
            precommits: c.cert_type == mc::RoundCertificateType::Precommit,
            votes: Votes(votes),
        });
    }
    fn broadcast(&mut self, m: Msg) {
        self.out.push(Output::Broadcast(Arc::new(m)));
    }
    fn send(&mut self, to: PeerId, m: Msg) {
        self.out.push(Output::Send(to, Arc::new(m)));
    }
}

fn io(e: std::io::Error) -> Fatal {
    Fatal::Storage(e.to_string())
}
