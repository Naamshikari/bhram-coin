//! One worker thread owns the wallet and the node. The window's requests
//! queue here, so no two of them can ever touch money at the same time,
//! and the window itself never waits.
use crate::desk::{Act, Desk};
use crate::feed::{listen, Live};
use crate::node::{look, Http, Seen, Signals};
use crate::runner::{disk_use, Runner};
use crate::settings::{write_atomic, Loaded, Route, Settings, Store};
use crate::view::*;
use crate::link;
use bhram_wallet::bhram::Bhram;
use bhram_wallet::host::files::SystemClock;
use bhram_wallet::host::Clock;
use bhram_wallet::node::HttpChain;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

pub type Money = Desk<HttpChain<Http>>;
pub type Job = Box<dyn FnOnce(&mut Core) + Send>;

const TICK: Duration = Duration::from_millis(1500);
/// A tick this late means the computer slept.
const SLEPT_MS: u64 = 20_000;

pub struct Core {
    pub desk: Money,
    pub settings: Settings,
    store: Store,
    /// The settings file was unreadable: stay off the network until the
    /// person has looked at the connection setting.
    held: bool,
    /// Set until this copy knows which network it belongs to.
    no_network: Option<String>,
    genesis: bhram_core::GenesisHash,
    /// Parts the network was made with.
    parts: Vec<bhram_ledger::ModuleId>,
    dir: PathBuf,
    http: Http,
    runner: Option<Runner>,
    node_dir: PathBuf,
    votes_for: Option<String>,
    seen: Seen,
    disk: Option<u64>,
    trouble: Option<String>,
    /// Signs of the emergency lock. Kept while the network is out of
    /// reach: that is when they matter most.
    lock: Option<bhram_rpc::LockNotice>,
    duty: Option<DutyView>,
    pub updates: UpdateView,
    last_tick_ms: u64,
    ticks: u64,
    last: Option<View>,
    push: Box<dyn Fn(&View) + Send>,
    pub live: Arc<Live>,
}

const PAGE: usize = 50;
const NO_NETWORK: &str = "";
/// Which network the wallet file has been used on.
const WALLET_NETWORK: &str = "wallet-network";
const GONE: &str = "The node program is missing from this installation. Install BHRAM again.";

fn money(dir: &Path, http: &Http, g: bhram_core::GenesisHash) -> Money {
    Desk::new(dir, HttpChain::new(http.clone(), g), Bhram::new(g))
}

fn need_view(n: &bhram_rpc::BondNeed) -> NeedView {
    let next = n.next.as_ref();
    NeedView {
        minimum: Micro(n.minimum.0),
        short: Micro(n.short.0),
        counts_until_ms: n.counts_until_ms,
        next_minimum: next.map(|x| Micro(x.minimum.0)),
        next_short: Micro(next.map_or(0, |x| x.short.0)),
        earliest_ms: next.map(|x| x.earliest_ms),
        about_ms: next.and_then(|x| x.about_ms),
        due: n.due.map(|d| match d {
            bhram_rpc::Due::Now => Due::Now,
            bhram_rpc::Due::Soon => Due::Soon,
        }),
    }
}

impl Core {
    pub fn new(
        dir: &Path,
        program: Option<PathBuf>,
        shipped: Option<PathBuf>,
        updates: UpdateView,
        push: Box<dyn Fn(&View) + Send>,
        live: Arc<Live>,
    ) -> Result<Core, String> {
        let store = Store::new(dir);
        let (settings, held) = match store.load() {
            Loaded::Ok(s) => (s, false),
            Loaded::Damaged => (Settings::default(), true),
        };
        let node_dir = dir.join("node");
        let http = Http::default();
        let (known, no_network) = match link::genesis(&node_dir, shipped.as_deref()) {
            Ok(Some(g)) => (g, None),
            Ok(None) => (link::Network::default(), Some(NO_NETWORK.to_string())),
            Err(e) => (link::Network::default(), Some(e)),
        };
        let now = SystemClock.now_ms();
        let mut c = Core {
            desk: money(dir, &http, known.hash),
            genesis: known.hash,
            parts: known.parts,
            settings,
            store,
            held,
            no_network,
            dir: dir.into(),
            http,
            runner: program.map(|p| Runner::new(p, node_dir.clone())),
            votes_for: link::votes_for(&node_dir),
            node_dir,
            seen: Seen::default(),
            disk: None,
            trouble: None,
            lock: None,
            duty: None,
            updates,
            last_tick_ms: now,
            ticks: 0,
            last: None,
            push,
            live,
        };
        c.signals().touch();
        c.tell();
        c.connect();
        listen(&c.live, c.http.apart()).map_err(|e| e.to_string())?;
        Ok(c)
    }

