//! Real links on localhost, honest and hostile.
use bhram_net::{
    Answer, Bytes, Config, Handler, Message, NetError, Network, Offence, PeerId, Receivers, Seed, Status,
    MAX_CONSENSUS, MAX_TX,
};
use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::Receiver;
use tokio::time::{timeout, Instant};

const NET: &str = "bhram-test";
const GEN: [u8; 32] = [5; 32];

struct Echo;
impl Handler for Echo {
    fn answer(&self, _: PeerId, q: &[u8]) -> Answer {
        match q {
            b"nonsense" => Answer::Nonsense,
            b"from a newer version" => Answer::Nothing,
            q => Answer::Reply(q.repeat(2)),
        }
    }
}
fn cfg(key: u8) -> Config {
    let mut c = Config::new(NET, GEN, [key; 32]);
    c.listen = vec!["127.0.0.1:0".parse().unwrap()];
    c.max_per_group = 32;
    c
}
async fn start(c: Config) -> (Network, Receivers) {
    Network::start(c, Arc::new(Echo)).await.unwrap()
}
async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(25);
    while !f() {
        assert!(Instant::now() < end, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}
async fn recv(r: &mut Receiver<Message>) -> Message {
    timeout(Duration::from_secs(10), r.recv())
        .await
        .expect("message in time")
        .unwrap()
}
async fn pair(a: u8, b: u8) -> ((Network, Receivers), (Network, Receivers)) {
    let one = start(cfg(a)).await;
    let mut c = cfg(b);
    c.seeds = vec![one.0.seed()];
    let two = start(c).await;
    until("pair", || one.0.peers().len() == 1 && two.0.peers().len() == 1).await;
    (one, two)
}

/// A program that speaks QUIC to us but follows no other rule.
struct Rogue(Endpoint);
impl Rogue {
    async fn new(key: [u8; 32]) -> Self {
        let e = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::from_bytes(&key))
            .relay_mode(RelayMode::Disabled)
            .bind()
            .await
            .unwrap();
        Rogue(e)
    }
    async fn dial(&self, n: &Network) -> Option<Connection> {
        self.dial_as(n, format!("bhram/{NET}/{}/1", "05".repeat(8)).as_bytes())
            .await
    }
    async fn dial_as(&self, n: &Network, alpn: &[u8]) -> Option<Connection> {
        let at: SocketAddr = n.seed().hosts[0].parse().unwrap();
        let to = EndpointAddr::new(n.id()).with_ip_addr(at);
        timeout(Duration::from_secs(5), self.0.connect(to, alpn))
            .await
            .ok()?
            .ok()
    }
}
async fn stream(c: &Connection, bytes: &[u8]) -> iroh::endpoint::SendStream {
    let mut s = c.open_uni().await.unwrap();
    let _ = s.write_all(bytes).await;
    s
}
fn frame(kind: u8, len: u32, body: &[u8]) -> Vec<u8> {
    [&[kind][..], &len.to_le_bytes(), body].concat()
}

