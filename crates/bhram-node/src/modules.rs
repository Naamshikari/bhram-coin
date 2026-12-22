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
    let mut v: Vec<_> = all()
        .iter()
        .map(|m| ModuleVersion {
            id: m.id(),
            version: m.version(),
        })
        .collect();
    v.sort_unstable();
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

pub fn record_proof(l: &Ledger, id: u8, key: [u8; 32]) -> Option<bhram_ledger::ModuleProof> {
    l.prove_module(ModuleId::from_u8(id)?, &Hash32(key))
}
