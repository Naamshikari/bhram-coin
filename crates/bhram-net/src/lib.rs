//! BHRAM peer network.
//!
//! Why iroh: links are QUIC with TLS 1.3 where both sides prove the key
//! that names them, the key exchange is hybrid post-quantum
//! (X25519MLKEM768), and it brings hole punching with an end-to-end
//! encrypted relay fallback, so a home computer can take part without
//! opening ports. libp2p offers the same pieces but as many protocols to
//! assemble and bound one by one; bare quinn would leave NAT traversal
//! and key-named certificates for us to write.
//!
//! What this crate promises its user:
//! * Every message comes from the peer named with it.
//! * Memory per peer and the number of peers are bounded.
//! * Nothing a peer claims is trusted. Messages are handed up as bytes,
//!   and are passed on to others only when the node says they are good.
#![forbid(unsafe_code)]

mod addr;
mod book;
pub mod growth;
mod limit;
mod link;
mod quic;
#[cfg(test)]
mod siege;
#[cfg(test)]
mod spies;
mod stem;
mod wire;

pub use addr::{BadSeed, Group, PeerAddr, PeerId, Seed};
pub use book::{unix_now, write_atomic};
pub use bytes::Bytes;
pub use iroh::RelayUrl;
pub use link::{Knock, Later, Link, LinkError, Reader, Transport, Writer};
pub use wire::{Status, MAX_CONSENSUS, MAX_REQUEST, MAX_RESPONSE, MAX_TX};

use addr::is_local;
use book::{Book, Source};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use growth::{Flow, Shoot};
use limit::Bucket;
use quic::Quic;
use stem::{Step, Stem};
use lru::LruCache;
use n0_future::StreamExt;
use sha3::{Digest, Sha3_256};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, watch, Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::{timeout, Instant};
use wire::{Kind, ReadFail, Told};

const HANDSHAKE: Duration = Duration::from_secs(10);
const FRAME_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_secs(1);
const TELL_EVERY: Duration = Duration::from_secs(120);
/// A link this old may be the first one after a restart.
const ANCHOR_AGE: Duration = Duration::from_secs(600);
/// Between two extra links tried because nothing new arrives.
const LOOK_AROUND: Duration = Duration::from_secs(60);
const BAN: Duration = Duration::from_secs(30 * 60);
const MAX_BANS: usize = 4096;
const MAX_HANDSHAKES: usize = 64;
/// Bytes of one peer's payments waiting for the node at any time.
const PEER_BUDGET: usize = 5 * 1024 * 1024;
/// The same for votes and blocks, apart, so that neither holds up the
/// other. The room beside the largest message is for the votes that wait
/// before it, or it could not come in until the last of them is read.
const CONSENSUS_BUDGET: usize = MAX_CONSENSUS + PEER_BUDGET;
const _: () = assert!(PEER_BUDGET >= MAX_TX);
/// Smallest cost of a message, so tiny ones cannot flood the queues.
const MIN_COST: usize = 64 * 1024;
const SEEN: usize = 32 * 1024;
const PEER_KNOWN: usize = 8 * 1024;
const BAN_SCORE: i32 = -100;

/// QUIC close codes, for the other side's log.
const CLOSE_BYE: u32 = 0;
const CLOSE_FULL: u32 = 1;
const CLOSE_BROKE_RULES: u32 = 2;
const CLOSE_DUPLICATE: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Relays {
    /// Direct links only (local network, or an open port).
    #[default]
    Off,
    /// Free public relays run by the iroh project. They pass encrypted
    /// packets and see addresses and sizes, never content.
    Public,
    Custom(Vec<RelayUrl>),
}

#[derive(Clone, Debug)]
pub struct Config {
    pub network: String,
    pub genesis: [u8; 32],
    /// Names this node to others. Separate from any wallet or validator
    /// key: leaking it exposes no money and no votes.
    pub secret: [u8; 32],
    pub listen: Vec<SocketAddr>,
    pub seeds: Vec<Seed>,
    pub relays: Relays,
    /// Find peers on the local network without any configuration.
    pub lan: bool,
    pub book: Option<PathBuf>,
    pub max_inbound: usize,
    pub max_outbound: usize,
    /// Inbound links from one neighbourhood (see [`Group`]).
    pub max_per_group: usize,
    /// Send payments on a quiet first leg before telling everyone.
    pub stem: bool,
}
impl Config {
    pub fn new(network: &str, genesis: [u8; 32], secret: [u8; 32]) -> Self {
        Self {
            network: network.to_owned(),
            genesis,
            secret,
            listen: vec![],
            seeds: vec![],
            relays: Relays::Off,
            lan: false,
            book: None,
            max_inbound: 32,
            max_outbound: 8,
            max_per_group: 4,
            stem: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("cannot open the network port: {0}")]
    Bind(String),
    #[error(
        "UDP port {} is used by another program, perhaps another BHRAM node. Stop that one, \
         or choose another port (--listen, or `listen` in config.toml)", .0.port()
    )]
    PortInUse(SocketAddr),
    #[error("not connected to that peer")]
    NotConnected,
    #[error("the peer did not answer in time")]
    Timeout,
    #[error("the peer refused or gave no usable answer")]
    BadAnswer,
    #[error("the message is too large")]
    TooLarge,
}

/// Answers questions from peers. Runs on a blocking thread, so reading
/// the disk is fine.
pub trait Handler: Send + Sync + 'static {
    fn answer(&self, from: PeerId, question: &[u8]) -> Answer;
}
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Reply(Vec<u8>),
    /// We cannot say, or do not know this kind of question; a newer peer
    /// may ask it in good faith. Costs the peer nothing.
    Nothing,
    /// No honest software asks this.
    Nonsense,
}

