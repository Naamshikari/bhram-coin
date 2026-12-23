//! The parts that plug into the ledger, and what this node remembers
//! about them for its API.
use bhram_core::{Block, Decode, Encode, Hash32, OwnerCommit, Payload};
use bhram_island::module::Islands;
use bhram_offline::module::{self as offline, Call};
use bhram_offline::module::Offline;
use bhram_private::module::PrivatePool;
use bhram_programs::{Programs, Run, Step};
use bhram_private::state::{meta_key, public_deposit, stopped, Meta, Stop};
use bhram_selfname::SelfName;
use bhram_private::Compact;
use bhram_store::{Store, StoreError};
use bhram_ledger::{Genesis, Ledger, Module, ModuleId, ModuleVersion};
use std::sync::Arc;

/// Every module of this program. Adding one is one line here; every new
/// genesis lists them, and a node whose list differs from its genesis
/// refuses to start.
pub fn all() -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(PrivatePool),
        Arc::new(Offline::default()),
        Arc::new(Programs),
        Arc::new(Islands::new(bhram_island::Params::V1)),
        Arc::new(SelfName::default()),
    ]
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

/// Did the ledger refuse a payment because the two verifiers of its proof
/// disagree?
pub fn is_disagreement(e: &bhram_ledger::Error) -> bool {
    bhram_private::module::is_disagreement(e) || bhram_selfname::module::is_disagreement(e)
}

/// The record that stops the arming of self-naming notes, if there is one.
pub fn arming_stop(l: &Ledger) -> Option<Stop> {
    let store = l.module_store(ModuleId::SelfName)?;
    bhram_selfname::state::stopped(store)
        .inspect_err(|e| tracing::error!(error = %e, "the stop record of self-naming notes is damaged"))
        .ok()
        .flatten()
}
/// The record that stops the private pool, if there is one. Only the
/// chain can stop it, so all nodes do so in the same block.
pub fn pool_stop(l: &Ledger) -> Option<Stop> {
    let store = l.module_store(ModuleId::PrivatePool)?;
    stopped(store)
        .inspect_err(|e| tracing::error!(error = %e, "the private pool's stop record is damaged"))
        .ok()
        .flatten()
}
pub fn tell_pool_stop(s: &Stop) {
    tracing::error!(
        height = s.height,
        dispute = %s.dispute,
        accepted = ?s.accepted,
        "the private pool is stopped: its two verifiers disagree about a proof"
    );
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

/// Contracts by a key in their terms; the contract's id follows.
pub fn party_prefix(who: &[u8; 32]) -> Vec<u8> {
    [b"programs/party/", who.as_slice()].concat()
}

fn record_of(l: &Ledger, id: ModuleId, key: &Hash32) -> Option<Vec<u8>> {
    l.prove_module(id, key).map(|p| p.value)
}

/// Keys and values for the store's index.
pub type Entries = Vec<(Vec<u8>, Vec<u8>)>;

/// What the modules' transactions in this block did, for the lists
/// above. `after` is the state after it.
pub fn index(
    store: &Store,
    block: &Block,
    after: &Ledger,
) -> Result<Entries, StoreError> {
    let mut out: Entries = Vec::new();
    let mut feed = Feed::open(store)?;
    let entry = |tx: [u8; 32], c: &Compact| FeedEntry {
        height: block.header.height,
        time_ms: block.header.time_ms,
        tx,
        raw: c.to_bytes(),
    };
    // What other modules paid in stands between the pool's own payments, in
    // the order in which it happened; no transaction of the pool shows it.
    let deposits = |feed: &mut Feed, out: &mut Vec<_>| {
        let pool = after.module_store(ModuleId::PrivatePool);
        while let Some(c) = pool.and_then(|p| public_deposit(p, feed.count)) {
            out.push(feed.next(&entry([0; 32], &c)));
        }
    };
    for tx in &block.txs {
        let Payload::Module { kind, body } = &tx.payload else {
            continue;
        };
        if bhram_private::KINDS.contains(kind) {
            // It is final, so it parses.
            if let Ok((body, _)) = bhram_private::body::parse(tx) {
                deposits(&mut feed, &mut out);
                out.push(feed.next(&entry(tx.hash().0, &Compact::of(&body))));
            }
        }
        if offline::KINDS.contains(kind) {
            if let Ok(call) = Call::parse(*kind, body) {
                offline_facts(store, &call, after, &mut out)?;
            }
        }
        if *kind == bhram_programs::RUN {
            if let (Ok(run), Some(all)) = (Run::from_bytes(body), after.module_store(ModuleId::Programs)) {
                for (i, step) in (0u32..).zip(&run.steps) {
                    let Step::Create { .. } = step else { continue };
                    let id = bhram_programs::instance_id(&tx.hash().0, i);
                    for who in bhram_programs::parties(all, &id) {
                        out.push(([party_prefix(&who.0).as_slice(), &id.0].concat(), vec![]));
                    }
                }
            }
        }
    }
    deposits(&mut feed, &mut out);
    if feed.grew {
        let counted = record_of(after, ModuleId::PrivatePool, &meta_key())
            .and_then(|b| Meta::from_bytes(&b).ok())
            .map(|m| m.payments);
        if counted != Some(feed.count) {
            // A wallet would refuse this list, so it should be seen here.
            tracing::error!(listed = feed.count, ?counted, "the private feed has gaps");
        }
    }
    Ok(out)
}

struct Feed {
    count: u64,
    grew: bool,
}
impl Feed {
    fn open(store: &Store) -> Result<Self, StoreError> {
        Ok(Self {
            count: feed_count(store)?,
            grew: false,
        })
    }
    fn next(&mut self, e: &FeedEntry) -> (Vec<u8>, Vec<u8>) {
        self.count = self.count.saturating_add(1);
        self.grew = true;
        ([FEED_PREFIX, &self.count.to_be_bytes()].concat(), e.to_bytes())
    }
}
/// Payments of the private pool listed so far.
pub fn feed_count(store: &Store) -> Result<u64, StoreError> {
    match store.index_last(FEED_PREFIX, 1)?.first() {
        None => Ok(0),
        Some((k, _)) => k
            .as_slice()
            .try_into()
            .map(u64::from_be_bytes)
            .map_err(|_| StoreError::Corrupt("a key of the private feed".into())),
    }
}

fn offline_facts(
    store: &Store,
    call: &Call,
    after: &Ledger,
    out: &mut Entries,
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
    /// Zero if another part of the ledger paid into the pool by itself.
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

#[cfg(test)]
mod tests;
