//! Zones: separate sets of coins beside the main network, moved in
//! steps. The rules, their costs and the attacks are in docs/ZONES2.md.
//!
//! A zone's coins are locked in one reserve on the main network, which
//! keeps nothing of the zone but the root of a hash tree and what waits
//! to go in. A step carries the zone's payments and the opened parts of
//! the tree. **Every member of the main network computes every step
//! himself** ([`Rules::run`]) before he votes for the block with it; a
//! wrong step is a wrong block. So a zone's witnesses have nobody's
//! money in their hands. They choose the order and can be slow; when
//! they are too slow, anybody may take over ([`MainSide::check_author`]).
//!
//! There is no chain, no vote and no certificate inside a zone, and no
//! waiting time on the way out.

mod book;
mod desk;
mod main_side;
mod records;
mod rules;
mod tree;
mod wallet;

pub use book::{Book, Made};
pub use desk::{look, offer, Desk, Offer, OfferError, Order};
pub use main_side::{keys, MainSide, Status};
pub use records::*;
pub use rules::{entry_note, full_digest, network_of, Outcome, Rules};
pub use tree::{Tree, TreeError};
pub use wallet::{draft, move_in, past_the_witnesses, Go};

/// Fewest and most witnesses. The upper limit is what fits, with the
/// opener, into the signatures of one transaction.
pub const MIN_WITNESSES: usize = 7;
pub const MAX_WITNESSES: usize = 15;
/// A witness has the zone to himself for this many blocks, then the
/// next one.
pub const TURN_BLOCKS: u64 = 4;
/// What waits at the door is overdue this many epochs after it came:
/// at least one whole epoch. Then anybody may make the zone's steps.
pub const DUE_EPOCHS: u64 = 2;
/// Most waiting items one step takes.
pub const MAX_TAKEN: u32 = 64;
/// Smallest amount that can go in, in micro-BHRAM. Going out has no
/// limit but the fee, so nothing is ever trapped for being small.
pub const MIN_ENTRY: u64 = 100 * ITEM_FEE;
/// What every item at the door brings along for the step that takes it:
/// from the coins themselves, or paid with a brought payment. So a step
/// always pays for itself, whoever makes it.
pub const ITEM_FEE: u64 = bhram_core::params::MIN_FEE_MICRO;
/// All zones together may use this many bytes a second: a tenth of a
/// member's line of 20 Mbit/s.
pub const ZONE_BYTES_PER_SEC: u64 = 250_000;
/// Unused room is saved up to this much.
pub const MAX_ROOM: u64 = 1_000_000;
/// The last part of it, one largest step, is only for zones that are
/// late: busy zones cannot hold up anybody's way out.
pub const LATE_ROOM: u64 = bhram_core::params::MAX_TX_BYTES as u64;
/// Limits of a payment brought to the door of a zone, so that it always
/// fits into one step with the parts of the tree it needs.
pub const MAX_ASK_BYTES: usize = 120 * 1024;
pub const MAX_ASK_NOTES: usize = 64;

// Transaction kinds on the main network.
pub const OPEN: u8 = 48;
pub const ENTER: u8 = 49;
pub const ASK: u8 = 50;
pub const STEP: u8 = 51;
/// Never in a block: a zone payment on its way to the witnesses, in the
/// form of a main transaction so that every road for those carries it.
pub const OFFER: u8 = 47;
/// The one kind inside a zone besides a transfer.
pub const LEAVE: u8 = 39;
