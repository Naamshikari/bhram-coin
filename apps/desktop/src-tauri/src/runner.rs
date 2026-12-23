//! The node program that ships with the app, run as a child process.
use crate::settings::Settings;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long a node may take to finish writing before it is stopped hard.
/// It is asked by closing its input, and on Unix by a signal as well.
const PATIENCE: Duration = Duration::from_secs(15);
/// Restart delays after unexpected exits.
const BACKOFF: [u64; 5] = [1, 3, 10, 30, 60];

pub struct Runner {
    program: PathBuf,
    dir: PathBuf,
    /// The port that was wanted, and the one in use.
    want: u16,
    port: u16,
    child: Option<Child>,
    fails: usize,
    /// Not before this moment, after an unexpected exit.
    not_before: Option<Instant>,
    last_words: Option<String>,
}

/// Windows would otherwise flash a black window.
pub fn no_console(_c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _c.creation_flags(0x0800_0000);
    }
}

/// The node beside this program. Never one from the search path: another
/// program of the same name must not be started in its place.
pub fn program() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    let name = if cfg!(windows) { "bhram.exe" } else { "bhram" };
    let p = here.parent()?.join(name);
    p.is_file().then_some(p)
}
/// The program for Tor and Nym, beside the node's.
fn route_program(node: &Path) -> Option<PathBuf> {
    let p = node.with_file_name(if cfg!(windows) { "bhram-route.exe" } else { "bhram-route" });
    p.is_file().then_some(p)
}

impl Runner {
    pub fn new(program: PathBuf, dir: PathBuf, port: u16) -> Runner {
        Runner { program, dir, want: port, port, child: None, fails: 0, not_before: None, last_words: None }
    }

