//! The parts that plug into the ledger, and what this node remembers
//! about them for its API.
use bhram_core::Hash32;
use bhram_ledger::{Genesis, Ledger, Module, ModuleId, ModuleVersion};
use std::sync::Arc;

/// Every module of this program. Adding one is one line here; every new
/// genesis lists them, and a node whose list differs from its genesis
/// refuses to start.
pub fn all() -> Vec<Arc<dyn Module>> {
    vec![]
}
/// The list a new genesis carries.
pub fn versions() -> Vec<ModuleVersion> {
    let mut v: Vec<_> = all().iter().map(|m| ModuleVersion::of(m.as_ref())).collect();
    v.sort_by_key(|m| m.id);
    v
}
pub fn new_ledger(g: &Genesis) -> bhram_ledger::Result<Ledger> {
    Ledger::genesis_with(g, all())
}

/// Index of what belongs to an offline account. The ledger's own keys
/// are hashes and cannot be listed by owner.
pub fn device_prefix(owner: &[u8; 32]) -> Vec<u8> {
    [b"offline/device/", owner.as_slice()].concat()
}
/// Followed by a growing number, so the newest come last.
pub fn lot_prefix(owner: &[u8; 32]) -> Vec<u8> {
    [b"offline/lot/", owner.as_slice()].concat()
}
/// Followed by the ledger's record key; the value is who is flagged.
pub const FLAG_PREFIX: &[u8] = b"offline/flag/";

/// Payments of the private pool: the key goes on with their number from
/// 1, eight bytes big-endian, so that they stay in chain order.
pub const FEED_PREFIX: &[u8] = b"private/feed/";
pub struct FeedEntry {
    pub height: u64,
    pub time_ms: u64,
    pub tx: [u8; 32],
    /// The payment without its proof.
    pub raw: Vec<u8>,
}
impl FeedEntry {
    pub fn to_bytes(&self) -> Vec<u8> {
        [
            self.height.to_be_bytes().as_slice(),
            &self.time_ms.to_be_bytes(),
            &self.tx,
            &self.raw,
        ]
        .concat()
    }
    pub fn read(b: &[u8]) -> Option<Self> {
        let (height, b) = b.split_first_chunk()?;
        let (time_ms, b) = b.split_first_chunk()?;
        let (tx, raw) = b.split_first_chunk()?;
        Some(Self {
            height: u64::from_be_bytes(*height),
            time_ms: u64::from_be_bytes(*time_ms),
            tx: *tx,
            raw: raw.to_vec(),
        })
    }
}

pub fn record_proof(l: &Ledger, id: u8, key: [u8; 32]) -> Option<bhram_ledger::ModuleProof> {
    l.prove_module(ModuleId::from_u8(id)?, &Hash32(key))
}
