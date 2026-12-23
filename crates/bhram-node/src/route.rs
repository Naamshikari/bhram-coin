//! Payments that leave through Tor or Nym, and visitors who come that way.
//!
//! The networks themselves are in `bhram-route`, a program of its own that
//! must lie beside this one. This side decides what may leave how:
//! * With a private way chosen, a payment handed to this node goes there
//!   and nowhere else. If that way is down, the payment waits.
//! * With the normal way chosen again, a payment that was once given to
//!   Tor or Nym still does not go out the normal way, unless the person
//!   said so (`open_waiting`).
use crate::client::Client;
use bhram_rpc::door::Key;
use crate::config::{Config, Way};
use crate::shared::Shared;
use bhram_core::TxHash;
use sha3::{Digest, Sha3_256};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Folder of `bhram-route` in this node's folder.
pub const FOLDER: &str = "route";
/// Payments on their way at the same time.
const MAX_AT_ONCE: usize = 8;
const AGAIN: Duration = Duration::from_secs(60);
/// Longer than `bhram-route` itself waits.
const PATIENCE: Duration = Duration::from_secs(100);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a payment handed to this node leaves it.
pub enum Out {
    /// To peers, quietly at first; never one of these, by the name that
    /// `bhram-route` gave it.
    Normal { not: HashSet<String> },
    Private(Arc<Sender>),
}
impl Out {
    pub fn keeps_back(&self, raw: &[u8]) -> bool {
        match self {
            Out::Normal { not } => {
                !not.is_empty() && not.contains(&hex::encode(Sha3_256::digest(hex::encode(raw))))
            }
            Out::Private(_) => false,
        }
    }
}

/// The payments once given to Tor or Nym. A list that cannot be read
/// stops the node: without it one of them could get out.
fn given(dir: &Path) -> Result<HashSet<String>, String> {
    let at = dir.join(FOLDER).join("sent.json");
    let why = |e: String| format!("{}: {e}", at.display());
    match std::fs::read(&at) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashSet::new()),
        Err(e) => Err(why(e.to_string())),
        Ok(b) => {
            let l: Vec<(String, Way)> = serde_json::from_slice(&b).map_err(|e| why(e.to_string()))?;
            Ok(l.into_iter().map(|(h, _)| h).collect())
        }
    }
}

#[derive(Default)]
struct Line {
    /// Where `bhram-route` answers, while it runs.
    at: Mutex<Option<(SocketAddr, Key)>>,
    child: Mutex<Option<Child>>,
    stop: Mutex<bool>,
    bell: Condvar,
}
/// Runs `bhram-route` for as long as the node does.
pub struct Route {
    line: Arc<Line>,
    keeper: Option<std::thread::JoinHandle<()>>,
}

/// The program beside this one, never one from the search path.
fn program() -> Result<PathBuf, String> {
    let here = std::env::current_exe().map_err(|e| e.to_string())?;
    let p = here.with_file_name(if cfg!(windows) { "bhram-route.exe" } else { "bhram-route" });
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("Tor and Nym need the program {}, and it is missing", p.display()))
    }
}

/// Prepare what the settings ask for. `visitors` is where this node's
/// public API answers on this computer.
pub fn start(dir: &Path, cfg: &Config, visitors: Option<SocketAddr>) -> Result<(Out, Option<Route>), String> {
    let r = &cfg.route;
    let private = r.way != Way::Normal;
    if !private && r.open_waiting {
        match std::fs::remove_file(dir.join(FOLDER).join("sent.json")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("the list of private payments: {e}")),
            _ => {}
        }
    }
    let not = given(dir)?;
    if !private && visitors.is_none() {
        return Ok((Out::Normal { not }, None));
    }
    let program = program()?;
    let folder = dir.join(FOLDER);
    crate::keys::private_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut c = serde_json::Map::new();
    if private {
        c.insert("ask".into(), serde_json::json!({ "way": r.way, "nodes": r.ask, "api": "127.0.0.1:0" }));
    }
    if let Some(to) = visitors {
        c.insert("visitors".into(), serde_json::json!({ "ways": r.visitors, "to": to }));
    }
    let text = serde_json::to_vec_pretty(&c).map_err(|e| e.to_string())?;
    bhram_net::write_atomic(&folder.join("config.json"), &text).map_err(|e| format!("{}: {e}", folder.display()))?;
    let line = Arc::new(Line::default());
    let l = line.clone();
    let keeper = std::thread::Builder::new()
        .name("route".into())
        .spawn(move || l.keep(&program, &folder))
        .map_err(|e| e.to_string())?;
    let out = if private {
        Out::Private(Arc::new(Sender { line: line.clone(), waiting: Mutex::default(), busy: Mutex::default() }))
    } else {
        Out::Normal { not }
    };
    Ok((out, Some(Route { line, keeper: Some(keeper) })))
}

