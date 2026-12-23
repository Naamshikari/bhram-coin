//! What happens when time enters a new epoch: pay the old one, then
//! choose who votes in the new one.

use crate::duty::{epoch_root, EpochRecord};
use crate::emission::{epoch_pool, open_part, share, split};
use crate::error::{Error, Result};
use crate::light::hashes_root;
use crate::params::*;
use crate::paid::{PayOpen, LATE_EPOCHS};
use crate::state::{add, sub, EpochSummary, Ledger, Payout, PayoutReason, Validator};
use crate::table::Table;
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, NoteId, OwnerCommit, PublicKeys, RecordNote};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

impl Ledger {
    /// Runs inside the block with the record of the epoch, after what the
    /// record books and before the block's transactions.
    pub(crate) fn close_epoch(&mut self, note: &RecordNote) -> Result<EpochSummary> {
        let closed = self.epoch;
        let reported = self.reporters(note);
        let summary = self.pay_epoch(closed, note.epoch, &reported)?;

        // Seal the epoch's blocks for later duty challenges. This block
        // already belongs to the new epoch.
        let record = EpochRecord {
            epoch: closed,
            first_height: self.epoch_first,
            opened_ms: self.epoch_opened_ms,
            blocks: self.epoch_bodies.len() as u64,
            root: epoch_root(&self.epoch_bodies),
            hashes: hashes_root(&self.epoch_hashes),
        };
        if record.blocks > 0 {
            self.epoch_table.insert(record.key(), record);
            self.epochs.insert_mut(record.first_height, record);
        }
        self.epoch_bodies = Arc::new(Vec::new());
        self.epoch_hashes = Arc::new(Vec::new());
        self.epoch = add(closed, 1)?;
        self.epoch_first = self.height;
        self.epoch_opened_ms = self.time_ms;
        let min = min_bond(self.totals.minted);
        if min > self.min_bond {
            self.old_min_bond = std::mem::replace(&mut self.min_bond, min);
            self.raised_ms = self.time_ms;
        }
        self.seed = None;

        self.turn_validators(note.epoch, &reported)?;
        // One vote a day, whatever the length of an epoch is.
        if self.epoch.is_multiple_of(lock_vote_epochs(self.genesis.epoch_ms)) {
            self.emergency.votes.clear();
        }
        self.answered = Table::new();
        self.audit()?;
        Ok(summary)
    }

    /// Validators behind the reports of a record, by name.
    fn reporters(&self, note: &RecordNote) -> BTreeSet<OwnerCommit> {
        note.reporters
            .iter()
            .filter_map(|k| self.key_owner.get(k).copied())
            .collect()
    }

