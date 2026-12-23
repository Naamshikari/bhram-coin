use bhram_rpc::*;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Default)]
struct Fake {
    came: Arc<std::sync::atomic::AtomicBool>,
}
impl Api for Fake {
    fn status(&self) -> ApiResult<Status> {
        Ok(Status {
            network: "t".into(),
            genesis: "g".into(),
            version: "0".into(),
            health: Health::Stalled,
            message: "m".into(),
            height: 3,
            block: "b".into(),
            block_time_ms: 1,
            state_root: "r".into(),
            vote_epoch: 1,
            epoch: 0,
            peers: 0,
            claimed_height: 0,
            first_block: 1,
            pending_txs: 0,
            validator: Some(OwnValidator {
                key: "SECRETISH".into(),
                active: true,
                silent_because: None,
                lock_vote: None,
                need: None,
            }),
            private_pool_stopped: None,
            lock_notice: None,
        })
    }
    fn genesis(&self) -> ApiResult<Genesis> {
        Err(ApiError::Internal)
    }
    fn block(&self, h: u64) -> ApiResult<Block> {
        std::thread::sleep(Duration::from_millis(h));
        Err(ApiError::NotFound("block"))
    }
    fn tx(&self, _: [u8; 32]) -> ApiResult<Tx> {
        panic!("a bug in the node")
    }
    fn notes(&self, address: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<Notes> {
        Ok(Notes {
            address: format!("{address}/{limit}/{}", after.is_some()),
            height: 1,
            notes: vec![],
            next: None,
        })
    }
    fn history(&self, a: &str, b: Option<(u64, u32)>, _: usize) -> ApiResult<History> {
        Ok(History {
            address: format!("{a}{b:?}"),
            height: 1,
            items: vec![],
            next: None,
        })
    }
    fn positions(&self, a: &str) -> ApiResult<Positions> {
        Ok(Positions {
            address: a.into(),
            height: 1,
            positions: vec![],
            faucet_turns: 2,
        })
    }
    fn note_proof(&self, _: [u8; 32]) -> ApiResult<NoteProof> {
        Err(ApiError::NotFound("note"))
    }
    fn validators(&self, h: Option<u64>) -> ApiResult<Validators> {
        assert!(h.is_none_or(|h| h == 7));
        Err(ApiError::Unavailable("later".into()))
    }
    fn block_proof(&self, height: u64) -> ApiResult<BlockProof> {
        Ok(BlockProof { height, raw: String::new() })
    }
    fn booked_proof(&self, height: u64, _: [u8; 32]) -> ApiResult<BlockProof> {
        Ok(BlockProof { height, raw: String::new() })
    }
    fn incoming(&self, _: &str) -> ApiResult<Incoming> {
        Ok(Incoming { txs: vec![] })
    }
    fn count(&self, _: [u8; 32]) -> ApiResult<BlockProof> {
        Err(ApiError::NotFound("count"))
    }
    fn show_count(&self, _: Vec<u8>) -> ApiResult<Incoming> {
        Ok(Incoming { txs: vec![] })
    }
    fn signed_tx(&self, _: [u8; 32]) -> ApiResult<SignedTx> {
        Err(ApiError::NotFound("transaction"))
    }
    fn note_mark(&self, _: [u8; 32]) -> ApiResult<BlockProof> {
        Err(ApiError::NotFound("record"))
    }
    fn module_proof(&self, id: u8, key: [u8; 32]) -> ApiResult<ModuleProof> {
        match (id, key) {
            (2, [0xab, ..]) => Ok(ModuleProof { height: 9, raw: "00".into() }),
            _ => Err(ApiError::NotFound("record")),
        }
    }
    fn offline_account(&self, a: &str) -> ApiResult<OfflineAccount> {
        Ok(OfflineAccount { account: a.into(), devices: vec![], lots: vec![], more: false })
    }
    fn offline_flags(&self, after: Option<[u8; 32]>, limit: usize) -> ApiResult<OfflineFlags> {
        Ok(OfflineFlags { flags: vec![], next: Some(format!("{after:?}{limit}")) })
    }
    fn contracts_of(&self, _: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<Contracts> {
        Ok(Contracts { contracts: vec![], next: Some(format!("{after:?}{limit}")) })
    }
    fn asset_notes(&self, _: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<AssetNotes> {
        Ok(AssetNotes { notes: vec![], next: Some(format!("{after:?}{limit}")) })
    }
    /// The first byte says how much.
    fn preview_work(&self, raw: &[u8]) -> ApiResult<u32> { Ok(raw[0].into()) }
    fn preview(&self, raw: Vec<u8>, signers: Vec<String>) -> ApiResult<Tried> {
        let units = format!("-{}", raw.len());
        Ok(Tried { fee: Micro(5), changes: signers.into_iter().map(|account| AssetChange { account, asset: "00".into(), units: units.clone() }).collect() })
    }
    fn private_feed(&self, after: u64, limit: usize) -> ApiResult<PrivateFeed> {
        Ok(PrivateFeed { count: after + limit as u64, items: vec![] })
    }
    /// One event, number 7; everything before it is forgotten. The next
    /// one comes 300 ms after someone asks for it.
    fn events(&self, after: u64) -> ApiResult<Events> {
        let what = EventKind::Vote {
            height: 4,
            round: 0,
            step: "prevote".into(),
            validator: "v".into(),
            weight: Micro(9),
            block: None,
        };
        let came = self.came.load(std::sync::atomic::Ordering::SeqCst);
        let events = (7..=7 + u64::from(came)).filter(|n| *n > after);
        Ok(Events {
            next: 7 + u64::from(came),
            gap: after < 6,
            events: events.map(|seq| Event { seq, ms: 1, what: what.clone() }).collect(),
        })
    }
    fn event_after(&self, after: u64) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let came = self.came.clone();
        Box::pin(async move {
            if after == 7 {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                came.store(true, std::sync::atomic::Ordering::SeqCst);
            } else {
                std::future::pending().await
            }
        })
    }
    fn recovery(&self, a: &str) -> ApiResult<Recovery> {
        Ok(Recovery {
            address: a.into(),
            height: 1,
            waiting: Some(WaitingRecovery { new_owner: "n".into(), at_ms: 5 }),
            heir: a.into(),
            raw: String::new(),
        })
    }
    fn supply(&self) -> ApiResult<Supply> {
        Err(ApiError::Internal)
    }
    fn epoch(&self) -> ApiResult<Epoch> {
        Err(ApiError::Internal)
    }
    fn peers(&self) -> ApiResult<Peers> {
        Ok(Peers {
            count: 1,
            peers: vec![Peer {
                id: "p".into(),
                inbound: true,
                address: Some("10.1.2.3:4".into()),
                connected_secs: 1,
                height: 1,
                rtt_ms: None,
            }],
            me: Some("me@1.2.3.4:5".into()),
        })
    }
    fn submit(&self, raw: Vec<u8>) -> ApiResult<Submitted> {
        Ok(Submitted {
            hash: raw.len().to_string(),
            state: TxState::Pending,
            reason: None,
            height: None,
        })
    }
    fn fee(&self, _: Option<u32>) -> ApiResult<Fee> {
        Ok(Fee {
            fee: Micro(1000),
            minimum: Micro(1000),
        })
    }
}

async fn start(opts: Options) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    tokio::spawn(serve(l, Arc::new(Fake::default()), opts, std::future::pending()));
    at
}
async fn raw(at: SocketAddr, bytes: &[u8]) -> String {
    let mut s = TcpStream::connect(at).await.unwrap();
    let _ = s.write_all(bytes).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(20), s.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}
async fn get(at: SocketAddr, path: &str, more: &str) -> String {
    let r = format!("GET {path} HTTP/1.1\r\nhost: {at}\r\nconnection: close\r\n{more}\r\n");
    raw(at, r.as_bytes()).await
}
async fn send(at: SocketAddr, path: &str, body: &str) -> String {
    let r = format!(
        "POST {path} HTTP/1.1\r\nhost: {at}\r\nconnection: close\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    raw(at, r.as_bytes()).await
}
fn code(r: &str) -> u16 {
    r.get(9..12).and_then(|c| c.parse().ok()).unwrap_or(0)
}

#[tokio::test]
async fn answers_and_errors_have_the_documented_shape() {
    let at = start(Options::default()).await;
    let r = get(at, "/v1/status", "").await;
    assert_eq!(code(&r), 200, "{r}");
    assert!(r.contains("\"height\":3") && r.contains("SECRETISH"));
    assert!(r.contains("cache-control: no-store"));
    let r = get(at, "/health", "").await;
    assert_eq!(code(&r), 503, "a stalled network is not healthy");
    for (path, want, name) in [
        ("/v1/nothing", 404, "NOT_FOUND"),
        ("/", 404, "NOT_FOUND"),
        ("//", 404, "NOT_FOUND"),
        ("/v1/block/x", 400, "BAD_REQUEST"),
        ("/v1/block/-1", 400, "BAD_REQUEST"),
        ("/v1/block/x/proof", 400, "BAD_REQUEST"),
        ("/v1/block/1", 404, "NOT_FOUND"),
        ("/v1/tx/zz", 400, "BAD_REQUEST"),
        ("/v1/genesis", 500, "INTERNAL"),
        ("/v1/validators", 503, "UNAVAILABLE"),
        ("/v1/validators?height=7", 503, "UNAVAILABLE"),
        ("/v1/validators?height=x", 400, "BAD_REQUEST"),
        ("/v1/note/00/proof", 400, "BAD_REQUEST"),
        ("/v1/note/00/mark", 400, "BAD_REQUEST"),
        ("/v1/count/00", 400, "BAD_REQUEST"),
        ("/v1/tx/00/signed", 400, "BAD_REQUEST"),
        ("/v1/block/1/booked/00", 400, "BAD_REQUEST"),
        ("/v1/module/2/record/ab/proof", 400, "BAD_REQUEST"),
        ("/v1/module/offline/record/ab/proof", 400, "BAD_REQUEST"),
        ("/v1/offline/flags?limit=201", 400, "BAD_REQUEST"),
        ("/v1/offline/flags?after=1", 400, "BAD_REQUEST"),
        ("/v1/programs/address/a/notes?after=1", 400, "BAD_REQUEST"),
        ("/v1/programs/address/a/notes?limit=201", 400, "BAD_REQUEST"),
        ("/v1/programs/address/a/contracts?after=1", 400, "BAD_REQUEST"),
        ("/v1/programs/preview", 405, "WRONG_METHOD"),
        ("/v1/private/feed?after=x", 400, "BAD_REQUEST"),
        ("/v1/private/feed?after=-1", 400, "BAD_REQUEST"),
        ("/v1/private/feed?limit=201", 400, "BAD_REQUEST"),
        ("/v1/fee", 405, "WRONG_METHOD"),
        ("/v1/address/a/notes?limit=0", 400, "BAD_REQUEST"),
        ("/v1/address/a/notes?limit=201", 400, "BAD_REQUEST"),
        ("/v1/address/a/notes?x=1", 400, "BAD_REQUEST"),
        ("/v1/address/a/history?before=9", 400, "BAD_REQUEST"),
    ] {
        let r = get(at, path, "").await;
        assert_eq!(code(&r), want, "{path}: {r}");
        assert!(r.contains(&format!("{{\"error\":{{\"code\":\"{name}\"")), "{path}: {r}");
    }
    let r = get(at, "/v1/address/bhr1q/history?before=7-2", "").await;
    assert!(r.contains("Some((7, 2))"), "{r}");
    let r = get(at, &format!("/v1/module/2/record/{}/proof", "ab".repeat(32)), "").await;
    assert!(r.ends_with(r#"{"height":9,"raw":"00"}"#), "{r}");
    let r = get(at, &format!("/v1/module/1/record/{}/proof", "ab".repeat(32)), "").await;
    assert_eq!(code(&r), 404);
    let r = get(at, "/v1/offline/flags", "").await;
    assert!(r.contains("None50"), "{r}");
    assert_eq!(code(&get(at, "/v1/offline/address/bhr1q", "").await), 200);
    let r = get(at, "/v1/private/feed?after=7&limit=3", "").await;
    assert!(r.ends_with(r#"{"count":10,"items":[]}"#), "{r}");
    let r = get(at, "/v1/address/bhr1q/recovery", "").await;
    assert!(r.contains(r#""waiting":{"new_owner":"n","at_ms":5},"heir":"bhr1q""#), "{r}");
    let r = send(at, "/v1/tx", r#"{"raw":"00ff"}"#).await;
    assert!(r.contains(r#""state":"pending""#), "{r}");
    let r = send(at, "/v1/programs/preview", r#"{"raw":"00ff","signers":["bhr1q"]}"#).await;
    assert!(r.ends_with(r#"{"fee":"5","changes":[{"account":"bhr1q","asset":"00","units":"-2"}]}"#), "{r}");
    let many = format!(r#"{{"raw":"00","signers":[{}"a"]}}"#, r#""a","#.repeat(64));
    for wrong in [r#"{"raw":"","signers":[]}"#, r#"{"raw":"0g","signers":[]}"#, r#"{"raw":"00"}"#, many.as_str()] {
        assert_eq!(code(&send(at, "/v1/programs/preview", wrong).await), 400, "{wrong}");
    }
    let r = get(at, "/v1/programs/address/bhr1q/notes", "").await;
    assert!(r.contains("None50"), "{r}");
    let r = send(at, "/v1/fee", "{}").await;
    assert!(r.contains(r#""fee":"1000""#), "{r}");
}

#[tokio::test]
async fn the_largest_transaction_passes_and_one_byte_more_does_not() {
    assert_eq!(MAX_TX_BYTES, bhram_core::params::MAX_TX_BYTES);
    for access in [Access::Local, Access::Public] {
        let at = start(Options { access, ..Options::default() }).await;
        let body = |n: usize| format!("{{ \"raw\": \"{}\" }}", "ab".repeat(n));
        let r = send(at, "/v1/tx", &body(MAX_TX_BYTES)).await;
        assert!(r.contains(r#""state":"pending""#), "{r}");
        let r = send(at, "/v1/tx", &body(MAX_TX_BYTES + 1)).await;
        assert!((400..=413).contains(&code(&r)), "{r}");
    }
}

/// N5: malformed requests and a bug in one handler never stop the node.
#[tokio::test]
async fn nothing_sent_here_stops_the_server() {
    let at = start(Options::default()).await;
    let big = format!("{{\"raw\":\"{}\"}}", "0".repeat(MAX_TX_BYTES * 2 + 2000));
    assert_eq!(code(&send(at, "/v1/tx", &big).await), 413);
    for body in ["", "{", "[]", "{\"raw\":5}", "{\"raw\":\"0\"}", "{\"raw\":\"\"}", "{\"raw\":\"é\"}"] {
        assert_eq!(code(&send(at, "/v1/tx", body).await), 400, "{body}");
    }
    for junk in [
        &b"GET // HTTP/1.1\r\n\r\n"[..],
        b"\0\0\0\0\r\n\r\n",
        b"GET @evil/ HTTP/1.1\r\nhost: localhost\r\n\r\n",
        b"POST /v1/tx HTTP/1.1\r\nhost: localhost\r\ncontent-length: 99999\r\n\r\nabc",
    ] {
        let mut s = TcpStream::connect(at).await.unwrap();
        s.write_all(junk).await.unwrap();
        drop(s);
    }
    let r = get(at, &format!("/v1/tx/{}", "0".repeat(64)), "").await;
    assert_eq!(code(&r), 500);
    assert!(!r.contains("a bug in the node"), "details stay in the log");
    assert_eq!(code(&get(at, "/v1/status", "").await), 200);
}

#[tokio::test]
async fn a_web_page_cannot_use_a_local_node() {
    let at = start(Options {
        origins: vec!["https://wallet.example".into()],
        ..Options::default()
    })
    .await;
    let ask = |origin: &'static str| async move {
        let r = get(at, "/v1/status", &format!("origin: {origin}\r\n")).await;
        r.contains(&format!("access-control-allow-origin: {origin}"))
    };
    for good in ["http://localhost:5173", "http://127.0.0.1", "tauri://localhost", "https://wallet.example"] {
        assert!(ask(good).await, "{good}");
    }
    for bad in ["https://evil.example", "http://localhost.evil.example", "http://evil#localhost", "null",
        "http://127.0.0.1.evil.example"] {
        assert!(!ask(bad).await, "{bad}");
    }
    // A name pointed at 127.0.0.1 by its owner.
    let r = raw(at, b"GET /v1/status HTTP/1.1\r\nhost: evil.example\r\nconnection: close\r\n\r\n").await;
    assert_eq!(code(&r), 403, "{r}");
}

/// No wildcard for anything that sends, on any kind of node.
#[tokio::test]
async fn only_named_sites_may_send() {
    for access in [Access::Local, Access::Public] {
        let at = start(Options {
            access,
            origins: vec!["https://wallet.example".into()],
            ..Options::default()
        })
        .await;
        for (site, may) in [("https://wallet.example", true), ("https://evil.example", false), ("null", false)] {
            let ask = format!(
                "OPTIONS /v1/tx HTTP/1.1\r\nhost: {at}\r\norigin: {site}\r\nconnection: close\r\n\
                 access-control-request-method: POST\r\n\
                 access-control-request-headers: content-type\r\n\
                 access-control-request-private-network: true\r\n\r\n"
            );
            let r = raw(at, ask.as_bytes()).await;
            assert_eq!(r.contains("access-control-allow-origin: "), may, "{site}: {r}");
            let private = r.contains("access-control-allow-private-network: true");
            assert_eq!(private, may && access == Access::Local, "{site}: {r}");
            assert!(!r.contains("allow-origin: *"));
            let post = format!(
                "POST /v1/tx HTTP/1.1\r\nhost: {at}\r\norigin: {site}\r\nconnection: close\r\n\
                 content-type: application/json\r\ncontent-length: 14\r\n\r\n{{\"raw\":\"00ff\"}}"
            );
            let want = if may { 200 } else { 403 };
            assert_eq!(code(&raw(at, post.as_bytes()).await), want, "{site}");
        }
    }
}

#[tokio::test]
async fn a_public_node_limits_each_caller_and_hides_addresses() {
    let at = start(Options {
        access: Access::Public,
        limits: Limits {
            per_sec: 0.5,
            burst: 5.0,
            ..Limits::default()
        },
        ..Options::default()
    })
    .await;
    let r = raw(at, b"GET /v1/peers HTTP/1.1\r\nhost: node.example\r\norigin: https://a.example\r\nconnection: close\r\n\r\n").await;
    assert_eq!(code(&r), 200);
    assert!(r.contains("access-control-allow-origin: https://a.example"));
    assert!(!r.contains("10.1.2.3") && !r.contains("1.2.3.4"));
    assert!(!get(at, "/v1/status", "").await.contains("SECRETISH"));
    let mut slow = 0;
    for _ in 0..8 {
        let r = get(at, "/v1/status", "").await;
        if code(&r) == 429 {
            assert!(r.contains("retry-after:"));
            slow += 1;
        }
    }
    assert!((4..=5).contains(&slow), "{slow}");
}

/// By Tor or Nym: the circuit counts, not the address, which is this
/// computer's for all of them.
#[tokio::test]
async fn visitors_are_limited_by_their_circuit_and_get_the_public_side() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    tokio::spawn(serve_visitors(l, Arc::new(Fake::default()), std::future::pending()));
    let by = |n: u8| format!("x-bhram-circuit: fd00:0:0:{n}::1\r\n");
    assert!(!get(at, "/v1/status", &by(1)).await.contains("SECRETISH"));
    let mut slow = 0;
    for _ in 0..200 {
        slow += u8::from(code(&get(at, "/v1/status", &by(1)).await) == 429);
    }
    assert!(slow > 10, "{slow}");
    assert_eq!(code(&get(at, "/v1/status", &by(2)).await), 200);
    // Not handed on by `bhram-route`: nobody is served.
    assert_eq!(code(&get(at, "/v1/status", "").await), 404);
}

#[tokio::test]
async fn a_public_node_counts_the_work_of_a_try_and_not_the_calls() {
    let public = |per_sec, burst| Options {
        access: Access::Public,
        limits: Limits { per_sec, burst, ..Limits::default() },
        ..Options::default()
    };
    let ask = |at, work: u8| async move {
        let body = format!("{{\"raw\":\"{work:02x}\",\"signers\":[]}}");
        let head = format!("POST /v1/programs/preview HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        raw(at, head.as_bytes()).await
    };
    let count = |at, work, times| async move {
        let mut done = 0;
        for _ in 0..times { if code(&ask(at, work).await) == 200 { done += 1; } }
        done
    };
    assert_eq!(count(start(public(0.01, 60.0)).await, 1, 70).await, 60);
    assert_eq!(count(start(public(0.01, 60.0)).await, 20, 10).await, 3);
    // More than the whole allowance is possible, but only with a full one,
    // and has to be paid back.
    let at = start(public(0.01, 60.0)).await;
    assert_eq!(count(at, 200, 3).await, 1);
    let r = get(at, "/v1/status", "").await;
    assert_eq!(code(&r), 429);
    assert!(r.contains("retry-after: 14"), "about 140 requests at one in 100 s: {r}");
    // This computer's own programs are not counted.
    assert_eq!(count(start(Options::default()).await, 200, 5).await, 5);
}

#[tokio::test]
async fn slow_work_is_bounded_and_times_out_honestly() {
    let at = start(Options {
        limits: Limits {
            concurrent: 2,
            timeout: Duration::from_millis(300),
            ..Limits::default()
        },
        ..Options::default()
    })
    .await;
    let slow: Vec<_> = (0..2)
        .map(|_| tokio::spawn(async move { get(at, "/v1/block/1500", "").await }))
        .collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(get(at, "/v1/status", "").await.contains("BUSY"));
    for s in slow {
        assert_eq!(code(&s.await.unwrap()), 504);
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(code(&get(at, "/v1/status", "").await), 200);
}

#[tokio::test]
async fn events_are_waited_for_and_never_public() {
    let at = start(Options::default()).await;
    let r = get(at, "/v1/events", "").await;
    assert_eq!(code(&r), 200);
    assert!(
        r.ends_with(
            r#"{"next":7,"gap":true,"events":[{"seq":7,"ms":1,"kind":"vote","height":4,"round":0,"step":"prevote","validator":"v","weight":"9","block":null}]}"#
        ),
        "{r}"
    );
    let r = get(at, "/v1/events?after=7", "").await;
    assert!(r.ends_with(r#"{"next":7,"gap":false,"events":[]}"#), "no waiting unless asked: {r}");
    let t = std::time::Instant::now();
    let r = get(at, "/v1/events?after=7&wait=20", "").await;
    assert!(r.contains(r#""seq":8"#), "{r}");
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "told as soon as it happened");
    let t = std::time::Instant::now();
    let r = get(at, "/v1/events?after=8&wait=1", "").await;
    assert!(r.ends_with(r#""events":[]}"#) && t.elapsed().as_millis() >= 900, "{r}");
    for bad in ["wait=21", "after=-1", "after=x", "since=3"] {
        assert_eq!(code(&get(at, &format!("/v1/events?{bad}"), "").await), 400, "{bad}");
    }
    let public = start(Options { access: Access::Public, ..Options::default() }).await;
    assert_eq!(code(&get(public, "/v1/events", "").await), 404);
}

/// Callers that connect and never finish a request.
fn hurried(total: usize) -> Options {
    let connections = ConnLimits {
        total,
        head: Duration::from_millis(500),
        life: Duration::from_secs(3),
        ..ConnLimits::default()
    };
    let limits = Limits { connections, body: Duration::from_millis(500), per_sec: 1000.0, burst: 1000.0, ..Limits::default() };
    Options { access: Access::Public, limits, ..Options::default() }
}
/// How long until the node hangs up on someone who says this and waits.
async fn hangs_up(at: SocketAddr, says: &[u8]) -> Duration {
    let begin = std::time::Instant::now();
    let mut s = TcpStream::connect(at).await.unwrap();
    s.write_all(says).await.unwrap();
    let mut out = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(8), s.read_to_end(&mut out)).await;
    assert!(end.is_ok(), "still open after {} bytes said", says.len());
    begin.elapsed()
}

#[tokio::test]
async fn who_does_not_finish_a_request_is_cut_off() {
    let at = start(hurried(64)).await;
    let soon = Duration::from_millis(2500);
    assert!(hangs_up(at, b"").await < soon, "silent");
    assert!(hangs_up(at, b"GET /v1/sta").await < soon, "half a head");
    assert!(hangs_up(at, b"GET /v1/status HTTP/1.1\r\nhost: a\r\n\r\n").await < soon, "idle after an answer");
    let post = b"POST /v1/tx HTTP/1.1\r\nhost: a\r\ncontent-type: application/json\r\ncontent-length: 50\r\n\r\n{";
    assert!(hangs_up(at, post).await < soon, "half a body");
}

#[tokio::test]
async fn silent_callers_do_not_keep_others_out_for_long() {
    let at = start(hurried(8)).await;
    let mut held = Vec::new();
    for _ in 0..40 {
        held.push(TcpStream::connect(at).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(code(&get(at, "/v1/status", "").await), 200);
    drop(held);
}

#[tokio::test]
async fn a_connection_ends_even_if_it_is_always_busy() {
    let at = start(hurried(8)).await;
    // Asks on and on, each time before the head runs out of time.
    let mut s = TcpStream::connect(at).await.unwrap();
    let begin = std::time::Instant::now();
    while begin.elapsed() < Duration::from_secs(6) {
        if s.write_all(b"GET /health HTTP/1.1\r\nhost: a\r\n\r\n").await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let t = begin.elapsed();
    assert!(t > Duration::from_secs(2) && t < Duration::from_secs(5), "{t:?}");
}
