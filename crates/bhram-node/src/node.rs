//! Puts the parts together and runs them until told to stop.
use crate::api::{now_ms, NodeApi};
use crate::config::Config;
use crate::core::Core;
use crate::keys::Secrets;
use crate::pieces::{Answers, Pieces};
use crate::route::{self, Out};
use crate::shared::{Shared, Taken};
use bhram_core::params::{HEARTBEAT_MS, MAX_BLOCK_BYTES};
use bhram_core::{Decode, Encode, KeyPair, Tx, TxKind};
use bhram_consensus::KeySigner;
use bhram_ledger::{Genesis, Ledger};
use bhram_net::{Message, Network, Offence, PeerId};
use bhram_rpc::{Access, Options as ApiOptions};
use bhram_store::{Options as StoreOptions, Store};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch, Semaphore};

pub const GENESIS: &str = "genesis.bhram";
pub const BLOCKS: &str = "blocks";
/// What this node has voted for. Each key has its own: another key's
/// record must never pass for this one's.
fn votes(dir: &Path, key: Option<&KeyPair>) -> PathBuf {
    let id = key.map(|k| k.commit().to_string()).unwrap_or_default();
    dir.join(format!("votes-{}.log", id.get(..16).unwrap_or("none")))
}
pub const PEERS: &str = "peers.json";

