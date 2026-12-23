//! Payments waiting for a block. Bounded, one per note, public or private,
//! best fee first.
use bhram_core::{Encode, ModuleProof, NoteId, OwnerCommit, Payload, Tx, TxHash};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const MAX_TXS: usize = 5_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;

/// What only one waiting transaction may have.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Used {
    Note(NoteId),
    /// Nullifier of a private note.
    Private([u8; 32]),
    /// The one place for a sort of notice by a validator: they cost nothing.
    Notice(u8, OwnerCommit),
}
/// Everything `tx` uses up.
pub fn used(tx: &Tx) -> Vec<Used> {
    let mut all: Vec<_> = tx.inputs.iter().map(|i| Used::Note(i.note)).collect();
    // Anything but a payment of the private pool does not parse.
    if let Ok((body, _)) = bhram_private::body::parse(tx) {
        all.extend(body.nullifiers.map(Used::Private));
    }
    if first(tx) {
        let who = match &tx.payload {
            Payload::Evidence(pair) => Some(pair.0.validator),
            // One key may answer for many stakes.
            Payload::DutyAnswer { stake, .. } => Some(OwnerCommit(stake.0)),
            _ => tx.signer_commits().first().copied(),
        };
        all.extend(who.map(|w| Used::Notice(tx.kind().number(), w)));
    }
    all
}

#[derive(Clone)]
pub struct Entry {
    pub tx: Arc<Tx>,
    pub hash: TxHash,
    pub raw: Arc<Vec<u8>>,
    pub used: Vec<Used>,
    /// Still on its quiet first leg: only this node's owner may see it.
    pub quiet: bool,
    /// Order of arrival.
    seq: u64,
    /// Fee per 1000 bytes.
    rate: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    New,
    /// Was here; now public.
    Published,
    Known,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Another waiting payment spends the same coins, or a notice of the
    /// same sort by the same validator waits already.
    Conflict,
    Full,
}

/// The ledger lets only these be free: proofs of a fault or a break,
/// validators' notices, and test coins. All but the last go before every
/// payment. Without them the network would stop one day, or not lock when it
/// has to, and nobody could pay to keep them out: a block takes few of them.
fn first(tx: &Tx) -> bool {
    tx.fee.is_zero() && !matches!(tx.payload, Payload::Faucet { .. })
}
#[derive(Default)]
pub struct Pool {
    by_hash: HashMap<TxHash, Entry>,
    by_use: HashMap<Used, TxHash>,
    /// Best first: highest rate, then oldest.
    order: BTreeMap<(std::cmp::Reverse<u64>, u64), TxHash>,
    bytes: usize,
    seq: u64,
}

impl Pool {
    pub fn len(&self) -> usize {
        self.by_hash.len()
    }
    pub fn get(&self, h: &TxHash) -> Option<&Entry> {
        self.by_hash.get(h)
    }

    /// The waiting payments that `tx` takes the place of; a refusal if it
    /// may not. Only in the private pool does a higher fee do that: fees
    /// there come in a few steps, so a note can be paid with again only a
    /// few times.
    pub fn room_for(&self, tx: &Tx, used: &[Used]) -> Result<Vec<TxHash>, Refusal> {
        let mut out: Vec<TxHash> = used.iter().filter_map(|u| self.by_use.get(u)).copied().collect();
        out.sort_unstable();
        out.dedup();
        let private = |t: &Tx| t.inputs.is_empty() && bhram_private::body::parse(t).is_ok();
        let beats = |h: &TxHash| {
            self.by_hash.get(h).is_none_or(|e| private(&e.tx) && tx.fee > e.tx.fee)
        };
        if out.is_empty() || (private(tx) && out.iter().all(beats)) {
            Ok(out)
        } else {
            Err(Refusal::Conflict)
        }
    }