    /// Make the running parts agree with the settings.
    fn connect(&mut self) {
        self.seen = Seen::default();
        self.http.disconnect();
        if self.held {
            self.trouble = Some("Your settings could not be read, so BHRAM stayed offline. Choose the connection in Settings again.".into());
            return;
        }
        if self.no_network.is_some() {
            return;
        }
        self.trouble = None;
        if let (Route::Proxy, Some(socks)) = (self.settings.route, self.settings.socks()) {
            // The peer network cannot use a proxy, so nothing of ours
            // may talk to it while one is chosen.
            if let Some(r) = &mut self.runner {
                r.stop();
            }
            self.http.point_at(&self.settings.remote, Some(socks));
            return;
        }
        match &mut self.runner {
            Some(r) => {
                r.stop();
                r.retry();
                self.trouble = r.start(&self.settings).err();
            }
            None => self.trouble = Some(GONE.into()),
        }
        self.point();
    }

    /// At the program that runs here: the node, or the one for Tor and Nym.
    fn point(&self) {
        match self.runner.as_ref().and_then(Runner::door) {
            Some(d) => self.http.point_at_own(d, self.settings.hidden()),
            None => self.http.disconnect(),
        }
    }
    pub fn signals(&self) -> Arc<Signals> {
        self.http.signals.clone()
    }
    /// What the clock beside this thread has to know.
    fn tell(&self) {
        self.http.signals.know(self.desk.is_open(), self.settings.lock_after_minutes);
    }

    pub fn retry(&mut self) {
        self.connect();
    }

    /// Before anything about the network is decided.
    fn may_choose(&self) -> Result<(), String> {
        if self.no_network.is_none() {
            return Err("This copy already belongs to a network.".into());
        }
        Ok(())
    }

    /// Join the network of an invitation or a network file. Only possible
    /// once: a wallet folder belongs to one network.
    pub fn join(&mut self, given: &[u8], password: &str) -> Result<(), String> {
        self.may_choose()?;
        let (genesis, peer) = link::read_invite(given)?;
        // A wrong password must not leave a half-changed copy behind.
        self.desk.check_password(password)?;
        if let Some(p) = peer.filter(|p| !self.settings.peers.contains(p)) {
            let peers = self.settings.peers.iter().cloned().chain([p]).collect();
            let next = self.settings.with(crate::settings::Change { peers: Some(peers), ..Default::default() })?;
            self.store.save(&next)?;
            self.settings = next;
        }
        self.belong(&genesis, password)
    }

    /// Begin a new network. This computer is its first validator.
    pub fn found(&mut self, password: &str) -> Result<(), String> {
        self.may_choose()?;
        if self.settings.away() {
            return Err("Your connection is set to Tor, Nym or a proxy, and a new network cannot begin there. Join one instead.".into());
        }
        let seed = self.desk.voting_seed(password)?;
        let owner = self.desk_address().ok_or("Unlock your wallet first.")?;
        // Without this computer no payment is approved, so it stays on when
        // the window closes, and lets others in.
        let next = Settings { helping: true, ..self.settings.clone() };
        let r = self.runner.as_mut().ok_or(GONE)?;
        let genesis = r.found(&seed, &owner, &next)?;
        self.store.save(&next)?;
        self.held = false;
        self.settings = next;
        self.votes_for = link::votes_for(&self.node_dir);
        self.belong(&genesis, password)
    }

    fn belong(&mut self, genesis: &[u8], password: &str) -> Result<(), String> {
        let net = link::read_genesis(genesis)?;
        // A wallet kept from another network remembers that one's blocks
        // and coins. Its words start afresh here; the old file is set aside.
        let (mark, id) = (self.dir.join(WALLET_NETWORK), net.hash.to_string());
        let moved = self.desk.was_used() && std::fs::read_to_string(&mark).ok().as_deref() != Some(id.as_str());
        let words = if moved { Some(self.desk.wallet_words(password)?) } else { None };
        write_atomic(&self.node_dir.join(link::GENESIS), genesis)
            .map_err(|e| format!("The network file could not be saved: {e}"))?;
        self.desk = money(&self.dir, &self.http, net.hash);
        self.genesis = net.hash;
        self.parts = net.parts;
        self.no_network = None;
        self.connect();
        match words {
            Some(w) => self.desk.restore_words(&w, password)?,
            None => self.desk.unlock(password)?,
        }
        write_atomic(&mark, id.as_bytes()).map_err(|e| e.to_string())
    }

