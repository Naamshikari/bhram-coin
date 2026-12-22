//! Chronofold lab: small, seeded experiments that could kill the online design.
//!
//! Nothing here is cryptography. Signatures are modelled as facts that cannot be
//! forged, proofs as checks that cannot be fooled. What is tested is the logic
//! of who signs what, when, and what an adversary below one third of the bonded
//! weight can still do with message delays, forks and handovers.
#![forbid(unsafe_code)]

pub mod cost;
pub mod eras;
pub mod latency;
pub mod pay;
pub mod rivals;
pub mod rng;
pub mod sample;
