//! What happens when time enters a new epoch: pay the old one, then
//! choose who votes in the new one.

use crate::duty::{epoch_root, EpochRecord};
use crate::emission::{epoch_pool, open_part, share, split};
use crate::error::Result;
use crate::light::hashes_root;
use crate::params::*;
use crate::state::{add, sub, EpochSummary, Ledger, Payout, PayoutReason, Validator};
use crate::table::Table;
use crate::validators::{Member, ValidatorSet};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, NoteId, OwnerCommit};
use std::sync::Arc;

impl Ledger {
    /// Runs inside the first block of the new epoch, after its parent's
    /// votes were counted and before its transactions.
    pub(crate) fn close_epoch(&mut self) -> Result<EpochSummary> {
        let closed = self.epoch;
        let summary = self.pay_epoch(closed)?;

        // Seal the epoch's blocks for later duty challenges. This block
        // already belongs to the new epoch.
        let record = EpochRecord {
            epoch: closed,
            first_height: self.epoch_first,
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
        self.seed = None;

        self.choose_validators(record.blocks)?;
        self.signed.clear();
        self.answered = Table::new();
        self.audit()?;
        Ok(summary)
    }

    fn pay_epoch(&mut self, closed: u64) -> Result<EpochSummary> {
        // Voters of the closed epoch, cheaters left out.
        let mut voters: Vec<(OwnerCommit, u64)> = Vec::new();
        for (id, votes) in &self.signed {
            if let Some(v) = self.validators.get(id).filter(|v| !v.banned) {
                voters.push((v.owner, *votes));
            }
        }
        let votes: Vec<u64> = voters.iter().map(|v| v.1).collect();

        // Fees.
        let fees = self.totals.fees;
        let insurance = share(fees, FEE_INSURANCE_BPS);
        let fee_pay = split(share(fees, FEE_VALIDATOR_BPS), &votes);
        let paid: u64 = fee_pay.iter().sum();
        let burned = sub(sub(fees, insurance, "fees")?, paid, "fees")?;
        self.totals.fees = 0;
        self.totals.insurance = add(self.totals.insurance, insurance)?;
        self.totals.burned = add(self.totals.burned, burned)?;

        // New units. Only the epoch being closed is paid, however long
        // the network may have stood still after it.
        // A zone pays its witnesses from fees alone.
        let (pool, carry) = if self.genesis.zone.is_some() {
            (0, 0)
        } else {
            epoch_pool(self.totals.issued, self.genesis.epoch_ms, self.totals.carry)?
        };
        self.totals.carry = carry;
        let budget = open_part(pool, self.bonded_members());
        let duty_budget = share(budget, POOL_DUTY_BPS);
        let vote_pay = split(sub(budget, duty_budget, "pool")?, &votes);
        let mut duty: Vec<(OwnerCommit, u64)> = Vec::new();
        for (id, weight) in self.answered.iter() {
            if let Some(s) = self.stakes.get(id) {
                duty.push((s.owner, *weight));
            }
        }
        let weights: Vec<u64> = duty.iter().map(|d| d.1).collect();
        let duty_pay = split(duty_budget, &weights);

        let new_units = add(vote_pay.iter().sum(), duty_pay.iter().sum())?;
        self.totals.issued = add(self.totals.issued, new_units)?;

        let mut payouts = Vec::new();
        let rows = voters
            .iter()
            .zip(vote_pay.iter().zip(&fee_pay))
            .map(|(v, (a, b))| (v.0, add(*a, *b), PayoutReason::Votes))
            .chain(
                duty.iter()
                    .zip(&duty_pay)
                    .map(|(d, a)| (d.0, Ok(*a), PayoutReason::Duty)),
            );
        for (i, (owner, amount, reason)) in rows.enumerate() {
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

    /// Voting validators with real money behind them.
    fn bonded_members(&self) -> usize {
        self.last_set
            .members()
            .iter()
            .filter(|m| {
                self.record_of(&m.id)
                    .is_some_and(|v| !v.banned && v.bond >= MIN_BOND)
            })
            .count()
    }

    /// The record of the validator behind a voting key.
    fn record_of(&self, key: &OwnerCommit) -> Option<&Validator> {
        self.key_owner
            .get(key)
            .and_then(|name| self.validators.get(name))
    }

    fn choose_validators(&mut self, blocks: u64) -> Result<()> {
        if self.genesis.zone.is_some() {
            // The main network knows a zone's witnesses from its opening
            // and checks certificates against exactly those.
            return Ok(());
        }
        let oldest = self.oldest_evidence();
        let changed: Vec<(OwnerCommit, Validator)> = self
            .validators
            .iter()
            .filter_map(|(id, v)| {
                let mut n = v.clone();
                if self.signed.contains_key(id) {
                    n.silent_epochs = 0;
                } else if blocks >= DORMANT_MIN_BLOCKS
                    && self.last_set.get(&v.keys.commit()).is_some()
                {
                    n.silent_epochs = n.silent_epochs.saturating_add(1);
                    n.dormant = n.silent_epochs >= DORMANT_EPOCHS;
                }
                if let Some(k) = n.next_keys.take() {
                    let old = std::mem::replace(&mut n.keys, k);
                    n.old_keys.push((self.height, old));
                }
                n.old_keys.retain(|(last, _)| *last >= oldest);
                (n != *v).then_some((*id, n))
            })
            .collect();
        for (id, v) in changed {
            self.validators.insert(id, v);
        }

        let usable = |v: &Validator| !v.banned && !v.dormant;
        let member = |v: &Validator, weight| Member {
            id: v.keys.commit(),
            keys: v.keys.clone(),
            weight,
        };
        let mut chosen: Vec<Member> = self
            .validators
            .iter()
            .filter(|(_, v)| usable(v) && v.bond >= MIN_BOND)
            .map(|(_, v)| member(v, v.bond))
            .collect();
        if chosen.len() < FULL_PAYOUT_MIN_VALIDATORS {
            // Too few real bonds yet: the validators from the genesis
            // file keep a seat with the weight of a minimum bond.
            chosen.extend(
                self.validators
                    .iter()
                    .filter(|(_, v)| usable(v) && v.founding && v.bond < MIN_BOND)
                    .map(|(_, v)| member(v, MIN_BOND)),
            );
        }
        chosen.sort_by(|a, b| b.weight.cmp(&a.weight).then(a.id.cmp(&b.id)));
        chosen.truncate(MAX_VALIDATORS);
        if chosen.is_empty() {
            // Nobody eligible: keep the present set, with fresh keys,
            // rather than stop for ever.
            chosen = self
                .last_set
                .members()
                .iter()
                .filter_map(|m| self.record_of(&m.id).map(|v| member(v, m.weight)))
                .collect();
        }
        self.next_set = Arc::new(ValidatorSet::new(chosen)?);
        Ok(())
    }
}
