//! Real nym-sdk clients on a small mixnet of our own: two gateways and
//! three mix nodes that open and forward real Sphinx packets, inside this
//! process. Only the registration at a gateway is left out, because the
//! gateway's own program cannot be had here.
//!
//! The guard is the one of `own_network`.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

mod own_network;

use axum::extract::{ConnectInfo, Request, State as Keep};
use bhram_privnet::host::{serve, Door, HostLimits, Visitor};
use bhram_privnet::nym::{Maker, Nym, NymDoor};
use bhram_privnet::{
    Carrier, Consent, Direct, Fault, Later, Limits, Outcome, Privnet, Route, State, Target,
};
use futures::StreamExt;
use nym_client_core_gateways_storage::{GatewayDetails, GatewaysDetailsStore};
use nym_sdk::mixnet::{ed25519, x25519, Ephemeral, MixnetClientBuilder, MixnetClientStorage};
use nym_sdk::{GatewayPacketRouter, LocalGateway, NymNetworkDetails, PacketRouter};
use nym_sphinx_framing::packet::FramedNymPacket;
use nym_sphinx_framing::processing::{process_framed_packet, MixProcessingResultData};
use nym_topology::{
    provider_trait::async_trait, CachedEpochRewardedSet, EntryDetails, NymTopology,
    NymTopologyMetadata, RoutingNode, SupportedRoles, TopologyProvider,
};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Nodes 0 and 1 are gateways, 2 to 4 the three layers of mixing.
const NODES: u32 = 5;

struct Net {
    topology: NymTopology,
    gateways: Vec<ed25519::PublicKey>,
    packets: nym_mixnet_client::forwarder::MixForwardingSender,
    /// Who is connected to a gateway, by the address packets carry.
    clients: Mutex<HashMap<[u8; 32], PacketRouter>>,
    up: AtomicBool,
    hops: AtomicUsize,
    made: AtomicUsize,
    api: String,
}
struct Known(NymTopology);
#[async_trait]
impl TopologyProvider for Known {
    async fn get_new_topology(&mut self) -> Option<NymTopology> {
        Some(self.0.clone())
    }
}
struct Web(tokio::net::TcpListener);
impl Door for Web {
    fn next(&mut self) -> Later<'_, Option<Visitor>> {
        Box::pin(async {
            let (io, from) = self.0.accept().await.ok()?;
            Some(Visitor { io: Box::new(io), circuit: from.port().into() })
        })
    }
}
fn random() -> [u8; 32] {
    let mut b = [0; 32];
    getrandom::fill(&mut b).unwrap();
    b
}

impl Net {
    async fn start() -> Arc<Self> {
        // The one question every client asks the directory by web.
        let api = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/api/", api.local_addr().unwrap());
        let answer = serde_json::json!({
            "key_rotation_state": { "validity_epochs": 24, "initial_epoch_id": 0 },
            "current_absolute_epoch_id": 0, "current_epoch_start": "2026-12-22T00:00:00Z",
            "epoch_duration": { "secs": 3600, "nanos": 0 },
            "progress": { "current_key_rotation_id": 0, "current_rotation_starting_epoch": 0,
                          "current_rotation_ending_epoch": 23 },
        });
        let app = axum::Router::new().route(
            "/api/v1/epoch/key-rotation-info",
            axum::routing::get(move || async move { axum::Json(answer) }),
        );
        tokio::spawn(serve(Web(api), app, HostLimits::default()));

        let (mut nodes, mut keys, mut gateways) = (vec![], HashMap::new(), vec![]);
        for n in 0..NODES {
            let mix_host: SocketAddr = format!("127.0.1.{}:1789", n + 1).parse().unwrap();
            let sphinx = x25519::PrivateKey::from_bytes(&random()).unwrap();
            let identity = ed25519::PrivateKey::from_bytes(&random()).unwrap().public_key();
            let gateway = n < 2;
            if gateway {
                gateways.push(identity);
            }
            nodes.push(RoutingNode {
                node_id: n,
                mix_host,
                entry: gateway.then(|| EntryDetails {
                    ip_addresses: vec![mix_host.ip()],
                    clients_ws_port: 9000,
                    hostname: None,
                    clients_wss_port: None,
                }),
                identity_key: identity,
                sphinx_key: sphinx.public_key(),
                supported_roles: SupportedRoles {
                    mixnode: !gateway,
                    mixnet_entry: gateway,
                    mixnet_exit: gateway,
                },
            });
            keys.insert(mix_host, Arc::new(sphinx));
        }
        let set = |a: &[u32]| a.iter().copied().collect();
        let roles = CachedEpochRewardedSet {
            epoch_id: 0,
            entry_gateways: set(&[0, 1]),
            exit_gateways: set(&[0, 1]),
            layer1: set(&[2]),
            layer2: set(&[3]),
            layer3: set(&[4]),
            standby: set(&[]),
        };
        let now = std::time::SystemTime::now();
        let topology = NymTopology::new(NymTopologyMetadata::new(0, 0, now), roles, nodes);
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let net = Arc::new(Self {
            topology,
            gateways,
            packets: tx.into(),
            clients: Mutex::default(),
            up: AtomicBool::new(true),
            hops: AtomicUsize::new(0),
            made: AtomicUsize::new(0),
            api: at,
        });
        let (n, keys) = (net.clone(), Arc::new(keys));
        tokio::spawn(async move {
            while let Some(p) = rx.next().await {
                if n.up.load(Ordering::SeqCst) {
                    let (n, keys) = (n.clone(), keys.clone());
                    tokio::spawn(async move { n.carry(p.packet, &keys).await });
                }
            }
        });
        net
    }

