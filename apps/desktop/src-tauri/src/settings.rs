//! What the person chose, in one small file.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    #[default]
    Direct,
    Tor,
    Nym,
    Proxy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub start_at_login: bool,
    pub route: Route,
    pub proxy: String,
    /// The node to ask when the route is not direct: its onion or Nym
    /// address, or for a proxy its web address.
    pub remote: String,
    /// Back on the normal route: also send those payments openly that were
    /// given to Tor or Nym and are not final yet.
    pub open_waiting: bool,
    /// The ways, Tor or Nym, by which others may ask this node.
    pub visitors: Vec<Route>,
    pub peers: Vec<String>,
    pub zoom: u16,
    pub lock_after_minutes: u16,
    /// "Help run the network".
    pub helping: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_at_login: false,
            route: Route::Direct,
            proxy: String::new(),
            remote: String::new(),
            open_waiting: false,
            visitors: Vec::new(),
            peers: Vec::new(),
            zoom: 100,
            lock_after_minutes: 15,
            helping: false,
        }
    }
}

/// The fields the settings screen may change, one or more at a time.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    pub start_at_login: Option<bool>,
    pub route: Option<Route>,
    pub proxy: Option<String>,
    pub remote: Option<String>,
    pub open_waiting: Option<bool>,
    pub visitors: Option<Vec<Route>>,
    pub peers: Option<Vec<String>>,
    pub zoom: Option<u16>,
    pub lock_after_minutes: Option<u16>,
}

const MAX_PEERS: usize = 32;

/// `name:port`, `1.2.3.4:port` or `[::1]:port`.
pub fn check_host_port(text: &str) -> Result<(), String> {
    let bad = || format!("“{}” is not an address. Write it as name:port, for example 127.0.0.1:1080.", clip(text));
    let (host, port) = text.rsplit_once(':').ok_or_else(bad)?;
    let name_ok = !host.is_empty()
        && host.len() <= 253
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let v6_ok = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok());
    if (name_ok || v6_ok) && port.parse::<u16>().is_ok_and(|p| p > 0) {
        Ok(())
    } else {
        Err(bad())
    }
}

/// `<key>@<host>:<port>`, as another computer shows it.
pub fn check_peer(text: &str) -> Result<(), String> {
    let bad = || "That is not a computer's address. Copy it from the other person's Node page, all of it.".to_string();
    let (id, hosts) = text.split_once('@').unwrap_or((text, ""));
    if !(52..=64).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(bad());
    }
    hosts.split(',').filter(|h| !h.is_empty()).try_for_each(check_host_port).map_err(|_| bad())
}

/// A node inside Tor or Nym. `bhram-route` checks it completely.
fn check_hidden(way: Route, text: &str) -> Result<(), String> {
    let (host, port) = text.split_once(':').unwrap_or((text, "80"));
    let letters = |s: &str, more: &[u8]| s.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    if way == Route::Nym {
        let ok = text.len() <= 200 && letters(text, b".@") && text.split_once('@').is_some_and(|(a, b)| a.contains('.') && b.len() >= 32);
        return if ok { Ok(()) } else { Err("Type the Nym address of a node. It has a point and an @ in it.".into()) };
    }
    let ok = host.strip_suffix(".onion").is_some_and(|k| k.len() == 56 && letters(k, b"")) && port.parse::<u16>().is_ok_and(|p| p > 0);
    if ok { Ok(()) } else { Err("Type the onion address of a node: 56 letters and digits, then .onion.".into()) }
}

/// A public node on the web, or with a Tor of one's own as the proxy an
/// .onion name (Tor encrypts it).
pub fn check_remote(text: &str) -> Result<(), String> {
    let bad = || "Type the web address of a public node, starting with https://.".to_string();
    let (scheme, rest) = text.split_once("://").ok_or_else(bad)?;
    let host = rest.split(':').next().unwrap_or("");
    let port_ok = rest.split_once(':').is_none_or(|(_, p)| p.parse::<u16>().is_ok_and(|p| p > 0));
    let host_ok = host.contains('.')
        && host.len() <= 253
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let scheme_ok = scheme == "https" || (scheme == "http" && host.ends_with(".onion"));
    if host_ok && port_ok && scheme_ok { Ok(()) } else { Err(bad()) }
}

/// Never cuts inside a character.
fn clip(text: &str) -> String {
    text.chars().take(60).collect()
}

impl Settings {
    /// The proxy every connection must use, or None for a direct one.
    pub fn socks(&self) -> Option<&str> {
        match self.route {
            Route::Direct | Route::Tor | Route::Nym => None,
            Route::Proxy => Some(&self.proxy),
        }
    }