#[tokio::test(flavor = "multi_thread")]
async fn peers_exchange_votes_payments_questions_and_heights() {
    let ((a, mut ra), (b, mut rb)) = pair(1, 2).await;
    a.broadcast_consensus(b"vote").unwrap();
    let m = recv(&mut rb.consensus).await;
    assert_eq!((m.from, &m.bytes[..]), (a.id(), &b"vote"[..]));
    b.broadcast_tx(b"payment").unwrap();
    assert_eq!(recv(&mut ra.txs).await.bytes, Bytes::from_static(b"payment"));
    assert_eq!(a.ask(b.id(), b"hey").await.unwrap(), b"heyhey");
    assert!(matches!(
        a.ask(b.id(), &[0; 5000]).await,
        Err(NetError::TooLarge)
    ));
    a.set_status(Status {
        height: 42,
        hash: [1; 32],
    });
    until("height", || b.peers()[0].status.height == 42).await;
    // The largest transaction the core knows travels; one byte more not.
    let largest = vec![5; bhram_core::params::MAX_TX_BYTES];
    a.broadcast_tx(&largest).unwrap();
    assert_eq!(recv(&mut rb.txs).await.bytes, largest);
    assert!(matches!(
        a.broadcast_tx(&vec![0; bhram_core::params::MAX_TX_BYTES + 1]),
        Err(NetError::TooLarge)
    ));
    a.broadcast_consensus(&vec![7; MAX_CONSENSUS]).unwrap();
    let big = timeout(Duration::from_secs(60), rb.consensus.recv()).await;
    assert_eq!(big.expect("the largest in time").unwrap().bytes.len(), MAX_CONSENSUS);
    // Once is enough, unless a repeat is asked for.
    assert_eq!(a.broadcast_consensus(b"vote").unwrap(), 0);
    assert_eq!(a.repeat_consensus(b"vote").unwrap(), 1);
    recv(&mut rb.consensus).await;
    a.shutdown().await;
    until("goodbye is noticed", || b.peers().is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checked_message_travels_on_but_not_back() {
    let (a, mut ra) = start(cfg(1)).await;
    let mut c = cfg(2);
    c.seeds = vec![a.seed()];
    let (b, mut rb) = start(c).await;
    let mut c = cfg(3);
    c.seeds = vec![b.seed()];
    c.max_outbound = 1;
    let (z, mut rz) = start(c).await;
    // Each side counts the link when it is ready itself.
    until("chain", || {
        b.peers().len() == 2 && a.peers().iter().any(|p| p.id == b.id()) && !z.peers().is_empty()
    })
    .await;
    a.broadcast_tx(b"p1").unwrap();
    let m = recv(&mut rb.txs).await;
    assert!(rz.txs.try_recv().is_err(), "not passed on before the node says so");
    b.relay_tx(&m);
    assert_eq!(recv(&mut rz.txs).await.bytes, Bytes::from_static(b"p1"));
    z.broadcast_tx(b"p1").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(ra.txs.try_recv().is_err());
}

/// Peers learn of each other: C only knows B, and ends up linked to A.
#[tokio::test(flavor = "multi_thread")]
async fn strangers_are_introduced_and_a_restart_reconnects() {
    let dir = tempfile::tempdir().unwrap();
    let (a, _ra) = start(cfg(1)).await;
    let mut c = cfg(2);
    c.seeds = vec![a.seed()];
    let (b, _rb) = start(c).await;
    until("a-b", || b.peers().len() == 1).await;
    let mut c = cfg(3);
    c.seeds = vec![b.seed()];
    c.book = Some(dir.path().join("peers.json"));
    let (z, _rz) = start(c.clone()).await;
    until("c meets a", || a.peers().iter().any(|p| p.id == z.id())).await;
    z.shutdown().await;
    drop(z);
    // Restart with no seeds at all: the address book is enough.
    c.seeds = vec![];
    let (z, _rz) = start(c).await;
    until("back from the book", || !z.peers().is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_genesis_or_a_false_name_cannot_connect() {
    let (a, _ra) = start(cfg(1)).await;
    let mut c = cfg(2);
    c.genesis = [6; 32];
    c.seeds = vec![a.seed()];
    let (b, _rb) = start(c).await;
    // Right address, wrong key: the person in the middle is refused.
    let mut fake = a.seed();
    fake.id = SecretKey::from_bytes(&[77; 32]).public();
    let mut c = cfg(3);
    c.seeds = vec![fake];
    let (d, _rd) = start(c).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    for n in [&a, &b, &d] {
        assert!(n.peers().is_empty());
    }
}

/// The key exchange is hybrid post-quantum, not only classical.
#[tokio::test(flavor = "multi_thread")]
async fn links_use_a_post_quantum_key_exchange() {
    let (a, _ra) = start(cfg(1)).await;
    let r = Rogue::new([9; 32]).await;
    let c = r.dial(&a).await.unwrap();
    let shown = format!("{:?}", c.handshake_data().map(|d| {
        d.downcast::<noq_proto::crypto::rustls::HandshakeData>()
            .map(|d| format!("{:?}", d.negotiated_key_exchange_group))
    }));
    assert!(shown.contains("X25519MLKEM768"), "{shown}");
}

/// N5: whatever a peer sends, the node keeps serving the others.
#[tokio::test(flavor = "multi_thread")]
async fn malformed_peers_are_cut_off_and_nobody_else_notices() {
    let ((a, mut ra), (b, _rb)) = pair(1, 2).await;
    let good_status = frame(1, 33, &[0; 33]);
    let attacks: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("unknown stream", vec![vec![9], vec![1]]),
        ("same stream twice", vec![vec![1], vec![1]]),
        ("unknown kind", vec![vec![1], [&[2][..], &frame(99, 0, b"")].concat()]),
        ("vote on the payment stream", vec![vec![1], [&[2][..], &frame(4, 1, b"x")].concat()]),
        ("length bomb", vec![[&[1][..], &frame(4, u32::MAX, b"")].concat(), vec![2]]),
        ("payment too large", vec![vec![1], [&[2][..], &frame(3, MAX_TX as u32 + 1, b"")].concat()]),
        ("garbage peer list", vec![vec![1], [&[2][..], &frame(2, 5, &[0xff; 5])].concat()]),
        ("trailing bytes", vec![vec![1], [&[2][..], &frame(1, 40, &[0; 40])].concat()]),
        ("random", vec![vec![0xa5; 3000], vec![0x5a; 3000]]),
    ];
    for (n, (what, streams)) in attacks.iter().enumerate() {
        let r = Rogue::new([100 + n as u8; 32]).await;
        let c = r.dial(&a).await.expect(what);
        let mut open = vec![];
        for s in streams {
            open.push(stream(&c, s).await);
        }
        timeout(Duration::from_secs(8), c.closed())
            .await
            .unwrap_or_else(|_| panic!("{what}: still connected"));
        // Banned: the same key cannot simply come back.
        if let Some(c) = r.dial(&a).await {
            timeout(Duration::from_secs(5), c.closed())
                .await
                .unwrap_or_else(|_| panic!("{what}: allowed back"));
        }
    }
    // A well-formed one is not cut off.
    let r = Rogue::new([200; 32]).await;
    let c = r.dial(&a).await.unwrap();
    let _s = [
        stream(&c, &[1]).await,
        stream(&c, &[&[2][..], &good_status].concat()).await,
    ];
    assert!(timeout(Duration::from_secs(2), c.closed()).await.is_err());
    b.broadcast_consensus(b"still here").unwrap();
    assert_eq!(recv(&mut ra.consensus).await.bytes, Bytes::from_static(b"still here"));
}

/// N6 and flooding: a peer that never stops sending is slowed down,
/// holds a bounded amount of our memory, and cannot delay votes.
#[tokio::test(flavor = "multi_thread")]
async fn a_flood_is_bounded_and_votes_still_arrive() {
    let ((a, mut ra), (b, _rb)) = pair(1, 2).await;
    let r = Rogue::new([50; 32]).await;
    let c = r.dial(&a).await.unwrap();
    let _votes = stream(&c, &[1]).await;
    let mut s = stream(&c, &[2]).await;
    let flood = tokio::spawn(async move {
        let mut n = 0u64;
        let mut body = vec![0u8; 60_000];
        loop {
            n += 1;
            body[..8].copy_from_slice(&n.to_le_bytes());
            if s.write_all(&frame(3, body.len() as u32, &body)).await.is_err() {
                return n;
            }
        }
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    // The node has not read a single payment, and holds at most 5 MiB.
    let mut held = vec![];
    while let Ok(m) = ra.txs.try_recv() {
        held.push(m);
    }
    let bytes: usize = held.iter().map(|m| m.bytes.len()).sum();
    assert!(bytes <= 5 * 1024 * 1024 && held.len() <= 80, "{bytes}");
    for n in 0..20u8 {
        let t = Instant::now();
        b.broadcast_consensus(&[n; 100]).unwrap();
        assert_eq!(recv(&mut ra.consensus).await.bytes[0], n);
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }
    // Judged bad by the node: out.
    let rogue = held[0].from;
    drop(held);
    for _ in 0..10 {
        a.report(rogue, Offence::Invalid);
    }
    until("cut off", || !a.peers().iter().any(|p| p.id == rogue)).await;
    flood.abort();
}

/// One party with many keys gets a few slots, and honest peers keep
/// theirs and can still come in.
#[tokio::test(flavor = "multi_thread")]
async fn one_neighbourhood_cannot_take_all_slots() {
    let mut c = cfg(1);
    c.max_per_group = 3;
    c.max_inbound = 6;
    let (a, _ra) = start(c).await;
    let mut links = vec![];
    for n in 0..12u8 {
        let r = Rogue::new([60 + n; 32]).await;
        let conn = r.dial(&a).await;
        links.push((r, conn));
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(a.peers().len(), 3);
    // We still choose our own outbound peers.
    let (b, _rb) = start(cfg(2)).await;
    let mut c = cfg(3);
    c.max_per_group = 3;
    c.seeds = vec![b.seed()];
    let (d, _rd) = start(c).await;
    until("outbound", || d.peers().len() == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn questions_that_make_no_sense_cost_score_and_big_ones_are_refused() {
    let ((a, _ra), (b, _rb)) = pair(1, 2).await;
    for _ in 0..12 {
        assert!(a.ask(b.id(), b"from a newer version").await.is_err());
    }
    assert_eq!(b.peers()[0].score, 0, "not knowing the answer is not the asker's fault");
    for _ in 0..3 {
        assert!(a.ask(b.id(), b"nonsense").await.is_err());
    }
    assert!(b.peers()[0].score <= -30);
    assert_eq!(a.ask(b.id(), b"ok").await.unwrap(), b"okok");
    for _ in 0..8 {
        let _ = a.ask(b.id(), b"nonsense").await;
    }
    until("banned", || b.peers().is_empty()).await;
}

/// No seeds, no relays, no address book: machines on one network meet.
#[tokio::test(flavor = "multi_thread")]
async fn local_network_needs_no_configuration() {
    let make = |k| {
        let mut c = Config::new(NET, GEN, [k; 32]);
        c.lan = true;
        c
    };
    let (a, _ra) = start(make(31)).await;
    let (b, _rb) = start(make(32)).await;
    let end = Instant::now() + Duration::from_secs(20);
    while a.peers().is_empty() || b.peers().is_empty() {
        if Instant::now() > end {
            // Multicast is often blocked in containers; say so instead
            // of passing silently.
            eprintln!("NOT PROVEN HERE: multicast did not reach us");
            assert!(std::env::var_os("BHRAM_REQUIRE_LAN").is_none());
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    eprintln!("found each other on the local network");
}

/// A node that takes no calls keeps its own link although the other side
/// calls it all the time (as a seed does that hears it on the local
/// network), and both keep it.
#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_incoming_links_reaches_a_seed_that_calls_it() {
    let port = || std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let (at_a, at_b) = (port(), port());
    let seed = |key: u8, at: std::net::SocketAddr| Seed {
        id: bhram_net::peer_id(&[key; 32]),
        hosts: vec![at.to_string()],
    };
    let mut a = cfg(41);
    a.listen = vec![at_a];
    a.seeds = vec![seed(42, at_b)];
    let (a, _ra) = start(a).await;
    // Let it call a few times before anyone is there.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut b = cfg(42);
    b.listen = vec![at_b];
    b.max_inbound = 0;
    b.seeds = vec![seed(41, at_a)];
    let (b, _rb) = start(b).await;
    until("linked", || a.peers().len() == 1 && b.peers().len() == 1).await;
    tokio::time::sleep(Duration::from_secs(8)).await;
    let (pa, pb) = (a.peers(), b.peers());
    assert!(pa.len() == 1 && pb.len() == 1);
    assert!(pb[0].connected_secs >= 7, "one link that lasts, not many short ones");
    assert!(pa[0].inbound && !pb[0].inbound);
}

/// Payments walk quietly first and still reach everyone. Often enough
/// the one who tells everyone is not the one who made the payment.
#[tokio::test(flavor = "multi_thread")]
async fn payments_start_quietly_and_reach_everyone() {
    let mut nets: Vec<(Network, Receivers)> = vec![];
    for k in 1..=6u8 {
        let mut c = cfg(k);
        c.seeds = nets.iter().map(|(n, _)| n.seed()).collect();
        nets.push(start(c).await);
    }
    until("mesh", || nets.iter().all(|(n, _)| n.peers().len() == 5)).await;
    // The last node dialled all others, so it has outbound peers.
    let (origin, _keep) = nets.pop().unwrap();
    let me = origin.id();
    const N: usize = 12;
    let tasks: Vec<_> = nets
        .into_iter()
        .map(|(n, mut r)| {
            tokio::spawn(async move {
                let (mut walking, mut told) = (0, vec![]);
                while told.len() < N {
                    let m = recv(&mut r.txs).await;
                    if m.from != n.id() {
                        n.relay_tx(&m);
                    }
                    if m.quiet {
                        walking += 1;
                    } else {
                        told.push(m.from);
                    }
                }
                (walking, told)
            })
        })
        .collect();
    for i in 0..N {
        origin.submit_tx(format!("payment {i}").as_bytes()).unwrap();
    }
    let (mut walking, mut by_others) = (0, 0);
    for t in tasks {
        let (w, told) = t.await.unwrap();
        walking += w;
        by_others += told.iter().filter(|p| **p != me).count();
    }
    assert!(walking >= N, "every payment walked at least one step");
    assert!(by_others > 0);
}

/// A peer that swallows quiet payments only delays them.
#[tokio::test(flavor = "multi_thread")]
async fn a_swallowed_payment_is_told_by_its_maker() {
    let ((a, mut ra), (b, mut rb)) = pair(1, 2).await;
    b.submit_tx(b"lost?").unwrap();
    let first = recv(&mut ra.txs).await;
    assert!(first.quiet, "and node A now drops it");
    let _ = a;
    let m = timeout(Duration::from_secs(25), ra.txs.recv()).await.unwrap().unwrap();
    assert!(!m.quiet);
    assert_eq!(recv(&mut rb.txs).await.from, b.id(), "our own node is told too");
}
