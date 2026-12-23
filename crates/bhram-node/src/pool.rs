//! Payments waiting for a block. Bounded, one per note, best fee first.
use bhram_core::{Encode, NoteId, Tx, TxHash, TxKind};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const MAX_TXS: usize = 5_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct Entry {
    pub tx: Arc<Tx>,
    pub hash: TxHash,
    pub raw: Arc<Vec<u8>>,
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
    /// Another waiting payment spends the same coins.
    Conflict,
    Full,
}

#[derive(Default)]
pub struct Pool {
    by_hash: HashMap<TxHash, Entry>,
    by_note: HashMap<NoteId, TxHash>,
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
        if tx.inputs.iter().any(|i| self.by_note.contains_key(&i.note)) {
            return Err(Refusal::Conflict);
        }
        let raw = Arc::new(tx.to_bytes());
        let size = u64::try_from(raw.len()).unwrap_or(u64::MAX).max(1);
        // Proof of cheating or of a fault is free and goes first. Of a
        // module's transactions the ledger lets nothing else be free.
        let proves = match tx.kind() {
            TxKind::Evidence | TxKind::EchoEvidence | TxKind::LateReport => true,
            TxKind::Module(_) => tx.fee.is_zero(),
            _ => false,
        };
        let rate = if proves {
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
        for i in &tx.inputs {
            self.by_note.insert(i.note, hash);
        }
        self.bytes = self.bytes.saturating_add(raw.len());
        self.order.insert((std::cmp::Reverse(rate), self.seq), hash);
        self.by_hash.insert(
            hash,
            Entry {
                tx: Arc::new(tx),
                hash,
                raw,
                quiet,
                seq: self.seq,
                rate,
            },
        );
        Ok(Added::New)
    }
    pub fn remove(&mut self, h: &TxHash) -> Option<Entry> {
        let e = self.by_hash.remove(h)?;
        for i in &e.tx.inputs {
            self.by_note.remove(&i.note);
        }
        self.order.remove(&(std::cmp::Reverse(e.rate), e.seq));
        self.bytes = self.bytes.saturating_sub(e.raw.len());
        Some(e)
    }

    /// Of what goes into a block by itself.
    pub fn has_public(&self) -> bool {
        self.by_hash.values().any(|e| !e.quiet && e.tx.last_epoch == 0)
    }
    /// Best public ones, about `max` bytes.
    pub fn candidates(&self, max: usize) -> Vec<Tx> {
        let mut size = 0usize;
        let mut out = Vec::new();
        for e in self.order.values().filter_map(|h| self.by_hash.get(h)) {
            // What is voted on comes with its count, from the votes.
            if e.quiet || e.tx.last_epoch > 0 {
                continue;
            }
            size = size.saturating_add(e.raw.len());
            if size > max {
                break;
            }
            out.push(e.tx.as_ref().clone());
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
