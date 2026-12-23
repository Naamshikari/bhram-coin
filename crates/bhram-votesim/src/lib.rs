//! BHRAM's vote on a simulated network.
//!
//! Every member runs the real engine of `bhram-vote`: his book, his
//! streams, his votes, the records. Simulated are the lines, the
//! distances, the clocks, the disks and the computing time. One seed
//! decides everything, so every run can be repeated.

pub mod gossip;
pub mod net;
pub mod plan;
pub mod report;
pub mod rng;
pub mod sched;
pub mod world;

mod chain;
mod member;
mod phone;
mod reader;
