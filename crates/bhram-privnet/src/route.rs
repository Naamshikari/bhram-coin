use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// The two routes that hide the internet address. The normal one is not
/// in this program at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Tor,
    Nym,
}

impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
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
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a node address: use its .onion or Nym address")]
pub struct BadTarget(pub String);

impl Target {
    pub fn route(&self) -> Route {
        match self {
            Target::Onion(..) => Route::Tor,
            Target::Nym(_) => Route::Nym,
        }
    }
}
impl FromStr for Target {
    type Err = BadTarget;
    fn from_str(s: &str) -> Result<Self, BadTarget> {
        let bad = || BadTarget(s.chars().take(200).collect());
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
        ok.then_some(Target::Onion(host, port)).ok_or_else(bad)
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
        ] {
            let t: Target = s.parse().unwrap();
            assert_eq!((t.route(), t.to_string()), (r, s));
        }
    }
    #[test]
    fn names_and_numbers_are_refused() {
        let onion = "a".repeat(56);
        for s in [
            "node.example:8645", "localhost:8645", "node.example", "", "http://127.0.0.1:1",
            "127.0.0.1", "127.0.0.1:8645", "[::1]:8645", &format!("{onion}.onion.example"), &format!("x.{onion}.onion"),
            &format!("{onion}.onion:0"), "short.onion", "a@b", "a.b@c",
        ] {
            assert!(s.parse::<Target>().is_err(), "{s}");
        }
    }
}
