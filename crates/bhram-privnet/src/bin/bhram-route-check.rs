//! Try the private routes on the real networks: a small node and a wallet
//! in one program, meeting only through Tor or Nym.
//!
//!     cargo run --release -p bhram-privnet --features host,tor,nym --bin bhram-route-check
//!
//! `tor` or `nym` after `--` tries one route. A node address after `--`
//! asks that node for its status instead of a node made here.
use axum::extract::{ConnectInfo, Request};
use bhram_privnet::host::{serve, Door, HostLimits};
use bhram_privnet::{Carrier, Consent, Limits, Outcome, Privnet, Route, State, Target};
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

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
    let w = Privnet::open(None, vec![to], vec![c], Limits::default())?;
    w.switch(route, Consent::No).await?;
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
    let r = w.general()?.get("/v1/status").await?;
    say(format!("status {} in {:.1} s", r.status, at.elapsed().as_secs_f32()));
    let Some(seen) = seen else {
        w.stop().await;
        return if r.status == 200 { Ok(()) } else { Err("the node did not answer 200".into()) };
    };
    for n in 1..=2u8 {
        let at = Instant::now();
        match w.pay(&[n; 6000]).await {
            Outcome::Answered(r) if r.status == 200 => {}
            other => return Err(format!("test payment {n}: {other:?}").into()),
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

#[cfg(feature = "tor")]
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
    tokio::time::timeout(std::time::Duration::from_secs(300), up)
        .await
        .map_err(|_| "the onion address was not published within 300 s")?;
    wallet(c, to, Some(seen), since).await
}

#[cfg(feature = "nym")]
async fn nym(to: Option<Target>) -> Result<(), Bad> {
    use bhram_privnet::nym::{open_door, Nym};
    let since = Instant::now();
    let c = Arc::new(Nym::default());
    if let Some(to) = to {
        return wallet(c, to, None, since).await;
    }
    let dir = std::env::temp_dir().join("bhram-route-check").join("nym-node");
    let (to, door) = open_door(&dir).await?;
    println!("[nym {:>4} s] test node at {to}", since.elapsed().as_secs());
    wallet(c, to, Some(host(door)), since).await
}

#[tokio::main]
async fn main() -> ExitCode {
    let ask = std::env::args().nth(1);
    let to = match ask.as_deref() {
        None | Some("tor" | "nym") => None,
        Some(a) => match a.parse::<Target>() {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        },
    };
    let want = |r: Route| match (&to, ask.as_deref()) {
        (Some(t), _) => t.route() == r,
        (None, Some(a)) => a == r.to_string(),
        (None, None) => true,
    };
    let mut results: Vec<(Route, Result<(), Bad>)> = vec![];
    #[cfg(feature = "tor")]
    if want(Route::Tor) {
        results.push((Route::Tor, tor(to.clone()).await));
    }
    #[cfg(feature = "nym")]
    if want(Route::Nym) {
        results.push((Route::Nym, nym(to.clone()).await));
    }
    if results.is_empty() {
        eprintln!("nothing was tried: build with --features host,tor,nym");
        return ExitCode::from(2);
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