    /// `tx` has passed `Ledger::check_tx`.
    pub fn add(&mut self, tx: Tx, quiet: bool) -> Result<Added, Refusal> {
        let hash = tx.hash();
        if let Some(e) = self.by_hash.get_mut(&hash) {
            return Ok(if e.quiet && !quiet {
                e.quiet = false;
                Added::Published
            } else {
                Added::Known
            });
        }
        let used = used(&tx);
        for old in self.room_for(&tx, &used)? {
            self.remove(&old);
        }
        let raw = Arc::new(tx.to_bytes());
        let size = u64::try_from(raw.len()).unwrap_or(u64::MAX).max(1);
        let rate = if first(&tx) {
            u64::MAX
        } else {
            tx.fee.micro().saturating_mul(1000).checked_div(size).unwrap_or(0)
        };
        while self.by_hash.len() >= MAX_TXS || self.bytes.saturating_add(raw.len()) > MAX_BYTES {
            let Some((key, last)) = self.order.last_key_value().map(|(k, h)| (*k, *h)) else {
                return Err(Refusal::Full);
            };
            if key.0 .0 >= rate {
                return Err(Refusal::Full);
            }
            self.remove(&last);
        }
        self.seq = self.seq.saturating_add(1);
        for u in &used {
            self.by_use.insert(*u, hash);
        }
        self.bytes = self.bytes.saturating_add(raw.len());
        self.order.insert((std::cmp::Reverse(rate), self.seq), hash);
        self.by_hash.insert(
            hash,
            Entry {
                tx: Arc::new(tx),
                hash,
                raw,
                used,
                quiet,
                seq: self.seq,
                rate,
            },
        );
        Ok(Added::New)
    }
    pub fn remove(&mut self, h: &TxHash) -> Option<Entry> {
        let e = self.by_hash.remove(h)?;
        for u in &e.used {
            self.by_use.remove(u);
        }
        self.order.remove(&(std::cmp::Reverse(e.rate), e.seq));
        self.bytes = self.bytes.saturating_sub(e.raw.len());
        Some(e)
    }