/// A message from a peer. While it is alive it counts against that
/// peer's memory budget.
#[derive(Debug)]
pub struct Message {
    pub from: PeerId,
    pub bytes: Bytes,
    /// Still on its quiet first leg: check it, then call
    /// [`Network::relay_tx`], but do not show it to anyone or put it in
    /// a block. It comes again, with `false` here, once it is public.
    pub quiet: bool,
    /// Of a payment our own node made public: how many peers got it.
    pub told: usize,
    hash: [u8; 32],
    _budget: OwnedSemaphorePermit,
}

/// What a peer did wrong, as judged by the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offence {
    /// Cannot come from honest software: forged or unparsable bytes.
    Forged,
    /// Could be an honest race, bad only in quantity.
    Invalid,
    /// Slow or no answer.
    Unhelpful,
}
impl Offence {
    fn cost(self) -> i32 {
        match self {
            Offence::Forged => 100,
            Offence::Invalid => 10,
            Offence::Unhelpful => 5,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PeerInfo {
    pub id: PeerId,
    pub inbound: bool,
    /// Address in use; `None` while relayed.
    pub ip: Option<SocketAddr>,
    pub connected_secs: u64,
    pub score: i32,
    pub status: Status,
    pub rtt_ms: Option<u64>,
}

pub struct Receivers {
    pub consensus: mpsc::Receiver<Message>,
    pub txs: mpsc::Receiver<Message>,
}

struct Peer {
    link: Arc<dyn Link>,
    inbound: bool,
    group: Group,
    local: bool,
    since: Instant,
    consensus: mpsc::Sender<Bytes>,
    gossip: mpsc::Sender<Bytes>,
    known: LruCache<[u8; 32], ()>,
    score: i32,
    status: Status,
    useful: u64,
    /// How it does, for `growth`; judged only on outgoing links that
    /// are not `kept`.
    flow: Flow,
    kept: bool,
}

struct State {
    peers: HashMap<PeerId, Peer>,
    dialing: HashSet<PeerId>,
    book: Book,
    seen: LruCache<[u8; 32], ()>,
    stem: Stem,
    banned: HashMap<PeerId, Instant>,
    banned_ips: HashMap<IpAddr, Instant>,
    /// When to try one more link than we need.
    explore: Instant,
    looked: Instant,
}

struct Shared {
    me: PeerId,
    carriers: Vec<Arc<dyn Transport>>,
    cfg: Config,
    /// Counts payments we put in our own queue.
    own_budget: Arc<Semaphore>,
    state: Mutex<State>,
    handler: Arc<dyn Handler>,
    consensus: mpsc::Sender<Message>,
    txs: mpsc::Sender<Message>,
    status: watch::Sender<Status>,
    changed: Notify,
    handshakes: AtomicUsize,
    dropped: AtomicU64,
    stop: watch::Sender<bool>,
}

/// Handle to the running network. Cheap to clone.
#[derive(Clone)]
pub struct Network(Arc<Shared>);

/// The public name that belongs to a node's secret.
pub fn peer_id(secret: &[u8; 32]) -> PeerId {
    iroh::SecretKey::from_bytes(secret).public()
}
fn cap(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap_or(NonZeroUsize::MIN)
}
fn hash_of(kind: Kind, bytes: &[u8]) -> [u8; 32] {
    let mut h = Sha3_256::new();
    h.update([match kind {
        Kind::Tx | Kind::StemTx => 1u8,
        _ => 2,
    }]);
    h.update(bytes);
    h.finalize().into()
}
impl Network {
    pub async fn start(
        cfg: Config,
        handler: Arc<dyn Handler>,
    ) -> Result<(Self, Receivers), NetError> {
        // Another genesis is another protocol: such peers cannot even
        // finish the handshake.
        let tag: String = cfg.genesis.iter().take(8).map(|b| format!("{b:02x}")).collect();
        let alpn = format!("bhram/{}/{tag}/1", cfg.network).into_bytes();
        let quic = Quic::bind(&cfg.secret, alpn, &cfg.listen, &cfg.relays, cfg.max_inbound == 0).await?;
        let endpoint = quic.endpoint.clone();
        let lan_on = cfg.lan;
        let (net, rx) = Self::start_on(cfg, vec![Arc::new(quic)], handler);
        if lan_on {
            lan(&net.0, &endpoint, &tag);
        }
        Ok((net, rx))
    }

    /// Run over other carriers. Each must name peers by the key made
    /// from `cfg.secret`.
    pub fn start_on(
        cfg: Config,
        carriers: Vec<Arc<dyn Transport>>,
        handler: Arc<dyn Handler>,
    ) -> (Self, Receivers) {
        let me = iroh::SecretKey::from_bytes(&cfg.secret).public();
        let mut book = Book::open(cfg.book.clone());
        for s in &cfg.seeds {
            if s.id != me {
                book.add(PeerAddr::new(s.id), Source::Config);
            }
        }
        let room = cfg
            .max_inbound
            .saturating_add(cfg.max_outbound)
            .saturating_mul(PEER_BUDGET / MIN_COST)
            .clamp(64, 16 * 1024);
        let (consensus, consensus_rx) = mpsc::channel(room);
        let (txs, txs_rx) = mpsc::channel(room);
        let shared = Arc::new(Shared {
            me,
            carriers,
            own_budget: Arc::new(Semaphore::new(PEER_BUDGET)),
            state: Mutex::new(State {
                peers: HashMap::new(),
                dialing: HashSet::new(),
                book,
                seen: LruCache::new(cap(SEEN)),
                stem: Stem::new(),
                banned: HashMap::new(),
                banned_ips: HashMap::new(),
                explore: Instant::now() + growth::next_try(&mut rand::rng()),
                looked: Instant::now(),
            }),
            handler,
            consensus,
            txs,
            status: watch::Sender::new(Status::default()),
            changed: Notify::new(),
            handshakes: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
            stop: watch::Sender::new(false),
            cfg,
        });
        for c in &shared.carriers {
            tokio::spawn(accept_loop(shared.clone(), c.clone()));
        }
        tokio::spawn(maintain(shared.clone()));
        (
            Self(shared),
            Receivers {
                consensus: consensus_rx,
                txs: txs_rx,
            },
        )
    }

    pub fn id(&self) -> PeerId {
        self.0.me
    }
    /// What to give someone who wants to connect here.
    pub fn seed(&self) -> Seed {
        let a = self.0.own_addr();
        Seed {
            id: a.id,
            hosts: a.ips.iter().map(ToString::to_string).collect(),
        }
    }
    pub fn peers(&self) -> Vec<PeerInfo> {
        let s = self.0.lock();
        s.peers
            .iter()
            .map(|(id, p)| {
                PeerInfo {
                    id: *id,
                    inbound: p.inbound,
                    ip: p.link.ip(),
                    connected_secs: p.since.elapsed().as_secs(),
                    score: p.score,
                    status: p.status,
                    rtt_ms: p.link.rtt().and_then(|d| u64::try_from(d.as_millis()).ok()),
                }
            })
            .collect()
    }
    /// Resolves when a peer came, went, or reported a new height.
    pub async fn changed(&self) {
        self.0.changed.notified().await;
    }
    /// Messages not sent because a peer was too slow to take them.
    pub fn dropped(&self) -> u64 {
        self.0.dropped.load(Ordering::Relaxed)
    }

    /// Our own newest final block, told to every peer.
    pub fn set_status(&self, status: Status) {
        self.0.status.send_replace(status);
    }
    /// Send to every peer that does not have it yet.
    pub fn broadcast_tx(&self, tx: &[u8]) -> Result<usize, NetError> {
        self.0.spread(Kind::Tx, tx, None, false)
    }
    /// Send a payment that starts at this node: quietly first, if that
    /// is on, so that nobody can tell it came from here. True if it set
    /// out on that quiet leg; otherwise it was told to everyone and comes
    /// back to us as a [`Message`].
    pub fn submit_tx(&self, tx: &[u8]) -> Result<bool, NetError> {
        if tx.len() > MAX_TX {
            return Err(NetError::TooLarge);
        }
        let tx = Bytes::copy_from_slice(tx);
        Ok(self.0.walk(tx, None))
    }
    pub fn broadcast_consensus(&self, msg: &[u8]) -> Result<usize, NetError> {
        self.0.spread(Kind::Consensus, msg, None, false)
    }
    /// To one peer only.
    pub fn send_consensus(&self, to: PeerId, msg: &[u8]) -> Result<(), NetError> {
        let frame = wire::frame(Kind::Consensus, msg).ok_or(NetError::TooLarge)?;
        let s = self.0.lock();
        let p = s.peers.get(&to).ok_or(NetError::NotConnected)?;
        p.consensus.try_send(frame).map_err(|_| {
            self.0.dropped.fetch_add(1, Ordering::Relaxed);
            NetError::Timeout
        })
    }
    /// Say again what may have been lost, ignoring what peers were sent
    /// before. The caller decides how often.
    pub fn repeat_consensus(&self, msg: &[u8]) -> Result<usize, NetError> {
        self.0.forget(hash_of(Kind::Consensus, msg));
        self.0.spread(Kind::Consensus, msg, None, false)
    }
    pub fn repeat_tx(&self, tx: &[u8]) -> Result<usize, NetError> {
        self.0.forget(hash_of(Kind::Tx, tx));
        self.0.spread(Kind::Tx, tx, None, false)
    }
    /// Pass on a message the node has checked.
    pub fn relay_tx(&self, m: &Message) {
        if m.quiet {
            let _ = self.0.walk(m.bytes.clone(), Some(m.from));
            return;
        }
        self.0.brought(m);
        let _ = self.0.spread(Kind::Tx, &m.bytes, Some((m.from, m.hash)), false);
    }
    pub fn relay_consensus(&self, m: &Message) {
        self.0.brought(m);
        let _ = self
            .0
            .spread(Kind::Consensus, &m.bytes, Some((m.from, m.hash)), false);
    }
    /// The same to those that had it before too: a question that is asked
    /// again, because an answer was lost.
    pub fn relay_again(&self, m: &Message) {
        let _ = self
            .0
            .spread(Kind::Consensus, &m.bytes, Some((m.from, m.hash)), true);
    }

    /// Ask one peer something. The answer is untrusted.
    pub async fn ask(&self, peer: PeerId, question: &[u8]) -> Result<Vec<u8>, NetError> {
        if question.len() > MAX_REQUEST {
            return Err(NetError::TooLarge);
        }
        let link = {
            let s = self.0.lock();
            let p = s.peers.get(&peer).ok_or(NetError::NotConnected)?;
            p.link.clone()
        };
        let work = async {
            let (mut tx, rx) = link.ask().await.map_err(|_| NetError::NotConnected)?;
            tx.write_all(question)
                .await
                .map_err(|_| NetError::BadAnswer)?;
            tx.shutdown().await.map_err(|_| NetError::BadAnswer)?;
            wire::read_answer(rx).await.ok_or(NetError::BadAnswer)
        };
        timeout(REQUEST_TIMEOUT, work)
            .await
            .map_err(|_| NetError::Timeout)?
    }

    /// The node found something wrong with what this peer sent.
    pub fn report(&self, peer: PeerId, offence: Offence) {
        self.0.punish(peer, offence);
    }
    /// The peer gave something useful; it is kept when slots run out.
    pub fn thank(&self, peer: PeerId) {
        if let Some(p) = self.0.lock().peers.get_mut(&peer) {
            p.useful = p.useful.saturating_add(1);
            p.score = p.score.saturating_add(1).min(20);
        }
    }

    /// Nothing new has come for too long. Perhaps nothing happened,
    /// perhaps all our peers keep it from us: try one more link soon,
    /// at most one a minute.
    pub fn look_around(&self) {
        let mut s = self.0.lock();
        let now = Instant::now();
        if now >= s.looked + LOOK_AROUND {
            s.looked = now;
            s.explore = now;
        }
    }

    /// Close every link politely and save the address book.
    pub async fn shutdown(&self) {
        self.0.stop.send_replace(true);
        self.0.save_book().await;
        for p in self.0.lock().peers.values() {
            p.link.close(CLOSE_BYE, b"bye");
        }
        for c in &self.0.carriers {
            let _ = timeout(Duration::from_secs(3), c.shut()).await;
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing panics while holding it; if something ever did, the
        // maps are still consistent enough to keep serving peers.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }
    fn own_addr(&self) -> PeerAddr {
        let mut a = PeerAddr::new(self.me);
        for c in &self.carriers {
            c.describe(&mut a);
        }
        a
    }
    fn clean(&self, a: PeerAddr, teller_is_local: bool) -> PeerAddr {
        a.sanitise(teller_is_local, |h| {
            self.carriers.iter().any(|c| c.accepts_hint(h))
        })
    }

    /// One step of a payment's quiet leg.
    fn walk(&self, tx: Bytes, from: Option<PeerId>) -> bool {
        let hash = hash_of(Kind::Tx, &tx);
        let walked = {
            let mut s = self.lock();
            if s.seen.contains(&hash) {
                return false; // already public
            }
            let outbound: Vec<PeerId> = s
                .peers
                .iter()
                .filter(|(_, p)| !p.inbound)
                .map(|(id, _)| *id)
                .collect();
            let step = if self.cfg.stem {
                s.stem.step(hash, &tx, from, &outbound, Instant::now())
            } else {
                Step::Shout
            };
            match step {
                Step::Walk(to) => wire::frame(Kind::StemTx, &tx).is_some_and(|f| {
                    s.peers
                        .get(&to)
                        .is_some_and(|p| p.gossip.try_send(f).is_ok())
                }),
                Step::Shout => false,
            }
        };
        if !walked {
            self.shout(tx);
        }
        walked
    }
    /// Tell everyone, and our own node, that a payment is public.
    fn shout(&self, tx: Bytes) {
        let hash = hash_of(Kind::Tx, &tx);
        self.lock().stem.told(&hash);
        let told = self.spread(Kind::Tx, &tx, None, false).unwrap_or(0);
        let cost = u32::try_from(tx.len().max(MIN_COST)).unwrap_or(u32::MAX);
        if let Ok(budget) = self.own_budget.clone().try_acquire_many_owned(cost) {
            let _ = self.txs.try_send(Message {
                from: self.me,
                bytes: tx,
                quiet: false,
                told,
                hash,
                _budget: budget,
            });
        }
    }

    /// A message this peer brought first turned out to be valid.
    fn brought(&self, m: &Message) {
        if let Some(p) = self.lock().peers.get_mut(&m.from) {
            p.flow.brought(Instant::now());
        }
    }

    fn forget(&self, hash: [u8; 32]) {
        for p in self.lock().peers.values_mut() {
            p.known.pop(&hash);
        }
    }

    fn spread(
        &self,
        kind: Kind,
        bytes: &[u8],
        origin: Option<(PeerId, [u8; 32])>,
        again: bool,
    ) -> Result<usize, NetError> {
        let hash = origin.map_or_else(|| hash_of(kind, bytes), |(_, h)| h);
        let frame = wire::frame(kind, bytes).ok_or(NetError::TooLarge)?;
        let mut s = self.lock();
        s.seen.put(hash, ());
        let mut sent = 0usize;
        for p in s.peers.values_mut() {
            let brought = origin.is_some_and(|(from, _)| from == p.link.peer());
            if brought || (p.known.contains(&hash) && !again) {
                continue;
            }
            let queue = match kind {
                Kind::Consensus => &p.consensus,
                _ => &p.gossip,
            };
            if queue.try_send(frame.clone()).is_ok() {
                p.known.put(hash, ());
                sent = sent.saturating_add(1);
            } else {
                p.flow.failed(Instant::now());
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(sent)
    }

    fn punish(&self, id: PeerId, offence: Offence) {
        let mut s = self.lock();
        let Some(p) = s.peers.get_mut(&id) else {
            return;
        };
        p.score = p.score.saturating_sub(offence.cost());
        p.flow.failed(Instant::now());
        if p.score > BAN_SCORE.saturating_add(20) && offence != Offence::Forged {
            return;
        }
        tracing::info!(peer = %id.fmt_short(), ?offence, "peer banned");
        let ip = p.link.ip().map(|a| a.ip());
        p.link.close(CLOSE_BROKE_RULES, b"broke the rules");
        s.peers.remove(&id);
        let until = Instant::now() + BAN;
        if s.banned.len() < MAX_BANS {
            s.banned.insert(id, until);
        }
        // A new key is free, a new address less so. Local addresses are
        // left alone: that would lock out every other local program.
        if let Some(ip) = ip.filter(|ip| !is_local(*ip)) {
            if s.banned_ips.len() < MAX_BANS {
                s.banned_ips.insert(ip, until);
            }
        }
        drop(s);
        self.changed.notify_waiters();
    }

    /// Decide whether a finished handshake becomes a peer.
    fn admit(
        self: &Arc<Self>,
        link: &Arc<dyn Link>,
        inbound: bool,
        ip: Option<SocketAddr>,
    ) -> Result<Queues, u32> {
        let id = link.peer();
        let group = Group::of(ip.map(|a| a.ip()));
        let now = Instant::now();
        let mut s = self.lock();
        if s.banned.get(&id).is_some_and(|t| *t > now) {
            return Err(CLOSE_BROKE_RULES);
        }
        if let Some(old) = s.peers.get(&id) {
            // Both dialled at once: both sides keep the link opened by
            // the smaller key. Same direction again means the peer
            // restarted, so the new link wins.
            let keep_new = old.inbound == inbound || (id < self.me) == inbound;
            if !keep_new {
                return Err(CLOSE_DUPLICATE);
            }
            old.link.close(CLOSE_DUPLICATE, b"replaced");
            s.peers.remove(&id);
        } else if inbound {
            let in_group = s
                .peers
                .values()
                .filter(|p| p.inbound && p.group == group)
                .count();
            // Relayed peers have no address to tell them apart, so they
            // share at most half of the slots.
            let group_max = match group {
                Group::Relay => (self.cfg.max_inbound / 2).max(1),
                _ => self.cfg.max_per_group,
            };
            if in_group >= group_max {
                return Err(CLOSE_FULL);
            }
            let taken = s.peers.values().filter(|p| p.inbound).count();
            if taken >= self.cfg.max_inbound {
                let Some(out) = evict(&s.peers, group) else {
                    return Err(CLOSE_FULL);
                };
                if let Some(p) = s.peers.remove(&out) {
                    p.link.close(CLOSE_FULL, b"full");
                }
            }
        }
        let steady = s.peers.values().filter(|p| !p.inbound && p.kept).count();
        let kept = !inbound
            && (steady < growth::steady_slots(self.cfg.max_outbound)
                || self.cfg.seeds.iter().any(|x| x.id == id));
        let (consensus, consensus_rx) = mpsc::channel(512);
        let (gossip, gossip_rx) = mpsc::channel(1024);
        s.peers.insert(
            id,
            Peer {
                link: link.clone(),
                inbound,
                group,
                local: ip.is_some_and(|a| is_local(a.ip())),
                since: now,
                consensus,
                gossip,
                known: LruCache::new(cap(PEER_KNOWN)),
                score: 0,
                status: Status::default(),
                useful: 0,
                flow: Flow::new(now),
                kept,
            },
        );
        Ok(Queues {
            consensus: consensus_rx,
            gossip: gossip_rx,
        })
    }

    async fn save_book(&self) {
        let job = self.lock().book.take_save();
        if let Some((path, bytes)) = job {
            let done = tokio::task::spawn_blocking(move || write_atomic(&path, &bytes)).await;
            if !matches!(done, Ok(Ok(()))) {
                tracing::warn!("address book not saved");
            }
        }
    }

    fn told(&self) -> Option<Bytes> {
        let me = self.own_addr();
        let others = self.lock().book.sample(wire::MAX_TOLD);
        wire::encode(Kind::Peers, &Told { me, others })
    }
}

struct Queues {
    consensus: mpsc::Receiver<Bytes>,
    gossip: mpsc::Receiver<Bytes>,
}

/// Who gives up an inbound slot for a newcomer: the newest, least useful
/// peer of the most crowded neighbourhood. If no neighbourhood is more
/// crowded than the newcomer's own would become, nobody does, so a crowd
/// cannot push others out.
fn evict(peers: &HashMap<PeerId, Peer>, newcomer: Group) -> Option<PeerId> {
    let mut size: HashMap<Group, usize> = HashMap::new();
    for p in peers.values().filter(|p| p.inbound) {
        let n = size.entry(p.group).or_default();
        *n = n.saturating_add(1);
    }
    let own = size.get(&newcomer).copied().unwrap_or(0).saturating_add(1);
    let (group, n) = size.into_iter().max_by_key(|(_, n)| *n)?;
    if n <= own {
        return None;
    }
    peers
        .iter()
        .filter(|(_, p)| p.inbound && p.group == group)
        .min_by_key(|(_, p)| (p.useful, std::cmp::Reverse(p.since)))
        .map(|(id, _)| *id)
}

async fn accept_loop(net: Arc<Shared>, carrier: Arc<dyn Transport>) {
    while let Some(knock) = carrier.next().await {
        if net.stopped() {
            knock.ignore();
            continue;
        }
        let busy = net.handshakes.load(Ordering::Relaxed);
        let ip = knock.ip();
        let banned = ip.is_some_and(|a| {
            let now = Instant::now();
            net.lock().banned_ips.get(&a.ip()).is_some_and(|t| *t > now)
        });
        if banned || busy >= MAX_HANDSHAKES || net.cfg.max_inbound == 0 {
            knock.ignore();
            continue;
        }
        // Under load, make the sender prove its address before we spend
        // any work on it.
        if ip.is_some() && busy >= MAX_HANDSHAKES / 4 && !knock.ip_proven() {
            knock.prove_ip();
            continue;
        }
        net.handshakes.fetch_add(1, Ordering::Relaxed);
        let net = net.clone();
        tokio::spawn(async move {
            let link = timeout(HANDSHAKE, knock.open()).await;
            net.handshakes.fetch_sub(1, Ordering::Relaxed);
            if let Ok(Some(link)) = link {
                run_peer(net, link, true, ip).await;
            }
        });
    }
}

/// Once a second: dial if short of peers, notice sleep, save the book.
async fn maintain(net: Arc<Shared>) {
    let mut stop = net.stop.subscribe();
    let mut last_wall = SystemTime::now();
    let mut last_mono = Instant::now();
    let mut ticks = 0u64;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(TICK) => {}
            _ = stop.changed() => return,
        }
        ticks = ticks.wrapping_add(1);
        let slept = {
            let wall = last_wall.elapsed().unwrap_or_default();
            let mono = last_mono.elapsed();
            last_wall = SystemTime::now();
            last_mono = Instant::now();
            wall > Duration::from_secs(20) || mono > Duration::from_secs(20)
        };
        if slept {
            tracing::info!("back after a pause, reconnecting");
            net.lock().book.forget_failures();
            for c in &net.carriers {
                c.wake().await;
            }
        }
        {
            let now = Instant::now();
            let mut s = net.lock();
            s.banned.retain(|_, t| *t > now);
            s.banned_ips.retain(|_, t| *t > now);
            if ticks.is_multiple_of(30) {
                for p in s.peers.values_mut().filter(|p| p.score < 0) {
                    p.score = p.score.saturating_add(1);
                }
            }
        }
        let overdue = net.lock().stem.overdue(Instant::now());
        for tx in overdue {
            net.shout(tx);
        }
        trim(&net);
        for addr in pick(&net) {
            tokio::spawn(dial(net.clone(), addr));
        }
        if ticks.is_multiple_of(30) {
            keep_anchors(&net);
            net.save_book().await;
        }
    }
}
/// Note the steady links that have lasted longest, for the next start.
fn keep_anchors(net: &Arc<Shared>) {
    let mut s = net.lock();
    let mut old: Vec<(Instant, PeerId)> = s
        .peers
        .iter()
        .filter(|(_, p)| !p.inbound && p.kept && p.since.elapsed() >= ANCHOR_AGE)
        .map(|(id, p)| (p.since, *id))
        .collect();
    // While cut off, the ones noted before stay noted.
    if !old.is_empty() {
        old.sort_unstable_by_key(|(since, _)| *since);
        let ids: Vec<PeerId> = old.into_iter().map(|(_, id)| id).collect();
        s.book.anchor(&ids);
    }
}
/// After a new link had its trial, give up the poorest.
fn trim(net: &Arc<Shared>) {
    let now = Instant::now();
    let mut s = net.lock();
    let links: Vec<Shoot<PeerId>> = s
        .peers
        .iter()
        .filter(|(_, p)| !p.inbound)
        .map(|(id, p)| Shoot {
            id: *id,
            kept: p.kept,
            since: p.since,
            strength: p.flow.strength(now, p.link.rtt()),
        })
        .collect();
    let out = growth::weakest(&links, net.cfg.max_outbound, now, &mut rand::rng());
    if let Some(p) = out.and_then(|id| s.peers.remove(&id)) {
        p.link.close(CLOSE_BYE, b"found a better link");
        drop(s);
        net.changed.notify_waiters();
    }
}
fn pick(net: &Arc<Shared>) -> Vec<PeerAddr> {
    let mut s = net.lock();
    let outbound: Vec<Group> = s
        .peers
        .values()
        .filter(|p| !p.inbound)
        .map(|p| p.group)
        .collect();
    let want = net
        .cfg
        .max_outbound
        .saturating_sub(outbound.len().saturating_add(s.dialing.len()));
    let now = Instant::now();
    let (want, hungry) = if want > 0 {
        // Most links lost at once: do not wait out long pauses.
        (want, outbound.len() < net.cfg.max_outbound / 2)
    } else if outbound.len() <= net.cfg.max_outbound && s.dialing.is_empty() && now >= s.explore {
        s.explore = now + growth::next_try(&mut rand::rng());
        (1, false)
    } else {
        return vec![];
    };
    let me = net.me;
    let list = s.book.candidates(
        want,
        |id| {
            *id == me
                || s.peers.contains_key(id)
                || s.dialing.contains(id)
                || s.banned.contains_key(id)
        },
        &outbound,
        hungry,
    );
    s.dialing.extend(list.iter().map(|a| a.id));
    list
}

async fn dial(net: Arc<Shared>, addr: PeerAddr) {
    let id = addr.id;
    let mut addr = addr;
    // Names in the configuration are looked up on every attempt, so a
    // seed may change its address.
    if let Some(seed) = net.cfg.seeds.iter().find(|s| s.id == id) {
        for host in &seed.hosts {
            let found = timeout(HANDSHAKE, tokio::net::lookup_host(host.clone())).await;
            if let Ok(Ok(list)) = found {
                addr.ips.extend(list.take(4));
            }
        }
        addr.ips.sort_unstable();
        addr.ips.dedup();
    }
    let mut link = None;
    for c in net.carriers.iter().filter(|c| c.can_dial(&addr)) {
        match timeout(HANDSHAKE, c.dial(addr.clone())).await {
            // A carrier must never hand back someone else.
            Ok(Ok(l)) if l.peer() == id => {
                link = Some(l);
                break;
            }
            Ok(Err(e)) => {
                tracing::debug!(peer = %id.fmt_short(), via = c.name(), error = %e, "dial failed");
            }
            _ => {}
        }
    }
    {
        let mut s = net.lock();
        s.dialing.remove(&id);
        match &link {
            Some(l) => s.book.succeeded(&id, l.ip()),
            None => s.book.failed(&id),
        }
    }
    if let Some(link) = link {
        let ip = link.ip();
        run_peer(net, link, false, ip).await;
    }
}

/// Lives as long as the link.
async fn run_peer(net: Arc<Shared>, link: Arc<dyn Link>, inbound: bool, ip: Option<SocketAddr>) {
    if net.stopped() {
        link.close(CLOSE_BYE, b"bye");
        return;
    }
    let id = link.peer();
    let queues = match net.admit(&link, inbound, ip) {
        Ok(q) => q,
        Err(code) => {
            link.close(code, b"");
            // That we have no room for its call says nothing about ours.
            if !inbound && code != CLOSE_DUPLICATE {
                net.lock().book.failed(&id);
            }
            return;
        }
    };
    tracing::info!(peer = %id.fmt_short(), inbound, "peer connected");
    net.changed.notify_waiters();
    let started = Instant::now();
    let end = tokio::select! {
        r = send_consensus(link.as_ref(), queues.consensus) => r,
        r = send_gossip(&net, link.as_ref(), queues.gossip) => r,
        r = receive(&net, link.as_ref()) => r,
        r = answer(&net, link.as_ref()) => r,
        _ = link.closed() => Err(ReadFail::Closed),
    };
    if end == Err(ReadFail::Malformed) {
        net.punish(id, Offence::Forged);
    }
    link.close(CLOSE_BYE, b"");
    {
        let mut s = net.lock();
        let mine = s
            .peers
            .get(&id)
            .is_some_and(|p| Arc::ptr_eq(&p.link, &link));
        if mine {
            s.peers.remove(&id);
        }
        // Accepting and hanging up at once is not success. A link we gave
        // up for a better one to the same peer is no failure.
        if mine && !inbound && started.elapsed() < Duration::from_secs(5) {
            s.book.failed(&id);
        }
    }
    tracing::info!(peer = %id.fmt_short(), "peer gone");
    net.changed.notify_waiters();
}

type LinkEnd = Result<(), ReadFail>;
async fn write(s: &mut Writer, bytes: &[u8]) -> LinkEnd {
    match timeout(FRAME_TIMEOUT, s.write_all(bytes)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(ReadFail::Closed),
    }
}
async fn open(link: &dyn Link, stream: u8) -> Result<Writer, ReadFail> {
    let urgent = stream == wire::STREAM_CONSENSUS;
    let mut s = link.open(urgent).await.map_err(|_| ReadFail::Closed)?;
    write(&mut s, &[stream]).await?;
    Ok(s)
}
/// Votes have their own stream so a pile of payments cannot delay them.
async fn send_consensus(link: &dyn Link, mut queue: mpsc::Receiver<Bytes>) -> LinkEnd {
    let mut s = open(link, wire::STREAM_CONSENSUS).await?;
    while let Some(frame) = queue.recv().await {
        write(&mut s, &frame).await?;
    }
    Err(ReadFail::Closed)
}
async fn send_gossip(
    net: &Arc<Shared>,
    link: &dyn Link,
    mut queue: mpsc::Receiver<Bytes>,
) -> LinkEnd {
    let mut s = open(link, wire::STREAM_GOSSIP).await?;
    let mut status = net.status.subscribe();
    status.mark_changed();
    let mut tell = tokio::time::interval(TELL_EVERY);
    loop {
        let frame = tokio::select! {
            biased;
            r = status.changed() => {
                r.map_err(|_| ReadFail::Closed)?;
                let now = *status.borrow_and_update();
                wire::encode(Kind::Status, &now)
            }
            _ = tell.tick() => net.told(),
            f = queue.recv() => Some(f.ok_or(ReadFail::Closed)?),
        };
        if let Some(f) = frame {
            write(&mut s, &f).await?;
        }
    }
}

async fn receive(net: &Arc<Shared>, link: &dyn Link) -> LinkEnd {
    // The peer must open its two streams promptly.
    let first = timeout(HANDSHAKE, take_stream(link))
        .await
        .map_err(|_| ReadFail::Closed)??;
    let second = timeout(HANDSHAKE, take_stream(link))
        .await
        .map_err(|_| ReadFail::Closed)??;
    if first.0 == second.0 {
        return Err(ReadFail::Malformed);
    }
    let id = link.peer();
    tokio::select! {
        r = read_stream(net, id, first) => r,
        r = read_stream(net, id, second) => r,
    }
}
async fn take_stream(link: &dyn Link) -> Result<(u8, Reader), ReadFail> {
    let mut r = link.accept().await.map_err(|_| ReadFail::Closed)?;
    let mut b = [0u8; 1];
    r.read_exact(&mut b).await.map_err(|_| ReadFail::Closed)?;
    match b[0] {
        s @ (wire::STREAM_CONSENSUS | wire::STREAM_GOSSIP) => Ok((s, r)),
        _ => Err(ReadFail::Malformed),
    }
}
async fn read_stream(
    net: &Arc<Shared>,
    from: PeerId,
    (stream, mut r): (u8, Reader),
) -> LinkEnd {
    let (mut count, mut size, most) = if stream == wire::STREAM_CONSENSUS {
        (Bucket::new(1000, 4000), Bucket::new(8 << 20, 16 << 20), CONSENSUS_BUDGET)
    } else {
        (Bucket::new(500, 2000), Bucket::new(4 << 20, 8 << 20), PEER_BUDGET)
    };
    let budget = Arc::new(Semaphore::new(most));
    loop {
        let (kind, len) = wire::read_header(&mut r, stream).await?;
        let cost = u32::try_from(len.clamp(MIN_COST, most)).unwrap_or(u32::MAX);
        let permit = budget
            .clone()
            .acquire_many_owned(cost)
            .await
            .map_err(|_| ReadFail::Closed)?;
        tokio::time::sleep(count.take(1).max(size.take(len))).await;
        let bytes = timeout(FRAME_TIMEOUT, wire::read_body(&mut r, len))
            .await
            .map_err(|_| ReadFail::Closed)??;
        match kind {
            Kind::Status => {
                let status: Status = wire::decode(&bytes).ok_or(ReadFail::Malformed)?;
                if let Some(p) = net.lock().peers.get_mut(&from) {
                    p.status = status;
                }
                net.changed.notify_waiters();
            }
            Kind::Peers => {
                let told: Told = wire::decode(&bytes).ok_or(ReadFail::Malformed)?;
                if told.me.id != from || told.others.len() > wire::MAX_TOLD {
                    return Err(ReadFail::Malformed);
                }
                let mut s = net.lock();
                let teller = s.peers.get(&from).map(|p| (p.local, p.group));
                let local = teller.is_some_and(|t| t.0);
                for a in std::iter::once(told.me).chain(told.others) {
                    if a.id != net.me {
                        s.book.add_from(net.clean(a, local), Source::Peer(from), teller.map(|t| t.1));
                    }
                }
            }
            Kind::StemTx => {
                let hash = hash_of(kind, &bytes);
                // Not marked as seen: it will come again when public.
                if !net.lock().seen.contains(&hash) {
                    let m = Message {
                        from,
                        bytes,
                        quiet: true,
                        told: 0,
                        hash,
                        _budget: permit,
                    };
                    net.txs.send(m).await.map_err(|_| ReadFail::Closed)?;
                }
            }
            Kind::Tx | Kind::Consensus => {
                let hash = hash_of(kind, &bytes);
                let new = {
                    let mut s = net.lock();
                    if let Some(p) = s.peers.get_mut(&from) {
                        p.known.put(hash, ());
                    }
                    if kind == Kind::Tx {
                        s.stem.told(&hash);
                    }
                    // Repeats of votes go up again: after a restart the
                    // sender repeats them precisely because they were
                    // missed, and the node ignores ones it has.
                    s.seen.put(hash, ()).is_none() || kind == Kind::Consensus
                };
                if new {
                    let m = Message {
                        from,
                        bytes,
                        quiet: false,
                        told: 0,
                        hash,
                        _budget: permit,
                    };
                    let to = if kind == Kind::Tx { &net.txs } else { &net.consensus };
                    to.send(m).await.map_err(|_| ReadFail::Closed)?;
                }
            }
        }
    }
}

async fn answer(net: &Arc<Shared>, link: &dyn Link) -> LinkEnd {
    let mut rate = Bucket::new(20, 60);
    let mut size = Bucket::new(16 << 20, 32 << 20);
    let from = link.peer();
    loop {
        // One question at a time per peer: answering costs disk reads.
        let (mut tx, rx) = link.asked().await.map_err(|_| ReadFail::Closed)?;
        tokio::time::sleep(rate.take(1)).await;
        let q = timeout(FRAME_TIMEOUT, wire::read_all(rx, MAX_REQUEST)).await;
        let Ok(Some(q)) = q else {
            continue;
        };
        let handler = net.handler.clone();
        let a = tokio::task::spawn_blocking(move || handler.answer(from, &q)).await;
        match a {
            Ok(Answer::Reply(a)) if a.len() <= MAX_RESPONSE => {
                tokio::time::sleep(size.take(a.len())).await;
                let len = u32::try_from(a.len()).unwrap_or(0).to_le_bytes();
                if write(&mut tx, &len).await.is_err() || write(&mut tx, &a).await.is_err() {
                    continue;
                }
                let _ = tx.shutdown().await;
            }
            Ok(Answer::Nonsense) => {
                net.punish(from, Offence::Invalid);
            }
            // A stream that ends without a length means no answer.
            _ => {}
        }
    }
}

/// Peers on the same local network find each other with no setup.
fn lan(net: &Arc<Shared>, endpoint: &iroh::Endpoint, tag: &str) {
    let service = format!("bhram-{tag}");
    let found = MdnsAddressLookup::builder()
        .service_name(service)
        // Who takes no calls should not invite any.
        .advertise(net.cfg.max_inbound > 0)
        .build(net.me);
    let mdns = match found {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!(error = %e, "local network discovery is off");
            return;
        }
    };
    if let Ok(services) = endpoint.address_lookup() {
        services.add(mdns.clone());
    }
    let net = net.clone();
    tokio::spawn(async move {
        let mut events = mdns.subscribe().await;
        let mut stop = net.stop.subscribe();
        loop {
            let event = tokio::select! {
                e = events.next() => e,
                _ = stop.changed() => return,
            };
            let Some(event) = event else { return };
            if let DiscoveryEvent::Discovered { endpoint_info, .. } = event {
                let a = PeerAddr::from_endpoint(&endpoint_info.to_endpoint_addr());
                // Anyone on this network can announce; only local
                // addresses are believed.
                let a = net.clean(a, true);
                net.lock().book.add(a, Source::Lan);
            }
        }
    });
}
