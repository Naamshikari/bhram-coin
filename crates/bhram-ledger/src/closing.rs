//! What happens when time enters a new epoch: pay the old one, then
//! choose who votes in the new one.

use crate::duty::{EpochRecord, Sealed};
use crate::emission::{epoch_pool, open_part, share, split};
use crate::error::Result;
use crate::light::hashes_root;
use crate::params::*;
use crate::seats::{draw, SEATS};
use crate::state::{add, sub, EpochSummary, Ledger, Payout, PayoutReason, Validator};
use crate::table::Table;
use crate::validators::{Member, ValidatorSet};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, Hash32, NoteId, OwnerCommit};
use std::collections::BTreeMap;
use std::sync::Arc;

impl Ledger {
    /// Runs inside the first block of the new epoch, after its parent's
    /// votes were counted and before its transactions.
    pub(crate) fn close_epoch(&mut self) -> Result<EpochSummary> {
        let closed = self.epoch;
        let summary = self.pay_epoch(closed)?;

        // Seal the epoch's blocks for later duty challenges. This block
        // already belongs to the new epoch.
        let last = self.epochs.iter().next_back().map(|(_, r)| *r);
        let proofs_checked = self.close_proofs(last.map_or(0, |r| r.proofs_checked.after()));
        let record = EpochRecord {
            epoch: closed,
            first_height: self.epoch_first,
            opened_ms: self.epoch_opened_ms,
            blocks: self.epoch_hashes.len() as u64,
            records: Sealed {
                seal: self.records.seal(),
                before: last.map_or(0, |r| r.records.after()),
            },
            proofs: Sealed {
                seal: self.proofs.seal(),
                before: last.map_or(0, |r| r.proofs.after()),
            },
            proofs_checked,
            hashes: hashes_root(&self.epoch_hashes),
        };
        if record.blocks > 0 {
            self.epoch_table.insert(record.key(), record);
            self.epochs.insert_mut(record.first_height, record);
        }
        self.records = Arc::default();
        self.proofs = Arc::default();
        self.epoch_hashes = Arc::new(Vec::new());
        self.epoch = add(closed, 1)?;
        self.epoch_first = self.height;
        self.epoch_opened_ms = self.time_ms;
        let min = min_bond(self.totals.minted);
        if min > self.min_bond {
            // The old minimum stays until enough have reached the new one.
            self.min_bond = min;
            self.reached_ms = None;
        }
        self.end_old_minimum();
        self.open_duty();

        self.choose_validators(record.blocks)?;
        self.signed.clear();
        self.emergency.votes.clear();
        self.answered = Table::new();
        self.stop_miscounts()?;
        self.audit()?;
        Ok(summary)
    }

    /// Questions, loads and what is still kept, for the epoch just opened.
    fn open_duty(&mut self) {
        // The leader of this block has added its value to the beacon. It
        // could only withhold the block, not choose among many.
        let seed = Hash32(tagged_hash(
            "duty-seed",
            &[&self.mix.0, &self.epoch.to_le_bytes()],
        ));
        self.seed = Some(seed);
        let on_duty: Vec<u64> = self
            .stakes
            .iter()
            .filter(|(_, s)| s.from_epoch <= self.epoch && s.ready.is_none())
            .map(|(_, s)| s.amount)
            .collect();
        let base = bhram_pieces::base(on_duty.iter().copied());
        self.duty_stake = on_duty.iter().fold(0, |sum, s| sum.saturating_add(*s));
        self.load_base = std::mem::replace(&mut self.load_base_next, base);
        self.open_checking(&seed, on_duty.len() as u64);
        // An epoch's proofs go once all of them are old enough, that is
        // when the next one opened long enough ago.
        while let Some(next) = self
            .record_at(self.proofs_from)
            .and_then(|r| r.first_height.checked_add(r.blocks))
            .filter(|next| *next < self.epoch_first)
        {
            let opened = self.record_at(next).map_or(u64::MAX, |r| r.opened_ms);
            if opened.saturating_add(PROOFS_KEPT_MS) > self.time_ms {
                break;
            }
            self.proofs_from = next;
        }
    }