pub fn read_genesis(dir: &Path) -> Result<Genesis, String> {
    let path = dir.join(GENESIS);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let g = Genesis::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    g.validate().map_err(|e| e.to_string())?;
    Ok(g)
}
pub fn write_genesis(path: &Path, g: &Genesis) -> Result<(), String> {
    bhram_net::write_atomic(path, &g.to_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}
pub fn open_store(dir: &Path, g: &Genesis, cfg: &Config) -> Result<Store, bhram_store::StoreError> {
    let opts = StoreOptions {
        reserve_bytes: cfg.storage.min_free_mb.saturating_mul(1024 * 1024),
        ..StoreOptions::default()
    };
    Store::open(&dir.join(BLOCKS), bhram_core::NETWORK_ID, g.hash().0, opts)
}

pub struct Running {
    pub net: Network,
    pub shared: Arc<Shared>,
    stop: watch::Sender<bool>,
    voting: Option<std::thread::JoinHandle<()>>,
    route: Option<route::Route>,
    serving: tokio::task::JoinHandle<()>,
}

pub struct Start {
    pub dir: PathBuf,
    pub config: Config,
    pub secrets: Secrets,
    pub clock_offset_ms: i64,
}

pub async fn start(s: Start) -> Result<Running, String> {
    let genesis = read_genesis(&s.dir)?;
    let id = genesis.hash();
    let key = s
        .secrets
        .voting_key()
        .map_err(|e| e.to_string())?
        .map(Arc::new);
    let voter = key.as_ref().map(|k| k.commit());
    let (dir, config) = (s.dir.clone(), s.config.clone());
    // Opening may replay blocks for a while.
    let shared = tokio::task::spawn_blocking(move || {
        let store = open_store(&dir, &genesis, &config).map_err(|e| e.to_string())?;
        Shared::open(genesis, store, voter, !config.api.public).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    let shared = Arc::new(shared);
    let pieces = Pieces::open(&s.dir, bhram_core::Hash32(id.0), &s.secrets.node)
        .map_err(|e| e.to_string())?;
    shared.keep_pieces(pieces);
    let l = shared.ledger();
    tracing::info!(network = bhram_core::NETWORK_ID, genesis = %id, height = l.height(),
        voting = voter.is_some(), "node starting");

    // The API port first: if it is taken, nothing else has started.
    let listener = TcpListener::bind(s.config.api.listen)
        .await
        .map_err(|e| format!("cannot use {} for the API: {e}", s.config.api.listen))?;
    let api = listener.local_addr().map_err(|e| e.to_string())?;
    // Before anything can leave: how it may.
    let visitors = if s.config.route.visitors.is_empty() {
        None
    } else {
        let l = TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
        let at = l.local_addr().map_err(|e| e.to_string())?;
        Some((l, at))
    };
    let (out, route) = route::start(&s.dir, &s.config, visitors.as_ref().map(|v| v.1))?;
    let out = Arc::new(out);
    let net_cfg = s.config.net(id.0, *s.secrets.node, s.dir.join(PEERS))?;
    let (net, rx) = Network::start(net_cfg, Arc::new(Answers(shared.clone())))
        .await
        .map_err(|e| e.to_string())?;
    net.set_status(bhram_net::Status {
        height: l.height(),
        hash: l.tip().0,
    });
    let (stop, stopped) = watch::channel(false);
    let (wake, woken) = mpsc::channel(1);
    shared.connect(net.clone(), wake);

    let wal = votes(&s.dir, key.as_deref());
    let signer = key.map(KeySigner::new);
    if let Some(s) = signer.clone() {
        // The secrets it leads with take a second or more to make, which
        // must not happen when its turn comes.
        let l = shared.ledger();
        tokio::task::spawn_blocking(move || ready_to_lead(&s, &l))
            .await
            .map_err(|e| e.to_string())?;
    }
    let core = Core {
        shared: shared.clone(),
        net: net.clone(),
        wal,
        signer: signer.clone(),
        inbox: rx.consensus,
        wake: woken,
        stop: stopped.clone(),
        clock_offset_ms: s.clock_offset_ms,
    };
    let rt = tokio::runtime::Handle::current();
    let voting = std::thread::Builder::new()
        .name("voting".into())
        // Checking blocks recurses into script and signature code.
        .stack_size(8 * 1024 * 1024)
        .spawn(move || core.run(&rt))
        .map_err(|e| e.to_string())?;
    tokio::spawn(payments(shared.clone(), net.clone(), rx.txs));
    if let Some(s) = signer {
        tokio::spawn(leader_chains(shared.clone(), net.clone(), s, stopped.clone()));
    }
    if shared.feed.on() {
        tokio::spawn(watch_peers(shared.clone(), net.clone(), stopped.clone()));
    }
    tokio::spawn(duty(shared.clone(), net.clone(), stopped.clone()));
    tokio::spawn(housekeeping(
        shared.clone(),
        net.clone(),
        s.config.storage.keep_blocks,
        out.clone(),
        stopped.clone(),
    ));
    let opts = ApiOptions {
        access: if s.config.api.public {
            Access::Public
        } else {
            Access::Local
        },
        origins: s.config.api.origins.clone(),
        ..ApiOptions::default()
    };
    if let Some((l, _)) = visitors {
        let (api, mut until) = (Arc::new(NodeApi(shared.clone(), None)), stopped.clone());
        tokio::spawn(async move {
            let end = async move {
                let _ = until.wait_for(|s| *s).await;
            };
            if let Err(e) = bhram_rpc::serve_visitors(l, api, end).await {
                tracing::error!(error = %e, "the API for visitors stopped");
            }
        });
    }
    let backend = Arc::new(NodeApi(shared.clone(), Some(out)));
    let mut until = stopped;
    let serving = tokio::spawn(async move {
        let end = async move {
            let _ = until.wait_for(|s| *s).await;
        };
        if let Err(e) = bhram_rpc::serve(listener, backend, opts, end).await {
            tracing::error!(error = %e, "the API stopped");
        }
    });
    tracing::info!(%api, peer = %net.seed(), "node running");
    Ok(Running {
        net,
        shared,
        stop,
        voting: Some(voting),
        route,
        serving,
    })
}

impl Running {
    /// Stop voting, save the state, say goodbye to peers.
    pub async fn shutdown(mut self) {
        tracing::info!("stopping");
        self.stop.send_replace(true);
        self.shared.feed.close();
        if let Some(r) = self.route.take() {
            let _ = tokio::task::spawn_blocking(move || drop(r)).await;
        }
        if let Some(t) = self.voting.take() {
            let _ = tokio::task::spawn_blocking(move || t.join()).await;
        }
        self.net.shutdown().await;
        let _ = tokio::time::timeout(Duration::from_secs(5), &mut self.serving).await;
        tracing::info!("stopped");
    }
    /// A failed write closed the database, and there is room again.
    pub fn wants_restart(&self) -> bool {
        self.shared.trouble() == Some(crate::shared::Trouble::DiskFull)
            && !self.shared.store.writable()
            && self.shared.store.has_space()
    }
    /// The voting thread ended without being asked to.
    pub fn broken(&self) -> bool {
        self.voting.as_ref().is_none_or(|t| t.is_finished())
    }
}

/// Tells the app who came and who left.
async fn watch_peers(shared: Arc<Shared>, net: Network, mut stop: watch::Receiver<bool>) {
    let mut known: HashSet<PeerId> = HashSet::new();
    loop {
        let now: HashMap<PeerId, bool> = net.peers().iter().map(|p| (p.id, p.inbound)).collect();
        for id in known.iter().filter(|id| !now.contains_key(*id)) {
            shared.feed.peer(id.to_string(), None);
        }
        for (id, inbound) in now.iter().filter(|(id, _)| !known.contains(*id)) {
            shared.feed.peer(id.to_string(), Some(*inbound));
        }
        known = now.into_keys().collect();
        tokio::select! {
            _ = net.changed() => {}
            // A change while we were looking wakes nobody.
            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            _ = stop.changed() => return,
        }
    }
}

fn carries_proof(raw: &[u8]) -> bool {
    Tx::from_bytes(raw).is_ok_and(|t| matches!(t.kind(), TxKind::Module(_)))
}

/// Check payments from peers, two at a time, and pass good ones on.
async fn payments(shared: Arc<Shared>, net: Network, mut rx: mpsc::Receiver<Message>) {
    let slots = Arc::new(Semaphore::new(2));
    while let Some(m) = rx.recv().await {
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return;
        };
        let (shared, net) = (shared.clone(), net.clone());
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let (hash, taken) = shared.take(&m.bytes, m.quiet);
            let ours = m.from == net.id();
            if let Some(h) = hash {
                if ours {
                    shared.feed.handed(h, m.told, false);
                } else if !m.quiet {
                    shared.feed.came_back(h);
                }
            }
            match taken {
                Taken::Pending { new: true } if !ours => net.relay_tx(&m),
                // Went round in a circle: the network layer decides.
                Taken::Pending { new: false } if m.quiet && !ours => net.relay_tx(&m),
                // Only for what no honest node would pass on. Two nodes
                // may well disagree about which of two payments that
                // spend the same coins came first.
                Taken::Broken(why) if !ours => {
                    tracing::debug!(%why, "bad payment from a peer");
                    let bad = if hash.is_none() {
                        Offence::Forged
                    } else {
                        Offence::Invalid
                    };
                    net.report(m.from, bad);
                }
                // An honest node passes on only what it checked itself,
                // so this is a race, and rare. A proof costs far more to
                // check than to invent: who sends many is dropped.
                Taken::Refused(_) if !ours && carries_proof(&m.bytes) => {
                    net.report(m.from, Offence::Unhelpful);
                }
                _ => {}
            }
        });
    }
}

