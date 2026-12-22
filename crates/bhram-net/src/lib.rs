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
mod limit;
mod wire;

pub use addr::{BadSeed, Group, PeerAddr, PeerId, Seed};
pub use book::{unix_now, write_atomic};
pub use bytes::Bytes;
pub use iroh::RelayUrl;
pub use wire::{Status, MAX_CONSENSUS, MAX_REQUEST, MAX_RESPONSE, MAX_TX};

use addr::is_local;
use book::{Book, Source};
use iroh::endpoint::{
    presets, Connection, IdleTimeout, Incoming, IncomingAddr, QuicTransportConfig, RecvStream,
    SendStream, VarInt,
};
use iroh::{Endpoint, RelayMode, SecretKey, TransportAddr};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use limit::Bucket;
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
use tokio::sync::{mpsc, watch, Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::{timeout, Instant};
use wire::{Kind, ReadFail, Told};

const HANDSHAKE: Duration = Duration::from_secs(10);
const FRAME_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_secs(1);
const TELL_EVERY: Duration = Duration::from_secs(120);
const BAN: Duration = Duration::from_secs(30 * 60);
const MAX_BANS: usize = 4096;
const MAX_HANDSHAKES: usize = 64;
/// Bytes of one peer's messages waiting for the node at any time.
const PEER_BUDGET: usize = 4 * 1024 * 1024;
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
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("cannot open the network port: {0}")]
    Bind(String),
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
/// the disk is fine. `None` means the question made no sense.
pub trait Handler: Send + Sync + 'static {
    fn answer(&self, from: PeerId, question: &[u8]) -> Option<Vec<u8>>;
}

/// A message from a peer. While it is alive it counts against that
/// peer's memory budget.
#[derive(Debug)]
pub struct Message {
    pub from: PeerId,
    pub bytes: Bytes,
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
    conn: Connection,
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
}

struct State {
    peers: HashMap<PeerId, Peer>,
    dialing: HashSet<PeerId>,
    book: Book,
    seen: LruCache<[u8; 32], ()>,
    banned: HashMap<PeerId, Instant>,
    banned_ips: HashMap<IpAddr, Instant>,
}

struct Shared {
    endpoint: Endpoint,
    alpn: Vec<u8>,
    cfg: Config,
    relays: Vec<RelayUrl>,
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

fn cap(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap_or(NonZeroUsize::MIN)
}
fn hash_of(kind: Kind, bytes: &[u8]) -> [u8; 32] {
    let mut h = Sha3_256::new();
    h.update([match kind {
        Kind::Tx => 1u8,
        _ => 2,
    }]);
    h.update(bytes);
    h.finalize().into()
}
fn varint(n: usize) -> VarInt {
    VarInt::from_u32(u32::try_from(n).unwrap_or(u32::MAX))
}

fn transport() -> QuicTransportConfig {
    let mut b = QuicTransportConfig::builder()
        // Two message streams from the peer, a few questions at a time.
        .max_concurrent_uni_streams(varint(2))
        .max_concurrent_bidi_streams(varint(8))
        .stream_receive_window(varint(2 * 1024 * 1024))
        .receive_window(varint(4 * 1024 * 1024))
        .send_window(4 * 1024 * 1024)
        .datagram_receive_buffer_size(None)
        .keep_alive_interval(Duration::from_secs(4));
    if let Ok(t) = IdleTimeout::try_from(Duration::from_secs(15)) {
        b = b.max_idle_timeout(Some(t));
    }
    b.build()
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
        let relay_mode = match &cfg.relays {
            Relays::Off => RelayMode::Disabled,
            Relays::Public => RelayMode::Default,
            Relays::Custom(list) => RelayMode::custom(list.iter().cloned()),
        };
        let relays: Vec<RelayUrl> = relay_mode.relay_map().urls();
        let secret = SecretKey::from_bytes(&cfg.secret);
        let mut builder = Endpoint::builder(presets::Minimal)
            .secret_key(secret)
            .alpns(vec![alpn.clone()])
            .relay_mode(relay_mode)
            .transport_config(transport());
        if !cfg.listen.is_empty() {
            builder = builder.clear_ip_transports();
            for a in &cfg.listen {
                builder = builder
                    .bind_addr(*a)
                    .map_err(|e| NetError::Bind(e.to_string()))?;
            }
        }
        let endpoint = builder
            .bind()
            .await
            .map_err(|e| NetError::Bind(e.to_string()))?;

        let mut book = Book::open(cfg.book.clone());
        for s in &cfg.seeds {
            if s.id != endpoint.id() {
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
            alpn,
            relays,
            state: Mutex::new(State {
                peers: HashMap::new(),
                dialing: HashSet::new(),
                book,
                seen: LruCache::new(cap(SEEN)),
                banned: HashMap::new(),
                banned_ips: HashMap::new(),
            }),
            handler,
            consensus,
            txs,
            status: watch::Sender::new(Status::default()),
            changed: Notify::new(),
            handshakes: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
            stop: watch::Sender::new(false),
            endpoint,
            cfg,
        });
        tokio::spawn(accept_loop(shared.clone()));
        tokio::spawn(maintain(shared.clone()));
        if shared.cfg.lan {
            lan(&shared, &tag);
        }
        Ok((
            Self(shared),
            Receivers {
                consensus: consensus_rx,
                txs: txs_rx,
            },
        ))
    }

