//! Light slips, armed money and the pocket. The design, with sizes,
//! states, failure cases and attacks, is `docs/SLIPS.md`.
//!
//! Nothing here is connected to the ledger yet: slips need the vote and
//! a changed pool circuit, the pocket needs the vote. The armed-money
//! contract runs on today's BHRAM Script. No outside review.
#![forbid(unsafe_code)]

pub mod armed;
mod hash;
pub mod note;
pub mod onetime;
pub mod packer;
pub mod payment;
pub mod pen;
pub mod pocket;
pub mod slip;

pub use note::{NoteKeys, NoteNumber, NoteTag};
pub use payment::{Intake, Offer, Payment, PaymentId, Refusal, Verdict};
pub use slip::{Slip, SlipId};