    /// This copy can reach Tor and Nym.
    pub fn has_route(&self) -> bool {
        route_program(&self.program).is_some()
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn start(&mut self, s: &Settings) -> Result<(), String> {
        if self.alive() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("The node's folder could not be made: {e}"))?;
        self.port = crate::link::api_port(self.want);
        // With Tor or Nym the node itself stays off: it would show this
        // computer's address to its peers.
        let (program, args) = if s.hidden() {
            let p = route_program(&self.program).ok_or("The program for Tor and Nym is missing from this installation. Install BHRAM again.")?;
            (p, crate::link::prepare_route(&self.dir, s, self.port)?)
        } else {
            crate::link::prepare(&self.program, &self.dir, s, self.port)?;
            (self.program.clone(), crate::link::run_args(&self.dir))
        };
        let log = self.dir.join("node.log");
        rotate(&log);
        let out = std::fs::OpenOptions::new().create(true).append(true).open(&log).map_err(|e| e.to_string())?;
        let mut c = Command::new(program);
        c.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(out.try_clone().map_err(|e| e.to_string())?))
            .stderr(Stdio::from(out));
        no_console(&mut c);
        self.child = Some(c.spawn().map_err(|e| format!("The node could not be started: {e}"))?);
        Ok(())
    }

    /// Give the node this wallet's voting key and start it again.
    pub fn vote(&mut self, seed: &str, owner: &str, s: &Settings) -> Result<(), String> {
        self.stop();
        self.retry();
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("The node's folder could not be made: {e}"))?;
        let given = crate::link::prepare(&self.program, &self.dir, s, self.port)
            .and_then(|()| crate::link::import_key(&self.program, &self.dir, seed, owner));
        // With or without the key, the wallet needs its node back.
        let started = self.start(s);
        given.and(started)
    }

    /// Make a new network with this wallet as its first validator and
    /// return its first block. The node starts once that block is in place.
    pub fn found(&mut self, seed: &str, owner: &str, s: &Settings) -> Result<Vec<u8>, String> {
        self.stop();
        self.retry();
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("The node's folder could not be made: {e}"))?;
        crate::link::prepare(&self.program, &self.dir, s, self.port)?;
        crate::link::import_key(&self.program, &self.dir, seed, owner)?;
        crate::link::found(&self.program, &self.dir, owner)
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.as_mut().map(Child::try_wait), Some(Ok(None)))
    }

    /// Call regularly. Starts a node that is wanted and gone, waiting
    /// longer each time it fails, and says why it stopped.
    pub fn keep(&mut self, s: &Settings) -> Result<(), String> {
        if self.alive() {
            if self.fails > 0 && self.not_before.is_none_or(|t| t.elapsed() > Duration::from_secs(120)) {
                self.fails = 0;
                self.last_words = None;
            }
            return Ok(());
        }
        if self.child.take().is_some() {
            let wait = BACKOFF.get(self.fails).or(BACKOFF.last()).copied().unwrap_or(60);
            self.fails = self.fails.saturating_add(1);
            self.not_before = Some(Instant::now() + Duration::from_secs(wait));
            self.last_words = last_line(&self.dir.join("node.log"));
        }
        if self.not_before.is_some_and(|t| Instant::now() < t) {
            // One quick restart is not worth a message.
            return if self.fails < 2 { Ok(()) } else { Err(self.reason()) };
        }
        self.start(s)
    }

    fn reason(&self) -> String {
        match &self.last_words {
            Some(w) => format!("The node keeps stopping. Its last message was: {w}"),
            None => "The node keeps stopping and did not say why.".into(),
        }
    }

    /// The person asked: forget the waiting time.
    pub fn retry(&mut self) {
        self.fails = 0;
        self.not_before = None;
    }

    /// Ask the node to finish, wait, and only then stop it hard. It is
    /// safe either way: the node's storage survives a power cut.
    pub fn stop(&mut self) {
        let Some(mut c) = self.child.take() else { return };
        // The node ends by itself when this closes, also if the app dies.
        if let Some(mut i) = c.stdin.take() {
            let _ = i.flush();
        }
        #[cfg(unix)]
        if let Some(pid) = i32::try_from(c.id()).ok().and_then(rustix::process::Pid::from_raw) {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if !matches!(c.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = c.kill();
        let _ = c.wait();
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Keep one older log. A full disk is the user's, not ours to fill.
fn rotate(log: &Path) {
    if std::fs::metadata(log).is_ok_and(|m| m.len() > 5_000_000) {
        let _ = std::fs::rename(log, log.with_extension("log.old"));
    }
}

/// Last non-empty line, read as bytes: a log can be cut anywhere, also in
/// the middle of a character.
fn last_line(log: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(log).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(4096))).ok()?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    let text = String::from_utf8_lossy(&b);
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().filter(|c| !c.is_control()).take(200).collect())
}