impl Line {
    fn keep(&self, program: &Path, folder: &Path) {
        let mut pause = Duration::from_secs(1);
        loop {
            let since = Instant::now();
            match self.run(program, folder) {
                Ok(()) => {}
                Err(e) => tracing::error!(error = %e, "cannot start bhram-route"),
            }
            *lock(&self.at) = None;
            if since.elapsed() > Duration::from_secs(120) {
                pause = Duration::from_secs(1);
            }
            let stop = lock(&self.stop);
            let (stop, _) = self.bell.wait_timeout_while(stop, pause, |s| !*s).unwrap_or_else(PoisonError::into_inner);
            if *stop {
                return;
            }
            tracing::warn!("bhram-route ended; private payments wait while it starts again");
            pause = pause.saturating_mul(2).min(Duration::from_secs(60));
        }
    }
    /// Returns when the program has ended.
    fn run(&self, program: &Path, folder: &Path) -> std::io::Result<()> {
        let mut c = Command::new(program);
        // It ends when its input closes, also if this node is killed.
        c.args(["run", "--dir"]).arg(folder).args(["--stop-with-stdin", "--key-stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let key;
        let out = {
            let stop = lock(&self.stop);
            if *stop {
                return Ok(());
            }
            let mut child = c.spawn()?;
            let mut b = [0u8; 32];
            bhram_random::fill(&mut b).map_err(|e| std::io::Error::other(e.to_string()))?;
            key = Key::new(b);
            if let Some(i) = child.stdin.as_mut() {
                use std::io::Write;
                writeln!(i, "{}", key.to_line()).and_then(|()| i.flush())?;
            }
            let out = child.stdout.take();
            *lock(&self.child) = Some(child);
            out
        };
        #[derive(serde::Deserialize)]
        struct Said {
            api: SocketAddr,
        }
        for l in BufReader::new(out.ok_or(std::io::ErrorKind::BrokenPipe)?).lines() {
            let Ok(l) = l else { break };
            if let Ok(s) = serde_json::from_str::<Said>(&l) {
                *lock(&self.at) = Some((s.api, key.clone()));
            }
        }
        if let Some(mut c) = lock(&self.child).take() {
            drop(c.stdin.take());
            let _ = c.kill();
            let _ = c.wait();
        }
        Ok(())
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        *lock(&self.line.stop) = true;
        self.line.bell.notify_all();
        // Closing its input ends the program, and that ends the keeper.
        if let Some(c) = lock(&self.line.child).as_mut() {
            drop(c.stdin.take());
        }
        if let Some(t) = self.keeper.take() {
            let _ = t.join();
        }
    }
}

struct Waiting {
    raw: Vec<u8>,
    tried: Option<Instant>,
}
/// Hands payments to `bhram-route` until the network has them.
pub struct Sender {
    line: Arc<Line>,
    waiting: Mutex<HashMap<TxHash, Waiting>>,
    busy: Mutex<HashSet<TxHash>>,
}
impl Sender {
    pub fn send(self: &Arc<Self>, shared: &Arc<Shared>, hash: TxHash, raw: &[u8]) {
        lock(&self.waiting).entry(hash).or_insert_with(|| Waiting { raw: raw.to_vec(), tried: None });
        self.go_on(shared);
    }
    /// Call it now and then. Those the network knows need nothing more.
    pub fn go_on(self: &Arc<Self>, shared: &Arc<Shared>) {
        let Some((at, key)) = lock(&self.line.at).clone() else { return };
        let quiet: HashSet<TxHash> = shared.pool().all().iter().filter(|e| e.quiet).map(|e| e.hash).collect();
        let mut busy = lock(&self.busy);
        let mut waiting = lock(&self.waiting);
        waiting.retain(|h, _| quiet.contains(h));
        for (hash, w) in waiting.iter_mut() {
            if busy.len() >= MAX_AT_ONCE {
                return;
            }
            if w.tried.is_some_and(|t| t.elapsed() < AGAIN) || !busy.insert(*hash) {
                continue;
            }
            w.tried = Some(Instant::now());
            let (me, shared, hash, raw, key) = (self.clone(), shared.clone(), *hash, w.raw.clone(), key.clone());
            let made = std::thread::Builder::new().name("private payment".into()).spawn(move || {
                let body = format!("{{\"raw\":\"{}\"}}", hex::encode(raw));
                match (Client { at, patience: PATIENCE, key: Some(key) }).post::<bhram_rpc::Submitted>("/v1/tx", &body) {
                    Ok(s) if s.state == bhram_rpc::TxState::Refused => {
                        tracing::warn!(why = s.reason.unwrap_or_default(), "the other node refused a private payment");
                    }
                    Ok(_) => shared.feed.handed(hash, 1, true),
                    Err(e) => tracing::warn!(error = %e, "a private payment waits"),
                }
                lock(&me.busy).remove(&hash);
            });
            if made.is_err() {
                busy.remove(&hash);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(open_waiting: bool) -> Config {
        let mut c = Config::default();
        c.route.open_waiting = open_waiting;
        c
    }
    #[test]
    fn what_was_once_private_stays_off_the_normal_way() {
        let d = tempfile::tempdir().unwrap();
        let (out, route) = start(d.path(), &normal(false), None).unwrap();
        assert!(route.is_none() && !out.keeps_back(b"\xabsecret"));
        std::fs::create_dir(d.path().join(FOLDER)).unwrap();
        let list = d.path().join(FOLDER).join("sent.json");
        // Written by `bhram-route`: SHA3-256 of "ab736563726574".
        std::fs::write(&list, r#"[["2f8f2668ebdeb164505b29a74354af2641731d30519ac2b4faae6ef550b85c09","tor"]]"#).unwrap();
        let (out, _) = start(d.path(), &normal(false), None).unwrap();
        assert!(out.keeps_back(b"\xabsecret") && !out.keeps_back(b"another"));
        // The person agreed.
        let (out, _) = start(d.path(), &normal(true), None).unwrap();
        assert!(!out.keeps_back(b"\xabsecret") && !list.exists());
        // A list that cannot be read is not an empty list.
        std::fs::write(&list, "[[\"").unwrap();
        assert!(start(d.path(), &normal(false), None).is_err());
    }
    #[test]
    fn without_the_program_a_private_way_does_not_start() {
        // It is not beside the test program.
        let d = tempfile::tempdir().unwrap();
        let mut c = Config::default();
        c.route.way = Way::Tor;
        assert!(start(d.path(), &c, None).err().is_some_and(|e| e.contains("bhram-route")));
    }
}