    pub fn has_public(&self) -> bool {
        self.by_hash.values().any(|e| !e.quiet)
    }
    /// Best public ones: up to `max` bytes that carry a proof and as much
    /// that do not. A block takes few proofs, so counted together they could
    /// leave no place for anything else.
    pub fn candidates(&self, max: usize) -> Vec<Tx> {
        let (mut with, mut without) = (0usize, 0usize);
        let mut out = Vec::new();
        for e in self.order.values().filter_map(|h| self.by_hash.get(h)) {
            if e.quiet {
                continue;
            }
            let sum = match e.tx.proof {
                ModuleProof::None => &mut without,
                _ => &mut with,
            };
            let after = sum.saturating_add(e.raw.len());
            if after <= max {
                *sum = after;
                out.push(e.tx.as_ref().clone());
            }
        }
        out
    }
    pub fn all(&self) -> Vec<Entry> {
        self.by_hash.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_core::*;
    use bhram_private::sealed::Sealed;
    use bhram_private::Body;

    fn tx(note: u8, fee: u64) -> Tx {
        let unlock = Unlock::Key;
        Tx::new(
            GenesisHash::ZERO,
            Payload::Transfer,
            vec![TxIn {
                note: NoteId([note; 32]),
                unlock,
            }],
            vec![],
            Amount::from_micro(fee).unwrap(),
            0,
        )
    }

    #[test]
    fn best_fee_first_one_per_note_quiet_hidden() {
        let mut p = Pool::default();
        assert_eq!(p.add(tx(1, 10), false), Ok(Added::New));
        assert_eq!(p.add(tx(2, 30), false), Ok(Added::New));
        assert_eq!(p.add(tx(3, 20), true), Ok(Added::New));
        assert_eq!(p.add(tx(1, 99), false), Err(Refusal::Conflict));
        assert_eq!(p.add(tx(2, 30), false), Ok(Added::Known));
        let fees = |p: &Pool| -> Vec<u64> {
            p.candidates(1 << 20).iter().map(|t| t.fee.micro()).collect()
        };
        assert_eq!(fees(&p), [30, 10]);
        assert_eq!(p.add(tx(3, 20), false), Ok(Added::Published));
        assert_eq!(fees(&p), [30, 20, 10]);
        p.remove(&tx(2, 30).hash());
        assert_eq!(fees(&p), [20, 10]);
        assert_eq!(p.add(tx(2, 5), false), Ok(Added::New), "its note is free again");
    }

    #[test]
    fn a_dispute_goes_before_every_payment() {
        let mut p = Pool::default();
        p.add(tx(1, 1_000_000), false).unwrap();
        let about = Payload::Module { kind: bhram_private::DISPUTE, body: vec![0; 212] };
        let t = Tx::new(GenesisHash::ZERO, about, vec![], vec![], Amount::ZERO, 0);
        assert_eq!(p.add(t.clone(), false), Ok(Added::New));
        assert_eq!(p.candidates(1 << 20)[0].hash(), t.hash());
    }

    fn private(nullifiers: [u8; 2], fee: u64, mark: u8, proof: usize) -> Tx {
        let sealed = || Sealed::from_bytes(&vec![1; Sealed::BYTES]).unwrap();
        let body = Body {
            root: [mark; 32],
            tree: 0,
            nullifiers: nullifiers.map(|n| [n; 32]),
            commitments: [[3; 32], [4; 32]],
            sealed: [sealed(), sealed()],
            deposit: Amount::ZERO,
        };
        let payload = Payload::Module { kind: bhram_private::TRANSFER, body: body.to_bytes() };
        let fee = Amount::from_micro(fee).unwrap();
        let end = bhram_private::state::END_MS;
        let mut t = Tx::new(GenesisHash::ZERO, payload, vec![], vec![], fee, end);
        t.proof = ModuleProof::Raw(vec![1; proof]);
        t
    }

    #[test]
    fn two_private_payments_of_one_note_do_not_both_wait() {
        let mut p = Pool::default();
        let first = private([1, 2], 10_000, 0, 100);
        assert_eq!(p.add(first.clone(), false), Ok(Added::New));
        for (n, other) in [[1, 9], [9, 1], [2, 9], [1, 2]].into_iter().enumerate() {
            let t = private(other, 10_000, 1 + n as u8, 100);
            assert_eq!(p.add(t, false), Err(Refusal::Conflict), "{other:?}");
        }
        assert_eq!(p.add(private([5, 6], 10_000, 1, 100), false), Ok(Added::New));
        // A higher step takes the place of the lower one, wholly.
        let more = private([2, 7], 40_000, 1, 100);
        assert_eq!(p.add(more.clone(), false), Ok(Added::New));
        assert!(p.get(&first.hash()).is_none() && p.get(&more.hash()).is_some());
        assert_eq!(p.add(first, false), Err(Refusal::Conflict));
        // Note 1 is free again.
        assert_eq!(p.add(private([1, 8], 10_000, 1, 100), false), Ok(Added::New));
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn proofs_leave_room_for_other_payments() {
        let mut p = Pool::default();
        for n in 0..50u8 {
            p.add(private([2 * n, 2 * n + 1], 640_000, 0, 1_000), false).unwrap();
        }
        let plain = tx(1, 10);
        p.add(plain.clone(), false).unwrap();
        let some = p.candidates(10_000);
        assert!(some.len() > 1 && some.len() < 10, "{}", some.len());
        assert!(some.iter().any(|t| t.hash() == plain.hash()));
    }

    /// Attack L3. Full blocks may not keep out what the network lives on.
    #[test]
    fn notices_go_before_payments_and_one_of_a_sort_waits() {
        let mut p = Pool::default();
        for i in 0..40u8 {
            let mut t = tx(i, 1_000);
            // A large one.
            let lock = Lock::MultiKey { threshold: 1, members: vec![OwnerCommit([1; 32]); 160] };
            let out = TxOut { value: Amount::ZERO, owner: OwnerCommit([1; 32]), lock: Some(lock) };
            t.outputs = vec![out; 32];
            assert_eq!(p.add(t, false), Ok(Added::New));
        }
        let k = KeyPair::device(&[1; 32], KeyRole::Validator).unwrap();
        let v = k.commit();
        let chain = LeaderChain { number: 1, first_height: 9, end: Hash32([3; 32]) };
        for payload in [
            Payload::RegisterChain { validator: v, chain },
            Payload::ChainCatchUp { validator: v, height: 9, value: Hash32([3; 32]) },
            Payload::EmergencyVote { validator: v, at_ms: 9 },
        ] {
            let mut t = Tx::new(GenesisHash::ZERO, payload, vec![], vec![], Amount::ZERO, 0);
            t.sign(&k).unwrap();
            assert_eq!(p.add(t.clone(), false), Ok(Added::New));
            let next = p.candidates(params::MAX_BLOCK_BYTES);
            assert!(next.iter().any(|x| x.hash() == t.hash()), "{:?}", t.kind());
        }
        // Free, so nobody may fill the pool with them.
        let again = Payload::EmergencyVote { validator: v, at_ms: 10 };
        let mut t = Tx::new(GenesisHash::ZERO, again, vec![], vec![], Amount::ZERO, 0);
        t.sign(&k).unwrap();
        assert_eq!(p.add(t, false), Err(Refusal::Conflict));
    }

    #[test]
    fn a_full_pool_keeps_the_better_payments() {
        let mut p = Pool::default();
        for i in 0..MAX_TXS as u64 {
            let mut t = tx(0, 1_000 + i);
            t.inputs[0].note.0[..8].copy_from_slice(&i.to_le_bytes());
            p.add(t, false).unwrap();
        }
        assert_eq!(p.add(tx(9, 500), false), Err(Refusal::Full));
        assert_eq!(p.add(tx(9, 900_000), false), Ok(Added::New));
        assert_eq!(p.len(), MAX_TXS);
        let bytes: usize = p.all().iter().map(|e| e.raw.len()).sum();
        assert_eq!(bytes, p.bytes);
    }
}