    /// This wallet asks somebody else's node, and its own is off.
    pub fn away(&self) -> bool {
        self.route != Route::Direct
    }
    /// Tor or Nym, through the program `bhram-route`.
    pub fn hidden(&self) -> bool {
        matches!(self.route, Route::Tor | Route::Nym)
    }

    pub fn with(&self, c: Change) -> Result<Settings, String> {
        let mut s = self.clone();
        if let Some(v) = c.start_at_login {
            s.start_at_login = v;
        }
        if let Some(v) = c.proxy {
            s.proxy = v.trim().to_string();
        }
        if let Some(v) = c.remote {
            s.remote = v.trim().trim_end_matches('/').to_string();
        }
        if let Some(v) = c.open_waiting {
            s.open_waiting = v;
        }
        if let Some(v) = c.visitors {
            s.visitors = v;
        }
        if let Some(v) = c.route {
            s.route = v;
        }
        if s.hidden() {
            s.remote = s.remote.trim_start_matches("http://").to_string();
        }
        // A yes to that is for the moment it was given in.
        s.open_waiting &= !s.away();
        if let Some(v) = c.peers {
            s.peers = v.iter().map(|p| p.trim().to_string()).collect();
        }
        if let Some(v) = c.zoom {
            s.zoom = v;
        }
        if let Some(v) = c.lock_after_minutes {
            s.lock_after_minutes = v;
        }
        s.check()?;
        Ok(s)
    }

    fn check(&self) -> Result<(), String> {
        if self.route == Route::Proxy {
            check_host_port(&self.proxy)?;
        }
        match self.route {
            Route::Direct => {}
            Route::Proxy => check_remote(&self.remote)?,
            way => check_hidden(way, &self.remote)?,
        }
        if ![&[][..], &[Route::Tor], &[Route::Nym], &[Route::Tor, Route::Nym]].contains(&self.visitors.as_slice()) {
            return Err("Others can reach your node by Tor, by Nym or by both.".into());
        }
        if self.peers.len() > MAX_PEERS {
            return Err(format!("At most {MAX_PEERS} computers can be listed."));
        }
        self.peers.iter().try_for_each(|p| check_peer(p))?;
        if ![100, 125, 150, 200].contains(&self.zoom) || self.lock_after_minutes > 24 * 60 {
            return Err("That value is not possible.".into());
        }
        Ok(())
    }
}

pub struct Store {
    path: PathBuf,
}

/// An unreadable file could have said "through Tor". Connecting directly
/// then would reveal what the person wanted hidden, so the app must hold
/// the network back until they have looked at the setting.
#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    Ok(Settings),
    Damaged,
}

impl Store {
    pub fn new(dir: &Path) -> Store {
        Store { path: dir.join("settings.json") }
    }
    pub fn load(&self) -> Loaded {
        match std::fs::read(&self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::Ok(Settings::default()),
            Err(_) => Loaded::Damaged,
            Ok(b) => match serde_json::from_slice::<Settings>(&b) {
                Ok(s) if s.check().is_ok() => Loaded::Ok(s),
                _ => Loaded::Damaged,
            },
        }
    }
    pub fn save(&self, s: &Settings) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
        write_atomic(&self.path, &text).map_err(|e| format!("Your choice could not be saved: {e}"))
    }
}

