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
    Proxy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub start_at_login: bool,
    pub route: Route,
    pub proxy: String,
    /// Web address of the node to ask when the route is not direct.
    pub remote: String,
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
    pub peers: Option<Vec<String>>,
    pub zoom: Option<u16>,
    pub lock_after_minutes: Option<u16>,
}

pub const TOR: &str = "127.0.0.1:9050";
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

/// A public node. Only https, or http to an .onion name (Tor encrypts it).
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
            Route::Direct => None,
            Route::Tor => Some(TOR),
            Route::Proxy => Some(&self.proxy),
        }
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
        if let Some(v) = c.route {
            s.route = v;
        }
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
        if self.route != Route::Direct {
            check_remote(&self.remote)?;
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

/// Afterwards the old or the new content is there, never half of one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("new");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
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
        assert_eq!(p.with(Change { route: Some(Route::Tor), ..Default::default() }).unwrap().socks(), Some(TOR));
        assert_eq!(s.socks(), None);
        // Hidden routes need a node to ask; there is no silent fallback.
        assert!(s.with(Change { route: Some(Route::Tor), ..Default::default() }).is_err());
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
        let s = Settings { route: Route::Tor, remote: "https://node.example.org".into(), helping: true, ..Default::default() };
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
    }
}
