use crate::*;
use axum::body::{Body, HttpBody};
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use lru::LruCache;
use serde::Deserialize;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tower_http::cors::{AllowOrigin, AllowPrivateNetwork, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// This computer only. Requests naming another host are refused, so
    /// a web page cannot reach the node by pointing its own domain here.
    Local,
    /// Anyone. Per-address limits apply and peers' addresses are hidden.
    Public,
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Requests per second for one address, and how many at once.
    pub per_sec: f64,
    pub burst: f64,
    /// Requests being answered at the same time.
    pub concurrent: usize,
    pub timeout: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            per_sec: 20.0,
            burst: 60.0,
            concurrent: 64,
            timeout: Duration::from_secs(15),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Options {
    pub access: Access,
    /// Web sites that may use a local node and send through a public one,
    /// for example `https://wallet.example`. Exact; there is no wildcard.
    pub origins: Vec<String>,
    pub limits: Limits,
    /// Answer only questions marked with this key, and mark the answers.
    pub key: Option<door::Key>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            access: Access::Local,
            origins: vec![],
            limits: Limits::default(),
            key: None,
        }
    }
}

impl Options {
    /// A web site that may do more than read public data.
    fn named(&self, origin: &HeaderValue) -> bool {
        origin
            .to_str()
            .is_ok_and(|o| local_origin(o) || self.origins.iter().any(|e| e == o))
    }
}

/// Callers waiting for the next event at the same time, and how long.
/// As many as one transaction can carry.
const MAX_SIGNERS: usize = 16;
const MAX_WAITING: usize = 16;
/// Room for the largest transaction as hex, and a little around it.
const MAX_BODY: usize = MAX_TX_BYTES * 2 + 1024;
const MAX_WAIT_SECS: u64 = 20;

struct Ctx {
    api: Arc<dyn Api>,
    waiting: Arc<Semaphore>,
    opts: Options,
    slots: Arc<Semaphore>,
    buckets: Mutex<LruCache<IpAddr, (f64, Instant)>>,
}
type Shared = State<Arc<Ctx>>;

struct Failure(StatusCode, &'static str, String);
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            error: ErrorInfo {
                code: self.1.to_owned(),
                message: self.2,
            },
        };
        (self.0, Json(body)).into_response()
    }
}
impl From<ApiError> for Failure {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Bad(m) => bad(m),
            ApiError::NotFound(w) => {
                Failure(StatusCode::NOT_FOUND, "NOT_FOUND", format!("{w} not found"))
            }
            ApiError::Unavailable(m) => Failure(StatusCode::SERVICE_UNAVAILABLE, "UNAVAILABLE", m),
            ApiError::Internal => Failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL",
                "the node could not answer; see its log".into(),
            ),
        }
    }
}
fn no_path() -> Failure {
    Failure(StatusCode::NOT_FOUND, "NOT_FOUND", "no such path".into())
}
fn bad(m: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, "BAD_REQUEST", m.into())
}
type Reply<T> = Result<Json<T>, Failure>;

/// Run one call on a blocking thread, a bounded number at a time. The
/// slot stays taken until the work really ends, even if the caller left.
async fn call<T: Send + 'static>(
    ctx: &Arc<Ctx>,
    f: impl FnOnce(&dyn Api) -> ApiResult<T> + Send + 'static,
) -> Result<T, Failure> {
    let Ok(slot) = ctx.slots.clone().try_acquire_owned() else {
        return Err(Failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "BUSY",
            "the node is busy; try again in a moment".into(),
        ));
    };
    let api = ctx.api.clone();
    let job = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        f(api.as_ref())
    });
    match tokio::time::timeout(ctx.opts.limits.timeout, job).await {
        Ok(Ok(r)) => Ok(r?),
        Ok(Err(e)) => {
            tracing::error!(error = %e, "API call failed");
            Err(ApiError::Internal.into())
        }
        Err(_) => Err(Failure(
            StatusCode::GATEWAY_TIMEOUT,
            "TIMEOUT",
            "no answer in time; the result is unknown, ask again".into(),
        )),
    }
}