    /// For someone who should join this network.
    pub fn invite(&self) -> Result<String, String> {
        let g = std::fs::read(self.node_dir.join(link::GENESIS)).map_err(|_| "Join or start a network first.")?;
        Ok(link::invite(&g, self.seen.node.address.as_deref()))
    }

    /// This node holds the voting key of the open wallet.
    fn votes_here(&self) -> bool {
        !self.settings.away() && self.votes_for.is_some() && self.votes_for == self.desk_address()
    }

    /// First half of becoming a validator: without it a bond would sit
    /// behind a key that no computer votes with.
    pub fn vote_here(&mut self, password: &str) -> Result<(), String> {
        if self.settings.away() {
            return Err("A validator cannot run through Tor, Nym or a proxy. Choose the normal connection in Settings first.".into());
        }
        if self.held || self.no_network.is_some() {
            return Err("Join the network first.".into());
        }
        let seed = self.desk.voting_seed(password)?;
        let owner = self.desk_address().ok_or("Unlock your wallet first.")?;
        let r = self.runner.as_mut().ok_or(GONE)?;
        let done = r.vote(&seed, &owner, &self.settings);
        self.point();
        self.seen = Seen::default();
        self.votes_for = link::votes_for(&self.node_dir);
        done
    }

    /// Vote for the emergency lock at this time, or with 0 take the vote
    /// back. `word` is what the person typed.
    pub fn lock_vote(&mut self, password: &str, word: &str, at_ms: u64) -> Result<(), String> {
        use bhram_core::{Encode, KeyPair, KeyRole, Payload, Tx};
        if at_ms != 0 && word.trim() != "LOCK" {
            return Err("Type LOCK in capital letters if you mean it.".into());
        }
        if !self.votes_here() {
            return Err("This computer does not have your voting key.".into());
        }
        let hex = self.desk.voting_seed(password)?;
        let seed = bhram_core::hash::from_hex(&hex, 32).ok().map(zeroize::Zeroizing::new)
            .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()).map(zeroize::Zeroizing::new)
            .ok_or("The voting key could not be read.")?;
        let key = KeyPair::from_seed(&seed, KeyRole::Validator).map_err(|e| e.to_string())?;
        let vote = Payload::EmergencyVote { validator: key.commit(), at_ms };
        let now = self.seen.node.last_block_ms.ok_or("There is no block yet.")?;
        let mut tx = Tx::new(self.genesis, vote, vec![], vec![], bhram_core::Amount::ZERO, now.saturating_add(3_600_000));
        tx.sign(&key).map_err(|e| e.to_string())?;
        let body = format!("{{\"raw\":\"{}\"}}", bhram_core::hash::to_hex(&tx.to_bytes()));
        let r = pollster::block_on(bhram_wallet::host::Node::post(&self.http, "/v1/tx", &body)).map_err(|_| "This computer is not connected. Nothing was sent.")?;
        let s: bhram_rpc::Submitted = serde_json::from_slice(&r.body).map_err(|_| "The node did not take the vote.")?;
        match s.state {
            bhram_rpc::TxState::Refused => Err(format!("The network refused it: {}.", s.reason.unwrap_or_default())),
            _ => Ok(()),
        }
    }

    /// Everything that could make a payment harmful, checked here too and
    /// not only in the window.
    pub fn prepare(&mut self, act: &Act) -> Result<Preview, String> {
        if matches!(act, Act::Bond { .. }) && !self.votes_here() {
            return Err("This computer does not have your voting key yet. Set it up first, or your bond would earn nothing.".into());
        }
        self.desk.prepare(act)
    }

    pub fn confirm(&mut self, draft: &str) -> Result<Payment, String> {
        let p = self.desk.confirm(draft)?;
        if let Some((begun, sent, private)) = self.desk.made(&p.id) {
            self.live.signed(&p.id, begun, sent, private);
        }
        Ok(p)
    }

    pub fn save(&mut self, next: Settings) -> Result<(), String> {
        let network = |s: &Settings| (s.route, s.proxy.clone(), s.remote.clone(), s.peers.clone(), s.helping, s.open_waiting, s.visitors.clone());
        if next.hidden() && next.route != self.settings.route && !self.can_hide() {
            return Err("This copy cannot reach Tor or Nym. Your connection was not changed.".into());
        }
        let reconnect = self.held || network(&next) != network(&self.settings);
        if !next.visitors.is_empty() && !self.runner.as_ref().is_some_and(Runner::has_route) {
            return Err("The program for Tor and Nym is missing from this installation. Install BHRAM again.".into());
        }
        self.store.save(&next)?;
        self.held = false;
        self.settings = next;
        if reconnect {
            self.connect();
        }
        Ok(())
    }

    /// Something outside `Http` may show this computer's address: only on the
    /// normal connection, and not while the choice cannot be read.
    pub fn may_go_direct(&self) -> bool {
        !self.held && !self.settings.away()
    }

    fn can_hide(&self) -> bool {
        self.runner.as_ref().is_some_and(Runner::has_route)
    }

    pub fn tick(&mut self) {
        let now = SystemClock.now_ms();
        let slept = now.saturating_sub(self.last_tick_ms) > SLEPT_MS;
        self.last_tick_ms = now;
        self.ticks = self.ticks.wrapping_add(1);
        if self.held || self.no_network.is_some() {
            return;
        }
        let remote = self.settings.away();
        if self.settings.route != Route::Proxy {
            if let Some(r) = &mut self.runner {
                if slept {
                    r.retry();
                }
                let ran = r.alive();
                self.trouble = r.keep(&self.settings).err();
                if !ran {
                    self.point();
                }
            }
        }
        self.seen = look(&self.http, link::NETWORK, remote);
        if self.seen.lock.is_some() || self.seen.node.phase == Phase::Synced {
            self.lock = self.seen.lock.clone();
        }
        self.live.follow(!remote, self.votes_for.clone());
        if !remote && (self.disk.is_none() || self.ticks.is_multiple_of(40)) {
            self.disk = Some(disk_use(&self.node_dir));
        }
        if self.seen.usable && self.desk.is_open() {
            // Failing to ask changes nothing: the last checked numbers and
            // every pending payment stay as they are.
            let _ = self.desk.sync();
        }
        // Somebody else's node can say nothing about what is kept here.
        self.duty = self.desk_address().filter(|_| self.seen.usable && !remote && self.desk.is_open())
            .and_then(|a| crate::node::duty(&self.http, &a, self.seen.pieces.as_ref()));
    }

    fn desk_address(&self) -> Option<String> {
        let mut v = View::default();
        self.desk.show(&mut v);
        v.wallet.address
    }

    /// Everything of this wallet, newest first, rewards included.
    fn payments(&self) -> Vec<Payment> {
        let mut out = self.desk.payments().unwrap_or_default();
        // Undecided first, then by time.
        out.sort_by_key(|p| (p.state != PaymentState::Pending, std::cmp::Reverse(p.time_ms)));
        out
    }
    /// One page, and whether there is more.
    pub fn history(&self, before: Option<&str>) -> (Vec<Payment>, bool) {
        let all = self.payments();
        let from = before.map_or(0, |b| all.iter().position(|p| p.id == b).map_or(all.len(), |i| i + 1));
        let more = all.len() > from.saturating_add(PAGE);
        (all.into_iter().skip(from).take(PAGE).collect(), more)
    }

    pub fn view(&self) -> View {
        let mut v = View { node: self.seen.node.clone(), network: self.seen.network.clone(), ..Default::default() };
        v.node.helping = self.settings.helping;
        v.node.disk_bytes = self.disk.filter(|_| !v.node.remote);
        if let Some(t) = &self.trouble {
            v.node = NodeView { phase: Phase::Failed, message: Some(t.clone()), helping: self.settings.helping, ..Default::default() };
        }
        if let Some(t) = &self.no_network {
            v.node = NodeView { phase: Phase::Nonet, message: Some(t.clone()), helping: self.settings.helping, ..Default::default() };
        }
        v.node.visitors = self.settings.visitors.iter().filter_map(|r| serde_json::to_value(r).ok()?.as_str().map(str::to_owned)).collect();
        v.node.hidden_addresses = crate::link::hidden_addresses(&self.node_dir, &self.settings);
        v.update = self.updates.clone();
        v.ready = READY.on(&self.parts);
        v.ready.nym &= self.can_hide();
        if self.no_network.is_none() {
            v.network_number = Some(bhram_wallet::network::number(&self.genesis));
            v.official = bhram_wallet::network::official(&self.genesis);
        }
        v.faucet = link::FAUCET > 0;
        self.desk.show(&mut v);
        if let Some(h) = &mut v.hidden {
            h.stopped = self.seen.stops.iter().any(|s| s.part == Part::Private);
        }
        if v.wallet.state == WalletState::Open {
            v.payments = self.payments();
            v.payments.truncate(PAGE);
        }
        if let (Some(e), Some(earn)) = (&self.seen.epoch, &mut v.earn) {
            earn.epoch_ends_ms = Some(e.ends_ms);
        }
        v.stops = self.seen.stops.clone();
        v.duty = self.duty.clone();
        v.lock_warning = self.lock.as_ref().map(|n| {
            let (unclaimed, deposit) = self.desk.at_risk().map_or((None, 0), |(n, d)| (Some(n), d));
            LockWarning {
                locks_ms: n.locks_at_ms,
                asks: n.asks.iter().map(|a| LockAsk { at_ms: a.at_ms, votes: a.votes, weight: Micro(a.weight.0) }).collect(),
                total: Micro(n.total.0),
                opened: n.opened.len(),
                hearsay: v.node.remote,
                connected: v.node.phase == Phase::Synced,
                unclaimed,
                deposit: Micro(deposit),
            }
        });
        let need = v.wallet.address.as_ref().and_then(|a| self.seen.needs.iter().find(|n| n.0 == *a));
        // Without the network's rules there is nothing true to say here.
        v.validator = v.validator.zip(self.seen.epoch.as_ref()).map(|(mut x, e)| {
            x.here = self.votes_here();
            x.need = need.map(|n| need_view(&n.1));
            x.min_bond = Micro(link::min_bond(self.seen.network.as_ref().map_or(0, |n| n.minted.0)));
            x.wait_ms = Some(link::unbond_ms(e.length_ms));
            if let Some(o) = self.seen.validator.as_ref().filter(|o| o.active) {
                if x.bond.0 > 0 {
                    x.state = ValidatorState::Active;
                }
                if x.here {
                    x.lock_vote = o.lock_vote;
                    x.lock_at_ms = self.seen.node.last_block_ms.map(|t| bhram_rpc::lock_time(self.lock.as_ref().map_or(&[], |n| &n.asks), t, None));
                }
            }
            x
        });
        v
    }

    /// Tell the window, if anything changed.
    pub fn publish(&mut self) {
        self.tell();
        let v = self.view();
        if !self.desk.is_open() {
            self.live.forget();
        }
        for p in v.payments.iter().filter(|p| p.state == PaymentState::Refused) {
            self.live.refused(&p.id, SystemClock.now_ms(), p.reason.as_deref().unwrap_or_default());
        }
        if self.last.as_ref() != Some(&v) {
            (self.push)(&v);
            self.last = Some(v);
        }
    }

    pub fn close(&mut self) {
        self.desk.lock();
        self.http.disconnect();
        if let Some(r) = &mut self.runner {
            r.stop();
        }
    }
}

