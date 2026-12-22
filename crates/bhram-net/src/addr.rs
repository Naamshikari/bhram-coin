//! Peer addresses. A peer is its public key; addresses are only hints
//! about where to try, because the encrypted handshake proves the key.
use iroh::{EndpointAddr, EndpointId, RelayUrl, TransportAddr};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;

pub type PeerId = EndpointId;

/// Most addresses kept for one peer.
pub const MAX_ADDRS: usize = 8;

/// `id`, `id@ip:port,ip:port` or `id@name.example:port`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seed {
    pub id: PeerId,
    pub hosts: Vec<String>,
}
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("a peer is written as <key>@<host>:<port>, for example 1f0c…@203.0.113.5:8644")]
pub struct BadSeed;

impl FromStr for Seed {
    type Err = BadSeed;
    fn from_str(s: &str) -> Result<Self, BadSeed> {
        let (id, hosts) = s.trim().split_once('@').unwrap_or((s.trim(), ""));
        let id = PeerId::from_str(id).map_err(|_| BadSeed)?;
        let hosts: Vec<String> = hosts
            .split(',')
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(str::to_owned)
            .collect();
        let ok = |h: &String| {
            h.parse::<SocketAddr>().is_ok()
                || h.rsplit_once(':').is_some_and(|(name, port)| {
                    !name.is_empty()
                        && name.len() <= 253
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
                        && port.parse::<u16>().is_ok_and(|p| p > 0)
                })
        };
        if hosts.len() > MAX_ADDRS || !hosts.iter().all(ok) {
            return Err(BadSeed);
        }
        Ok(Self { id, hosts })
    }
}
impl fmt::Display for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.id)?;
        if !self.hosts.is_empty() {
            write!(f, "@{}", self.hosts.join(","))?;
        }
        Ok(())
    }
}

/// What peers tell each other and what the address book stores.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerAddr {
    pub id: PeerId,
    pub ips: Vec<SocketAddr>,
    pub relay: Option<String>,
    /// Addresses of other carriers, `kind:address` (for example an
    /// onion name). Kept only if one of our carriers wants them.
    #[serde(default)]
    pub other: Vec<String>,
}
const MAX_OTHER: usize = 2;
const MAX_HINT: usize = 256;
impl PeerAddr {
    pub fn new(id: PeerId) -> Self {
        Self {
            id,
            ips: vec![],
            relay: None,
            other: vec![],
        }
    }
    pub fn from_endpoint(a: &EndpointAddr) -> Self {
        Self {
            id: a.id,
            ips: a.ip_addrs().copied().take(MAX_ADDRS).collect(),
            relay: a.relay_urls().next().map(|u| u.to_string()),
            other: vec![],
        }
    }
    /// Keep only what is safe to dial when a stranger supplied it.
    ///
    /// Relays outside our own list are dropped: following one would let
    /// a stranger make this machine open web connections of their
    /// choice (N13). Private and loopback addresses are kept only when
    /// the teller is itself on such a network.
    pub fn sanitise(mut self, teller_is_local: bool, wanted: impl Fn(&str) -> bool) -> Self {
        self.ips.truncate(MAX_ADDRS);
        self.ips
            .retain(|a| a.port() != 0 && (is_public(a.ip()) || (teller_is_local && is_local(a.ip()))));
        let ok = |h: &String| h.len() <= MAX_HINT && wanted(h);
        self.relay = self.relay.filter(ok);
        self.other.truncate(MAX_OTHER);
        self.other.retain(ok);
        self
    }
    pub fn to_endpoint(&self) -> EndpointAddr {
        let ips = self.ips.iter().map(|a| TransportAddr::Ip(*a));
        let relay = self
            .relay
            .as_deref()
            .and_then(|r| RelayUrl::from_str(r).ok())
            .map(TransportAddr::Relay);
        EndpointAddr::from_parts(self.id, ips.chain(relay))
    }
    pub fn is_dialable(&self) -> bool {
        !self.ips.is_empty() || self.relay.is_some() || !self.other.is_empty()
    }
}

fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}
/// Loopback, home and link-local networks.
pub fn is_local(ip: IpAddr) -> bool {
    match unmap(ip) {
        IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local() || is_cgnat(a),
        IpAddr::V6(a) => {
            let top = a.segments()[0];
            a.is_loopback() || top & 0xfe00 == 0xfc00 || top & 0xffc0 == 0xfe80
        }
    }
}
fn is_cgnat(a: Ipv4Addr) -> bool {
    let [x, y, ..] = a.octets();
    x == 100 && (64..128).contains(&y)
}
/// An address that could belong to a peer on the open internet.
pub fn is_public(ip: IpAddr) -> bool {
    let ip = unmap(ip);
    if is_local(ip) || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    match ip {
        IpAddr::V4(a) => {
            let [x, ..] = a.octets();
            !a.is_broadcast() && !a.is_documentation() && x != 0 && x < 240
        }
        // 2000::/3 is the only range handed out so far.
        IpAddr::V6(a) => a.segments()[0] & 0xe000 == 0x2000,
    }
}

/// Peers that probably share an owner: one /24 (IPv4), one /48 (IPv6),
/// or everyone who arrived through a relay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Group {
    V4([u8; 3]),
    V6([u16; 3]),
    Relay,
}
impl Group {
    pub fn of(ip: Option<IpAddr>) -> Self {
        match ip.map(unmap) {
            None => Group::Relay,
            Some(IpAddr::V4(a)) => {
                let [x, y, z, _] = a.octets();
                Group::V4([x, y, z])
            }
            Some(IpAddr::V6(a)) => {
                let [x, y, z, ..] = Ipv6Addr::segments(&a);
                Group::V6([x, y, z])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id() -> PeerId {
        iroh::SecretKey::from_bytes(&[3; 32]).public()
    }

    #[test]
    fn seeds_parse_and_print() {
        for tail in ["", "@203.0.113.5:8644", "@[2001:db8::1]:1,node.example:8644"] {
            let s = format!("{}{tail}", id());
            assert_eq!(s.parse::<Seed>().unwrap().to_string(), s);
        }
        for bad in ["", "x", "abc@1.2.3.4:5", "@1.2.3.4:5"] {
            assert!(bad.parse::<Seed>().is_err(), "{bad}");
        }
        for tail in ["@nohost", "@:5", "@h:0", "@h:99999", "@a b:5", "@http://x/:80"] {
            assert!(format!("{}{tail}", id()).parse::<Seed>().is_err(), "{tail}");
        }
    }

    /// N13: a stranger cannot point us at our own network or at a URL.
    #[test]
    fn told_addresses_are_filtered() {
        let told = PeerAddr {
            id: id(),
            ips: ["8.8.8.8:1", "127.0.0.1:1", "192.168.1.1:80", "169.254.169.254:80",
                "[::1]:1", "[::ffff:10.0.0.1]:1", "[fd00::1]:1", "0.0.0.0:1", "224.0.0.1:1",
                "100.100.1.1:1", "255.255.255.255:9", "9.9.9.9:0"]
                .map(|a| a.parse().unwrap()).to_vec(),
            relay: Some("https://internal.example/".into()),
            other: vec!["onion:abc".into(), "http://10.0.0.1/".into(), "onion:third".into()],
        };
        let mut told8 = told.clone();
        told8.ips = told8.ips.split_off(1);
        let ours = |h: &str| h == "https://relay.ours/" || h.starts_with("onion:");
        let out = told.clone().sanitise(false, ours);
        assert_eq!(out.ips, ["8.8.8.8:1".parse().unwrap()]);
        assert_eq!(out.relay, None);
        assert_eq!(out.other, ["onion:abc"]);
        assert!(told8.sanitise(false, ours).ips.is_empty());
        let lan = told.sanitise(true, ours);
        assert!(lan.ips.contains(&"192.168.1.1:80".parse().unwrap()));
        assert!(!lan.ips.contains(&"0.0.0.0:1".parse().unwrap()));
        let mut good = PeerAddr::new(id());
        good.relay = Some("https://relay.ours/".into());
        assert!(good.sanitise(false, ours).relay.is_some());
    }

    #[test]
    fn groups_join_neighbours() {
        let g = |s: &str| Group::of(Some(s.parse().unwrap()));
        assert_eq!(g("1.2.3.4"), g("1.2.3.200"));
        assert_eq!(g("1.2.3.4"), g("::ffff:1.2.3.9"));
        assert_ne!(g("1.2.3.4"), g("1.2.4.4"));
        assert_eq!(g("2001:db8:1:2::1"), g("2001:db8:1:ffff::1"));
        assert_eq!(Group::of(None), Group::Relay);
    }
}
