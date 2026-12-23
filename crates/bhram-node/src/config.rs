//! `config.toml`. Every setting has a safe default; an unknown one is an
//! error, so a typing mistake never goes unnoticed.
use bhram_net::{RelayUrl, Relays, Seed};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub const FILE: &str = "config.toml";
pub const P2P_PORT: u16 = 8644;
pub const API_PORT: u16 = 8645;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub network: Net,
    pub api: Api,
    pub route: Route,
    pub storage: Storage,
    pub log: Log,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Net {
    pub listen: Vec<SocketAddr>,
    /// Peers to try first: `<key>@<host>:<port>`.
    pub seeds: Vec<String>,
    /// "public", "off", or a list of relay addresses.
    pub relays: RelaySetting,
    /// Find nodes on the local network.
    pub lan: bool,
    pub max_inbound: usize,
    pub max_outbound: usize,
    pub max_per_neighbourhood: usize,
    /// Hide that a payment came from here (see bhram-net, `stem.rs`).
    pub quiet_payments: bool,
}
impl Default for Net {
    fn default() -> Self {
        Self {
            listen: vec![
                SocketAddr::from(([0, 0, 0, 0], P2P_PORT)),
                SocketAddr::from(([0u16; 8], P2P_PORT)),
            ],
            seeds: vec![],
            relays: RelaySetting::Word("public".into()),
            lan: true,
            max_inbound: 32,
            max_outbound: 8,
            max_per_neighbourhood: 4,
            quiet_payments: true,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RelaySetting {
    Word(String),
    List(Vec<String>),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Api {
    pub listen: SocketAddr,
    /// Let anyone on the network read chain data and send payments
    /// here, with limits for each caller. Off: this computer only.
    pub public: bool,
    /// Web sites that may use a node that is not public, and send
    /// through one that is: `https://wallet.example`. None by default;
    /// a wildcard is not possible.
    pub origins: Vec<String>,
}
impl Default for Api {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], API_PORT)),
            public: false,
            origins: vec![],
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    #[default]
    Normal,
    Tor,
    Nym,
}
/// Tor and Nym (see docs/PRIVNET.md).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Route {
    /// How payments handed to this node leave it. "tor" and "nym" hide its
    /// internet address from everyone; if that way is down they wait.
    pub way: Way,
    /// Nodes that take them, by onion or Nym address; one at random.
    pub ask: Vec<String>,
    /// Let others reach this node's public API by "tor", "nym" or both.
    pub visitors: Vec<Way>,
    /// Back on the normal way: also send those openly that were given to
    /// Tor or Nym and are not final yet.
    pub open_waiting: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Storage {
    /// Keep the contents of only this many newest blocks; 0 keeps all.
    /// A node that drops blocks cannot answer duty questions about them.
    pub keep_blocks: u64,
    pub min_free_mb: u64,
}
impl Default for Storage {
    fn default() -> Self {
        Self {
            keep_blocks: 0,
            min_free_mb: 256,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Log {
    /// error, warn, info, debug
    pub level: String,
    /// One JSON object per line instead of text.
    pub json: bool,
}
impl Default for Log {
    fn default() -> Self {
        Self {
            level: "info".into(),
            json: false,
        }
    }
}

impl Config {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            r => r.map_err(|e| format!("{}: {e}", path.display()))?,
        };
        let c: Self = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        c.check().map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(c)
    }
    pub fn check(&self) -> Result<(), String> {
        self.seeds()?;
        self.relays()?;
        let r = &self.route;
        if r.way != Way::Normal && r.ask.is_empty() {
            return Err("route.way needs a node in route.ask".into());
        }
        if r.visitors.contains(&Way::Normal) {
            return Err("route.visitors takes \"tor\" and \"nym\"; api.public is the normal way".into());
        }
        let n = &self.network;
        if n.max_inbound > 200 || !(1..=50).contains(&n.max_outbound) {
            return Err("max_inbound is at most 200, max_outbound 1 to 50".into());
        }
        for o in &self.api.origins {
            let host = o.strip_prefix("https://").or_else(|| o.strip_prefix("http://"));
            let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-:[]".contains(&b);
            if host.is_none_or(|h| h.is_empty() || !h.bytes().all(plain)) {
                return Err(format!(
                    "origin {o:?}: write a web site exactly, like \"https://wallet.example\""
                ));
            }
        }
        if !self.api.public && !self.api.listen.ip().is_loopback() {
            return Err(
                "api.listen is reachable from other computers but api.public is false; set \
                 one or the other"
                    .into(),
            );
        }
        Ok(())
    }
    pub fn to_text(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| e.to_string())
    }
    fn seeds(&self) -> Result<Vec<Seed>, String> {
        let parse = |s: &String| s.parse().map_err(|e| format!("seed {s:?}: {e}"));
        self.network.seeds.iter().map(parse).collect()
    }
    fn relays(&self) -> Result<Relays, String> {
        match &self.network.relays {
            RelaySetting::Word(w) if w == "public" => Ok(Relays::Public),
            RelaySetting::Word(w) if w == "off" => Ok(Relays::Off),
            RelaySetting::Word(w) => Err(format!("relays: {w:?} is not \"public\" or \"off\"")),
            RelaySetting::List(l) => l
                .iter()
                .map(|r| RelayUrl::from_str(r).map_err(|e| format!("relay {r:?}: {e}")))
                .collect::<Result<_, _>>()
                .map(Relays::Custom),
        }
    }
    pub fn net(
        &self,
        genesis: [u8; 32],
        key: [u8; 32],
        book: PathBuf,
    ) -> Result<bhram_net::Config, String> {
        let n = &self.network;
        let mut c = bhram_net::Config::new(bhram_core::NETWORK_ID, genesis, key);
        c.listen = n.listen.clone();
        c.seeds = self.seeds()?;
        c.relays = self.relays()?;
        c.lan = n.lan;
        c.book = Some(book);
        c.max_inbound = n.max_inbound;
        c.max_outbound = n.max_outbound;
        c.max_per_group = n.max_per_neighbourhood;
        c.stem = n.quiet_payments;
        Ok(c)
    }
}

/// Peers from a list cut at its commas: a piece that is only a place
/// belongs to the peer before it.
pub fn whole(pieces: &[String]) -> Vec<String> {
    let mut peers: Vec<String> = vec![];
    for p in pieces {
        match peers.last_mut() {
            Some(last) if last.contains('@') && p.parse::<Seed>().is_err() => {
                last.push(',');
                last.push_str(p);
            }
            _ => peers.push(p.clone()),
        }
    }
    peers
}

#[cfg(test)]
mod tests {
    use super::*;
    fn load(text: &str) -> Result<Config, String> {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(FILE), text).unwrap();
        Config::load(d.path())
    }