    fn pay_epoch(&mut self, closed: u64) -> Result<EpochSummary> {
        // Voters of the closed epoch, cheaters left out.
        let mut voters: Vec<(OwnerCommit, u64)> = Vec::new();
        // Whoever is below the present minimum saves up for it first.
        let mut saving: Vec<(OwnerCommit, u64)> = Vec::new();
        for (id, votes) in &self.signed {
            if let Some(v) = self.validators.get(id).filter(|v| !v.banned) {
                voters.push((self.heir(&v.owner), *votes));
                saving.push((*id, self.min_bond.saturating_sub(v.bond)));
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
        self.flows.fees_insured = insurance;
        self.flows.fees_burned = burned;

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
            if let Some(s) = self.stakes.get(id).filter(|s| s.unpaid_until <= closed) {
                duty.push((self.heir(&s.owner), *weight));
            }
        }
        // Each stake is paid its share of all stake on duty. What the
        // silent ones would have had is never issued: if the others got
        // it, refusing somebody a piece would pay.
        let mut weights: Vec<u64> = duty.iter().map(|d| d.1).collect();
        let answered: u64 = weights.iter().sum();
        weights.push(sub(self.duty_stake, answered, "stake on duty")?);
        let mut duty_pay = split(duty_budget, &weights);
        duty_pay.pop();

        let new_units = add(vote_pay.iter().sum(), duty_pay.iter().sum())?;
        self.totals.issued = add(self.totals.issued, new_units)?;
        self.totals.minted = add(self.totals.minted, new_units)?;

        let mut payouts = Vec::new();
        let mut into_bonds: Vec<(OwnerCommit, u64)> = Vec::new();
        let rows = voters
            .iter()
            .zip(vote_pay.iter().zip(&fee_pay))
            .zip(&saving)
            .map(|((v, (a, b)), s)| {
                let all = add(*a, *b);
                let kept = all.as_ref().map_or(0, |a| s.1.min(*a));
                if kept > 0 {
                    into_bonds.push((s.0, kept));
                }
                (
                    v.0,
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

    fn choose_validators(&mut self, blocks: u64) -> Result<()> {
        if self.genesis.zone.is_some() {
            // The main network knows a zone's witnesses from its opening
            // and checks certificates against exactly those.
            let same = self.next_set.members().to_vec();
            self.next_set = Arc::new(ValidatorSet::new(same, self.mix)?);
            return Ok(());
        }
        let oldest = self.oldest_evidence();
        // The first height the new set decides.
        let next = add(self.height, 1)?;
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
                // A new key waits for its leader chain, or the validator
                // would lose its seat in between.
                if n.next_keys
                    .as_ref()
                    .is_some_and(|(_, c)| c.leads(next, self.epoch))
                {
                    let (k, chain) = n.next_keys.take()?;
                    n.chain = chain;
                    n.next_chain = None;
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

        // Who cannot show an element cannot lead, and a set of such
        // members would stand still: enough blocks for a whole epoch.
        let blocks = self.genesis.epoch_ms / MIN_BLOCK_MS + 2;
        let (epoch, last) = (self.epoch, next.saturating_add(blocks));
        let usable = move |v: &Validator| {
            !v.banned && !v.dormant && v.chain_at(next, epoch) && v.chain_at(last, epoch)
        };
        let member = |v: &Validator, weight| Member {
            id: v.keys.commit(),
            keys: v.keys.clone(),
            weight,
        };
        let due = self.weights(&usable)?;
        let chosen_by = |seats: &BTreeMap<OwnerCommit, u64>| -> Vec<Member> {
            seats
                .iter()
                .filter(|(name, _)| due.contains_key(*name))
                .filter_map(|(name, w)| self.validators.get(name).map(|v| member(v, *w)))
                .collect()
        };
        let drawn = if due.len() > MAX_VALIDATORS {
            self.seats(&due)?
        } else {
            None
        };
        let mut chosen = match &drawn {
            Some((_, seats)) => chosen_by(seats),
            None => chosen_by(&due),
        };
        (self.drawn_day, self.drawn) = drawn.unwrap_or_default();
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
        self.settle(due);
        self.next_set = Arc::new(ValidatorSet::new(chosen, self.mix)?);
        Ok(())
    }

    /// Does the start still last? By what was minted when the epoch
    /// began, so nothing changes in the middle of one.
    pub(crate) fn starting(&self) -> bool {
        self.genesis.zone.is_none() && self.min_bond < min_bond(START_ENDS)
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
        v.bond >= self.old_min_bond.max(START_BOND)
    }

    /// The minimum before a rise ends for those who still have only that,
    /// a week after at least seven validators with more than two thirds of
    /// all bonds have reached the new one. If too few of them stay, the week
    /// begins again. Until then a rise leaves nobody without a seat, and
    /// nobody can outweigh a handful of small bonds.
    fn end_old_minimum(&mut self) {
        if self.old_min_bond == self.min_bond {
            return;
        }
        let (mut all, mut there, mut count) = (0u128, 0u128, 0usize);
        for (_, v) in self.validators.iter().filter(|(_, v)| !v.banned) {
            all += u128::from(v.bond);
            if v.bond >= self.min_bond.max(START_BOND) {
                there += u128::from(v.bond);
                count += 1;
            }
        }
        if count < FULL_PAYOUT_MIN_VALIDATORS || there * 3 <= all * 2 {
            self.reached_ms = None;
            return;
        }
        let since = *self.reached_ms.get_or_insert(self.time_ms);
        if self.time_ms >= since.saturating_add(RAISE_GRACE_MS) {
            self.old_min_bond = self.min_bond;
            self.reached_ms = None;
        }
    }

    /// Everybody who may vote, by name, with the weight they are due.
    ///
    /// Bonds weigh what they are. During the start, starters weigh the
    /// same as each other, and together at least as much as all others
    /// together: newcomers cannot take a chain over in its first weeks
    /// for the price of a few small bonds. Nor can the starters go on alone
    /// once the others have bonded as much as they weigh at least: then
    /// neither side reaches two thirds without the other.
    fn weights(&self, usable: &impl Fn(&Validator) -> bool) -> Result<BTreeMap<OwnerCommit, u64>> {
        let start = self.starting();
        let mut due = BTreeMap::new();
        let mut starters = Vec::new();
        let mut others = 0u64;
        for (name, v) in self.validators.iter().filter(|(_, v)| usable(v)) {
            if start && v.founding {
                starters.push((*name, v.bond));
            } else if self.has_bond(v) {
                others = add(others, v.bond)?;
                due.insert(*name, v.bond);
            }
        }
        let n = starters.len() as u64;
        let most = starters.iter().map(|s| s.1).max().unwrap_or(0);
        let each = others.div_ceil(n.max(1)).max(START_BOND).max(most);
        due.extend(starters.into_iter().map(|(name, _)| (name, each)));
        // Rather the largest of the small bonds than a handful of people:
        // a rise of the minimum must not empty the set.
        if due.len() < FULL_PAYOUT_MIN_VALIDATORS {
            let mut small: Vec<(u64, OwnerCommit)> = self
                .validators
                .iter()
                .filter(|(name, v)| usable(v) && v.bond > 0 && !due.contains_key(*name))
                .map(|(name, v)| (v.bond, *name))
                .collect();
            small.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let free = FULL_PAYOUT_MIN_VALIDATORS - due.len();
            due.extend(small.into_iter().take(free).map(|(b, name)| (name, b)));
        }
        Ok(due)
    }

    /// Day of the draw and who sits, by name. Drawn once a day; between
    /// draws the same people stay, less those who left, unless a third of
    /// the seats is empty.
    #[allow(clippy::type_complexity)]
    fn seats(
        &self,
        due: &BTreeMap<OwnerCommit, u64>,
    ) -> Result<Option<(u64, BTreeMap<OwnerCommit, u64>)>> {
        let day = self.time_ms / DRAW_MS;
        let left: u64 = self
            .drawn
            .iter()
            .filter(|(name, _)| due.contains_key(*name))
            .map(|(_, seats)| seats)
            .sum();
        if day == self.drawn_day && left > SEATS * 2 / 3 {
            return Ok(Some((day, self.drawn.clone())));
        }
        // By the weights of an epoch ago and the validators' first names.
        // Whoever left since then keeps its place on the line and loses
        // the seat afterwards: taking it off the line would move the
        // others, and that would be a way to choose.
        let line: Vec<(OwnerCommit, u64)> = self
            .validators
            .iter()
            .filter(|(_, v)| v.settled > 0)
            .map(|(name, v)| (*name, v.settled))
            .collect();
        if line.len() <= MAX_VALIDATORS {
            // The first epoch above a hundred: too early for a draw by
            // settled weights, so those who sat stay one more epoch.
            return Ok(Some((0, self.sitting()?)));
        }
        let seed = tagged_hash("lottery-draw", &[&self.mix.0, &day.to_le_bytes()]);
        let seats = draw(&seed, &line)?
            .into_iter()
            .filter_map(|(i, seats)| line.get(i).map(|c| (c.0, seats)))
            .collect();
        Ok(Some((day, seats)))
    }

    fn sitting(&self) -> Result<BTreeMap<OwnerCommit, u64>> {
        Ok(self
            .last_set
            .members()
            .iter()
            .filter_map(|m| self.key_owner.get(&m.id).map(|name| (*name, m.weight)))
            .collect())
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
