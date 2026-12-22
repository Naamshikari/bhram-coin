//! The moving number (owner's point 6).
//!
//! When a phone locks a bond it picks a secret and hashes it several
//! hundred times. The last value, the top of the ladder, goes on chain:
//! the chain knows in advance what every later number must lead to. In
//! each minute the phone shows the rung for that minute; anyone can hash
//! it up to the top, nobody can compute a later rung from an earlier one.
//!
//! What it catches: a note file, a recording or a screenshot taken
//! earlier and used later. What it does not catch: a full clone of the
//! phone, secret included. That is what the copy proof and bond are for.

use crate::error::{ensure, Result};
use crate::params::SLOT_MS;
use bhram_core::hash::tagged_hash;
use bhram_core::Hash32;
use zeroize::Zeroizing;

/// Enough for a life of 6 hours in one-minute slots.
pub const LADDER_SLOTS: u16 = 366;

fn up(x: &[u8; 32]) -> [u8; 32] {
    tagged_hash("offline/ladder", &[x])
}

/// The secret of one lot. Belongs in the phone's own storage, never in
/// a backup. Keeping the 32 bytes given to [`Ladder::new`] is the way to
/// store it: the same bytes always give the same ladder. Save them before
/// the bond is locked; without them the note cannot be paid with.
pub struct Ladder(Zeroizing<[u8; 32]>);

impl Ladder {
    pub fn new(secret: [u8; 32]) -> Self {
        Self(Zeroizing::new(secret))
    }
    fn climb(&self, steps: u16) -> [u8; 32] {
        (0..steps).fold(*self.0, |x, _| up(&x))
    }
    /// Public top, locked on chain with the bond.
    pub fn top(&self) -> Hash32 {
        Hash32(self.climb(LADDER_SLOTS))
    }
    /// The rung of a slot; slot 0 is one below the top.
    pub fn rung(&self, slot: u16) -> Result<[u8; 32]> {
        ensure(slot < LADDER_SLOTS, "the note is too old")?;
        Ok(self.climb(LADDER_SLOTS - 1 - slot))
    }
}

pub fn slot_at(issued_ms: u64, now_ms: u64) -> Result<u16> {
    let slot = now_ms.saturating_sub(issued_ms) / SLOT_MS;
    u16::try_from(slot)
        .ok()
        .filter(|s| *s < LADDER_SLOTS)
        .ok_or(crate::Error::Rule("the note is too old"))
}
/// Start of a slot.
pub fn slot_time(issued_ms: u64, slot: u16) -> u64 {
    issued_ms.saturating_add(u64::from(slot) * SLOT_MS)
}

pub fn check_rung(top: &Hash32, slot: u16, rung: &[u8; 32]) -> Result<()> {
    ensure(slot < LADDER_SLOTS, "the note is too old")?;
    let got = (0..=slot).fold(*rung, |x, _| up(&x));
    ensure(got == top.0, "the moving number is wrong")
}

/// Eight digits for the screen, from the chain's beacon value, the note,
/// the slot and the rung.
pub fn digits(beacon: &Hash32, note: &Hash32, slot: u16, rung: &[u8; 32]) -> u32 {
    let h = tagged_hash(
        "offline/number",
        &[&beacon.0, &note.0, &slot.to_le_bytes(), rung],
    );
    let [a, b, c, d, ..] = h;
    u32::from_le_bytes([a, b, c, d]) % 100_000_000
}
