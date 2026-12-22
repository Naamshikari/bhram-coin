//! The Nym mixnet inside the program (nym-sdk).
//!
//! Nym has no circuits. What links two requests there is the Nym identity
//! they are sent from, so every [`Isolation`] gets an identity of its own:
//! new keys, a new registration at an entry gateway picked at random, and
//! reply packets that do not tell the node who will receive them.
use crate::carrier::{Carrier, Fault, Isolation, Later, State, Stream};
use crate::route::{Route, Target};
use nym_sdk::mixnet::{MixnetClient, MixnetClientBuilder, MixnetStream, Recipient, StreamId};
use nym_sdk::{DebugConfig, NymNetworkDetails, ShutdownToken, ShutdownTracker};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{watch, Notify, OnceCell};
use tokio::task::JoinHandle;
use tokio::time::{sleep, Instant};

/// Makes one connected identity, whose tasks all belong to the tracker.
pub type Maker =
    Arc<dyn Fn(ShutdownTracker) -> Later<'static, Result<MixnetClient, Fault>> + Send + Sync>;

/// An identity costs traffic all the time (cover packets), so there are
/// few, and one that nobody uses is closed.
const IDENTITIES: usize = 8;
const IDLE: Duration = Duration::from_secs(90);
/// One identity is connected ahead, so that a payment need not wait for
/// it. After this long without any request it is closed as well.
const SPARE: Duration = Duration::from_secs(300);
/// For the node to say that it is listening.
const HELLO: Duration = Duration::from_secs(60);
/// Reply packets sent along with each message.
const REPLIES: u32 = 10;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
fn not(e: impl std::fmt::Display) -> Fault {
    Fault::NotSent(e.to_string())
}

/// Ends every task started with its tracker, also when connecting is
/// given up halfway. (Left to itself nym-sdk would do this with a panic
/// hook for the whole program, one more for each identity.)
struct Stop(ShutdownToken);
impl Stop {
    fn new() -> (Self, ShutdownTracker) {
        let t = ShutdownToken::new();
        (Self(t.clone()), ShutdownTracker::new_from_external_shutdown_token(t))
    }
}
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

struct Identity {
    client: tokio::sync::Mutex<MixnetClient>,
    stop: Stop,
}
impl Identity {
    fn gone(&self) -> bool {
        self.stop.0.is_cancelled()
    }
}

struct Place {
    identity: Arc<OnceCell<Arc<Identity>>>,
    used: Instant,
}
#[derive(Default)]
struct Pool {
    on: bool,
    spare: Option<Arc<Identity>>,
    places: HashMap<Isolation, Place>,
    asked: Option<Instant>,
    keeper: Option<JoinHandle<()>>,
}
struct Inner {
    make: Maker,
    state: watch::Sender<State>,
    pool: Mutex<Pool>,
    wake: Notify,
}

pub struct Nym(Arc<Inner>);

impl Default for Nym {
    fn default() -> Self {
        Self::with_maker(Arc::new(|tasks| {
            Box::pin(async {
                let b = MixnetClientBuilder::new_ephemeral();
                b.network_details(NymNetworkDetails::new_mainnet())
                    .debug_config(quiet())
                    .custom_shutdown(tasks)
                    // By number, so its name is not looked up.
                    .no_hostname(true)
                    .build()
                    .map_err(not)?
                    .connect_to_mixnet()
                    .await
                    .map_err(not)
            })
        }))
    }
}

/// Everything as other Nym programs have it, so ours do not stand out,
/// except that no statistics are ever reported.
fn quiet() -> DebugConfig {
    let mut c = DebugConfig::default();
    c.stats_reporting.enabled = false;
    c.stats_reporting.provider_address = None;
    c
}

