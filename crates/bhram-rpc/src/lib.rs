//! The node's JSON API.
//!
//! It can read public chain data and take signed transactions. It has
//! no command that spends, signs, stops or changes the node, so there is
//! no password to leak and nothing for a web page to abuse.
#![forbid(unsafe_code)]

use std::future::Future;
use std::pin::Pin;

mod types;
pub use types::*;

#[cfg(feature = "server")]
mod gate;
#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
pub use gate::ConnLimits;
#[cfg(feature = "server")]
pub use server::{router, serve, serve_visitors, Access, Limits, Options};

/// Largest transaction accepted, in bytes (hex doubles it).
pub use bhram_core::params::MAX_TX_BYTES;
pub const MAX_PAGE: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// The question is malformed.
    Bad(String),
    NotFound(&'static str),
    /// The node cannot answer right now; try again.
    Unavailable(String),
    /// Something broke. Details go to the log, not to the caller.
    Internal,
}
pub type ApiResult<T> = Result<T, ApiError>;

/// What a node provides. Called on blocking threads.
/// The time a validator's vote for the emergency lock should name. Votes
/// count together only for the same time, so without a wish it is the one
/// most others voted for, else two days ahead; always a whole hour, and
/// long enough for the 24 hours of notice. `now_ms`: time of the last block.
pub fn lock_time(asks: &[LockAsk], now_ms: u64, hours: Option<u64>) -> u64 {
    const HOUR: u64 = 3_600_000;
    let soonest = now_ms.saturating_add(24 * HOUR).saturating_add(5 * 60_000);
    let joined = asks.iter().find(|a| a.at_ms >= soonest).filter(|_| hours.is_none());
    joined.map_or_else(
        || {
            let wish = now_ms.saturating_add(hours.unwrap_or(48).saturating_mul(HOUR));
            wish.max(soonest).div_ceil(HOUR).saturating_mul(HOUR)
        },
        |a| a.at_ms,
    )
}

pub trait Api: Send + Sync + 'static {
    fn status(&self) -> ApiResult<Status>;
    fn genesis(&self) -> ApiResult<Genesis>;
    fn block(&self, height: u64) -> ApiResult<Block>;
    fn tx(&self, hash: [u8; 32]) -> ApiResult<Tx>;
    /// `after` is a note id from an earlier answer.
    fn notes(&self, address: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<Notes>;
    /// `before` is (height, index) from an earlier answer.
    fn history(
        &self,
        address: &str,
        before: Option<(u64, u32)>,
        limit: usize,
    ) -> ApiResult<History>;
    /// `None`: the set deciding the next block.
    fn validators(&self, height: Option<u64>) -> ApiResult<Validators>;
    fn positions(&self, address: &str) -> ApiResult<Positions>;
    fn note_proof(&self, id: [u8; 32]) -> ApiResult<NoteProof>;
    fn block_proof(&self, height: u64) -> ApiResult<BlockProof>;
    /// A payment that the record in this block booked.
    fn booked_proof(&self, height: u64, tx: [u8; 32]) -> ApiResult<BlockProof>;
    /// Payments to this address that are final by votes and in no block.
    fn incoming(&self, address: &str) -> ApiResult<Incoming>;
    /// The votes that make a payment final, with all that a wallet needs
    /// to check them against the block at `height`.
    fn count(&self, tx: [u8; 32]) -> ApiResult<BlockProof>;
    /// A payment and its count, from whoever was paid (P4).
    fn show_count(&self, raw: Vec<u8>) -> ApiResult<Incoming>;
    /// A booked payment as it was sent, as long as this node has it: a
    /// record keeps no signatures.
    fn signed_tx(&self, tx: [u8; 32]) -> ApiResult<SignedTx>;
    /// What the newest record says about a note; `height` is its block.
    fn note_mark(&self, id: [u8; 32]) -> ApiResult<BlockProof>;
    fn module_proof(&self, module: u8, key: [u8; 32]) -> ApiResult<ModuleProof>;
    fn offline_account(&self, address: &str) -> ApiResult<OfflineAccount>;
    /// `after` is a key from an earlier answer.
    fn offline_flags(&self, after: Option<[u8; 32]>, limit: usize) -> ApiResult<OfflineFlags>;
    /// Asset notes that contracts made. `after` is an id from an earlier
    /// answer.
    fn contracts_of(&self, address: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<Contracts>;
    fn asset_notes(&self, address: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<AssetNotes>;
    /// How much of a caller's allowance trying this call takes, in
    /// requests. Cheap to find out.
    fn preview_work(&self, raw: &[u8]) -> ApiResult<u32>;
    /// What a contract call would do now, signed by these.
    fn preview(&self, raw: Vec<u8>, signers: Vec<String>) -> ApiResult<Tried>;
    /// `after`: how many payments the caller has already.
    fn private_feed(&self, after: u64, limit: usize) -> ApiResult<PrivateFeed>;
    fn recovery(&self, address: &str) -> ApiResult<Recovery>;
    fn supply(&self) -> ApiResult<Supply>;
    fn epoch(&self) -> ApiResult<Epoch>;
    fn peers(&self) -> ApiResult<Peers>;
    /// The same bytes always give the same answer.
    fn submit(&self, raw: Vec<u8>) -> ApiResult<Submitted>;
    fn fee(&self, bytes: Option<u32>) -> ApiResult<Fee>;
    /// What happened after event number `after`; does not wait.
    fn events(&self, after: u64) -> ApiResult<Events>;
    /// Resolves once there is an event after that number.
    fn event_after(&self, after: u64) -> Pin<Box<dyn Future<Output = ()> + Send>>;
}
