//! The voting thread. It alone owns the consensus engine and is the only
//! writer of blocks. Everything reaches it through one queue.
use crate::app::{NodeApp, WalFile};
use crate::ballots::{Book, Packing};
use bhram_consensus::votes::{Gossip, Stand, Votes};
use crate::shared::{Shared, Trouble};
use bhram_consensus::{Config, Engine, Fatal, KeySigner, Msg, Now, Output, Status};
use bhram_consensus::wire::Here;
use bhram_core::{Decode, Encode, OwnerCommit, Payload, SigPurpose, VoteKind};
use bhram_vote::types::PaymentId;
use bhram_net::{Message, Network, Offence, PeerId};
use lru::LruCache;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, watch};

type Voter = Engine<NodeApp, KeySigner, WalFile>;

pub struct Core {
    pub shared: Arc<Shared>,
    pub net: Network,
    pub signer: Option<KeySigner>,
    pub wal: PathBuf,
    /// What this node wrote before it voted on payments.
    pub book: PathBuf,
    pub inbox: mpsc::Receiver<Message>,
    pub wake: mpsc::Receiver<()>,
    pub stop: watch::Receiver<bool>,
    /// Only tests change this: the computer's clock is wrong by so much.
    pub clock_offset_ms: i64,
}

struct Clock {
    start: Instant,
    offset_ms: i64,
}
impl Clock {
    fn now(&self) -> Now {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| u64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        Now {
            // Never zero, so "a moment ago" can be expressed.
            mono_ms: u64::try_from(self.start.elapsed().as_millis())
                .unwrap_or(u64::MAX)
                .saturating_add(1_000),
            wall_ms: wall.saturating_add_signed(self.offset_ms),
        }
    }
}

/// A validator that starts asks all others where they stand, and is
/// linked to a few of them only. Questions are passed on; each answer
/// goes back the way its question came.
struct Paths {
    came_from: LruCache<[u8; 32], Path>,
    asked: LruCache<PeerId, (f64, Instant)>,
}
struct Path {
    from: PeerId,
    since: Instant,
    answered: HashSet<OwnerCommit>,
}
impl Paths {
    /// Questions one neighbour may have passed on: a few at once, then
    /// one in two seconds. A question costs one answer per validator.
    const BURST: f64 = 8.0;
    const PER_SEC: f64 = 0.5;

    fn new() -> Self {
        let n = |n| NonZeroUsize::new(n).unwrap_or(NonZeroUsize::MIN);
        Self {
            came_from: LruCache::new(n(1_024)),
            asked: LruCache::new(n(1_024)),
        }
    }
    /// Pass this question on?
    fn question(&mut self, nonce: &[u8; 32], from: PeerId, now: Instant) -> bool {
        // Asked again after a while: something was lost on the way.
        let again = Duration::from_secs(4);
        if self.came_from.peek(nonce).is_some_and(|p| now.duration_since(p.since) < again) {
            return false;
        }
        let (level, at) = self.asked.get_or_insert_mut(from, || (Self::BURST, now));
        let gained = now.duration_since(*at).as_secs_f64() * Self::PER_SEC;
        *level = (*level + gained).min(Self::BURST);
        *at = now;
        if *level < 1.0 {
            return false;
        }
        *level -= 1.0;
        let path = Path {
            from,
            since: now,
            answered: HashSet::new(),
        };
        self.came_from.put(*nonce, path);
        true
    }
    /// Who gets this answer, if anyone still waits for it.
    fn answer(&mut self, nonce: &[u8; 32], who: OwnerCommit) -> Option<PeerId> {
        let p = self.came_from.get_mut(nonce)?;
        let room = p.answered.len() < bhram_core::params::MAX_VALIDATORS;
        (room && p.answered.insert(who)).then_some(p.from)
    }
}

/// Votes on payments: the book they rest on, and who packs what.
struct Desk {
    book: Book<WalFile>,
    packing: Packing,
    shown_ms: u64,
}

enum End {
    Stopped,
    Failed(Fatal),
}