/// Bytes used by a folder. Links are not followed.
pub fn disk_use(dir: &Path) -> u64 {
    let Ok(list) = std::fs::read_dir(dir) else { return 0 };
    list.flatten().fold(0u64, |n, e| {
        let size = match e.metadata() {
            Ok(m) if m.is_dir() => disk_use(&e.path()),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        };
        n.saturating_add(size)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, body: &str) -> PathBuf {
        let p = dir.join("node.sh");
        std::fs::write(&p, format!("#!/bin/sh\n[ $1 = init ] && {{ touch \"$3/keys.json\"; exit 0; }}\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    fn runner(dir: &Path, body: &str) -> Runner {
        Runner::new(script(dir, body), dir.join("node"), 1)
    }

    #[test]
    fn stops_politely_and_leaves_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let done = d.path().join("done");
        // Ends when its input closes, as after a crash of the app.
        let ready = d.path().join("ready");
        let mut r = runner(d.path(), &format!("trap '' TERM\n: > {}\ncat >/dev/null\necho bye > {}", ready.display(), done.display()));
        r.start(&Settings::default()).unwrap();
        // On a busy computer the script may need a while to get that far.
        let began = Instant::now();
        while !ready.exists() && began.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(r.alive());
        let began = Instant::now();
        r.stop();
        assert!(done.exists() && began.elapsed() < PATIENCE && !r.alive());
    }

    #[test]
    fn with_tor_only_the_program_for_it_runs() {
        let d = tempfile::tempdir().unwrap();
        let ran = d.path().join("ran");
        let mut r = runner(d.path(), &format!("echo node >> {}", ran.display()));
        let s = Settings { route: crate::settings::Route::Tor, remote: format!("{}.onion", "b".repeat(56)), ..Default::default() };
        // Not there: an error, and not the node instead.
        assert!(!r.has_route());
        assert!(r.start(&s).unwrap_err().contains("missing"));
        let p = d.path().join("bhram-route");
        std::fs::write(&p, format!("#!/bin/sh\necho \"$1 $4\" >> {}\ncat >/dev/null\n", ran.display())).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        r.start(&s).unwrap();
        let began = Instant::now();
        while std::fs::read_to_string(&ran).unwrap_or_default().is_empty() && began.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(r.keep(&s).is_ok() && r.alive());
        r.stop();
        assert_eq!(std::fs::read_to_string(&ran).unwrap(), "run --stop-with-stdin\n");
        let c = std::fs::read_to_string(d.path().join("node/route/config.json")).unwrap();
        assert!(c.contains(&s.remote) && c.contains("\"way\":\"tor\"") && c.contains("127.0.0.1:"), "{c}");
        // No keys were made and no node was set up for it.
        assert!(!d.path().join("node/keys.json").exists() && !d.path().join("node/config.toml").exists());
    }

    #[test]
    fn a_node_that_keeps_stopping_is_reported_with_its_last_words() {
        let d = tempfile::tempdir().unwrap();
        let mut r = runner(d.path(), "printf 'gr\\303\\266\\303\\237e \\303' ; exit 3");
        let s = Settings::default();
        r.start(&s).unwrap();
        let mut said = None;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(50));
            if let Err(e) = r.keep(&s) { said = Some(e); break; }
        }
        let said = said.expect("reported");
        assert!(said.contains("größe"), "{said}");
        r.retry();
        assert!(r.keep(&s).is_ok());
    }

    #[test]
    fn the_voting_key_travels_through_the_pipe_only() {
        let d = tempfile::tempdir().unwrap();
        let (seen, args) = (d.path().join("seen"), d.path().join("args"));
        let mut r = runner(d.path(), &format!(
            "if [ $1 = keys ]; then echo \"$@\" > {}; env >> {}; cat > {}; exit 0; fi\ncat >/dev/null",
            args.display(), args.display(), seen.display()));
        let seed = "ab".repeat(32);
        r.vote(&seed, "bhr1me", &Settings::default()).unwrap();
        assert!(r.alive());
        r.stop();
        assert_eq!(std::fs::read_to_string(&seen).unwrap().trim(), seed);
        assert!(!std::fs::read_to_string(&args).unwrap().contains(&seed));
        assert_eq!(crate::link::votes_for(&d.path().join("node")).as_deref(), Some("bhr1me"));
        for f in std::fs::read_dir(d.path().join("node")).unwrap().flatten() {
            assert!(!String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).contains(&seed));
        }
    }

    #[test]
    fn a_refused_voting_key_is_not_called_ready() {
        let d = tempfile::tempdir().unwrap();
        let mut r = runner(d.path(), "[ $1 = keys ] && { echo 'has another key' >&2; exit 1; }\ncat >/dev/null");
        let e = r.vote("00", "bhr1me", &Settings::default()).unwrap_err();
        assert!(e.contains("has another key"), "{e}");
        assert!(r.alive(), "the wallet still has its node");
        assert_eq!(crate::link::votes_for(&d.path().join("node")), None);
    }

    #[test]
    fn counts_the_disk_use() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("a")).unwrap();
        std::fs::write(d.path().join("a/b"), [0; 100]).unwrap();
        std::fs::write(d.path().join("c"), [0; 23]).unwrap();
        assert_eq!(disk_use(d.path()), 123);
    }
}
