//! `bhram-route check`: try the private routes on the real networks, with
//! a small node and a wallet in one program that meet only through Tor or
//! Nym. With a node address, that node is asked for its status instead.
use axum::extract::{ConnectInfo, Request};
use bhram_privnet::host::{serve, Door, HostLimits};
use bhram_privnet::{Carrier, Limits, Privnet, Route, State, Target};
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

type Bad = Box<dyn std::error::Error + Send + Sync>;
type Seen = Arc<Mutex<Vec<IpAddr>>>;

/// The node: answers, and remembers which circuit each request came by.
fn node(seen: Seen) -> axum::Router {
    axum::Router::new().fallback(move |who: ConnectInfo<SocketAddr>, _: Request| async move {
        seen.lock().unwrap_or_else(PoisonError::into_inner).push(who.0.ip());
        "{\"ok\":true}"
    })
}
fn host(door: impl Door) -> Seen {
    let seen = Seen::default();
    tokio::spawn(serve(door, node(seen.clone()), HostLimits::default()));
    seen
}

async fn wallet(c: Arc<dyn Carrier>, to: Target, seen: Option<Seen>, since: Instant) -> Result<(), Bad> {
    let route = c.route();
    let say = |s: String| println!("[{route} {:>4} s] {s}", since.elapsed().as_secs());
    let w = Privnet::open(None, vec![to], c, Limits::default())?;
    let mut states = w.watch();
    let show = tokio::spawn(async move {
        while states.changed().await.is_ok() {
            if let State::Connecting { percent, what } = &*states.borrow_and_update() {
                println!("[{route}        ] {percent}% {what}");
            }
        }
    });
    let started = w.start().await;
    show.abort();
    started?;
    say("wallet connected".into());
    let at = Instant::now();
    // A new address takes a while to be found.
    let r = loop {
        match w.general()?.get("/v1/status").await {
            Ok(r) => break r,
            Err(e) if e.maybe_sent() || at.elapsed() > Duration::from_secs(180) => return Err(e.into()),
            Err(e) => say(format!("not yet: {e}")),
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    };
    say(format!("status {} in {:.1} s", r.status, at.elapsed().as_secs_f32()));
    let Some(seen) = seen else {
        w.stop().await;
        return if r.status == 200 { Ok(()) } else { Err("the node did not answer 200".into()) };
    };
    for n in 1..=2u8 {
        let at = Instant::now();
        let body = format!("{{\"raw\":\"{}\"}}", format!("{n:02x}").repeat(6000));
        let r = w.general()?.post("/v1/tx", body.as_bytes()).await?;
        if r.status != 200 {
            return Err(format!("test payment {n}: answer {}", r.status).into());
        }
        say(format!("test payment {n} answered in {:.1} s", at.elapsed().as_secs_f32()));
    }
    w.stop().await;
    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let different: HashSet<_> = seen.iter().collect();
    if different.len() != seen.len() {
        return Err("two requests came by the same circuit".into());
    }
    say(format!("{} requests, all on different circuits", seen.len()));
    Ok(())
}

async fn tor(to: Option<Target>) -> Result<(), Bad> {
    use bhram_privnet::tor::Tor;
    let since = Instant::now();
    // Kept, so that a second run starts faster and spares Tor's servers.
    let dir = std::env::temp_dir().join("bhram-route-check");
    let c = Arc::new(Tor::open(&dir.join("wallet"))?);
    if let Some(to) = to {
        return wallet(c, to, None, since).await;
    }
    let node = Tor::open(&dir.join("node"))?;
    let (to, door) = node.host(80).await?;
    println!("[tor {:>4} s] test node at {to}, waiting until Tor knows it", since.elapsed().as_secs());
    let up = door.reachable();
    let seen = host(door);
    if tokio::time::timeout(Duration::from_secs(120), up).await.is_err() {
        println!("[tor {:>4} s] not everywhere yet; trying all the same", since.elapsed().as_secs());
    }
    wallet(c, to, Some(seen), since).await
}

async fn nym(to: Option<Target>) -> Result<(), Bad> {
    use bhram_privnet::nym::{open_door, Nym};
    let since = Instant::now();
    let c = Arc::new(Nym::default());
    if let Some(to) = to {
        return wallet(c, to, None, since).await;
    }
    let dir = std::env::temp_dir().join("bhram-route-check").join("nym-node");
    let (first, door) = open_door(&dir).await?;
    println!("[nym {:>4} s] test node at {first}", since.elapsed().as_secs());
    // A node that starts again must be found at the same address. Only a
    // real gateway can show that.
    drop(door);
    let (to, door) = open_door(&dir).await?;
    if to != first {
        return Err("the node's Nym address changed when it started again".into());
    }
    println!("[nym {:>4} s] started again, same address", since.elapsed().as_secs());
    wallet(c, to, Some(host(door)), since).await
}

/// A blocked network often answers nothing at all.
async fn in_time(work: impl std::future::Future<Output = Result<(), Bad>>) -> Result<(), Bad> {
    let most = Duration::from_secs(600);
    tokio::time::timeout(most, work).await.unwrap_or_else(|_| Err("not done within 10 minutes; the network may be blocked here".into()))
}

pub async fn run(ask: Option<&str>) -> ExitCode {
    let to = match ask {
        None | Some("tor" | "nym") => None,
        Some(a) => match a.parse::<Target>() {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        },
    };
    let want = |r: Route| match (&to, ask) {
        (Some(t), _) => t.route() == r,
        (None, Some(a)) => a == r.to_string(),
        (None, None) => true,
    };
    let mut results: Vec<(Route, Result<(), Bad>)> = vec![];
    if want(Route::Tor) {
        results.push((Route::Tor, in_time(tor(to.clone())).await));
    }
    if want(Route::Nym) {
        results.push((Route::Nym, in_time(nym(to.clone())).await));
    }
    println!();
    let mut good = true;
    for (route, r) in &results {
        match r {
            Ok(()) => println!("{route}: WORKS"),
            Err(e) => {
                good = false;
                println!("{route}: FAILED: {e}");
            }
        }
    }
    if good { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