    /// Walk a packet, and the receipt that falls out at its end, from
    /// node to node; each one can only open its own layer.
    async fn carry(
        &self,
        first: nym_sphinx_forwarding::packet::MixPacket,
        keys: &HashMap<SocketAddr, Arc<x25519::PrivateKey>>,
    ) {
        let mut next = Some(first);
        while let Some(p) = next.take() {
            let key = keys.iter().find(|(at, _)| p.next_hop() == (**at).into()).unwrap().1;
            self.hops.fetch_add(1, Ordering::Relaxed);
            let framed = FramedNymPacket::from_mix_packet(p, false);
            match process_framed_packet(framed, key.inner()).unwrap().processing_data {
                MixProcessingResultData::ForwardHop { packet, delay } => {
                    if let Some(d) = delay {
                        tokio::time::sleep(d.to_duration()).await;
                    }
                    next = Some(packet);
                }
                MixProcessingResultData::FinalHop { final_hop_data: end } => {
                    let to = self.clients.lock().unwrap().get(&end.destination.as_bytes()).cloned();
                    if let Some(to) = to {
                        let _ = to.route_received(vec![end.message]);
                    }
                    next = end.forward_ack;
                }
            }
        }
    }

    fn maker(self: &Arc<Self>) -> Maker {
        let net = self.clone();
        Arc::new(move |tasks| {
            let net = net.clone();
            Box::pin(async move {
                let not = |e: String| Fault::NotSent(e);
                if !net.up.load(Ordering::SeqCst) {
                    return Err(not("no gateway answers".into()));
                }
                let n = net.made.fetch_add(1, Ordering::SeqCst);
                let gateway = net.gateways[n % 2];
                let storage = Ephemeral::default();
                let known = storage.gateway_details_store();
                known.store_gateway_details(&GatewayDetails::new_custom(gateway, None).into()).await.unwrap();
                known.set_active_gateway(&gateway.to_base58_string()).await.unwrap();
                let (tx, router) = futures::channel::oneshot::channel();
                let mut details = NymNetworkDetails::new_empty();
                let api = serde_json::json!([{ "url": net.api, "front_hosts": null }]);
                details.networking.nym_api_urls = serde_json::from_value(api).unwrap();
                // Fewer packets than in real use: this computer plays every part.
                let mut pace = nym_sdk::DebugConfig::default();
                pace.traffic.message_sending_average_delay = Duration::from_millis(60);
                pace.cover_traffic.loop_cover_traffic_average_delay = Duration::from_secs(1);
                let client = MixnetClientBuilder::new_with_storage(storage)
                    .network_details(details)
                    .debug_config(pace)
                    .custom_topology_provider(Box::new(Known(net.topology.clone())))
                    .custom_gateway_transceiver(Box::new(LocalGateway::new(gateway, net.packets.clone(), tx)))
                    .custom_shutdown(tasks)
                    .build()
                    .map_err(|e| not(e.to_string()))?
                    .connect_to_mixnet()
                    .await
                    .map_err(|e| not(e.to_string()))?;
                let to = client.nym_address().as_sphinx_destination().address.as_bytes();
                let router = router.await.unwrap();
                net.clients.lock().unwrap().insert(to, router);
                Ok(client)
            })
        })
    }
}

