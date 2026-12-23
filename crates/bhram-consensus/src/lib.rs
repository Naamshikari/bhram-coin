//! BHRAM consensus.
//!
//! The voting rules are not ours: they are Malachite's implementation of
//! Tendermint (`arc-malachitebft-core-consensus`), used unchanged. This
//! crate is everything around it: which bytes are signed, a log that
//! survives torn writes, the rule that a node restored from an old
//! backup stays quiet, block sync, and the step into the ledger.
//!
//! [`Engine`] does no I/O of its own and reads no clock. It is told what
//! time it is and what arrived, and answers with messages to send. The
//! node binary and the simulator run this same type.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod app;
mod ctx;
mod engine;
pub mod sync;
pub mod votes;
pub mod wal;
pub mod wire;

pub use app::{App, BlockStore, KeySigner, LedgerApp, MemStore, Signer, Stored, Tip, TxSource};
pub use engine::{Config, Engine, Fatal, Now, Output, PeerId, Status};
pub use wire::Msg;
