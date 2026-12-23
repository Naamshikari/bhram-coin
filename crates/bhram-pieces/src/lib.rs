//! History in coded pieces. See docs/PIECES.md.
//!
//! A byte string is cut into 96 columns, any 32 of which give it back
//! ([`code`]). A [`Sealer`] commits to the columns of a whole epoch, block
//! by block; a [`CellProof`] shows 256 bytes of one column under that
//! commitment. [`assign`] says which member keeps which columns, [`ask`]
//! which cell it is asked for, [`check`] which old proof it re-checks.
//!
//! Pure: no clock, no randomness of its own, no files, no network.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod ask;
pub mod assign;
pub mod check;
pub mod code;
mod error;
mod restore;
mod seal;

pub use assign::{base, columns_of, load, COPIES};
pub use code::{cut, COLUMNS, DATA};
pub use error::{Error, Result};
pub use restore::{repair, restore, Restored, Uncut};
pub use seal::{column_root, column_roots, part_top, CellProof, Seal, Sealer, CELL_BYTES, PART_BYTES};