    /// Each member has an equal part of the pool for its report. The part
    /// of whoever does not report is never issued: the others gain nothing
    /// by leaving a report out, and it can be shown later
    /// ([`Ledger::late_report`]).
    fn pay_epoch(
        &mut self,
        closed: u64,
        vote_epoch: u64,
        reported: &BTreeSet<OwnerCommit>,
    ) -> Result<EpochSummary> {
        // Whoever reported, cheaters left out.
        let mut voters: Vec<OwnerCommit> = Vec::new();
        // A starter without the present minimum saves up for it first.
        let mut saving: Vec<(OwnerCommit, u64)> = Vec::new();
        for id in reported {
            if let Some(v) = self.validators.get(id).filter(|v| !v.banned) {
                voters.push(self.heir(&v.owner));
                let short = self.min_bond.saturating_sub(v.bond);
                let saves = v.founding && self.starting();
                saving.push((*id, if saves { short } else { 0 }));
            }
        }
        let list = self.records.list(vote_epoch);
        let seats = list.map_or(1, |l| l.members().len().max(1)) as u64;

        // Fees.
        let fees = self.totals.fees;
        let insurance = share(fees, FEE_INSURANCE_BPS);
        // A fee cannot stay unissued: the part nobody claims is burned.
        let fee_each = share(fees, FEE_VALIDATOR_BPS) / seats;
        let paid = fee_each.saturating_mul(voters.len() as u64);
        let burned = sub(sub(fees, insurance, "fees")?, paid, "fees")?;
        self.totals.fees = 0;
        self.totals.insurance = add(self.totals.insurance, insurance)?;
        self.totals.burned = add(self.totals.burned, burned)?;

        // New units. Only the epoch being closed is paid, however long
        // the network may have stood still after it.
        let (pool, carry) =
            epoch_pool(self.totals.issued, self.genesis.epoch_ms, self.totals.carry)?;
        self.totals.carry = carry;
        let budget = open_part(pool, self.bonded_members());
        let duty_budget = share(budget, POOL_DUTY_BPS);
        let each = sub(budget, duty_budget, "pool")? / seats;
        let mut duty: Vec<(OwnerCommit, u64)> = Vec::new();
        for (id, weight) in self.answered.iter() {
            if let Some(s) = self.stakes.get(id) {
                duty.push((self.heir(&s.owner), *weight));
            }
        }
        let weights: Vec<u64> = duty.iter().map(|d| d.1).collect();
        let duty_pay = split(duty_budget, &weights);

        let vote_units = each.saturating_mul(voters.len() as u64);
        let new_units = add(vote_units, duty_pay.iter().sum())?;
        let open = PayOpen {
            each,
            paid: reported.clone(),
        };
        self.pay_open.insert(vote_epoch, open);
        self.pay_open.retain(|e, _| e.saturating_add(LATE_EPOCHS) > vote_epoch);
        self.totals.issued = add(self.totals.issued, new_units)?;
        self.totals.minted = add(self.totals.minted, new_units)?;

        let mut payouts = Vec::new();
        let mut into_bonds: Vec<(OwnerCommit, u64)> = Vec::new();
        let rows = voters
            .iter()
            .zip(&saving)
            .map(|(owner, s)| {
                let all = add(each, fee_each);
                let kept = all.as_ref().map_or(0, |a| s.1.min(*a));
                if kept > 0 {
                    into_bonds.push((s.0, kept));
                }
                (
                    *owner,
                    all.and_then(|a| sub(a, kept, "savings")),
                    PayoutReason::Votes,
                )
            })
            .chain(
                duty.iter()
                    .zip(&duty_pay)
                    .map(|(d, a)| (d.0, Ok(*a), PayoutReason::Duty)),
            );
        let rows: Vec<_> = rows.collect();
        for (name, amount) in into_bonds {
            if let Some(mut v) = self.validators.get(&name).cloned() {
                v.bond = add(v.bond, amount)?;
                self.totals.bonded = add(self.totals.bonded, amount)?;
                self.validators.insert(name, v);
            }
        }
        for (i, (owner, amount, reason)) in rows.into_iter().enumerate() {
            let amount = amount?;
            if amount == 0 {
                continue;
            }
            let id = NoteId(tagged_hash(
                "epoch-note",
                &[
                    &self.genesis_hash.0,
                    &closed.to_le_bytes(),
                    &(i as u64).to_le_bytes(),
                ],
            ));
            payouts.push(Payout {
                note: self.create_note(id, Amount::from_micro(amount)?, owner, None)?,
                reason,
            });
        }
        Ok(EpochSummary {
            closed,
            pool,
            issued: new_units,
            fees_burned: burned,
            fees_insurance: insurance,
            payouts,
        })
    }

    /// Voting validators with real money behind them, or starters.
    pub(crate) fn bonded_members(&self) -> usize {
        self.last_set
            .members()
            .iter()
            .filter(|m| {
                self.record_of(&m.id)
                    .is_some_and(|v| !v.banned && self.has_bond(v))
            })
            .count()
    }

    /// The record of the validator behind a voting key.
    fn record_of(&self, key: &OwnerCommit) -> Option<&Validator> {
        self.key_owner
            .get(key)
            .and_then(|name| self.validators.get(name))
    }

    /// Moves everybody to the epoch after `closed`: who was silent, whose
    /// new key begins, whose money may go. The member lists themselves
    /// stand in the record.
    fn turn_validators(&mut self, closed: u64, reported: &BTreeSet<OwnerCommit>) -> Result<()> {
        let oldest = self.oldest_evidence();
        let sat: BTreeSet<OwnerCommit> = self
            .records
            .list(closed)
            .map(|l| l.members().iter().map(|m| m.bond).collect())
            .unwrap_or_default();
        let now = self.records.list(closed.saturating_add(1)).cloned();
        let paid_out = add(self.time_ms, EVIDENCE_MS)?;
        let changed: Vec<(OwnerCommit, Validator)> = self
            .validators
            .iter()
            .filter_map(|(id, v)| {
                let mut n = v.clone();
                if reported.contains(id) {
                    n.silent_epochs = 0;
                } else if sat.contains(id) {
                    n.silent_epochs = n.silent_epochs.saturating_add(1);
                    n.dormant = n.silent_epochs >= DORMANT_EPOCHS;
                }
                let begins = |k: &PublicKeys| now.as_ref().is_some_and(|l| l.has(&k.commit()));
                if n.next_keys.as_ref().is_some_and(|(k, _)| begins(k)) {
                    let (k, chain) = n.next_keys.take()?;
                    n.chain = chain;
                    n.next_chain = None;
                    let old = std::mem::replace(&mut n.keys, k);
                    n.old_keys.push((self.height, old));
                }
                n.old_keys.retain(|(last, _)| *last >= oldest);
                // Its weight counted for the last time in the epoch that
                // closes now: seven days for evidence from here.
                for u in n.unbonding.iter_mut().filter(|u| u.ready_epoch == self.epoch) {
                    u.ready_ms = u.ready_ms.max(paid_out);
                }
                (n != *v).then_some((*id, n))
            })
            .collect();
        for (id, v) in changed {
            self.validators.insert(id, v);
        }
        let due: BTreeMap<OwnerCommit, u64> = self
            .records
            .list(closed.saturating_add(2))
            .map(|l| l.members().iter().map(|m| (m.bond, m.weight)).collect())
            .unwrap_or_default();
        self.settle(due);
        self.next_set = Arc::new(self.block_voters()?);
        Ok(())
    }