/// The order in which the engine's messages made sense: it hands out an
/// inner step before the one that caused it.
fn place(o: &Output) -> (u64, u32, u8) {
    match o {
        Output::Broadcast(m) => match m.as_ref() {
            Msg::Proposal(v, _) => (v.height, v.round, 0),
            Msg::Vote(v) => (v.height, v.round, if v.kind == VoteKind::Prevote { 1 } else { 2 }),
            _ => (0, 0, 0),
        },
        Output::Final { height, .. } => (*height, u32::MAX, 3),
        Output::Send(..) => (0, 0, 0),
    }
}

impl Core {
    /// Runs until told to stop. A full disk is waited out; any other
    /// failure ends voting for good while the node keeps answering
    /// questions about what is stored.
    pub fn run(mut self, rt: &tokio::runtime::Handle) {
        loop {
            match self.vote(rt) {
                End::Stopped => return,
                End::Failed(e) => {
                    tracing::error!(error = %e, "this node stopped taking part");
                    let mut t = self.shared.trouble.lock().unwrap_or_else(|p| p.into_inner());
                    t.get_or_insert_with(|| Trouble::Failed(e.to_string()));
                }
            }
            // Keep the queues moving so that peers are not held up.
            let recovered = rt.block_on(async {
                loop {
                    let pause = tokio::time::sleep(Duration::from_secs(5));
                    tokio::select! {
                        _ = self.stop.changed() => return false,
                        m = self.inbox.recv() => if m.is_none() { return false },
                        _ = self.wake.recv() => {}
                        _ = pause => {
                            let full = self.shared.trouble() == Some(Trouble::DiskFull);
                            if full && self.shared.store.writable() && self.shared.store.has_space() {
                                return true;
                            }
                        }
                    }
                }
            });
            if !recovered {
                return;
            }
            tracing::info!("there is disk space again, continuing");
            *self.shared.trouble.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }

    fn vote(&mut self, rt: &tokio::runtime::Handle) -> End {
        let clock = Clock {
            start: Instant::now(),
            offset_ms: self.clock_offset_ms,
        };
        let mut entropy = [0u8; 32];
        if getrandom::fill(&mut entropy).is_err() {
            return End::Failed(Fatal::Engine("no random numbers".into()));
        }
        let ledger = self.shared.ledger();
        let me = self.signer.as_ref().map(|s| s.key.commit());
        let sat = ledger.records().newest() > 0
            && me.is_some_and(|k| ledger.records().key_was_used(&k));
        let file = WalFile::new(self.book.clone(), Box::new(self.shared.clone()));
        let (book, entries, disk) = match Book::open(file, ledger.genesis_hash(), sat) {
            Ok(b) => b,
            Err(e) => return End::Failed(Fatal::Storage(e.to_string())),
        };
        let key = self.signer.as_ref().map(|s| s.key.clone());
        let votes = Votes::new(key, entries, disk, &ledger);
        if votes.retired() {
            tracing::error!(
                "this validator's record of its votes is missing or old. Its voting key is given \
                 up: it signs no payment any more. Enter a new voting key with your owner key"
            );
        }
        let mut desk = Desk {
            book,
            packing: Packing::default(),
            shown_ms: 0,
        };
        let engine = Engine::new(
            NodeApp::new(self.shared.clone(), votes),
            self.signer.clone(),
            WalFile::new(self.wal.clone(), Box::new(self.shared.clone())),
            Config::default(),
            clock.now(),
            entropy,
        );
        let mut e: Voter = match engine {
            Ok(e) => e,
            Err(f) => return End::Failed(f),
        };
        let mut checked = LruCache::new(NonZeroUsize::new(8_192).unwrap_or(NonZeroUsize::MIN));
        let mut paths = Paths::new();
        self.publish(&e);
        loop {
            let now = clock.now();
            // Votes on payments go out in short steps.
            let most = if self.signer.is_some() { 50 } else { 500 };
            let wait = e.next_deadline().saturating_sub(now.mono_ms).min(most);
            enum Got {
                Msg(Message),
                Tick,
                Stop,
            }
            let got = rt.block_on(async {
                tokio::select! {
                    biased;
                    _ = self.stop.changed() => Got::Stop,
                    _ = tokio::time::sleep(Duration::from_millis(wait)) => Got::Tick,
                    m = self.inbox.recv() => m.map_or(Got::Stop, Got::Msg),
                    _ = self.wake.recv() => Got::Tick,
                }
            });
            let now = clock.now();
            let out = match got {
                Got::Stop => {
                    self.save_state(&e);
                    return End::Stopped;
                }
                Got::Tick => e.tick(now),
                Got::Msg(m) => {
                    let Ok(msg) = Msg::from_bytes(&m.bytes) else {
                        self.net.report(m.from, Offence::Forged);
                        continue;
                    };
                    if let Msg::Pay(g) = msg {
                        self.pay_message(&mut e, &m, g, now.wall_ms);
                        if let Err(f) = self.settle_votes(&mut e, &mut desk, now.wall_ms) {
                            return End::Failed(f);
                        }
                        continue;
                    }
                    self.pass_on(&e, &m, &msg, &mut checked, &mut paths);
                    let r = e.handle(now, *m.from.as_bytes(), msg);
                    // Its memory is released before the next one.
                    drop(m);
                    r
                }
            };
            match out {
                Ok(out) => {
                    let mut told: Vec<&Output> = out.iter().collect();
                    told.sort_by_key(|o| place(o));
                    for o in told {
                        match o {
                            Output::Broadcast(m) => self.show(&e, m),
                            Output::Final { height, .. } => self.shared.feed.settle(*height),
                            Output::Send(..) => {}
                        }
                    }
                    self.send(out);
                }
                Err(f) => return End::Failed(f),
            }
            if let Err(f) = self.settle_votes(&mut e, &mut desk, now.wall_ms) {
                return End::Failed(f);
            }
            self.publish(&e);
        }
    }

    fn pay_message(&self, e: &mut Voter, m: &Message, g: Gossip, now: u64) {
        let vote = matches!(g, Gossip::Vote { .. });
        let app = &mut e.app;
        match app.votes.handle(&app.ledger, now, *m.from.as_bytes(), g) {
            Ok(true) => {
                // Payments spread by themselves; votes and counts here.
                self.net.relay_consensus(m);
                if vote {
                    self.net.thank(m.from);
                }
            }
            Ok(false) => {}
            Err(why) => {
                tracing::debug!(%why, "bad message about payments");
                self.net.report(m.from, Offence::Forged);
            }
        }
    }

    /// Takes new payments, votes if it is time, writes the book, and only
    /// then sends.
    fn settle_votes(&self, e: &mut Voter, desk: &mut Desk, now: u64) -> Result<(), Fatal> {
        let app = &mut e.app;
        let me = self.signer.as_ref().map(|s| s.key.commit());
        let new = std::mem::take(&mut self.shared.ballots().queue);
        for tx in new {
            let id = PaymentId::from(tx.hash());
            let _ = app.votes.pay(&app.ledger, tx, false);
            let at = me.and_then(|me| Packing::when(&app.ledger, &me, &id, now));
            if let Some(at) = at {
                desk.packing.add(at, id);
            }
        }
        for id in desk.packing.take_due(now) {
            if let Stand::Pending { .. } = app.votes.stand(&app.ledger, &id) {
                if let Some(tx) = app.votes.payment(&id).cloned() {
                    let _ = app.votes.pay(&app.ledger, tx, true);
                }
            }
        }
        let shown = std::mem::take(&mut self.shared.ballots().shown);
        for c in shown {
            let g = Gossip::Count(Box::new(c));
            let bytes = Msg::Pay(g.clone()).to_bytes();
            // Others have to know it too: any of them may lead.
            if app.votes.handle(&app.ledger, now, [0; 32], g) == Ok(true) {
                let _ = self.net.repeat_consensus(&bytes);
            }
        }
        let asks = self.shared.ballots().take_asks();
        for (tx, answer) in asks {
            let found = app.votes.show(&app.ledger, &tx.into());
            // Whoever asked may be gone.
            let _ = answer.try_send(found.map(|(t, c)| (t, c, app.ledger.clone())));
        }
        app.votes.tick(&app.ledger, now);
        let out = app.votes.take(&app.ledger);
        if !out.write().is_empty() {
            desk.book.write(out.write()).map_err(|e| Fatal::Storage(e.to_string()))?;
        }
        let old = out.forget_before();
        desk.book.forget(old, |id| app.votes.is_open(id)).map_err(|e| Fatal::Storage(e.to_string()))?;
        let done = out.written();
        for (to, g) in done.send {
            let bytes = Msg::Pay(g).to_bytes();
            match to.map(|t| PeerId::from_bytes(&t)) {
                None => {
                    let _ = self.net.repeat_consensus(&bytes);
                }
                Some(Ok(to)) => {
                    let _ = self.net.send_consensus(to, &bytes);
                }
                Some(Err(_)) => {}
            }
        }
        for id in &done.is_final {
            self.shared.feed.paid(bhram_core::TxHash(id.0 .0));
        }
        for bytes in done.evidence {
            if app.free(Payload::EchoEvidence(bytes)) {
                tracing::warn!("a validator voted for two payments of one note; the proof goes into the next block");
            }
        }
        if !done.is_final.is_empty() || now.saturating_sub(desk.shown_ms) >= 500 {
            desk.shown_ms = now;
            self.show_votes(app);
        }
        Ok(())
    }

    /// For the API and for checking new payments.
    fn show_votes(&self, app: &NodeApp) {
        let paid: Vec<_> = app.votes.ahead().cloned().collect();
        let mut waiting = Vec::new();
        {
            let mut pool = self.shared.pool();
            for tx in &paid {
                pool.remove(&tx.hash());
            }
            waiting.extend(pool.all().into_iter().filter(|e| e.tx.last_epoch > 0).map(|e| e.tx));
        }
        let mut b = self.shared.ballots();
        b.renew(paid, &waiting);
        for tx in waiting {
            let stand = app.votes.stand(&app.ledger, &tx.hash().into());
            if let Stand::Pending { weight, total } = stand {
                let w = |n: u128| u64::try_from(n).unwrap_or(u64::MAX);
                b.weight.insert(tx.hash(), (w(weight), w(total)));
            }
        }
    }

    /// Votes and proposals reach validators that are not linked to each
    /// other through the nodes between them. Only genuine ones about
    /// the present are passed on.
    fn pass_on(
        &self,
        e: &Voter,
        m: &Message,
        msg: &Msg,
        checked: &mut LruCache<[u8; 32], ()>,
        paths: &mut Paths,
    ) {
        let next = e.app.ledger.height().saturating_add(1);
        match msg {
            Msg::Probe { validator, nonce } => {
                let set = e.app.ledger.validators_at(next);
                let known = set.is_some_and(|s| s.get(validator).is_some());
                let mine = self.shared.voter == Some(*validator);
                if known && !mine && paths.question(nonce, m.from, Instant::now()) {
                    self.net.relay_again(m);
                }
                return;
            }
            Msg::ProbeReply(r) => {
                let genuine = e.app.ledger.validators_at(next).is_some_and(|s| s.get(&r.from).is_some());
                if let Some(to) = genuine.then(|| paths.answer(&r.nonce, r.from)).flatten() {
                    let _ = self.net.send_consensus(to, &m.bytes);
                }
                return;
            }
            Msg::Here(h) => {
                let key = bhram_core::hash::sha3_256(&m.bytes);
                if checked.put(key, ()).is_some() || h.height != next {
                    return;
                }
                let d = Here::digest(&e.app.ledger.genesis_hash(), h.height, h.round);
                let set = e.app.ledger.validators_at(next);
                let keys = set.as_ref().and_then(|s| s.get(&h.validator)).map(|v| &v.keys);
                if keys.is_some_and(|k| k.verify(SigPurpose::Handshake, &d, &h.sig).is_ok()) {
                    self.net.relay_consensus(m);
                }
                return;
            }
            _ => {}
        }
        let (vote, rest) = match msg {
            Msg::Proposal(v, _) | Msg::Vote(v) => (v, false),
            Msg::Polka(v) | Msg::Round { votes: v, .. } => match v.0.first() {
                Some(v) => (v, true),
                None => return,
            },
            _ => return,
        };
        let key = bhram_core::hash::sha3_256(&m.bytes);
        if checked.put(key, ()).is_some() {
            return;
        }
        let Some(set) = e.app.ledger.validators_at(vote.height) else {
            return;
        };
        let genesis = e.app.ledger.genesis_hash();
        // A bundle is passed on if its first vote is genuine; the
        // receiver checks all of them before believing any.
        if set.verify_vote(&genesis, vote).is_ok() {
            self.net.relay_consensus(m);
            if !rest {
                self.net.thank(m.from);
                self.show(e, msg);
            }
        } else if vote.height > e.app.ledger.height() {
            self.net.report(m.from, Offence::Invalid);
        }
    }

    /// Tell the app about a proposal or vote known to be genuine.
    fn show(&self, e: &Voter, msg: &Msg) {
        match msg {
            Msg::Proposal(v, b) => self.shared.feed.proposed(v, &b.block),
            Msg::Vote(v) => {
                if let Some(set) = e.app.ledger.validators_at(v.height) {
                    self.shared.feed.vote(v, &set);
                }
            }
            _ => {}
        }
    }

    fn send(&self, out: Vec<Output>) {
        for o in out {
            match o {
                Output::Broadcast(m) => {
                    let _ = self.net.repeat_consensus(&m.to_bytes());
                }
                Output::Send(to, m) => {
                    if let Ok(to) = bhram_net::PeerId::from_bytes(&to) {
                        let _ = self.net.send_consensus(to, &m.to_bytes());
                    }
                }
                Output::Final { height, hash } => {
                    tracing::info!(height, block = %hash, "final");
                    self.net.set_status(bhram_net::Status {
                        height,
                        hash: hash.0,
                    });
                }
            }
        }
    }

    fn publish(&self, e: &Voter) {
        // Also blocks that came whole from a peer.
        self.shared.feed.settle(e.app.ledger.height());
        let mut v = self.shared.voting.lock().unwrap_or_else(|p| p.into_inner());
        v.asking_peers = e.status() == Status::Probing;
        v.mute = e.mute();
        v.round = match e.status() {
            Status::Deciding { round } => round,
            _ => 0,
        };
        let round = v.round;
        drop(v);
        let next = e.app.ledger.height().saturating_add(1);
        self.shared.feed.round(next, round);
    }

    fn save_state(&self, e: &Voter) {
        let l = &e.app.ledger;
        if l.height() == 0 {
            return;
        }
        if let Err(e) = self.shared.store.save_checkpoint(l.height(), &l.snapshot()) {
            tracing::warn!(error = %e, "state not saved; the next start takes longer");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn peer(n: u8) -> PeerId {
        bhram_net::peer_id(&[n; 32])
    }

    #[test]
    fn answers_go_back_once_and_questions_are_rationed() {
        let mut p = Paths::new();
        let t = Instant::now();
        let who = |n| OwnerCommit([n; 32]);
        assert!(p.question(&[1; 32], peer(1), t));
        assert!(!p.question(&[1; 32], peer(2), t), "seen before");
        assert_eq!(p.answer(&[1; 32], who(5)), Some(peer(1)));
        assert_eq!(p.answer(&[1; 32], who(5)), None, "once for each validator");
        assert_eq!(p.answer(&[2; 32], who(5)), None, "nobody asked that");
        let passed = (2..100u8).filter(|n| p.question(&[*n; 32], peer(1), t)).count();
        assert_eq!(passed, 7);
        assert!(p.question(&[100; 32], peer(2), t), "others are not affected");
        assert!(p.question(&[101; 32], peer(1), t + Duration::from_secs(3)));
    }

    #[test]
    fn when_a_validator_holds_back() {
        let v = |mute, round| crate::shared::Voting { asking_peers: false, mute, round };
        assert!(!v((5, Some(1)), 0).may_sign(4));
        assert!(!v((5, Some(1)), 2).may_sign(5) && v((5, Some(1)), 3).may_sign(5));
        assert!(!v((5, None), 0).may_sign(6) && v((5, None), 1).may_sign(6));
        assert!(v((5, None), 0).may_sign(7));
    }
}