type Log = Arc<Mutex<Vec<String>>>;
fn node(log: Log) -> axum::Router {
    async fn note(Keep(log): Keep<Log>, who: ConnectInfo<SocketAddr>, req: Request) -> String {
        assert!(!who.0.ip().is_loopback());
        let path = req.uri().path().to_string();
        let body = axum::body::to_bytes(req.into_body(), 1 << 20).await.unwrap();
        log.lock().unwrap().push(format!("{path} {}", String::from_utf8_lossy(&body)));
        "y".repeat(60_000)
    }
    axum::Router::new().fallback(note).with_state(log)
}

#[test]
fn real_nym_clients_on_a_mixnet_of_our_own() {
    if own_network::outside() {
        return;
    }
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    own_network::no_udp();
    rt.block_on(run());
}

async fn run() {
    let since = Instant::now();
    let say = |s: &str| println!("{:>5.1} s  {s}", since.elapsed().as_secs_f32());
    let bait = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let open_node: Target = bait.local_addr().unwrap().to_string().parse().unwrap();
    let bitten = Arc::new(AtomicUsize::new(0));
    let b = bitten.clone();
    tokio::spawn(async move {
        while bait.accept().await.is_ok() {
            b.fetch_add(1, Ordering::SeqCst);
        }
    });

    let net = Net::start().await;
    let (address, door) = NymDoor::with_maker(net.maker()).await.unwrap();
    let log = Log::default();
    tokio::spawn(serve(door, node(log.clone()), HostLimits::default()));
    say("the node is on the mixnet");

    let nym: Arc<dyn Carrier> = Arc::new(Nym::with_maker(net.maker()));
    let limits = Limits {
        tries: 2,
        dial: Duration::from_secs(20),
        answer: Duration::from_secs(60),
        ..Limits::default()
    };
    let carriers = vec![Arc::new(Direct::default()) as Arc<dyn Carrier>, nym];
    let w = Privnet::open(None, vec![open_node, address], carriers, limits).unwrap();
    w.switch(Route::Nym, Consent::No).await.unwrap();
    assert!(w.general().unwrap().get("/v1/early").await.is_err());
    assert_eq!(net.made.load(Ordering::SeqCst), 1);
    w.start().await.unwrap();
    assert_eq!(w.state(), State::Ready);
    say("the wallet is on the mixnet");

    let r = w.general().unwrap().get("/v1/status").await.unwrap();
    assert_eq!((r.status, r.body.len()), (200, 60_000));
    say("first answer");
    assert!(net.hops.load(Ordering::SeqCst) > 5 * 30, "it did not go through the mixnet");

    // The same person again needs no new identity; a payment does.
    let settled = |net: &Arc<Net>| {
        let net = net.clone();
        async move {
            // The spare is replaced in the background.
            tokio::time::sleep(Duration::from_secs(2)).await;
            net.made.load(Ordering::SeqCst)
        }
    };
    let before = settled(&net).await;
    w.general().unwrap().get("/v1/status").await.unwrap();
    assert_eq!(settled(&net).await, before);
    for n in 0..2u8 {
        let paid = w.pay(&[n; 6000]).await;
        assert!(matches!(&paid, Outcome::Answered(r) if r.status == 200), "{paid:?}");
        assert_eq!(settled(&net).await, before + 1 + usize::from(n));
        say("a payment, from an identity of its own");
    }
    w.account("alice").unwrap().get("/v1/alice").await.unwrap();
    assert_eq!(settled(&net).await, before + 3);
    assert_eq!(log.lock().unwrap().len(), 5);

    // The mixnet goes away: nothing finds another way out.
    net.up.store(false, Ordering::SeqCst);
    let paid = w.pay(b"after").await;
    assert!(matches!(paid, Outcome::NotSent(_)), "{paid:?}");
    say(&format!("without Nym: {paid:?}"));
    assert_eq!((log.lock().unwrap().len(), bitten.load(Ordering::SeqCst)), (5, 0));

    // Stopping ends the cover traffic too.
    net.up.store(true, Ordering::SeqCst);
    w.stop().await;
    assert_eq!(w.state(), State::Off);
    assert!(matches!(w.pay(b"off").await, Outcome::NotSent(_)));
}
