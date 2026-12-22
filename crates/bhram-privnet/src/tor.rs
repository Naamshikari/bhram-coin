//! Tor inside the program (Arti): no other program, no local proxy port
//! that another program could use or watch.
//!
//! What this file relies on Arti for: relays are contacted by number
//! address from the list built into Arti, so there is nothing to look up;
//! an onion address is only accepted if its checksum is right; and a
//! stream is handed over only after the node has accepted it, so a failed
//! dial means that no byte of a request was sent.
use crate::carrier::{Carrier, Fault, Isolation, Later, State, Stream};
use crate::route::{Route, Target};
use arti_client::config::{BoolOrAuto, TorClientConfigBuilder};
use arti_client::isolation::IsolationHelper;
use arti_client::status::BootstrapStatus;
use arti_client::{BootstrapBehavior, StreamPrefs, TorClient, TorClientConfig};
use futures::StreamExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, Mutex};
use tokio::task::JoinHandle;
use tor_rtcompat::PreferredRuntime;

type Client = Arc<TorClient<PreferredRuntime>>;

struct Live {
    client: Client,
    follow: JoinHandle<()>,
}
impl Drop for Live {
    fn drop(&mut self) {
        self.follow.abort();
    }
}

pub struct Tor {
    config: TorClientConfig,
    state: watch::Sender<State>,
    live: Mutex<Option<Live>>,
}

/// Our isolation value in Arti's terms: a circuit is shared only by
/// streams with the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Apart(u128);
impl IsolationHelper for Apart {
    fn compatible_same_type(&self, other: &Self) -> bool {
        self == other
    }
    fn join_same_type(&self, other: &Self) -> Option<Self> {
        (self == other).then_some(*self)
    }
}

fn not(e: &dyn std::error::Error) -> Fault {
    Fault::NotSent(why(e))
}
/// The whole chain of causes. Arti leaves addresses out of its messages.
fn why(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut at = e.source();
    while let Some(e) = at {
        let more = e.to_string();
        if !s.contains(&more) {
            s = format!("{s}: {more}");
        }
        at = e.source();
    }
    s
}

fn show(s: &BootstrapStatus) -> State {
    if s.ready_for_traffic() {
        return State::Ready;
    }
    let percent = (0..100u8).rev().find(|p| f32::from(*p) <= s.as_frac() * 100.0).unwrap_or(0);
    let what = match s.blocked() {
        Some(b) => b.message().to_string(),
        None => "connecting to Tor".into(),
    };
    State::Connecting { percent, what }
}

impl Tor {
    /// `dir` belongs to this program alone. It keeps Tor's list of relays
    /// and the entry relays chosen, so that they stay the same: changing
    /// them often would make a bad one more likely.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let mut c = TorClientConfigBuilder::from_directories(dir.join("state"), dir.join("cache"));
        // Refuse everything but onion services, whatever is asked.
        c.address_filter().allow_local_addrs(false).allow_onion_addrs(true);
        Ok(Self::with_config(c.build().map_err(|e| why(&e))?))
    }
    /// For a test network of one's own: `network` is Arti's `tor_network`.
    #[cfg(feature = "own-network")]
    pub fn on_network(dir: &Path, network: &serde_json::Value) -> Result<Self, String> {
        let c = serde_json::json!({
            "tor_network": network,
            "storage": { "state_dir": dir.join("state"), "cache_dir": dir.join("cache"),
                         "permissions": { "dangerously_trust_everyone": true } },
        });
        let c: TorClientConfigBuilder = serde_json::from_value(c).map_err(|e| e.to_string())?;
        Ok(Self::with_config(c.build().map_err(|e| why(&e))?))
    }
    fn with_config(config: TorClientConfig) -> Self {
        Self { config, state: watch::Sender::new(State::Off), live: Mutex::default() }
    }

    async fn up(&self) -> Result<Client, Fault> {
        let client = {
            let mut live = self.live.lock().await;
            match &*live {
                Some(l) => l.client.clone(),
                None => {
                    // Chosen here because a program may contain two. This
                    // one can do the hybrid post-quantum key exchange. An
                    // error only means that a choice was already made.
                    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
                    let client = TorClient::builder()
                        .config(self.config.clone())
                        // A request before `start` fails; it starts nothing.
                        .bootstrap_behavior(BootstrapBehavior::Manual)
                        // The one before may still be letting go of `dir`.
                        .local_resource_timeout(Duration::from_secs(5))
                        .create_unbootstrapped_async()
                        .await
                        .map_err(|e| not(&e))?;
                    let (mut events, state) = (client.bootstrap_events(), self.state.clone());
                    let follow = tokio::spawn(async move {
                        while let Some(s) = events.next().await {
                            state.send_replace(show(&s));
                        }
                    });
                    *live = Some(Live { client: client.clone(), follow });
                    client
                }
            }
        };
        client.bootstrap().await.map_err(|e| not(&e))?;
        // The relay list may come from the disk; ready means connected.
        self.state.send_replace(show(&client.bootstrap_status()));
        let mut state = self.state.subscribe();
        let closed = |_| Fault::NotSent("Tor was closed".into());
        state.wait_for(|s| *s == State::Ready).await.map_err(closed)?;
        Ok(client)
    }
}