    pub fn id(&self) -> PeerId {
        self.0.endpoint.id()
    }
    /// What to give someone who wants to connect here.
    pub fn seed(&self) -> Seed {
        let a = PeerAddr::from_endpoint(&self.0.endpoint.addr());
        Seed {
            id: a.id,
            hosts: a.ips.iter().map(ToString::to_string).collect(),
        }
    }
    pub fn bound(&self) -> Vec<SocketAddr> {
        self.0.endpoint.bound_sockets()
    }
    pub fn peers(&self) -> Vec<PeerInfo> {
        let s = self.0.lock();
        s.peers
            .iter()
            .map(|(id, p)| {
                let (ip, rtt) = path_of(&p.conn);
                PeerInfo {
                    id: *id,
                    inbound: p.inbound,
                    ip,
                    connected_secs: p.since.elapsed().as_secs(),
                    score: p.score,
                    status: p.status,
                    rtt_ms: rtt.and_then(|d| u64::try_from(d.as_millis()).ok()),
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
        self.0.spread(Kind::Tx, tx, None)
    }
    pub fn broadcast_consensus(&self, msg: &[u8]) -> Result<usize, NetError> {
        self.0.spread(Kind::Consensus, msg, None)
    }
    /// Say again what may have been lost, ignoring what peers were sent
    /// before. The caller decides how often.
    pub fn repeat_consensus(&self, msg: &[u8]) -> Result<usize, NetError> {
        self.0.forget(hash_of(Kind::Consensus, msg));
        self.0.spread(Kind::Consensus, msg, None)
    }
    pub fn repeat_tx(&self, tx: &[u8]) -> Result<usize, NetError> {
        self.0.forget(hash_of(Kind::Tx, tx));
        self.0.spread(Kind::Tx, tx, None)
    }
    /// Pass on a message the node has checked.
    pub fn relay_tx(&self, m: &Message) {
        let _ = self.0.spread(Kind::Tx, &m.bytes, Some((m.from, m.hash)));
    }
    pub fn relay_consensus(&self, m: &Message) {
        let _ = self
            .0
            .spread(Kind::Consensus, &m.bytes, Some((m.from, m.hash)));
    }

    /// Ask one peer something. The answer is untrusted.
    pub async fn ask(&self, peer: PeerId, question: &[u8]) -> Result<Vec<u8>, NetError> {
        if question.len() > MAX_REQUEST {
            return Err(NetError::TooLarge);
        }
        let conn = {
            let s = self.0.lock();
            let p = s.peers.get(&peer).ok_or(NetError::NotConnected)?;
            p.conn.clone()
        };
        let work = async {
            let (mut tx, mut rx) = conn.open_bi().await.map_err(|_| NetError::NotConnected)?;
            tx.write_all(question)
                .await
                .map_err(|_| NetError::BadAnswer)?;
            tx.finish().map_err(|_| NetError::BadAnswer)?;
            rx.read_to_end(MAX_RESPONSE)
                .await
                .map_err(|_| NetError::BadAnswer)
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

    /// Close every link politely and save the address book.
    pub async fn shutdown(&self) {
        self.0.stop.send_replace(true);
        self.0.save_book().await;
        for p in self.0.lock().peers.values() {
            p.conn.close(VarInt::from_u32(CLOSE_BYE), b"bye");
        }
        let _ = timeout(Duration::from_secs(3), self.0.endpoint.close()).await;
    }
}

fn path_of(conn: &Connection) -> (Option<SocketAddr>, Option<Duration>) {
    let paths = conn.paths();
    let Some(p) = paths.iter().find(|p| p.is_selected()).or_else(|| paths.iter().next()) else {
        return (None, None);
    };
    let ip = match p.remote_addr() {
        TransportAddr::Ip(a) => Some(*a),
        _ => None,
    };
    (ip, Some(p.rtt()))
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
    ) -> Result<usize, NetError> {
        let hash = origin.map_or_else(|| hash_of(kind, bytes), |(_, h)| h);
        let frame = wire::frame(kind, bytes).ok_or(NetError::TooLarge)?;
        let mut s = self.lock();
        s.seen.put(hash, ());
        let mut sent = 0usize;
        for p in s.peers.values_mut() {
            if p.known.contains(&hash) {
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
        if p.score > BAN_SCORE.saturating_add(20) && offence != Offence::Forged {
            return;
        }
        tracing::info!(peer = %id.fmt_short(), ?offence, "peer banned");
        let ip = path_of(&p.conn).0.map(|a| a.ip());
        p.conn
            .close(VarInt::from_u32(CLOSE_BROKE_RULES), b"broke the rules");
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
        conn: &Connection,
        inbound: bool,
        ip: Option<SocketAddr>,
    ) -> Result<Queues, u32> {
        let id = conn.remote_id();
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
            let me = self.endpoint.id();
            let keep_new = old.inbound == inbound || (id < me) == inbound;
            if !keep_new {
                return Err(CLOSE_DUPLICATE);
            }
            old.conn
                .close(VarInt::from_u32(CLOSE_DUPLICATE), b"replaced");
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
                    p.conn.close(VarInt::from_u32(CLOSE_FULL), b"full");
                }
            }
        }
        let (consensus, consensus_rx) = mpsc::channel(512);
        let (gossip, gossip_rx) = mpsc::channel(1024);
        s.peers.insert(
            id,
            Peer {
                conn: conn.clone(),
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
        let me = PeerAddr::from_endpoint(&self.endpoint.addr());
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

async fn accept_loop(net: Arc<Shared>) {
    while let Some(incoming) = net.endpoint.accept().await {
        if net.stopped() {
            incoming.ignore();
            continue;
        }
        let busy = net.handshakes.load(Ordering::Relaxed);
        let ip = match incoming.remote_addr() {
            IncomingAddr::Ip(a) => Some(a),
            _ => None,
        };
        let banned = ip.is_some_and(|a| {
            let now = Instant::now();
            net.lock().banned_ips.get(&a.ip()).is_some_and(|t| *t > now)
        });
        if banned || busy >= MAX_HANDSHAKES {
            incoming.ignore();
            continue;
        }
        // Under load, make the sender prove its address before we spend
        // any work on it.
        if ip.is_some() && busy >= MAX_HANDSHAKES / 4 && !incoming.remote_addr_validated() {
            let _ = incoming.retry();
            continue;
        }
        net.handshakes.fetch_add(1, Ordering::Relaxed);
        let net = net.clone();
        tokio::spawn(async move {
            let conn = timeout(HANDSHAKE, handshake(incoming)).await;
            net.handshakes.fetch_sub(1, Ordering::Relaxed);
            if let Ok(Some(conn)) = conn {
                run_peer(net, conn, true, ip).await;
            }
        });
    }
}
async fn handshake(incoming: Incoming) -> Option<Connection> {
    incoming.accept().ok()?.await.ok()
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
            net.endpoint.network_change().await;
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
        for addr in pick(&net) {
            tokio::spawn(dial(net.clone(), addr));
        }
        if ticks.is_multiple_of(30) {
            net.save_book().await;
        }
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
    if want == 0 {
        return vec![];
    }
    let me = net.endpoint.id();
    let list = s.book.candidates(
        want,
        |id| {
            *id == me
                || s.peers.contains_key(id)
                || s.dialing.contains(id)
                || s.banned.contains_key(id)
        },
        &outbound,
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
    let conn = timeout(
        HANDSHAKE,
        net.endpoint.connect(addr.to_endpoint(), &net.alpn),
    )
    .await;
    let conn = match conn {
        Ok(Ok(c)) => Some(c),
        Ok(Err(e)) => {
            tracing::debug!(peer = %id.fmt_short(), error = %e, "dial failed");
            None
        }
        Err(_) => None,
    };
    {
        let mut s = net.lock();
        s.dialing.remove(&id);
        match &conn {
            Some(c) => s.book.succeeded(&id, path_of(c).0),
            None => s.book.failed(&id),
        }
    }
    if let Some(conn) = conn {
        let ip = path_of(&conn).0;
        run_peer(net, conn, false, ip).await;
    }
}

/// Lives as long as the link.
async fn run_peer(net: Arc<Shared>, conn: Connection, inbound: bool, ip: Option<SocketAddr>) {
    if net.stopped() {
        conn.close(VarInt::from_u32(CLOSE_BYE), b"bye");
        return;
    }
    let id = conn.remote_id();
    let queues = match net.admit(&conn, inbound, ip) {
        Ok(q) => q,
        Err(code) => {
            conn.close(VarInt::from_u32(code), b"");
            if code != CLOSE_DUPLICATE {
                net.lock().book.failed(&id);
            }
            return;
        }
    };
    tracing::info!(peer = %id.fmt_short(), inbound, "peer connected");
    net.changed.notify_waiters();
    let started = Instant::now();
    let budget = Arc::new(Semaphore::new(PEER_BUDGET));
    let end = tokio::select! {
        r = send_consensus(&conn, queues.consensus) => r,
        r = send_gossip(&net, &conn, queues.gossip) => r,
        r = receive(&net, &conn, budget) => r,
        r = answer(&net, &conn) => r,
        _ = conn.closed() => Err(ReadFail::Closed),
    };
    if end == Err(ReadFail::Malformed) {
        net.punish(id, Offence::Forged);
    }
    conn.close(VarInt::from_u32(CLOSE_BYE), b"");
    {
        let mut s = net.lock();
        let mine = s
            .peers
            .get(&id)
            .is_some_and(|p| p.conn.stable_id() == conn.stable_id());
        if mine {
            s.peers.remove(&id);
        }
        // Accepting and hanging up at once is not success.
        if started.elapsed() < Duration::from_secs(5) {
            s.book.failed(&id);
        }
    }
    tracing::info!(peer = %id.fmt_short(), "peer gone");
    net.changed.notify_waiters();
}

type LinkEnd = Result<(), ReadFail>;
async fn write(s: &mut SendStream, bytes: &[u8]) -> LinkEnd {
    match timeout(FRAME_TIMEOUT, s.write_all(bytes)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(ReadFail::Closed),
    }
}
async fn open(conn: &Connection, stream: u8) -> Result<SendStream, ReadFail> {
    let mut s = conn.open_uni().await.map_err(|_| ReadFail::Closed)?;
    write(&mut s, &[stream]).await?;
    Ok(s)
}
/// Votes have their own stream so a pile of payments cannot delay them.
async fn send_consensus(conn: &Connection, mut queue: mpsc::Receiver<Bytes>) -> LinkEnd {
    let mut s = open(conn, wire::STREAM_CONSENSUS).await?;
    let _ = s.set_priority(1);
    while let Some(frame) = queue.recv().await {
        write(&mut s, &frame).await?;
    }
    Err(ReadFail::Closed)
}
async fn send_gossip(
    net: &Arc<Shared>,
    conn: &Connection,
    mut queue: mpsc::Receiver<Bytes>,
) -> LinkEnd {
    let mut s = open(conn, wire::STREAM_GOSSIP).await?;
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

async fn receive(net: &Arc<Shared>, conn: &Connection, budget: Arc<Semaphore>) -> LinkEnd {
    // The peer must open its two streams promptly.
    let first = timeout(HANDSHAKE, take_stream(conn))
        .await
        .map_err(|_| ReadFail::Closed)??;
    let second = timeout(HANDSHAKE, take_stream(conn))
        .await
        .map_err(|_| ReadFail::Closed)??;
    if first.0 == second.0 {
        return Err(ReadFail::Malformed);
    }
    let id = conn.remote_id();
    tokio::select! {
        r = read_stream(net, id, first, budget.clone()) => r,
        r = read_stream(net, id, second, budget) => r,
    }
}
async fn take_stream(conn: &Connection) -> Result<(u8, RecvStream), ReadFail> {
    let mut r = conn.accept_uni().await.map_err(|_| ReadFail::Closed)?;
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
    (stream, mut r): (u8, RecvStream),
    budget: Arc<Semaphore>,
) -> LinkEnd {
    let (mut count, mut size) = if stream == wire::STREAM_CONSENSUS {
        (Bucket::new(1000, 4000), Bucket::new(8 << 20, 16 << 20))
    } else {
        (Bucket::new(500, 2000), Bucket::new(4 << 20, 8 << 20))
    };
    loop {
        let (kind, len) = wire::read_header(&mut r, stream).await?;
        let cost = u32::try_from(len.clamp(MIN_COST, PEER_BUDGET)).unwrap_or(u32::MAX);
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
                let local = s.peers.get(&from).is_some_and(|p| p.local);
                let me = net.endpoint.id();
                for a in std::iter::once(told.me).chain(told.others) {
                    if a.id != me {
                        s.book
                            .add(a.sanitise(local, &net.relays), Source::Peer(from));
                    }
                }
            }
            Kind::Tx | Kind::Consensus => {
                let hash = hash_of(kind, &bytes);
                let new = {
                    let mut s = net.lock();
                    if let Some(p) = s.peers.get_mut(&from) {
                        p.known.put(hash, ());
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

async fn answer(net: &Arc<Shared>, conn: &Connection) -> LinkEnd {
    let mut rate = Bucket::new(20, 60);
    let mut size = Bucket::new(16 << 20, 32 << 20);
    let from = conn.remote_id();
    loop {
        // One question at a time per peer: answering costs disk reads.
        let (mut tx, mut rx) = conn.accept_bi().await.map_err(|_| ReadFail::Closed)?;
        tokio::time::sleep(rate.take(1)).await;
        let q = timeout(FRAME_TIMEOUT, rx.read_to_end(MAX_REQUEST)).await;
        let Ok(Ok(q)) = q else {
            let _ = tx.reset(VarInt::from_u32(CLOSE_BROKE_RULES));
            continue;
        };
        let handler = net.handler.clone();
        let a = tokio::task::spawn_blocking(move || handler.answer(from, &q)).await;
        match a {
            Ok(Some(a)) if a.len() <= MAX_RESPONSE => {
                tokio::time::sleep(size.take(a.len())).await;
                if write(&mut tx, &a).await.is_err() {
                    continue;
                }
                let _ = tx.finish();
            }
            Ok(None) => {
                let _ = tx.reset(VarInt::from_u32(CLOSE_BROKE_RULES));
                net.punish(from, Offence::Invalid);
            }
            _ => {
                let _ = tx.reset(VarInt::from_u32(CLOSE_BYE));
            }
        }
    }
}

/// Peers on the same local network find each other with no setup.
fn lan(net: &Arc<Shared>, tag: &str) {
    let service = format!("bhram-{tag}");
    let found = MdnsAddressLookup::builder()
        .service_name(service)
        .build(net.endpoint.id());
    let mdns = match found {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!(error = %e, "local network discovery is off");
            return;
        }
    };
    if let Ok(services) = net.endpoint.address_lookup() {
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
                let a = a.sanitise(true, &net.relays);
                net.lock().book.add(a, Source::Lan);
            }
        }
    });
}