fn hash(s: &str, what: &str) -> Result<[u8; 32], Failure> {
    let v = unhex(s, 32).filter(|v| v.len() == 32);
    v.and_then(|v| v.try_into().ok())
        .ok_or_else(|| bad(format!("{what} must be 64 hex digits")))
}
fn unhex(s: &str, max: usize) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || s.len() / 2 > max {
        return None;
    }
    let digit = |b: &u8| (*b as char).to_digit(16);
    s.as_bytes()
        .chunks(2)
        .map(|c| match c {
            [a, b] => u8::try_from(digit(a)? * 16 + digit(b)?).ok(),
            _ => None,
        })
        .collect()
}
fn page(limit: Option<usize>) -> Result<usize, Failure> {
    match limit {
        None => Ok(50),
        Some(n) if (1..=MAX_PAGE).contains(&n) => Ok(n),
        Some(_) => Err(bad(format!("limit must be 1 to {MAX_PAGE}"))),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    after: Option<String>,
    before: Option<String>,
    limit: Option<usize>,
}
type PageQuery = Result<Query<Page>, QueryRejection>;
fn query(q: PageQuery) -> Result<Page, Failure> {
    q.map(|q| q.0)
        .map_err(|_| bad("unknown or malformed query parameter"))
}
fn body<T>(b: Result<Json<T>, JsonRejection>) -> Result<T, Failure> {
    b.map(|b| b.0).map_err(|e| match e.status() {
        StatusCode::PAYLOAD_TOO_LARGE => Failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            "TOO_LARGE",
            "the request is too large".into(),
        ),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => Failure(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "NOT_JSON",
            "send JSON with content-type application/json".into(),
        ),
        _ => bad("the body is not the expected JSON"),
    })
}