fn ready_to_lead(s: &KeySigner, l: &Ledger) {
    if let Some(c) = l.leader_chain(&s.key.commit()) {
        s.chain(c.number, c.first_height);
    }
}

/// Keeps this validator able to lead: registers the next leader chain
/// long before the present one ends, and shows an element of it if its
/// turn did not come for long. Both are free and need no wallet.
async fn leader_chains(
    shared: Arc<Shared>,
    net: Network,
    signer: KeySigner,
    mut stop: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(20)) => {}
            _ = stop.changed() => return,
        }
        let (shared, net, signer) = (shared.clone(), net.clone(), signer.clone());
        let done = tokio::task::spawn_blocking(move || {
            let l = shared.ledger();
            ready_to_lead(&signer, &l);
            let due = [signer.renewal(&l), signer.catch_up(&l)];
            for tx in due.into_iter().flatten() {
                let raw = tx.to_bytes();
                match shared.take(&raw, false).1 {
                    Taken::Pending { new } => {
                        if new {
                            tracing::info!(kind = ?tx.kind(), "sent, to go on leading blocks");
                        }
                        let _ = net.repeat_tx(&raw);
                    }
                    Taken::Final { .. } => {}
                    why => tracing::warn!(?why, "this validator will not be able to lead blocks"),
                }
            }
        });
        if done.await.is_err() {
            tracing::error!("the leader chain check failed");
        }
    }
}