impl Nym {
    /// For a test network of one's own.
    pub fn with_maker(make: Maker) -> Self {
        Self(Arc::new(Inner {
            make,
            state: watch::Sender::new(State::Off),
            pool: Mutex::default(),
            wake: Notify::new(),
        }))
    }
}
impl Drop for Nym {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Inner {
    async fn new_identity(&self) -> Result<Arc<Identity>, Fault> {
        let (stop, tasks) = Stop::new();
        let client = (self.make)(tasks).await?;
        Ok(Arc::new(Identity { client: tokio::sync::Mutex::new(client), stop }))
    }
    fn close(&self) {
        let old = std::mem::take(&mut *lock(&self.pool));
        if let Some(k) = &old.keeper {
            k.abort();
        }
    }
    /// Keeps one identity ready and closes those not in use.
    async fn keep(self: Arc<Self>) {
        let mut pause = Duration::from_secs(5);
        loop {
            let want = {
                let mut p = lock(&self.pool);
                p.places.retain(|_, w| {
                    let busy = Arc::strong_count(&w.identity) > 1
                        || w.identity.get().is_some_and(|i| Arc::strong_count(i) > 1);
                    busy || w.used.elapsed() < IDLE
                });
                let awake = p.asked.is_some_and(|a| a.elapsed() < SPARE);
                if !awake || p.spare.as_ref().is_some_and(|s| s.gone()) {
                    p.spare = None;
                }
                awake && p.spare.is_none()
            };
            if want {
                match self.new_identity().await {
                    Ok(i) => {
                        lock(&self.pool).spare = Some(i);
                        pause = Duration::from_secs(5);
                        self.state.send_if_modified(|s| {
                            let changed = *s != State::Ready;
                            *s = State::Ready;
                            changed
                        });
                    }
                    Err(e) => {
                        let what = format!("connecting to Nym again: {e}");
                        self.state.send_replace(State::Connecting { percent: 0, what });
                        sleep(pause).await;
                        pause = (pause * 2).min(Duration::from_secs(60));
                        continue;
                    }
                }
            }
            let _ = tokio::time::timeout(Duration::from_secs(10), self.wake.notified()).await;
        }
    }

    /// The identity for `apart`, made now if there is none.
    async fn identity(&self, apart: Isolation) -> Result<Arc<Identity>, Fault> {
        let cell = {
            let mut p = lock(&self.pool);
            if !p.on {
                return Err(not("Nym is not started"));
            }
            p.asked = Some(Instant::now());
            let gone = |w: &Place| w.identity.get().is_some_and(|i| i.gone());
            if p.places.get(&apart).is_some_and(gone) {
                p.places.remove(&apart);
            }
            if !p.places.contains_key(&apart) && p.places.len() >= IDENTITIES {
                // The one longest unused makes room; never one in use.
                let free = |w: &Place| {
                    Arc::strong_count(&w.identity) == 1
                        && w.identity.get().is_none_or(|i| Arc::strong_count(i) == 1)
                };
                let old = p.places.iter().filter(|(_, w)| free(w)).min_by_key(|(_, w)| w.used);
                let old = old.map(|(k, _)| *k).ok_or_else(|| not("too many requests at once"))?;
                p.places.remove(&old);
            }
            let w = p.places.entry(apart).or_insert_with(|| Place {
                identity: Arc::default(),
                used: Instant::now(),
            });
            w.used = Instant::now();
            w.identity.clone()
        };
        let made = cell.get_or_try_init(|| async {
            let spare = lock(&self.pool).spare.take().filter(|s| !s.gone());
            self.wake.notify_one();
            match spare {
                Some(s) => Ok(s),
                None => self.new_identity().await,
            }
        });
        made.await.cloned()
    }
}

impl Carrier for Nym {
    fn route(&self) -> Route {
        Route::Nym
    }
    fn state(&self) -> watch::Receiver<State> {
        self.0.state.subscribe()
    }
    fn start(&self) -> Later<'_, Result<(), Fault>> {
        Box::pin(async move {
            let i = &self.0;
            if lock(&i.pool).on && *i.state.borrow() == State::Ready {
                return Ok(());
            }
            i.close();
            let what = "registering with a Nym gateway".into();
            i.state.send_replace(State::Connecting { percent: 0, what });
            let first = match i.new_identity().await {
                Ok(first) => first,
                Err(e) => {
                    i.state.send_replace(State::Failed(e.to_string()));
                    return Err(e);
                }
            };
            *lock(&i.pool) = Pool {
                on: true,
                spare: Some(first),
                asked: Some(Instant::now()),
                keeper: Some(tokio::spawn(i.clone().keep())),
                ..Pool::default()
            };
            i.state.send_replace(State::Ready);
            Ok(())
        })
    }
    fn dial<'a>(&'a self, to: &'a Target, apart: Isolation) -> Later<'a, Result<Stream, Fault>> {
        Box::pin(async move {
            let Target::Nym(address) = to else {
                return Err(not("that address is not a Nym address"));
            };
            let to = Recipient::try_from_base58_string(address).map_err(not)?;
            let id = self.0.identity(apart).await?;
            let mut stream = {
                let mut c = id.client.lock().await;
                c.open_stream(to, Some(REPLIES)).await.map_err(not)?
            };
            // Nothing of the request has been sent up to here, so silence
            // is a certain "not sent".
            stream.wait_established(HELLO).await.map_err(not)?;
            Ok(Box::new(Held { stream, _identity: id }) as Stream)
        })
    }
    fn stop(&self) -> Later<'_, ()> {
        self.0.close();
        self.0.state.send_replace(State::Off);
        Box::pin(async {})
    }
}