async fn block(State(c): Shared, Path(height): Path<String>) -> Reply<Block> {
    let h = height
        .parse()
        .map_err(|_| bad("height must be a whole number"))?;
    call(&c, move |a| a.block(h)).await.map(Json)
}
async fn tx(State(c): Shared, Path(h): Path<String>) -> Reply<Tx> {
    let h = hash(&h, "transaction hash")?;
    call(&c, move |a| a.tx(h)).await.map(Json)
}
async fn notes(State(c): Shared, Path(addr): Path<String>, q: PageQuery) -> Reply<Notes> {
    let q = query(q)?;
    let limit = page(q.limit)?;
    let after = q.after.map(|a| hash(&a, "after")).transpose()?;
    call(&c, move |a| a.notes(&addr, after, limit))
        .await
        .map(Json)
}
async fn history(State(c): Shared, Path(addr): Path<String>, q: PageQuery) -> Reply<History> {
    let q = query(q)?;
    let limit = page(q.limit)?;
    let before = q
        .before
        .map(|b| {
            b.split_once('-')
                .and_then(|(h, i)| Some((h.parse().ok()?, i.parse().ok()?)))
                .ok_or_else(|| bad("before must be a value from an earlier answer"))
        })
        .transpose()?;
    call(&c, move |a| a.history(&addr, before, limit))
        .await
        .map(Json)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct At {
    height: Option<u64>,
}
async fn validators(
    State(c): Shared,
    q: Result<Query<At>, QueryRejection>,
) -> Reply<Validators> {
    let q = q.map_err(|_| bad("unknown or malformed query parameter"))?.0;
    call(&c, move |a| a.validators(q.height)).await.map(Json)
}
async fn positions(State(c): Shared, Path(addr): Path<String>) -> Reply<Positions> {
    call(&c, move |a| a.positions(&addr)).await.map(Json)
}
async fn note_proof(State(c): Shared, Path(id): Path<String>) -> Reply<NoteProof> {
    let id = hash(&id, "note id")?;
    call(&c, move |a| a.note_proof(id)).await.map(Json)
}
async fn block_proof(State(c): Shared, Path(height): Path<String>) -> Reply<BlockProof> {
    let h = height
        .parse()
        .map_err(|_| bad("height must be a whole number"))?;
    call(&c, move |a| a.block_proof(h)).await.map(Json)
}
async fn module_proof(
    State(c): Shared,
    Path((id, key)): Path<(String, String)>,
) -> Reply<ModuleProof> {
    let id = id.parse().map_err(|_| bad("module must be a number"))?;
    let key = hash(&key, "record key")?;
    call(&c, move |a| a.module_proof(id, key)).await.map(Json)
}
async fn offline_account(State(c): Shared, Path(addr): Path<String>) -> Reply<OfflineAccount> {
    call(&c, move |a| a.offline_account(&addr)).await.map(Json)
}
async fn offline_flags(State(c): Shared, q: PageQuery) -> Reply<OfflineFlags> {
    let q = query(q)?;
    let limit = page(q.limit)?;
    let after = q.after.map(|a| hash(&a, "after")).transpose()?;
    call(&c, move |a| a.offline_flags(after, limit)).await.map(Json)
}
async fn contracts_of(State(c): Shared, Path(addr): Path<String>, q: PageQuery) -> Reply<Contracts> {
    let q = query(q)?;
    let limit = page(q.limit)?;
    let after = q.after.map(|a| hash(&a, "after")).transpose()?;
    call(&c, move |a| a.contracts_of(&addr, after, limit)).await.map(Json)
}
async fn asset_notes(State(c): Shared, Path(addr): Path<String>, q: PageQuery) -> Reply<AssetNotes> {
    let q = query(q)?;
    let limit = page(q.limit)?;
    let after = q.after.map(|a| hash(&a, "after")).transpose()?;
    call(&c, move |a| a.asset_notes(&addr, after, limit)).await.map(Json)
}
async fn zone_keep(State(c): Shared, Path(id): Path<String>) -> Reply<Zone> {
    let id = hash(&id, "zone")?;
    call(&c, move |a| a.zone_keep(id)).await.map(Json)
}
async fn zone_open(State(c): Shared, Path(id): Path<String>, b: Result<Json<ZoneAskTree>, JsonRejection>) -> Reply<ZoneNotes> {
    let id = hash(&id, "zone")?;
    let ask = body(b)?;
    if ask.ids.len() > MAX_ZONE_IDS {
        return Err(bad("too many note ids"));
    }
    let ids = ask.ids.iter().map(|i| hash(i, "note id")).collect::<Result<Vec<_>, _>>()?;
    call(&c, move |a| a.zone_open(id, &ask.address, &ids)).await.map(Json)
}
async fn zone_tx(State(c): Shared, Path(id): Path<String>) -> Reply<ZoneTx> {
    let id = hash(&id, "payment")?;
    call(&c, move |a| a.zone_tx(id)).await.map(Json)
}
async fn zone_pay(State(c): Shared, Path(id): Path<String>, b: Result<Json<SubmitTx>, JsonRejection>) -> Reply<ZoneTx> {
    let id = hash(&id, "zone")?;
    let raw = unhex(&body(b)?.raw, MAX_TX_BYTES)
        .filter(|r| !r.is_empty())
        .ok_or_else(|| bad("raw must be one transaction as hex"))?;
    call(&c, move |a| a.zone_pay(id, raw)).await.map(Json)
}
async fn zone_step(State(c): Shared, Path(id): Path<String>, b: Result<Json<ZoneAuthor>, JsonRejection>) -> Reply<ZoneStep> {
    let id = hash(&id, "zone")?;
    let ask = body(b)?;
    call(&c, move |a| a.zone_step(id, ask)).await.map(Json)
}
async fn preview(
    State(c): Shared,
    Extension(who): Extension<Caller>,
    b: Result<Json<TryRun>, JsonRejection>,
) -> Result<Json<Tried>, Response> {
    let refuse = |f: Failure| f.into_response();
    let b = body(b).map_err(refuse)?;
    let raw = unhex(&b.raw, MAX_TX_BYTES)
        .filter(|r| !r.is_empty())
        .ok_or_else(|| refuse(bad("raw must be one transaction as hex")))?;
    if b.signers.len() > MAX_SIGNERS {
        return Err(refuse(bad("too many signers")));
    }
    // One call can ask for as much work as many: that is what counts. The
    // request itself was counted already.
    let copy = raw.clone();
    let work = call(&c, move |a| a.preview_work(&copy)).await.map_err(refuse)?;
    if let Some(wait) = who.0.and_then(|ip| c.over_limit(ip, f64::from(work.saturating_sub(1)))) {
        return Err(slow_down(wait));
    }
    call(&c, move |a| a.preview(raw, b.signers)).await.map(Json).map_err(refuse)
}
async fn private_feed(State(c): Shared, q: PageQuery) -> Reply<PrivateFeed> {
    let q = query(q)?;
    let limit = page(q.limit)?;
    let after = match q.after {
        None => 0,
        Some(n) => n.parse().map_err(|_| bad("after must be a whole number"))?,
    };
    call(&c, move |a| a.private_feed(after, limit)).await.map(Json)
}
async fn recovery(State(c): Shared, Path(addr): Path<String>) -> Reply<Recovery> {
    call(&c, move |a| a.recovery(&addr)).await.map(Json)
}
async fn submit(
    State(c): Shared,
    b: Result<Json<SubmitTx>, JsonRejection>,
) -> Reply<Submitted> {
    let raw = unhex(&body(b)?.raw, MAX_TX_BYTES)
        .filter(|r| !r.is_empty())
        .ok_or_else(|| bad("raw must be one transaction as hex"))?;
    call(&c, move |a| a.submit(raw)).await.map(Json)
}
async fn fee(State(c): Shared, b: Result<Json<FeeRequest>, JsonRejection>) -> Reply<Fee> {
    let b = body(b)?;
    call(&c, move |a| a.fee(b.bytes)).await.map(Json)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listen {
    #[serde(default)]
    after: u64,
    #[serde(default)]
    wait: u64,
}
/// Which payments started here is nobody else's business, so a public
/// node has no such path at all.
async fn events(State(c): Shared, q: Result<Query<Listen>, QueryRejection>) -> Reply<Events> {
    if c.opts.access == Access::Public {
        return Err(no_path());
    }
    let q = q.map_err(|_| bad("after and wait must be whole numbers"))?.0;
    if q.wait > MAX_WAIT_SECS {
        return Err(bad(format!("wait must be 0 to {MAX_WAIT_SECS} seconds")));
    }
    let now = call(&c, move |a| a.events(q.after)).await?;
    if q.wait == 0 || now.gap || !now.events.is_empty() {
        return Ok(Json(now));
    }
    let Ok(_place) = c.waiting.try_acquire() else {
        return Err(Failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "BUSY",
            "too many programs wait for events already".into(),
        ));
    };
    let _ = tokio::time::timeout(Duration::from_secs(q.wait), c.api.event_after(q.after)).await;
    call(&c, move |a| a.events(q.after)).await.map(Json)
}
async fn peers(State(c): Shared) -> Reply<Peers> {
    let mut p = call(&c, |a| a.peers()).await?;
    if c.opts.access == Access::Public {
        p.peers.clear();
        p.me = None;
    }
    Ok(Json(p))
}
async fn status(State(c): Shared) -> Reply<Status> {
    let mut s = call(&c, |a| a.status()).await?;
    if c.opts.access == Access::Public {
        s.validator = None;
    }
    Ok(Json(s))
}
/// For service managers: 200 while the node does its work, else 503.
async fn health(State(c): Shared) -> Response {
    match call(&c, |a| a.status()).await {
        Ok(s) => {
            let ok = matches!(s.health, Health::Ok | Health::Syncing | Health::Alone);
            let code = if ok {
                StatusCode::OK
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            };
            let body = serde_json::json!({ "health": s.health, "message": s.message });
            (code, Json(body)).into_response()
        }
        Err(e) => e.into_response(),
    }
}

fn local_host(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let name = match host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        Some((v6, _)) => v6,
        None => host.split(':').next().unwrap_or(""),
    };
    name.eq_ignore_ascii_case("localhost")
        || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}
