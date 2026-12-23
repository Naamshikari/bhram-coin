//! The simulated world: places, distances, lines, losses, cuts.
//!
//! Delays are rounded one-way times between large cities, half of the
//! usual round trips. They are an assumption of the simulation, not a
//! measurement of ours.

use crate::rng::Rng;

/// Simulated time in microseconds.
pub type Us = u64;
pub const MS: Us = 1_000;
pub const SEC: Us = 1_000_000;

pub const PLACES: [&str; 9] = [
    "North America West",
    "North America East",
    "South America",
    "Europe",
    "Africa",
    "Middle East",
    "India",
    "East Asia",
    "Australia",
];
/// Share of the people in each place, in percent.
const SHARE: [u64; 9] = [12, 16, 8, 26, 6, 5, 12, 11, 4];
/// One way, in milliseconds.
const FAR: [[u64; 9]; 9] = [
    [8, 32, 90, 70, 150, 110, 115, 60, 75],
    [32, 8, 60, 42, 115, 80, 100, 85, 100],
    [90, 60, 12, 95, 170, 130, 150, 135, 150],
    [70, 42, 95, 8, 80, 50, 65, 115, 135],
    [150, 115, 170, 80, 20, 90, 100, 165, 200],
    [110, 80, 130, 50, 90, 12, 25, 80, 115],
    [115, 100, 150, 65, 100, 25, 12, 60, 80],
    [60, 85, 135, 115, 165, 80, 60, 15, 65],
    [75, 100, 150, 135, 200, 115, 80, 65, 10],
];
/// Nothing ever arrives sooner than this. The parallel run relies on it.
pub const LEAST_DELAY: Us = 8 * MS;

/// A machine's line.
#[derive(Debug, Clone, Copy)]
pub struct Line {
    pub place: u8,
    /// From the house to the network, one way.
    pub last_mile: Us,
    pub up_bps: u64,
    pub down_bps: u64,
    /// Lost packets, per million.
    pub loss: u32,
}

impl Line {
    pub fn home(rng: &mut Rng, mbit: u64, loss: u32) -> Self {
        Self {
            place: place(rng),
            last_mile: 2 * MS + rng.below(8 * MS),
            up_bps: mbit * 1_000_000,
            down_bps: mbit * 1_000_000,
            loss,
        }
    }
    /// A phone on a mobile network.
    pub fn phone(rng: &mut Rng, loss: u32) -> Self {
        Self {
            place: place(rng),
            last_mile: 15 * MS + rng.below(30 * MS),
            up_bps: 5_000_000,
            down_bps: 20_000_000,
            loss,
        }
    }
    /// A phone on a bad line: slow both ways and many losses.
    pub fn bad_phone(rng: &mut Rng) -> Self {
        Self {
            place: place(rng),
            last_mile: 150 * MS + rng.below(250 * MS),
            up_bps: 250_000,
            down_bps: 1_000_000,
            loss: 80_000,
        }
    }
}

fn place(rng: &mut Rng) -> u8 {
    let mut left = rng.below(100);
    for (i, s) in SHARE.iter().enumerate() {
        if left < *s {
            return i as u8;
        }
        left -= s;
    }
    0
}

/// Time between two cities, without the last miles.
pub fn far(a: u8, b: u8) -> Us {
    FAR[usize::from(a)][usize::from(b)] * MS
}

/// One transfer, one way. A lost piece is sent again after a round trip
/// and a quarter, twice as long each further time. `pieces` is the number
/// of 1,200-byte pieces: only the slowest one counts, so a long message
/// meets a loss more often but not more than once per round.
pub fn delay(a: &Line, b: &Line, bytes: usize, rng: &mut Rng) -> Us {
    let way = far(a.place, b.place) + a.last_mile + b.last_mile;
    // Small swings of the queues on the way.
    let mut total = way + rng.below(way / 10 + MS);
    let loss = a.loss.saturating_add(b.loss);
    if loss > 0 {
        let pieces = bytes.div_ceil(1_200).max(1) as u32;
        let mut again = way * 5 / 2;
        let mut pending = pieces;
        for _ in 0..6 {
            pending = lost(pending, loss, rng);
            if pending == 0 {
                break;
            }
            total += again;
            again *= 2;
        }
    }
    total.max(LEAST_DELAY)
}

/// How many of `n` pieces are lost.
fn lost(n: u32, loss: u32, rng: &mut Rng) -> u32 {
    if n <= 64 {
        return (0..n).filter(|_| rng.chance(loss)).count() as u32;
    }
    // Many pieces: the mean, rounded up or down by chance.
    let mean = u64::from(n) * u64::from(loss);
    let whole = mean / 1_000_000;
    (whole + u64::from(rng.below(1_000_000) < mean % 1_000_000)) as u32
}

/// The network falls apart into halves for a while.
#[derive(Debug, Clone, Copy)]
pub struct Cut {
    pub from: Us,
    pub to: Us,
}
impl Cut {
    /// The Americas, Australia and East Asia on one side, the rest on
    /// the other: 51 to 49 percent of the people.
    pub fn side(place: u8) -> bool {
        matches!(place, 0 | 1 | 2 | 7 | 8)
    }
    pub fn stops(&self, now: Us, a: u8, b: u8) -> bool {
        now >= self.from && now < self.to && Self::side(a) != Self::side(b)
    }
}