/// A stream that keeps its identity connected.
struct Held {
    stream: MixnetStream,
    _identity: Arc<Identity>,
}
impl AsyncRead for Held {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, b)
    }
}
impl AsyncWrite for Held {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, b)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(feature = "host")]
pub use service::{open_door, NymDoor};
pub use store::Kept;

#[cfg(feature = "host")]
mod service {
    use super::*;
    use crate::host::{Door, Visitor};
    use nym_sdk::mixnet::MixnetListener;
    use std::path::Path;

    /// The node's Nym address, open for visitors.
    pub struct NymDoor {
        listener: MixnetListener,
        _client: MixnetClient,
        _stop: Stop,
    }

    /// Connect the node under its lasting address. Its keys and its entry
    /// gateway are kept in `dir`; the address changes if either is lost.
    pub async fn open_door(dir: &Path) -> Result<(Target, NymDoor), Fault> {
        let kept = Kept::open(dir).map_err(not)?;
        let maker: Maker = Arc::new(move |tasks| {
            let b = MixnetClientBuilder::new_with_storage(kept.clone());
            Box::pin(async {
                b.network_details(NymNetworkDetails::new_mainnet())
                    .debug_config(quiet())
                    .custom_shutdown(tasks)
                    .no_hostname(true)
                    .build()
                    .map_err(not)?
                    .connect_to_mixnet()
                    .await
                    .map_err(not)
            })
        });
        NymDoor::with_maker(maker).await
    }
    impl NymDoor {
        /// For a test network of one's own.
        pub async fn with_maker(make: Maker) -> Result<(Target, Self), Fault> {
            let (stop, tasks) = Stop::new();
            let mut client = make(tasks).await?;
            let to = Target::Nym(client.nym_address().to_string());
            let listener = client.listener().map_err(not)?;
            Ok((to, Self { listener, _client: client, _stop: stop }))
        }
    }
    impl Door for NymDoor {
        fn next(&mut self) -> Later<'_, Option<Visitor>> {
            Box::pin(async move {
                let io = self.listener.accept().await?;
                // Nym does not say which visits belong together.
                let circuit = StreamId::as_u64(io.id());
                Some(Visitor { io: Box::new(io), circuit })
            })
        }
    }
}