fn local_origin(origin: &str) -> bool {
    // The desktop app's own windows.
    if matches!(origin, "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost") {
        return true;
    }
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    rest.and_then(|r| HeaderValue::from_str(r).ok())
        .is_some_and(|h| local_host(&HeaderMap::from_iter([(header::HOST, h)])))
}

/// Whose allowance a request uses; nobody's on a local node.
#[derive(Clone, Copy)]
struct Caller(Option<IpAddr>);

fn slow_down(wait: u64) -> Response {
    let mut r = Failure(
        StatusCode::TOO_MANY_REQUESTS,
        "SLOW_DOWN",
        format!("too many requests; try again in {wait} s"),
    )
    .into_response();
    r.headers_mut().insert(header::RETRY_AFTER, wait.into());
    r
}

async fn guard(State(c): Shared, mut req: Request<Body>, next: Next) -> Response {
    req.extensions_mut().insert(Caller(None));
    if c.opts.access == Access::Local {
        if !local_host(req.headers()) {
            return Failure(
                StatusCode::FORBIDDEN,
                "WRONG_HOST",
                "this node answers only on this computer".into(),
            )
            .into_response();
        }
    } else if let Some(ConnectInfo(from)) = req.extensions().get::<ConnectInfo<SocketAddr>>().copied() {
        if let Some(wait) = c.over_limit(from.ip(), 1.0) {
            return slow_down(wait);
        }
        req.extensions_mut().insert(Caller(Some(from.ip())));
    }
    // Browsers name the site that sends; programs name none.
    let stranger = req.headers().get(header::ORIGIN).is_some_and(|o| !c.opts.named(o));
    if req.method() == Method::POST && stranger {
        return Failure(
            StatusCode::FORBIDDEN,
            "WRONG_ORIGIN",
            "this web site may not send through this node".into(),
        )
        .into_response();
    }
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    r
}
impl Ctx {
    /// Take `n` requests off this address's allowance. Seconds to wait, if
    /// it asked too often. More than fits at once needs a full allowance
    /// and leaves a debt.
    fn over_limit(&self, ip: IpAddr, n: f64) -> Option<u64> {
        // One home or server usually holds a whole IPv6 /64.
        let key = match ip {
            IpAddr::V6(a) => IpAddr::V6((u128::from(a) >> 64 << 64).into()),
            v4 => v4,
        };
        let l = &self.opts.limits;
        let now = Instant::now();
        let mut b = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        let (level, at) = b.get_or_insert_mut(key, || (l.burst, now));
        *level = (*level + now.duration_since(*at).as_secs_f64() * l.per_sec).min(l.burst);
        *at = now;
        let needed = n.min((l.burst - 1.0).max(1.0));
        if *level < needed {
            return Some(((needed - *level) / l.per_sec).ceil().max(1.0) as u64);
        }
        *level -= n;
        None
    }
}

