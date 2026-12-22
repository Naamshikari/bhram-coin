//! The voting thread. It alone owns the consensus engine and is the only
//! writer of blocks. Everything reaches it through one queue.
use crate::app::{NodeApp, WalFile};
use crate::shared::{Shared, Trouble};
use bhram_consensus::{Config, Engine, Fatal, KeySigner, Msg, Now, Output, Signer, Status};
use bhram_core::{Decode, Encode, KeyPair};
use bhram_net::{Message, Network, Offence};
use lru::LruCache;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, watch};

type Voter = Engine<NodeApp, KeySigner, WalFile>;

pub struct Core {
    pub shared: Arc<Shared>,
    pub net: Network,
    pub key: Option<Arc<KeyPair>>,
    pub wal: PathBuf,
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

enum End {
    Stopped,
    Failed(Fatal),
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
        let engine = Engine::new(
            NodeApp::new(self.shared.clone()),
            self.key.clone().map(KeySigner),
            WalFile::new(self.wal.clone()),
            Config::default(),
            clock.now(),
            entropy,
        );
        let mut e: Voter = match engine {
            Ok(e) => e,
            Err(f) => return End::Failed(f),
        };
        let mut checked = LruCache::new(NonZeroUsize::new(8_192).unwrap_or(NonZeroUsize::MIN));
        self.publish(&e);
        loop {
            let now = clock.now();
            let wait = e.next_deadline().saturating_sub(now.mono_ms).min(1_000);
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
                    self.pass_on(&e, &m, &msg, &mut checked);
                    let r = e.handle(now, *m.from.as_bytes(), msg);
                    // Its memory is released before the next one.
                    drop(m);
                    r
                }
            };
            match out {
                Ok(out) => self.send(out),
                Err(f) => return End::Failed(f),
            }
            self.publish(&e);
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
    ) {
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
            }
        } else if vote.height > e.app.ledger.height() {
            self.net.report(m.from, Offence::Invalid);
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
        let mut v = self.shared.voting.lock().unwrap_or_else(|p| p.into_inner());
        v.asking_peers = e.status() == Status::Probing;
        v.sign_from = e.sign_from();
        v.round = match e.status() {
            Status::Deciding { round } => round,
            _ => 0,
        };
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

/// So that `KeySigner` and its trait stay in use on follower builds.
pub fn voter_id(k: &Arc<KeyPair>) -> bhram_core::OwnerCommit {
    KeySigner(k.clone()).id()
}