/// Runs until every sender is gone.
pub fn work(mut core: Core, jobs: Receiver<Job>) {
    let mut next = std::time::Instant::now();
    loop {
        let wait = next.saturating_duration_since(std::time::Instant::now());
        match jobs.recv_timeout(wait) {
            Ok(job) => {
                job(&mut core);
                core.publish();
            }
            Err(RecvTimeoutError::Timeout) => {
                core.signals().behind(true);
                core.tick();
                core.signals().behind(false);
                core.publish();
                next = std::time::Instant::now() + TICK;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    core.close();
}

/// Locks now, whatever the worker is waiting for.
pub fn lock_now(jobs: &Sender<Job>, signals: &Arc<Signals>) -> Result<(), String> {
    signals.stop();
    let done = signals.clone();
    let r = ask(jobs, move |c| {
        c.desk.lock();
        done.go_on();
    });
    if r.is_err() {
        signals.go_on();
    }
    r
}

/// Run `f` on the worker and wait for its answer.
pub fn ask<T: Send + 'static>(
    jobs: &Sender<Job>,
    f: impl FnOnce(&mut Core) -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let gone = |_| "BHRAM is closing.".to_string();
    jobs.send(Box::new(move |c| {
        let _ = tx.send(f(c));
    }))
    .map_err(|_| "BHRAM is closing.".to_string())?;
    rx.recv().map_err(gone)
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod app_tests;
#[cfg(test)]
#[path = "network_tests.rs"]
mod network_tests;
#[cfg(test)]
#[path = "devnet_tests.rs"]
mod devnet_tests;
#[cfg(all(test, target_os = "linux"))]
#[path = "tor_tests.rs"]
mod tor_tests;
