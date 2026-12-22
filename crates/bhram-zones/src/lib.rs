//! Zones: small networks beside the main one.
//!
//! A zone is a BHRAM chain of its own, with 7 to 15 witnesses who all
//! have a bond on the main network. It issues nothing: coins are locked
//! in the zone's reserve on the main network ([`MainSide`]), appear in
//! the zone ([`ZoneSide`]), and disappear there before they are paid out
//! again here. The main network pays only what is in that one reserve,
//! so nothing that happens in a zone, not even all its witnesses
//! cheating together, can create a coin or touch another zone.
//!
//! What a user of a zone does trust: that no more than two thirds of its
//! witnesses cheat together. They could sign one false history and empty
//! the reserve, and would keep their bonds: nothing here can prove a
//! single certified block false. What can be shown, in the delay before
//! every payout, is a contradiction: two histories or two votes. That
//! costs the bonds. The reserve is never larger than a third of them.

mod main_side;
mod records;
mod zone_side;

pub use main_side::{keys, MainSide, Phase};
pub use records::*;
pub use zone_side::{exit_key, ZoneSide};

/// Fewest and most witnesses. The upper limit is what fits, with the
/// opener, into the signatures of one transaction.
pub const MIN_WITNESSES: usize = 7;
pub const MAX_WITNESSES: usize = 15;
/// Epochs between a claim on the main network and its payout. Shorter
/// than the waiting time of a bond, so a cheater's bond is still there.
pub const EXIT_EPOCHS: u64 = 2;
/// Epochs in which a newer header can be shown before a zone that
/// stopped or contradicted itself is closed.
pub const CLOSE_EPOCHS: u64 = 24;
/// Smallest amount that can cross, in micro-BHRAM.
pub const MIN_CROSSING: u64 = 100 * bhram_core::params::MIN_FEE_MICRO;
/// The reserve may be at most one part in this many of the bonds.
pub const BOND_COVER: u64 = 3;

// Transaction kinds. 32 to 37 belong to the private pool, 40 to 46 to
// offline cash, 56 to 63 to programs, 64 to 71 to islands.
pub const OPEN: u8 = 48;
pub const ENTER: u8 = 49;
pub const CLAIM: u8 = 50;
pub const COLLECT: u8 = 51;
pub const CANCEL: u8 = 52;
pub const HEADER: u8 = 53;
pub const CONFLICT: u8 = 54;
pub const DOUBLE_VOTE: u8 = 55;
pub const CLAIM_NOTE: u8 = 47;
// Inside a zone:
pub const IMPORT: u8 = 38;
pub const LEAVE: u8 = 39;