/// A lasting identity in plain files. Nym's own file storage brings a
/// second SQLite, which cannot be linked together with Arti's.
mod store {
    use async_trait::async_trait;
    use nym_client_core::config::disk_persistence::ClientKeysPaths;
    use nym_client_core_gateways_storage::{
        ActiveGateway, BadGateway, GatewayDetails, GatewayPublishedData, GatewayRegistration,
        GatewaysDetailsStore, GenerationId, InMemGatewaysDetails, InMemStorageError,
        RawRemoteGatewayDetails, RemoteGatewayDetails,
    };
    use nym_gateway_requests::shared_key::SharedSymmetricKey;
    use nym_sdk::mixnet::{
        ed25519, EmptyReplyStorage, EphemeralCredentialStorage, MixnetClientStorage, OnDiskKeys,
    };
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    #[derive(Debug, thiserror::Error)]
    pub enum KeptError {
        #[error(transparent)]
        Gateway(#[from] BadGateway),
        #[error(transparent)]
        Unknown(#[from] InMemStorageError),
        #[error("the saved Nym gateway cannot be used: {0}")]
        File(String),
    }
    type R<T> = Result<T, KeptError>;

    #[derive(Clone)]
    pub struct Gateways {
        now: InMemGatewaysDetails,
        file: PathBuf,
    }
    impl Gateways {
        async fn load(&self) -> R<()> {
            let bad = |e: String| KeptError::File(e);
            let b = match std::fs::read(&self.file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                r => r.map_err(|e| bad(e.to_string()))?,
            };
            let raw: RawRemoteGatewayDetails =
                serde_json::from_slice(&b).map_err(|e| bad(e.to_string()))?;
            let g = GatewayDetails::Remote(RemoteGatewayDetails::try_from(raw)?);
            let id = g.gateway_id().to_base58_string();
            self.now.store_gateway_details(&g.into()).await?;
            Ok(self.now.set_active_gateway(&id).await?)
        }
        async fn save(&self) -> R<()> {
            let g = self.now.active_gateway().await?.registration;
            let Some(GatewayDetails::Remote(d)) = g.map(|g| g.details) else {
                return Ok(());
            };
            let bad = |e: String| KeptError::File(e);
            let b = serde_json::to_vec(&RawRemoteGatewayDetails::from(&d)).map_err(|e| bad(e.to_string()))?;
            crate::write_private(&self.file, &b).map_err(|e| bad(e.to_string()))
        }
    }

    #[async_trait]
    impl GatewaysDetailsStore for Gateways {
        type StorageError = KeptError;
        async fn active_gateway(&self) -> R<ActiveGateway> {
            let g = self.now.active_gateway().await?;
            if g.registration.is_some() {
                return Ok(g);
            }
            self.load().await?;
            Ok(self.now.active_gateway().await?)
        }
        async fn set_active_gateway(&self, id: &str) -> R<()> {
            self.now.set_active_gateway(id).await?;
            self.save().await
        }
        async fn all_gateways(&self) -> R<Vec<GatewayRegistration>> {
            self.active_gateway().await?;
            Ok(self.now.all_gateways().await?)
        }
        async fn has_gateway_details(&self, id: &str) -> R<bool> {
            self.active_gateway().await?;
            Ok(self.now.has_gateway_details(id).await?)
        }
        async fn load_gateway_details(&self, id: &str) -> R<GatewayRegistration> {
            self.active_gateway().await?;
            Ok(self.now.load_gateway_details(id).await?)
        }
        async fn store_gateway_details(&self, g: &GatewayRegistration) -> R<()> {
            self.now.store_gateway_details(g).await?;
            self.save().await
        }
        async fn update_gateway_published_data(&self, id: &ed25519::PublicKey, d: &GatewayPublishedData) -> R<()> {
            self.now.update_gateway_published_data(id, d).await?;
            self.save().await
        }
        async fn update_gateway_keys(&self, id: &ed25519::PublicKey, n: GenerationId, k: Arc<SharedSymmetricKey>) -> R<()> {
            self.now.update_gateway_keys(id, n, k).await?;
            self.save().await
        }
        async fn remove_gateway_details(&self, id: &str) -> R<()> {
            Ok(self.now.remove_gateway_details(id).await?)
        }
    }

    /// Keys and gateway of a node that wants to keep its address.
    #[derive(Clone)]
    pub struct Kept {
        keys: OnDiskKeys,
        gateways: Gateways,
        replies: EmptyReplyStorage,
        credentials: EphemeralCredentialStorage,
    }
    impl Kept {
        pub fn open(dir: &Path) -> std::io::Result<Self> {
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
            Ok(Self {
                keys: OnDiskKeys::new(ClientKeysPaths::new_base(dir)),
                gateways: Gateways { now: Default::default(), file: dir.join("gateway.json") },
                replies: Default::default(),
                credentials: Default::default(),
            })
        }
    }
    impl MixnetClientStorage for Kept {
        type KeyStore = OnDiskKeys;
        type ReplyStore = EmptyReplyStorage;
        type CredentialStore = EphemeralCredentialStorage;
        type GatewaysDetailsStore = Gateways;
        fn into_runtime_stores(self) -> (EmptyReplyStorage, EphemeralCredentialStorage, Gateways) {
            (self.replies, self.credentials, self.gateways)
        }
        fn key_store(&self) -> &OnDiskKeys {
            &self.keys
        }
        fn reply_store(&self) -> &EmptyReplyStorage {
            &self.replies
        }
        fn credential_store(&self) -> &EphemeralCredentialStorage {
            &self.credentials
        }
        fn gateway_details_store(&self) -> &Gateways {
            &self.gateways
        }
    }
}
