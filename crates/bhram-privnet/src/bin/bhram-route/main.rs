//! `bhram-route`: BHRAM's connection through Tor or Nym. A program of its
//! own beside `bhram`, started by it and by the desktop app, or by hand.
//!
//!     bhram-route run --dir FOLDER [--stop-with-stdin [--key-stdin]]
//!     bhram-route check [tor | nym | ADDRESS]
//!
//! `run` reads `FOLDER/config.json`. It never connects to a node in any
//! other way than the one chosen there.
mod check;

use bhram_privnet::door::Key;
use bhram_privnet::front::{onward, router};
use bhram_privnet::host::{keep_serving, HostLimits};
use bhram_privnet::{Carrier, Fault, Limits, Privnet, Route, Target};
use serde::Deserialize;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

type Res<T = ()> = Result<T, String>;

const HELP: &str = "use: bhram-route run --dir FOLDER [--stop-with-stdin [--key-stdin]]\n     \
                    bhram-route check [tor | nym | ADDRESS]";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    /// For this computer's own payments and questions.
    ask: Option<Ask>,
    /// For those who come to this computer's node.
    visitors: Option<Visitors>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    way: Route,
    nodes: Vec<String>,
    /// Where the wallet or the node on this computer finds this program.
    api: SocketAddr,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visitors {
    ways: Vec<Route>,
    /// The node's public API on this computer.
    to: SocketAddr,
}

fn read(dir: &Path) -> Res<Config> {
    let at = dir.join("config.json");
    let why = |e: String| format!("{}: {e}", at.display());
    let b = std::fs::read(&at).map_err(|e| why(e.to_string()))?;
    let c: Config = serde_json::from_slice(&b).map_err(|e| why(e.to_string()))?;
    let near = [c.ask.as_ref().map(|a| a.api), c.visitors.as_ref().map(|v| v.to)];
    if near.iter().flatten().any(|a| !a.ip().is_loopback()) {
        return Err(why("only addresses of this computer are possible here".into()));
    }
    if c.ask.is_none() && c.visitors.is_none() {
        return Err(why("nothing to do".into()));
    }
    Ok(c)
}

fn tor(dir: &Path) -> Res<bhram_privnet::tor::Tor> {
    // Tests only: a file with a Tor network of our own.
    #[cfg(feature = "own-network")]
    if let Some(f) = std::env::var_os("BHRAM_TEST_TOR_NETWORK") {
        let n = std::fs::read(f).map_err(|e| e.to_string())?;
        let n = serde_json::from_slice(&n).map_err(|e| e.to_string())?;
        return bhram_privnet::tor::Tor::on_network(dir, &n);
    }
    bhram_privnet::tor::Tor::open(dir)
}
fn carrier(way: Route, dir: &Path) -> Res<Arc<dyn Carrier>> {
    match way {
        Route::Tor => Ok(Arc::new(tor(&dir.join("tor"))?)),
        Route::Nym => Ok(Arc::new(bhram_privnet::nym::Nym::default())),
    }
}

/// One line for the program that started this one.
fn tell(what: serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{what}").and_then(|()| out.flush());
}

async fn run(dir: PathBuf, key: Option<Key>) -> Res {
    let c = read(&dir)?;
    let mut work = tokio::task::JoinSet::new();
    if let Some(a) = &c.ask {
        let nodes: Vec<Target> = a.nodes.iter().map(|n| n.parse()).collect::<Result<_, _>>().map_err(|e| format!("{e}"))?;
        let net = Privnet::open(Some(dir.join("sent.json")), nodes, carrier(a.way, &dir)?, Limits::default())
            .map_err(|e| e.to_string())?;
        let door = tokio::net::TcpListener::bind(a.api).await.map_err(|e| format!("cannot use {}: {e}", a.api))?;
        tell(serde_json::json!({ "api": door.local_addr().map_err(|e| e.to_string())? }));
        let app = router(net.clone(), key);
        work.spawn(async move { net.keep().await });
        work.spawn(async move {
            if let Err(e) = axum::serve(door, app).await {
                tracing::error!(error = %e, "the local API stopped");
            }
        });
    }
    if let Some(v) = &c.visitors {
        for way in v.ways.iter().copied() {
            let app = onward(v.to);
            let file = dir.join(format!("{way}-address"));
            let _ = std::fs::remove_file(&file);
            let said = move |r: Result<Target, Fault>| match r {
                Ok(to) => {
                    tracing::info!(%way, address = %to, "open for visitors");
                    if let Err(e) = bhram_privnet::write_private(&file, to.to_string().as_bytes()) {
                        tracing::warn!(error = %e, "the address could not be written down");
                    }
                }
                Err(e) => tracing::warn!(%way, error = %e, "not open for visitors, trying again"),
            };
            match way {
                Route::Tor => {
                    // Not the folder of the wallet's side: the two must not
                    // share entry relays, or one could be known by the other.
                    let tor = Arc::new(tor(&dir.join("tor-visitors"))?);
                    let open = move || {
                        let tor = tor.clone();
                        async move { tor.host(80).await }
                    };
                    work.spawn(keep_serving(open, app, HostLimits::default(), said));
                }
                Route::Nym => {
                    let keys = dir.join("nym-visitors");
                    let open = move || {
                        let keys = keys.clone();
                        async move { bhram_privnet::nym::open_door(&keys).await }
                    };
                    work.spawn(keep_serving(open, app, HostLimits::default(), said));
                }
            }
        }
    }
    match work.join_next().await {
        // None of them ends by itself.
        Some(r) => Err(r.err().map_or("a part of this program stopped".into(), |e| e.to_string())),
        None => Err("nothing to do".into()),
    }
}

/// Resolves when standard input is closed: the program that started this
/// one is gone.
async fn stdin_closed() {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = tx.send(());
    });
    let _ = rx.await;
}
async fn asked_to_stop(stdin: bool) {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let closed = async {
        if stdin { stdin_closed().await } else { std::future::pending().await }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => drop(s.recv().await),
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { () = ctrl_c => {}, () = closed => {}, () = term => {} }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("bhram-route: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (dir, stdin, keyed) = match args.as_slice() {
        ["check"] => return rt.block_on(check::run(None)),
        ["check", what] => return rt.block_on(check::run(Some(what))),
        ["run", "--dir", dir] => (PathBuf::from(dir), false, false),
        ["run", "--dir", dir, "--stop-with-stdin"] => (PathBuf::from(dir), true, false),
        ["run", "--dir", dir, "--stop-with-stdin", "--key-stdin"] => (PathBuf::from(dir), true, true),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    let filter = std::env::var("BHRAM_LOG").unwrap_or_else(|_| "error,bhram_route=info,bhram_privnet=info".into());
    let filter = tracing_subscriber::EnvFilter::try_new(filter).unwrap_or_else(|_| "error".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
    let key = if keyed {
        let mut l = String::new();
        let k = std::io::stdin().read_line(&mut l).ok().and_then(|_| Key::from_line(&l));
        if k.is_none() {
            eprintln!("bhram-route: the key on standard input is not 64 hexadecimal digits");
            return ExitCode::FAILURE;
        }
        k
    } else {
        None
    };
    let r = rt.block_on(async {
        tokio::select! { r = run(dir, key) => r, () = asked_to_stop(stdin) => Ok(()) }
    });
    // Nothing here has to be finished; a half-open circuit simply ends.
    rt.shutdown_timeout(std::time::Duration::from_secs(3));
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bhram-route: {e}");
            ExitCode::FAILURE
        }
    }
}
