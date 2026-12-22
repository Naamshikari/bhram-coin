//! Address book: who we have heard of, on disk, bounded, and split by
//! who told us so that one peer cannot fill it.
use crate::addr::{Group, PeerAddr, PeerId, MAX_ADDRS};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 2000;
/// Never-reached entries kept from one teller.
const MAX_PER_TELLER: usize = 64;
/// Never-reached entries kept in one network neighbourhood.
const MAX_PER_GROUP: usize = 16;
/// Failures in a row before an entry that never worked is dropped.
const GIVE_UP: u32 = 8;
const HUNGRY_WAIT: Duration = Duration::from_secs(30);
const MAX_FILE: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// Written in the configuration by the person running this node.
    Config,
    /// Announced itself on the local network.
    Lan,
    Peer(PeerId),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    addr: PeerAddr,
    source: Source,
    /// Unix seconds of the last completed handshake.
    #[serde(default)]
    last_ok: Option<u64>,
    #[serde(skip)]
    failures: u32,
    #[serde(skip)]
    not_before: Option<Instant>,
    /// Last failure.
    #[serde(skip)]
    tried: Option<Instant>,
}

pub struct Book {
    path: Option<PathBuf>,
    entries: HashMap<PeerId, Entry>,
    dirty: bool,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Book {
    /// A missing or unreadable file is an empty book: it is only a
    /// convenience, and the seeds and the local network still work.
    pub fn open(path: Option<PathBuf>) -> Self {
        let entries = path
            .as_deref()
            .and_then(|p| match load(p) {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::warn!(error = %e, "address book not read, starting a new one");
                    None
                }
            })
            .unwrap_or_default();
        Self {
            path,
            entries,
            dirty: false,
        }
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true if the peer is now in the book. `addr` must already
    /// be sanitised when it came from a stranger.
    pub fn add(&mut self, addr: PeerAddr, source: Source) -> bool {
        if let Some(e) = self.entries.get_mut(&addr.id) {
            let trusted = matches!(source, Source::Config | Source::Lan)
                || source == Source::Peer(addr.id);
            // Others may add hints but never replace ones that worked.
            for ip in addr.ips {
                if !e.addr.ips.contains(&ip) {
                    if trusted {
                        e.addr.ips.insert(0, ip);
                    } else if e.addr.ips.len() < MAX_ADDRS {
                        e.addr.ips.push(ip);
                    }
                    self.dirty = true;
                }
            }
            e.addr.ips.truncate(MAX_ADDRS);
            if addr.relay.is_some() && (trusted || e.addr.relay.is_none()) {
                self.dirty |= e.addr.relay != addr.relay;
                e.addr.relay = addr.relay;
            }
            if source == Source::Config {
                e.source = source;
            }
            return true;
        }
        if !addr.is_dialable() && matches!(source, Source::Peer(_)) {
            return false;
        }
        if let Source::Peer(teller) = source {
            let group = Group::of(addr.ips.first().map(|a| a.ip()));
            let fresh = |e: &&Entry| e.last_ok.is_none();
            let same_teller = |e: &&Entry| e.source == Source::Peer(teller);
            let same_group = |e: &&Entry| Group::of(e.addr.ips.first().map(|a| a.ip())) == group;
            let new = self.entries.values().filter(fresh);
            if new.clone().filter(same_teller).count() >= MAX_PER_TELLER
                || new.filter(same_group).count() >= MAX_PER_GROUP
            {
                return false;
            }
        }
        if self.entries.len() >= MAX_ENTRIES && !self.make_room() {
            return false;
        }
        self.entries.insert(
            addr.id,
            Entry {
                addr,
                source,
                last_ok: None,
                failures: 0,
                not_before: None,
                tried: None,
            },
        );
        self.dirty = true;
        true
    }
    fn make_room(&mut self) -> bool {
        // Worst first: never worked and failing most.
        let victim = self
            .entries
            .iter()
            .filter(|(_, e)| e.last_ok.is_none() && e.source != Source::Config)
            .max_by_key(|(_, e)| e.failures)
            .map(|(id, _)| *id);
        victim.is_some_and(|id| self.entries.remove(&id).is_some())
    }

    pub fn succeeded(&mut self, id: &PeerId, addr: Option<std::net::SocketAddr>) {
        if let Some(e) = self.entries.get_mut(id) {
            e.last_ok = Some(unix_now());
            e.failures = 0;
            e.not_before = None;
            if let Some(a) = addr {
                e.addr.ips.retain(|x| *x != a);
                e.addr.ips.insert(0, a);
                e.addr.ips.truncate(MAX_ADDRS);
            }
            self.dirty = true;
        }
    }
    /// Wait 1 s, 2 s, 4 s … up to 10 minutes (30 s for configured peers).
    pub fn failed(&mut self, id: &PeerId) {
        let Some(e) = self.entries.get_mut(id) else {
            return;
        };
        e.failures = e.failures.saturating_add(1);
        e.tried = Some(Instant::now());
        let max = if e.source == Source::Config { 30 } else { 600 };
        let base = 1u64
            .checked_shl(e.failures.saturating_sub(1).min(20))
            .unwrap_or(max)
            .min(max);
        let jitter = rand::random_range(0..=base * 250);
        e.not_before =
            Instant::now().checked_add(Duration::from_millis(base * 1000 + jitter));
        if e.failures >= GIVE_UP && e.last_ok.is_none() && e.source != Source::Config {
            self.entries.remove(id);
            self.dirty = true;
        }
    }
    /// After sleep or a network change every address deserves a new try.
    pub fn forget_failures(&mut self) {
        for e in self.entries.values_mut() {
            e.failures = 0;
            e.not_before = None;
        }
    }

    /// Up to `n` peers to dial now. Configured ones first, then a random
    /// mix that prefers neighbourhoods we are not connected to yet. When
    /// `hungry`, nobody waits longer than [`HUNGRY_WAIT`].
    pub fn candidates(
        &self,
        n: usize,
        skip: impl Fn(&PeerId) -> bool,
        used: &[Group],
        hungry: bool,
    ) -> Vec<PeerAddr> {
        let now = Instant::now();
        let ready = |e: &Entry| {
            e.not_before.is_none_or(|t| t <= now)
                || (hungry && e.tried.is_none_or(|t| now.duration_since(t) >= HUNGRY_WAIT))
        };
        let mut all: Vec<&Entry> = self
            .entries
            .values()
            .filter(|e| !skip(&e.addr.id) && ready(e))
            .collect();
        all.shuffle(&mut rand::rng());
        all.sort_by_key(|e| {
            let group = Group::of(e.addr.ips.first().map(|a| a.ip()));
            (
                e.source != Source::Config,
                e.last_ok.is_none(),
                used.contains(&group),
            )
        });
        let mut groups = used.to_vec();
        let mut out = Vec::new();
        for e in all {
            if out.len() >= n {
                break;
            }
            let group = Group::of(e.addr.ips.first().map(|a| a.ip()));
            let stranger = matches!(e.source, Source::Peer(_));
            if stranger && groups.iter().filter(|g| **g == group).count() >= 2 {
                continue;
            }
            groups.push(group);
            out.push(e.addr.clone());
        }
        out
    }

    /// Random peers that really worked, to tell others about.
    pub fn sample(&self, n: usize) -> Vec<PeerAddr> {
        let mut good: Vec<_> = self
            .entries
            .values()
            .filter(|e| e.last_ok.is_some() && e.addr.is_dialable())
            .map(|e| e.addr.clone())
            .collect();
        good.shuffle(&mut rand::rng());
        good.truncate(n);
        good
    }

    /// What to write, if anything changed since the last call.
    pub fn take_save(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let path = self.path.clone()?;
        let list: Vec<&Entry> = self.entries.values().collect();
        serde_json::to_vec(&list).ok().map(|b| (path, b))
    }
}

/// Write beside, flush, rename: a crash leaves the old file or the new
/// one, never half of either.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

fn load(path: &Path) -> std::io::Result<HashMap<PeerId, Entry>> {
    let meta = match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        other => other?,
    };
    if meta.len() > MAX_FILE {
        return Err(std::io::Error::other("address book is too large"));
    }
    let list: Vec<Entry> = serde_json::from_slice(&std::fs::read(path)?)?;
    Ok(list
        .into_iter()
        .take(MAX_ENTRIES)
        .map(|mut e| {
            e.addr.ips.truncate(MAX_ADDRS);
            (e.addr.id, e)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(n: u32) -> PeerId {
        let mut k = [0u8; 32];
        k[..4].copy_from_slice(&n.to_le_bytes());
        iroh::SecretKey::from_bytes(&k).public()
    }
    fn peer(n: u32, ip: [u8; 4]) -> PeerAddr {
        PeerAddr {
            ips: vec![(ip, 1000).into()],
            ..PeerAddr::new(id(n))
        }
    }

    #[test]
    fn one_teller_cannot_fill_the_book() {
        let mut b = Book::open(None);
        for n in 0..500u32 {
            let ip = [8, (n >> 8) as u8, n as u8, 1];
            b.add(peer(n, ip), Source::Peer(id(9999)));
        }
        assert_eq!(b.len(), MAX_PER_TELLER);
        // Many tellers, one neighbourhood.
        for n in 1000..1100u32 {
            b.add(peer(n, [9, 9, 9, n as u8]), Source::Peer(id(n + 5000)));
        }
        assert_eq!(b.len(), MAX_PER_TELLER + MAX_PER_GROUP);
    }

    #[test]
    fn the_book_is_bounded_and_keeps_peers_that_worked() {
        let mut b = Book::open(None);
        b.add(peer(0, [1, 1, 1, 1]), Source::Config);
        b.add(peer(1, [2, 2, 2, 2]), Source::Lan);
        b.succeeded(&id(1), None);
        for n in 2..4000u32 {
            let ip = [8, (n >> 8) as u8, n as u8, 1];
            b.add(peer(n, ip), Source::Peer(id(100_000 + n / 60)));
        }
        assert_eq!(b.len(), MAX_ENTRIES);
        assert!(b.entries.contains_key(&id(0)) && b.entries.contains_key(&id(1)));
    }

    #[test]
    fn dialling_spreads_over_neighbourhoods() {
        let mut b = Book::open(None);
        for n in 0..10 {
            b.add(peer(n, [7, 7, 7, n as u8]), Source::Peer(id(50)));
        }
        b.add(peer(20, [6, 6, 6, 6]), Source::Peer(id(51)));
        b.add(peer(21, [5, 5, 5, 5]), Source::Config);
        let c = b.candidates(8, |_| false, &[], false);
        assert_eq!(c[0].id, id(21), "configured peers come first");
        assert!(c.iter().any(|a| a.id == id(20)));
        assert_eq!(c.len(), 4, "at most two from one neighbourhood");
    }

    #[test]
    fn a_dead_peer_is_retried_later_and_finally_dropped() {
        let mut b = Book::open(None);
        b.add(peer(1, [1, 1, 1, 1]), Source::Peer(id(2)));
        b.add(peer(3, [3, 1, 1, 1]), Source::Config);
        for _ in 0..GIVE_UP {
            b.failed(&id(1));
            b.failed(&id(3));
        }
        assert_eq!(b.len(), 1, "configured peers are never dropped");
        assert!(b.candidates(5, |_| false, &[], false).is_empty());
        assert!(b.candidates(5, |_| false, &[], true).is_empty(), "tried just now");
        let e = b.entries.get_mut(&id(3)).unwrap();
        e.not_before = Some(Instant::now() + Duration::from_secs(600));
        e.tried = Instant::now().checked_sub(HUNGRY_WAIT);
        assert!(b.candidates(5, |_| false, &[], false).is_empty());
        assert_eq!(b.candidates(5, |_| false, &[], true).len(), 1, "but not for ever");
        b.forget_failures();
        assert_eq!(b.candidates(5, |_| false, &[], false).len(), 1);
    }

    #[test]
    fn saved_and_loaded_and_damage_is_harmless() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("peers.json");
        let mut b = Book::open(Some(path.clone()));
        b.add(peer(1, [1, 1, 1, 1]), Source::Lan);
        b.succeeded(&id(1), None);
        let (p, bytes) = b.take_save().unwrap();
        assert!(b.take_save().is_none(), "nothing new to write");
        write_atomic(&p, &bytes).unwrap();
        assert_eq!(Book::open(Some(path.clone())).sample(5).len(), 1);
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert_eq!(Book::open(Some(path)).len(), 0);
    }
}