/// For a node that another program runs for itself. See `door`.
async fn only_with_key(State(key): State<door::Key>, req: Request<Body>, next: Next) -> Response {
    let path = req.uri().path_and_query().map(|p| p.as_str()).unwrap_or_default();
    let ask = req.headers().get(door::ASK).and_then(|a| a.to_str().ok()).unwrap_or_default();
    let Some(number) = key.asked(ask, req.method().as_str(), path) else {
        return Failure(StatusCode::FORBIDDEN, "WRONG_KEY", "this node belongs to another program".into()).into_response();
    };
    let (mut head, body) = next.run(req).await.into_parts();
    // Every answer here is JSON that is in memory already.
    let Ok(body) = axum::body::to_bytes(body, usize::MAX).await else {
        return Failure(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL", "the answer broke off".into()).into_response();
    };
    if let Ok(v) = HeaderValue::from_str(&key.told(&number, head.status.as_u16(), &body)) {
        head.headers.insert(HeaderName::from_static(door::TOLD), v);
    }
    Response::from_parts(head, body.into())
}

macro_rules! simple { ($name:ident) => {
    get(|State(c): Shared| async move { call(&c, |a| a.$name()).await.map(Json) })
} }

pub fn router(api: Arc<dyn Api>, opts: Options) -> Router {
    let cors = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::CONTENT_TYPE])
        .max_age(Duration::from_secs(3600));
    let own = opts.clone();
    // Public data, no cookies, no passwords: any site may read a public
    // node. Sending is only for the named sites and this computer's own.
    let anyone_reads = opts.access == Access::Public;
    let known = own.clone();
    let cors = cors
        .allow_origin(AllowOrigin::predicate(move |o, req| {
            let asked = req.headers.get(header::ACCESS_CONTROL_REQUEST_METHOD);
            let reads = match asked {
                Some(m) if req.method == Method::OPTIONS => m == "GET",
                _ => req.method == Method::GET,
            };
            (anyone_reads && reads) || own.named(o)
        }))
        // Browsers ask before a web site may reach this computer.
        .allow_private_network(AllowPrivateNetwork::predicate(move |o, _| {
            !anyone_reads && known.named(o)
        }));
    let ctx = Arc::new(Ctx {
        api,
        waiting: Arc::new(Semaphore::new(MAX_WAITING)),
        slots: Arc::new(Semaphore::new(opts.limits.concurrent.max(1))),
        buckets: Mutex::new(LruCache::new(
            NonZeroUsize::new(10_000).unwrap_or(NonZeroUsize::MIN),
        )),
        opts,
    });
    let key = ctx.opts.key.clone();
    let missing = || async { no_path() };
    let wrong = || async {
        Failure(
            StatusCode::METHOD_NOT_ALLOWED,
            "WRONG_METHOD",
            "that path does not take this method".into(),
        )
    };
    let app = Router::new()
        .route("/health", get(health))
        .route("/v1/status", get(status))
        .route("/v1/genesis", simple!(genesis))
        .route("/v1/block/{height}", get(block))
        .route("/v1/block/{height}/proof", get(block_proof))
        .route("/v1/tx/{hash}", get(tx))
        .route("/v1/address/{addr}/notes", get(notes))
        .route("/v1/address/{addr}/history", get(history))
        .route("/v1/address/{addr}/positions", get(positions))
        .route("/v1/note/{id}/proof", get(note_proof))
        .route("/v1/module/{id}/record/{key}/proof", get(module_proof))
        .route("/v1/offline/address/{addr}", get(offline_account))
        .route("/v1/offline/flags", get(offline_flags))
        .route("/v1/programs/address/{addr}/notes", get(asset_notes))
        .route("/v1/programs/address/{addr}/contracts", get(contracts_of))
        .route("/v1/zones", simple!(zones))
        .route("/v1/zones/{id}/keep", post(zone_keep))
        .route("/v1/zones/{id}/open", post(zone_open))
        .route("/v1/zones/{id}/pay", post(zone_pay))
        .route("/v1/zones/{id}/step", post(zone_step))
        .route("/v1/zones/tx/{hash}", get(zone_tx))
        .route("/v1/programs/preview", post(preview))
        .route("/v1/private/feed", get(private_feed))
        .route("/v1/address/{addr}/recovery", get(recovery))
        .route("/v1/validators", get(validators))
        .route("/v1/supply", simple!(supply))
        .route("/v1/epoch", simple!(epoch))
        .route("/v1/peers", get(peers))
        .route("/v1/events", get(events))
        .route("/v1/tx", post(submit))
        .route("/v1/fee", post(fee))
        .fallback(missing)
        .method_not_allowed_fallback(wrong)
        .layer(RequestBodyLimitLayer::new(MAX_BODY))
        .layer(middleware::from_fn(too_large))
        .layer(middleware::from_fn_with_state(ctx.clone(), guard))
        .layer(cors)
        .with_state(ctx);
    match key {
        Some(k) => app.layer(middleware::from_fn_with_state(k, only_with_key)),
        None => app,
    }
}