impl Carrier for Tor {
    fn route(&self) -> Route {
        Route::Tor
    }
    fn state(&self) -> watch::Receiver<State> {
        self.state.subscribe()
    }
    fn start(&self) -> Later<'_, Result<(), Fault>> {
        Box::pin(async move {
            let r = self.up().await;
            if let Err(e) = &r {
                self.state.send_replace(State::Failed(e.to_string()));
            }
            r.map(drop)
        })
    }
    fn dial<'a>(&'a self, to: &'a Target, apart: Isolation) -> Later<'a, Result<Stream, Fault>> {
        Box::pin(async move {
            let Target::Onion(host, port) = to else {
                return Err(Fault::NotSent("that address is not an onion address".into()));
            };
            let client = self.live.lock().await.as_ref().map(|l| l.client.clone());
            let client = client.ok_or_else(|| Fault::NotSent("Tor is not started".into()))?;
            let mut how = StreamPrefs::new();
            let apart: Box<dyn arti_client::isolation::Isolation> = Box::new(Apart(apart.0));
            how.set_isolation(apart).connect_to_onion_services(BoolOrAuto::Explicit(true));
            let s = client.connect_with_prefs((host.as_str(), *port), &how).await;
            Ok(Box::new(s.map_err(|e| not(&e))?) as Stream)
        })
    }
    fn stop(&self) -> Later<'_, ()> {
        Box::pin(async move {
            drop(self.live.lock().await.take());
            self.state.send_replace(State::Off);
        })
    }
}

#[cfg(feature = "host")]
pub use service::TorDoor;

#[cfg(feature = "host")]
mod service {
    use super::*;
    use crate::host::{Door, Visitor};
    use futures::stream::BoxStream;
    use futures::FutureExt;
    use safelog::DisplayRedacted;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tor_cell::relaycell::msg::Connected;
    use tor_hsservice::config::OnionServiceConfigBuilder;
    use tor_hsservice::{RunningOnionService, StreamRequest};
    use tokio::time::{sleep, timeout};
    use tor_proto::stream::IncomingStreamRequest;

    const CIRCUITS: usize = 1024;
    const STREAMS: u32 = 16;
    /// A circuit is given up after this long, so that idle ones cannot
    /// fill all places. A wallet simply makes a new one.
    const CIRCUIT_LIFE: Duration = Duration::from_secs(20 * 60);

    /// The node's onion service. Closing it takes the address off Tor.
    pub struct TorDoor {
        service: Arc<RunningOnionService>,
        calls: BoxStream<'static, Visitor>,
    }

    impl Tor {
        /// Open this node's onion address. The same `dir` gives the same
        /// address every time; its secret key is in there. The address is
        /// answered some time after this returns: see [`TorDoor::reachable`].
        pub async fn host(&self, port: u16) -> Result<(Target, TorDoor), Fault> {
            let client = self.up().await?;
            let config = OnionServiceConfigBuilder::default()
                .nickname("bhram".parse().map_err(|_| Fault::NotSent("service name".into()))?)
                .max_concurrent_streams_per_circuit(STREAMS)
                .build()
                .map_err(|e| not(&e))?;
            let (service, calls) = client
                .launch_onion_service(config)
                .map_err(|e| not(&e))?
                .ok_or_else(|| Fault::NotSent("the onion service is switched off".into()))?;
            let id = service
                .onion_address()
                .ok_or_else(|| Fault::NotSent("the onion service has no key".into()))?;
            let count = AtomicU64::new(1);
            let calls = calls.flat_map_unordered(CIRCUITS, move |call| {
                let circuit = count.fetch_add(1, Ordering::Relaxed);
                let visitors = async move {
                    match call.accept().await {
                        Ok(s) => s.filter_map(move |s| greet(s, port, circuit)).left_stream(),
                        Err(_) => futures::stream::empty().right_stream(),
                    }
                };
                Box::pin(visitors.flatten_stream().take_until(Box::pin(sleep(CIRCUIT_LIFE))))
            });
            let to = Target::Onion(id.display_unredacted().to_string(), port);
            Ok((to, TorDoor { service, calls: calls.boxed() }))
        }
    }
    impl TorDoor {
        /// Waits until Tor's directory says where to find this address.
        /// May come late, or never on a young test network: Arti waits
        /// until two days in turn are published. So use it to tell the
        /// person, never as a condition for anything.
        pub fn reachable(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
            let mut now = self.service.status_events();
            let already = self.service.status().state().is_fully_reachable();
            async move {
                while !already {
                    match now.next().await {
                        Some(s) if !s.state().is_fully_reachable() => {}
                        _ => return,
                    }
                }
            }
        }
    }
    impl Door for TorDoor {
        fn next(&mut self) -> Later<'_, Option<Visitor>> {
            Box::pin(self.calls.next())
        }
    }

    /// Only our one port exists; asking for anything else ends the circuit.
    async fn greet(call: StreamRequest, port: u16, circuit: u64) -> Option<Visitor> {
        let ours = matches!(call.request(),
            IncomingStreamRequest::Begin(b) if b.port().get() == port);
        if !ours {
            let _ = call.shutdown_circuit();
            return None;
        }
        let io = timeout(Duration::from_secs(30), call.accept(Connected::new_empty())).await;
        Some(Visitor { io: Box::new(io.ok()?.ok()?), circuit })
    }
}