/// Answers for the stakes that named this node's duty key, once an epoch
/// each. A few times a minute, because an epoch may be short.
async fn duty(shared: Arc<Shared>, net: Network, mut stop: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            _ = stop.changed() => return,
        }
        let (shared, net) = (shared.clone(), net.clone());
        let done = tokio::task::spawn_blocking(move || {
            let Some(p) = shared.pieces() else { return };
            for tx in p.answers(&shared).into_iter().chain(p.shows(&shared)) {
                let raw = tx.to_bytes();
                match shared.take(&raw, false).1 {
                    Taken::Pending { new } => {
                        if new {
                            tracing::info!(kind = ?tx.kind(), "sent for the duty");
                        }
                        let _ = net.repeat_tx(&raw);
                    }
                    Taken::Final { .. } => {}
                    why => tracing::warn!(?why, "a duty message was not taken"),
                }
            }
        });
        if done.await.is_err() {
            tracing::error!("answering for stakes failed");
        }
    }
}

/// Repeat what may have been lost; look after the pieces of history.
async fn housekeeping(
    shared: Arc<Shared>,
    net: Network,
    keep: u64,
    out: Arc<Out>,
    mut stop: watch::Receiver<bool>,
) {
    let mut tick = 0u64;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(10)) => {}
            _ = stop.changed() => return,
        }
        tick = tick.wrapping_add(1);
        let waiting: Vec<_> = shared.pool().all();
        for e in waiting.iter().filter(|e| !e.quiet).take(200) {
            if let Ok(n) = net.repeat_tx(&e.raw) {
                shared.feed.handed_again(e.hash, n);
            }
        }
        if let Out::Private(p) = &*out {
            let (p, shared) = (p.clone(), shared.clone());
            let _ = tokio::task::spawn_blocking(move || p.go_on(&shared)).await;
        }
        // Every minute brings a block, payments or not. If none comes,
        // the peers we have may be hiding it.
        let ledger = shared.ledger();
        let last = ledger.time_ms().max(shared.genesis.time_ms);
        if now_ms().saturating_sub(last) > HEARTBEAT_MS.saturating_mul(3) {
            net.look_around();
        }
        drop(ledger);
        if tick.is_multiple_of(30) {
            let shared = shared.clone();
            let _ = tokio::task::spawn_blocking(move || {
                // Younger ones may still be needed as evidence.
                let below = shared.ledger().oldest_evidence_height();
                match shared.store.prune_commits(below, MAX_BLOCK_BYTES / 2) {
                    Ok((0, _)) => {}
                    Ok((n, bytes)) => tracing::info!(count = n, bytes, "old certificates dropped"),
                    Err(e) => tracing::warn!(error = %e, "old certificates not dropped"),
                }
            })
            .await;
        }
        // A minute after the start, then every five.
        if tick % 30 == 6 {
            let shared = shared.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(p) = shared.pieces() {
                    p.look_after(&shared, keep);
                }
            })
            .await;
        }
    }
}
