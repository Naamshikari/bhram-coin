//! Two phones without internet pay through a third one that has it. The
//! design, its limits and what is missing: docs/NEIGHBOUR.md.
//!
//! No radio, clock, disk or randomness in here: bytes, times and random
//! numbers come in, bytes go out.
//!
//! * [`envelope`]: what the helper carries and cannot read.
//! * [`light`]: the payee's own check of a count, without the records.
//! * [`purchase`]: never the same money twice, whatever gets lost.
//! * [`helper`]: what the third phone is willing to do.
//! * [`sound`]: the melody. A hint of nearness, never a proof.

pub mod envelope;
pub mod helper;
pub mod light;
pub mod purchase;
pub mod sound;
