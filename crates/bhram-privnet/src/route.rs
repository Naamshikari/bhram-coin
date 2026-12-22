use serde::{Deserialize, Serialize};
use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    #[default]
    Normal,
    Tor,
    Nym,
}

/// What a route hides and what it does not, in words for the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Disclosure {
    pub hides: &'static [&'static str],
    pub still_visible: &'static [&'static str],
    /// What it takes: time and data.
    pub cost: &'static str,
}

impl Route {
    /// Hides the internet address from the node itself.
    pub fn hides_address(self) -> bool {
        self != Route::Normal
    }

    pub fn disclosure(self) -> Disclosure {
        match self {
            Route::Normal => Disclosure {
                hides: &[
                    "Other nodes cannot easily tell which node a payment started at.",
                ],
                still_visible: &[
                    "The node you connect to sees your internet address, your account and your payments. If it is your own node, that is only you.",
                    "Your internet provider sees that you use BHRAM.",
                    "The first node that receives a payment on its quiet walk sees your node's address and may guess it started there.",
                ],
                cost: "Nothing extra.",
            },
            Route::Tor => Disclosure {
                hides: &[
                    "The node does not see your internet address.",
                    "Your internet provider does not see that you use BHRAM, or which node.",
                    "Payments and accounts travel on separate circuits, so the network does not tie them together for the node.",
                ],
                still_visible: &[
                    "Your internet provider sees that you use Tor.",
                    "The node still sees which account you ask about and the payment itself.",
                    "Someone who watches both your connection and the node's can match them by time and size.",
                    "Tor's circuits are not yet protected against a future quantum computer. Someone who records traffic today could trace it later.",
                ],
                cost: "Slower: every payment first builds a path of its own, usually several seconds.",
            },
            Route::Nym => Disclosure {
                hides: &[
                    "The node does not see your internet address.",
                    "Packets are mixed, delayed and joined by cover traffic, so matching by time is much harder than with Tor.",
                    "Every payment uses a new Nym identity.",
                ],
                still_visible: &[
                    "Your internet provider, a Nym entry gateway and a public name service see that you use Nym.",
                    "The entry gateway sees your internet address, this computer's clock and how much you send, never to whom or what.",
                    "The node still sees which account you ask about and the payment itself.",
                    "Nym's packets are not yet protected against a future quantum computer.",
                ],
                cost: "Slower, and it sends cover traffic: up to about 8 MB a minute for each identity in use. Avoid it on mobile data.",
            },
        }
    }
}
impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Route::Normal => "normal",
            Route::Tor => "tor",
            Route::Nym => "nym",
        })
    }
}

/// Where a node answers. There is no form for a name that would have to
/// be looked up, so a lookup cannot leak it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// `<56 letters>.onion`, port 80 unless given.
    Onion(String, u16),
    /// `<identity>.<encryption>@<gateway>`.
    Nym(String),
    Direct(SocketAddr),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a node address: use an .onion address, a Nym address, or numbers like 127.0.0.1:8645")]
pub struct BadTarget(pub String);

impl Target {
    pub fn route(&self) -> Route {
        match self {
            Target::Onion(..) => Route::Tor,
            Target::Nym(_) => Route::Nym,
            Target::Direct(_) => Route::Normal,
        }
    }
}
impl FromStr for Target {
    type Err = BadTarget;
    fn from_str(s: &str) -> Result<Self, BadTarget> {
        let bad = || BadTarget(s.chars().take(200).collect());
        if let Ok(a) = s.parse::<SocketAddr>() {
            return Ok(Target::Direct(a));
        }
        if s.contains('@') {
            return nym_shape(s).then(|| Target::Nym(s.into())).ok_or_else(bad);
        }
        let (host, port) = match s.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().ok().filter(|p| *p != 0).ok_or_else(bad)?),
            None => (s, 80),
        };
        let host = host.to_ascii_lowercase();
        let ok = host.strip_suffix(".onion").is_some_and(|k| {
            k.len() == 56 && k.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7'))
        });
        // Arti checks the key and its checksum before it connects.
        ok.then(|| Target::Onion(host, port)).ok_or_else(bad)
    }
}
fn nym_shape(s: &str) -> bool {
    let key = |k: &str| {
        (32..=44).contains(&k.len())
            && k.bytes().all(|b| b.is_ascii_alphanumeric() && !b"0OIl".contains(&b))
    };
    let Some((client, gateway)) = s.split_once('@') else {
        return false;
    };
    client.split_once('.').is_some_and(|(id, enc)| key(id) && key(enc)) && key(gateway)
}
impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Onion(h, 80) => f.write_str(h),
            Target::Onion(h, p) => write!(f, "{h}:{p}"),
            Target::Nym(a) => f.write_str(a),
            Target::Direct(a) => a.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let onion = format!("{}.onion", "a".repeat(56));
        let k = "D".repeat(43);
        for (s, r) in [
            (onion.clone(), Route::Tor),
            (format!("{onion}:8645"), Route::Tor),
            (format!("{k}.{k}@{k}"), Route::Nym),
            ("127.0.0.1:8645".into(), Route::Normal),
            ("[::1]:8645".into(), Route::Normal),
        ] {
            let t: Target = s.parse().unwrap();
            assert_eq!((t.route(), t.to_string()), (r, s));
        }
    }
    #[test]
    fn names_are_refused() {
        let onion = "a".repeat(56);
        for s in [
            "node.example:8645", "localhost:8645", "node.example", "", "http://127.0.0.1:1",
            "127.0.0.1", &format!("{onion}.onion.example"), &format!("x.{onion}.onion"),
            &format!("{onion}.onion:0"), "short.onion", "a@b", "a.b@c",
        ] {
            assert!(s.parse::<Target>().is_err(), "{s}");
        }
    }
    #[test]
    fn every_route_says_what_it_shows() {
        for r in [Route::Normal, Route::Tor, Route::Nym] {
            assert!(!r.disclosure().hides.is_empty() && !r.disclosure().still_visible.is_empty());
            assert!(!r.disclosure().cost.is_empty());
        }
    }
}