/// Afterwards the old or the new content is there, never half of one. Only
/// this person can read it. The name in between is new and random, so no
/// neighbour is overwritten and no link is followed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut b = [0u8; 8];
    bhram_random::fill(&mut b).map_err(std::io::Error::other)?;
    let name: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = dir.join(format!(".bhram-{name}.new"));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let done = o.open(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all())).and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for ok in ["node.example.org:8646", "10.0.0.2:1", "[::1]:8646", "a:65535"] {
            assert!(check_host_port(ok).is_ok(), "{ok}");
        }
        for bad in ["", "a", "a:", "a:0", "a:70000", ":80", "a b:80", "http://a:80", "::1:80", "é:80", "[x]:80", "a:80 --flag"] {
            assert!(check_host_port(bad).is_err(), "{bad}");
        }
        // A long multi-byte text must not cut inside a character.
        assert!(check_host_port(&"é".repeat(300)).is_err());
    }

    #[test]
    fn a_proxy_needs_an_address() {
        let s = Settings::default();
        assert!(s.with(Change { route: Some(Route::Proxy), ..Default::default() }).is_err());
        let p = s
            .with(Change {
                route: Some(Route::Proxy),
                proxy: Some(" 127.0.0.1:1080 ".into()),
                remote: Some("https://node.example.org/".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(p.socks(), Some("127.0.0.1:1080"));
        assert_eq!(s.socks(), None);
        // A web address is no address inside Tor. Hidden routes need a node to ask; there is no silent fallback.
        assert!(p.with(Change { route: Some(Route::Tor), ..Default::default() }).is_err());
        assert!(s.with(Change { route: Some(Route::Tor), ..Default::default() }).is_err());
    }

    #[test]
    fn tor_and_nym_need_an_address_of_their_own_kind() {
        let onion = format!("{}.onion", "b2".repeat(28));
        let nym = format!("{0}.{0}@{0}", "F".repeat(43));
        let go = |route, remote: &str| Settings::default().with(Change { route: Some(route), remote: Some(remote.into()), open_waiting: Some(true), ..Default::default() });
        let s = go(Route::Tor, &format!(" http://{onion}/ ")).unwrap();
        assert_eq!((s.remote.as_str(), s.socks(), s.away(), s.open_waiting), (onion.as_str(), None, true, false));
        assert!(go(Route::Tor, &format!("{onion}:8645")).is_ok() && go(Route::Nym, &nym).is_ok());
        for (way, bad) in [(Route::Tor, nym.as_str()), (Route::Nym, &onion), (Route::Tor, "a.onion"), (Route::Tor, ""), (Route::Nym, "a.b@c"),
            (Route::Tor, &format!("{onion}:0")), (Route::Tor, &format!("{onion}\""))] {
            assert!(go(way, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn public_nodes_and_computers() {
        for ok in ["https://node.example.org", "https://node.example.org:8443", "http://abcdef.onion"] {
            assert!(check_remote(ok).is_ok(), "{ok}");
        }
        for bad in ["", "node.example.org", "http://node.example.org", "https://me:pw@node.example.org", "https://a.b/x",
            "https://", "ftp://a.b", "https://a.b:0"] {
            assert!(check_remote(bad).is_err(), "{bad}");
        }
        let key = "7f".repeat(32);
        for ok in [key.clone(), format!("{key}@203.0.113.5:8644"), format!("{key}@a.example:1,[::1]:2")] {
            assert!(check_peer(&ok).is_ok(), "{ok}");
        }
        for bad in ["a.example:1".to_string(), format!("{key}@a.example"), format!("{key} @a.example:1"), String::new()] {
            assert!(check_peer(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn saves_and_loads_and_holds_back_when_damaged() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(&d.path().join("x"));
        assert_eq!(store.load(), Loaded::Ok(Settings::default()));
        let s = Settings { route: Route::Tor, remote: format!("{}.onion", "b".repeat(56)), helping: true, ..Default::default() };
        store.save(&s).unwrap();
        assert_eq!(store.load(), Loaded::Ok(s));
        std::fs::write(d.path().join("x/settings.json"), "{\"route\":\"tor\"").unwrap();
        assert_eq!(store.load(), Loaded::Damaged);
        std::fs::write(d.path().join("x/settings.json"), "{\"route\":\"proxy\",\"proxy\":\"nonsense\"}").unwrap();
        assert_eq!(store.load(), Loaded::Damaged);
    }

    #[test]
    fn unknown_changes_are_refused() {
        assert!(serde_json::from_str::<Change>("{\"helping\":true}").is_err());
        let visit = |v: Vec<Route>| Settings::default().with(Change { visitors: Some(v), ..Default::default() });
        assert_eq!(visit(vec![Route::Tor]).unwrap().visitors, [Route::Tor]);
        assert!(Settings::default().visitors.is_empty(), "off at first");
        for bad in [vec![Route::Direct], vec![Route::Proxy], vec![Route::Tor, Route::Tor]] { assert!(visit(bad).is_err()); }
    }

    #[test]
    fn a_saved_file_harms_no_neighbour_and_is_private() {
        let d = tempfile::tempdir().unwrap();
        let (to, near) = (d.path().join("copy.bhram"), d.path().join("copy.new"));
        std::fs::write(&near, b"mine").unwrap();
        std::fs::write(&to, b"old").unwrap();
        write_atomic(&to, b"new").unwrap();
        assert_eq!((std::fs::read(&to).unwrap(), std::fs::read(&near).unwrap()), (b"new".to_vec(), b"mine".to_vec()));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2, "nothing is left over");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&to).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(write_atomic(&d.path().join("no\0name"), b"x").is_err());
    }
}