    /// The key a validator votes with in the list made now: a new one as
    /// soon as its leader chain has begun, or it would lose its seat in
    /// between.
    pub(crate) fn key_due<'v>(&self, v: &'v Validator) -> &'v PublicKeys {
        let next = self.height.saturating_add(1);
        match &v.next_keys {
            Some((k, c)) if c.leads(next, self.epoch) => k,
            _ => &v.keys,
        }
    }
    /// Who cannot show an element cannot lead, and a set of such members
    /// would stand still: enough blocks for the epoch the list is for.
    fn usable(&self, v: &Validator) -> bool {
        let next = self.height.saturating_add(1);
        let blocks = self.genesis.epoch_ms.saturating_mul(3) / MIN_BLOCK_MS + 2;
        let last = next.saturating_add(blocks);
        let can_lead = v.chain_at(next, self.epoch) && v.chain_at(last, self.epoch);
        let new_key = v.next_keys.as_ref().is_some_and(|(_, c)| c.leads(next, self.epoch));
        !v.banned && !v.dormant && (can_lead || new_key)
    }

    /// Does the start still last? By what was minted when the epoch
    /// began, so nothing changes in the middle of one.
    pub(crate) fn starting(&self) -> bool {
        self.min_bond < min_bond(START_ENDS)
    }

    /// Enough of its own at stake to count, for a seat and for how much
    /// of the pool is paid.
    fn has_bond(&self, v: &Validator) -> bool {
        // A starter counts without any while the start lasts. Asking it for
        // a bond once the minimum rises would end the emission: nobody
        // counts, so nothing is paid, so nobody can ever save one.
        if v.founding && self.starting() {
            return true;
        }
        let grace =
            self.raised_ms > 0 && self.time_ms < self.raised_ms.saturating_add(RAISE_GRACE_MS);
        let least = if grace {
            self.old_min_bond
        } else {
            self.min_bond
        };
        v.bond >= least.max(START_BOND)
    }

    /// Everybody who may vote, by name, with the weight they are due.
    ///
    /// Bonds weigh what they are. During the start, starters weigh the
    /// same as each other, and so much that they are a quorum alone even
    /// with a third of them off: a newcomer that bonds a little and falls
    /// silent stops nobody. The price is that they alone answer for the
    /// network in that time. Owner's decision of 22 Dec 2026.
    pub(crate) fn weights(&self) -> Result<BTreeMap<OwnerCommit, u64>> {
        let start = self.starting();
        let mut due = BTreeMap::new();
        let mut starters = Vec::new();
        let mut others = 0u64;
        for (name, v) in self.validators.iter().filter(|(_, v)| self.usable(v)) {
            if start && v.founding {
                starters.push((*name, v.bond));
            } else if self.has_bond(v) {
                others = add(others, v.bond)?;
                due.insert(*name, v.bond);
            }
        }
        let n = starters.len() as u64;
        let most = starters.iter().map(|s| s.1).max().unwrap_or(0);
        // `off` of `n` starters may be silent. The rest is more than two
        // thirds of all when (n - 3 * off) * each > 2 * others.
        let off = n.saturating_sub(1) / 3;
        let here = n.saturating_sub(off.saturating_mul(3)).max(1);
        let alone = others.checked_mul(2).ok_or(Error::Overflow)? / here;
        let each = add(alone, 1)?.max(START_BOND).max(most);
        due.extend(starters.into_iter().map(|(name, _)| (name, each)));
        // Rather the largest of the small bonds than a handful of people:
        // a rise of the minimum must not empty the set.
        if due.len() < FULL_PAYOUT_MIN_VALIDATORS {
            let mut small: Vec<(u64, OwnerCommit)> = self
                .validators
                .iter()
                .filter(|(name, v)| self.usable(v) && v.bond > 0 && !due.contains_key(*name))
                // Or a place would stay empty.
                .filter(|(_, v)| self.may_sit(&self.key_due(v).commit()))
                .map(|(name, v)| (v.bond, *name))
                .collect();
            small.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let free = FULL_PAYOUT_MIN_VALIDATORS - due.len();
            due.extend(small.into_iter().take(free).map(|(b, name)| (name, b)));
        }
        Ok(due)
    }

    fn settle(&mut self, due: BTreeMap<OwnerCommit, u64>) {
        let changed: Vec<(OwnerCommit, Validator)> = self
            .validators
            .iter()
            .filter_map(|(name, v)| {
                let now = due.get(name).copied().unwrap_or(0);
                (v.settled != now).then(|| {
                    let mut v = v.clone();
                    v.settled = now;
                    (*name, v)
                })
            })
            .collect();
        for (name, v) in changed {
            self.validators.insert(name, v);
        }
    }
}
