//! Radio in memory: one shared channel per group of phones, with loss,
//! delay, jamming and splits. Whole numbers only, no clock of its own,
//! random numbers from the caller's seed.
//!
//! A message is cut into frames. A lost frame is sent again after a
//! pause until its tries are used up; then the whole message is lost and
//! nobody is told. Phones that hear each other share the air: one frame
//! at a time. This is simpler than real Bluetooth or Wi-Fi (no
//! collisions, no capture, no distance), and says so in the results.

use std::collections::BTreeMap;

/// SplitMix64. For the simulation only.
#[derive(Debug, Clone)]
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// 0 to `n - 1`; 0 if `n` is 0. Slightly uneven, good enough here.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64().checked_rem(n).unwrap_or(0)
    }
    /// True `ppm` times in a million.
    pub fn chance(&mut self, ppm: u64) -> bool {
        self.below(1_000_000) < ppm
    }
}

/// Times in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    /// What the application really gets, not what the box says.
    pub bits_per_s: u64,
    pub frame_bytes: u64,
    /// Fixed cost of a frame: gaps, headers, acknowledgement.
    pub frame_us: u64,
    /// Until the other side's program has it.
    pub latency_us: u64,
    pub jitter_us: u64,
    /// Frame loss, parts per million.
    pub loss_ppm: u64,
    pub tries: u32,
    pub retry_us: u64,
}
impl Link {
    /// Phones on one local Wi-Fi without internet: 20 Mbit/s useful.
    pub const WIFI: Self = Self {
        bits_per_s: 20_000_000,
        frame_bytes: 1_400,
        frame_us: 300,
        latency_us: 4_000,
        jitter_us: 6_000,
        loss_ppm: 50_000,
        tries: 8,
        retry_us: 2_000,
    };
    /// Bluetooth Low Energy, connected, 2M PHY: 700 kbit/s useful.
    pub const BLE: Self = Self {
        bits_per_s: 700_000,
        frame_bytes: 244,
        frame_us: 0,
        latency_us: 20_000,
        jitter_us: 20_000,
        loss_ppm: 50_000,
        tries: 8,
        retry_us: 15_000,
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub at_us: u64,
    pub from: usize,
    pub to: usize,
    pub bytes: Vec<u8>,
}

pub struct Air {
    pub link: Link,
    rng: Rng,
    /// Phones hear each other if their group is the same.
    groups: Vec<u8>,
    busy_until: BTreeMap<u8, u64>,
    /// Jammed spans, `from <= t < to`; nothing gets through.
    jams: Vec<(u64, u64)>,
    queue: BTreeMap<(u64, u64), Delivery>,
    count: u64,
    pub sent_bytes: u64,
    pub lost_messages: u64,
}

impl Air {
    pub fn new(link: Link, phones: usize, seed: u64) -> Self {
        Self {
            link,
            rng: Rng(seed),
            groups: vec![0; phones],
            busy_until: BTreeMap::new(),
            jams: Vec::new(),
            queue: BTreeMap::new(),
            count: 0,
            sent_bytes: 0,
            lost_messages: 0,
        }
    }
    /// Move a phone to another group: a split of the network, or a phone
    /// that is switched off if it is alone there.
    pub fn place(&mut self, phone: usize, group: u8) {
        if let Some(g) = self.groups.get_mut(phone) {
            *g = group;
        }
    }
    pub fn group(&self, phone: usize) -> Option<u8> {
        self.groups.get(phone).copied()
    }
    pub fn jam(&mut self, from_us: u64, to_us: u64) {
        self.jams.push((from_us, to_us));
    }
    /// Jams that ended before `now` no longer matter.
    pub fn forget_jams(&mut self, now_us: u64) {
        self.jams.retain(|j| j.1 > now_us);
    }
    fn jammed(&self, t: u64) -> bool {
        self.jams.iter().any(|(a, b)| (*a..*b).contains(&t))
    }

    /// Puts a message on the air at `now`, to one phone or several that
    /// all listen to the same frames. Each of them asks again for frames
    /// it missed.
    pub fn send(&mut self, now_us: u64, from: usize, to: &[usize], bytes: &[u8]) {
        let Some(group) = self.group(from) else {
            return;
        };
        let start = self
            .busy_until
            .get(&group)
            .copied()
            .unwrap_or(0)
            .max(now_us);
        let mut t = start;
        let size = self.link.frame_bytes.max(1);
        let frames = (bytes.len() as u64).div_ceil(size).max(1);
        let mut alive: Vec<usize> = to
            .iter()
            .copied()
            .filter(|p| *p != from && self.group(*p) == Some(group))
            .collect();
        let gone = to.len().saturating_sub(alive.len());
        self.lost_messages = self.lost_messages.saturating_add(gone as u64);
        for f in 0..frames {
            let part = (bytes.len() as u64).saturating_sub(f * size).min(size);
            let bits = part.saturating_mul(8_000_000);
            let air = self
                .link
                .frame_us
                .saturating_add(bits.div_ceil(self.link.bits_per_s.max(1)));
            // Who still misses this frame.
            let mut missing = alive.clone();
            for n in 0..self.link.tries {
                if missing.is_empty() && n > 0 {
                    break;
                }
                if n > 0 {
                    t = t.saturating_add(self.link.retry_us);
                }
                let bad = self.jammed(t) || self.jammed(t.saturating_add(air));
                t = t.saturating_add(air);
                self.sent_bytes = self.sent_bytes.saturating_add(part);
                let (loss, rng) = (self.link.loss_ppm, &mut self.rng);
                missing.retain(|_| bad || rng.chance(loss));
            }
            self.lost_messages = self.lost_messages.saturating_add(missing.len() as u64);
            alive.retain(|p| !missing.contains(p));
            if alive.is_empty() {
                break;
            }
        }
        self.busy_until.insert(group, t);
        for p in alive {
            let at_us = t
                .saturating_add(self.link.latency_us)
                .saturating_add(self.rng.below(self.link.jitter_us.saturating_add(1)));
            self.count = self.count.saturating_add(1);
            let d = Delivery {
                at_us,
                from,
                to: p,
                bytes: bytes.to_vec(),
            };
            self.queue.insert((at_us, self.count), d);
        }
    }

    /// When the air around this phone is free again. A phone knows this
    /// of its own waiting messages and hears it from the others.
    pub fn free_at(&self, phone: usize) -> u64 {
        let g = self.group(phone).unwrap_or(0);
        self.busy_until.get(&g).copied().unwrap_or(0)
    }
    pub fn next_at(&self) -> Option<u64> {
        self.queue.keys().next().map(|k| k.0)
    }
    /// The next message that arrives by `until`.
    pub fn next_by(&mut self, until_us: u64) -> Option<Delivery> {
        let k = *self.queue.keys().next()?;
        (k.0 <= until_us).then(|| self.queue.remove(&k)).flatten()
    }
}