    #[test]
    fn what_we_write_is_what_we_read() {
        let c = Config::default();
        assert_eq!(load(&c.to_text().unwrap()).unwrap(), c);
        assert_eq!(load("").unwrap(), c);
        assert_eq!(Config::load(Path::new("/nonexistent")).unwrap(), c);
        let site = "[api]\norigins = [\"https://wallet.example\", \"http://a:8\"]";
        assert_eq!(load(site).unwrap().api.origins.len(), 2);
    }
    /// What a node says of itself can be given to another as it is.
    #[test]
    fn a_peer_with_several_places_stays_one() {
        let (a, b) = ("0a".repeat(32), "0b".repeat(32));
        let peers = [format!("{a}@10.1.0.93:17881,172.17.0.1:17881"), b, format!("{a}@[::1]:1")];
        let pieces: Vec<String> = peers.join(",").split(',').map(String::from).collect();
        assert_eq!(pieces.len(), 4);
        assert_eq!(whole(&pieces), peers);
        // A mistake stays for the check to name.
        assert_eq!(whole(&["here".into()]), ["here"]);
    }
    #[test]
    fn mistakes_are_named() {
        for (text, word) in [
            ("[network]\nseed = []", "seed"),
            ("[network]\nseeds = [\"here\"]", "here"),
            ("[network]\nrelays = \"sometimes\"", "sometimes"),
            ("[network]\nrelays = [\"not a url\"]", "not a url"),
            ("[api]\nlisten = \"0.0.0.0:8645\"", "api.public"),
            ("[network]\nmax_outbound = 0", "max_outbound"),
            ("[api]\norigins = [\"*\"]", "exactly"),
            ("[api]\norigins = [\"https://*.example\"]", "exactly"),
            ("[api]\norigins = [\"https://wallet.example/\"]", "exactly"),
            ("[route]\nway = \"tor\"", "route.ask"),
            ("[route]\nway = \"tro\"\nask = [\"x\"]", "tro"),
            ("[route]\nvisitors = [\"normal\"]", "route.visitors"),
            ("[api", "expected"),
        ] {
            let e = load(text).unwrap_err();
            assert!(e.contains(word) && e.contains(FILE), "{text}: {e}");
        }
        load("[api]\nlisten = \"0.0.0.0:8645\"\npublic = true").unwrap();
    }
}
