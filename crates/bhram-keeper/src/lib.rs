//! A node's share of history, in pieces. See docs/PIECES.md.
//!
//! [`Shelf`] is the disk: columns of closed epochs in a file of their own.
//! [`Keeper`] fills it from the node's blocks or from its neighbours,
//! answers the neighbours, and says which blocks may be dropped because
//! enough of their pieces were shown to be elsewhere.
//!
//! Neither knows how blocks are agreed on or how messages travel: the node
//! brings its blocks ([`Blocks`]) and its neighbours ([`Peers`]).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod keeper;
mod press;
mod shelf;
mod talk;

pub use keeper::{Blocks, Keeper, Peers, Report, CONFIRM_COLUMNS, CONFIRM_PEERS};
pub use shelf::{Shelf, ShelfError};
pub use talk::Peer;
