//! The parts that plug into the ledger, and what this node remembers
//! about them for its API.
use bhram_core::{Block, Decode, Encode, Hash32, OwnerCommit, Payload};
use bhram_offline::module::{self as offline, Call};
use bhram_offline::Offline;
use bhram_store::{Store, StoreError};
use bhram_ledger::{Genesis, Ledger, Module, ModuleId, ModuleVersion};
use std::sync::Arc;

/// Every module of this program. Adding one is one line here; every new
/// genesis lists them, and a node whose list differs from its genesis
/// refuses to start.
pub fn all() -> Vec<Arc<dyn Module>> {
    vec![Arc::new(Offline::default())]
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

fn record_of(l: &Ledger, id: ModuleId, key: &Hash32) -> Option<Vec<u8>> {
    l.prove_module(id, key).map(|p| p.value)
}

/// What the modules' transactions in this block did, for the lists
/// above. `after` is the state after it.
pub fn index(
    store: &Store,
    block: &Block,
    after: &Ledger,
) -> Result<Vec<(Vec<u8>, Vec<u8>)>, StoreError> {
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for tx in &block.txs {
        let Payload::Module { kind, body } = &tx.payload else {
            continue;
        };
        if offline::KINDS.contains(kind) {
            if let Ok(call) = Call::parse(*kind, body) {
                offline_facts(store, &call, after, &mut out)?;
            }
        }
    }
    Ok(out)
}

fn offline_facts(
    store: &Store,
    call: &Call,
    after: &Ledger,
    out: &mut Vec<(Vec<u8>, Vec<u8>)>,
) -> Result<(), StoreError> {
    let get = |key: Hash32| record_of(after, ModuleId::Offline, &key);
    match call {
        Call::Device { owner, device, .. } => {
            let key = [device_prefix(&owner.0).as_slice(), &device.0].concat();
            out.push((key, vec![]));
        }
        Call::Issue { owner, .. } => {
            // Numbered from 1; this block may have made several.
            let prefix = lot_prefix(&owner.0);
            let ours = |k: &[u8]| -> Option<u64> {
                Some(u64::from_be_bytes(k.strip_prefix(prefix.as_slice())?.try_into().ok()?))
            };
            let stored = match store.index_last(&prefix, 1)?.first() {
                Some((k, _)) => k.as_slice().try_into().map_or(0, u64::from_be_bytes),
                None => 0,
            };
            let mut n = out.iter().filter_map(|(k, _)| ours(k)).fold(stored, u64::max);
            loop {
                n = n.saturating_add(1);
                let id = offline::lot_id(owner, n);
                if get(offline::lot_key(&id)).is_none() {
                    break;
                }
                out.push(([prefix.as_slice(), &n.to_be_bytes()].concat(), id.0.to_vec()));
            }
        }
        _ => {}
    }
    for phone in offline::may_flag(call) {
        let wallet = get(offline::device_key(&phone))
            .and_then(|b| offline::Device::from_bytes(&b).ok())
            .map(|d| d.owner);
        for who in [Some(phone), wallet].into_iter().flatten() {
            let key = offline::flag_key(&who);
            // Known ones keep their first entry in the store.
            if get(key).is_some() {
                out.push(([FLAG_PREFIX, &key.0].concat(), OwnerCommit::to_bytes(&who)));
            }
        }
    }
    Ok(())
}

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
