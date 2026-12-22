//! What a node keeps of an epoch's pool proofs, and when it may drop them.
//!
//! Blocks and payments never wait for this. A payment enters here only
//! after the ledger accepted its block, which means its raw proof was
//! checked. Records may come late, never, or be wrong.

use crate::epoch::{Checker, FoldError, Payment, Record};
use bhram_private::proof::Proof;

/// Raw proofs are kept at least this many blocks after their epoch ended,
/// covered or not, so that others can still fetch and check them.
pub const RETENTION_BLOCKS: u64 = 2 * 86_400;

struct Entry {
    payment: Payment,
    raw: Option<Proof>,
    covered: bool,
}

/// One epoch.
pub struct EpochProofs {
    epoch: u64,
    entries: Vec<Entry>,
    /// Height of the epoch's last block once it is final.
    closed: Option<u64>,
    records: Vec<Record>,
}

impl EpochProofs {
    pub fn new(epoch: u64) -> Self {
        Self { epoch, entries: vec![], closed: None, records: vec![] }
    }

    /// The next payment of the epoch in block order. The raw proof is
    /// checked here too: nothing unproven gets in.
    pub fn add(&mut self, payment: Payment, raw: Proof) -> Result<(), FoldError> {
        if self.closed.is_some() {
            return Err(FoldError::Coverage);
        }
        bhram_private::second::verify(&payment.statement, &raw)
            .map_err(|_| FoldError::BadRawProof(self.entries.len()))?;
        self.entries.push(Entry { payment, raw: Some(raw), covered: false });
        Ok(())
    }
    pub fn close(&mut self, last_height: u64) {
        self.closed.get_or_insert(last_height);
    }

    /// Take a record from anyone. A wrong one changes nothing.
    pub fn accept(&mut self, checker: &Checker, record: Record) -> Result<(), FoldError> {
        // Only a finished epoch has a fixed list of payments.
        if self.closed.is_none() || record.epoch != self.epoch {
            return Err(FoldError::Coverage);
        }
        let first = record.first as usize;
        let range = first
            .checked_add(record.count as usize)
            .and_then(|end| self.entries.get(first..end))
            .ok_or(FoldError::Coverage)?;
        let payments: Vec<Payment> = range.iter().map(|e| e.payment.clone()).collect();
        checker.check(&record, &payments)?;
        for e in self.entries.iter_mut().skip(first).take(payments.len()) {
            e.covered = true;
        }
        if !self.records.contains(&record) {
            self.records.push(record);
        }
        Ok(())
    }

    /// Drop raw proofs that a verified record covers, after the window.
    /// Returns how many were dropped.
    pub fn prune(&mut self, height: u64) -> usize {
        let due = self
            .closed
            .and_then(|h| h.checked_add(RETENTION_BLOCKS))
            .is_some_and(|due| height >= due);
        if !due {
            return 0;
        }
        self.entries
            .iter_mut()
            .filter(|e| e.covered)
            .filter_map(|e| e.raw.take())
            .count()
    }

    /// The next stretch without a record, for a compactor.
    pub fn uncovered(&self, most: usize) -> Option<(u32, Vec<&Payment>, Vec<&Proof>)> {
        self.closed?;
        let first = self.entries.iter().position(|e| !e.covered)?;
        let run = self.entries[first..]
            .iter()
            .take(most)
            .take_while(|e| !e.covered)
            .filter_map(|e| Some((&e.payment, e.raw.as_ref()?)));
        let (payments, proofs) = run.unzip();
        Some((u32::try_from(first).ok()?, payments, proofs))
    }
    pub fn records(&self) -> &[Record] {
        &self.records
    }
    pub fn raw(&self, position: usize) -> Option<&Proof> {
        self.entries.get(position)?.raw.as_ref()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// A new node's check of an old epoch: every payment must be covered by
/// a valid record or come with its valid raw proof. `payments` are taken
/// from the blocks, in order; records and raw proofs from anyone.
pub fn sync(
    checker: &Checker,
    epoch: u64,
    payments: &[Payment],
    records: &[Record],
    raw: &[Option<Proof>],
) -> Result<(), FoldError> {
    if raw.len() != payments.len() {
        return Err(FoldError::Coverage);
    }
    let mut proven = vec![false; payments.len()];
    for r in records {
        if r.epoch != epoch {
            return Err(FoldError::Coverage);
        }
        let first = r.first as usize;
        let end = first.saturating_add(r.count as usize);
        let range = payments.get(first..end).ok_or(FoldError::Coverage)?;
        checker.check(r, range)?;
        proven[first..end].fill(true);
    }
    for (i, ((p, raw), proven)) in payments.iter().zip(raw).zip(proven).enumerate() {
        if proven {
            continue;
        }
        let raw = raw.as_ref().ok_or(FoldError::Coverage)?;
        bhram_private::second::verify(&p.statement, raw).map_err(|_| FoldError::BadRawProof(i))?;
    }
    Ok(())
}
