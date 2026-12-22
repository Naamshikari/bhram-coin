//! Many real nodes on a fake network with a fake clock.
//!
//! Every node here is the real `Engine` on the real `Ledger` with real
//! signatures. Only the network, the disk and the clocks are simulated.
//! One seed decides everything, so a failure is repeated by its seed.

pub mod disk;
pub mod world;

pub use world::{run, Failure, Plan, Report, Step};

/// SplitMix64: small, well known, and the same everywhere.
#[derive(Clone)]
pub struct Rng(pub u64);
impl Rng {
    // Not an iterator: it never ends.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    pub fn between(&mut self, a: u64, b: u64) -> u64 {
        a + self.below(b - a + 1)
    }
}