/// Note ids in one question about a zone.
const MAX_ZONE_IDS: usize = 2_000;
/// By which circuit a visitor came. Set by `bhram-route`.
const CIRCUIT: HeaderName = HeaderName::from_static("x-bhram-circuit");

/// The public API for those who come by Tor or Nym. They arrive from this
/// computer, handed on by `bhram-route`; the limits go by the circuit
/// it names. Only listen on this computer.
pub async fn serve_visitors(
    listener: TcpListener,
    api: Arc<dyn Api>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let circuit = |mut req: Request<Body>, next: Next| async move {
        let from = req.headers().get(CIRCUIT).and_then(|c| c.to_str().ok()?.parse::<IpAddr>().ok());
        match from {
            Some(ip) => {
                req.extensions_mut().insert(ConnectInfo(SocketAddr::from((ip, 0))));
                next.run(req).await
            }
            None => no_path().into_response(),
        }
    };
    let opts = Options { access: Access::Public, ..Options::default() };
    let app = router(api, opts).layer(middleware::from_fn(circuit));
    axum::serve(listener, app.into_make_service()).with_graceful_shutdown(stop).await
}

/// A body announced as too large is read and thrown away, up to a point,
/// before the answer: closing with unread data makes the system reset the
/// connection, on Windows always, and the caller never learns why.
async fn too_large(req: Request<Body>, next: Next) -> Response {
    let said = req.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse::<usize>().ok());
    if said.is_none_or(|n| n <= MAX_BODY) {
        return next.run(req).await;
    }
    let mut body = req.into_body();
    // Piece by piece: nothing of it is kept.
    let read = async {
        let mut left = MAX_BODY * 2;
        while let Some(Ok(f)) = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
            left = left.saturating_sub(f.data_ref().map_or(0, |d| d.len()));
            if left == 0 {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), read).await;
    Failure(StatusCode::PAYLOAD_TOO_LARGE, "TOO_LARGE", "the request is too large".into()).into_response()
}

/// Serve until `stop` resolves, then finish the requests in progress.
pub async fn serve(
    listener: TcpListener,
    api: Arc<dyn Api>,
    opts: Options,
    stop: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let app = router(api, opts).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).with_graceful_shutdown(stop).await
}
