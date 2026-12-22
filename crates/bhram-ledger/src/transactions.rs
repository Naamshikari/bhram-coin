//! One function per transaction kind. Every path that takes money out
//! of a note goes through `consume`; every path that locks or frees it
//! moves the same amount between two totals.

use crate::error::{Error, Result};
use crate::params::*;
use crate::state::{add, sub, Leads, Ledger, Stake, TxReceipt, Unbonding, Validator};
#[cfg(feature = "testnet")]
use bhram_core::{Amount, NoteId};
use bhram_core::{Hash32, LeaderChain, Note, OwnerCommit, Payload, PublicKeys, Tx, Vote};
use bhram_script::{check_spends, BlockContext};

impl Ledger {
    /// Caller works on a copy: an error may leave this one half done.
    pub(crate) fn apply_tx(&mut self, tx: &Tx) -> Result<TxReceipt> {
        tx.check_shape(&self.genesis_hash)?;
        if tx.valid_until != 0 && self.height > tx.valid_until {
            return Err(Error::Expired);
        }
        if self.genesis.zone.is_some()
            && !matches!(
                tx.payload,
                Payload::Transfer
                    | Payload::Module { .. }
                    | Payload::Recover(_)
                    | Payload::CancelRecovery { .. }
                    | Payload::RegisterChain { .. }
            )
        {
            return Err(Error::NotInAZone);
        }
        let signers = tx.signer_commits();
        let spent = self.consume(tx)?;
        if let Payload::Evidence(pair) = &tx.payload {
            // Everything cheap first: this kind may be free to send.
            self.precheck_evidence(&pair.0)?;
        }
        if let Payload::RegisterChain { validator, chain } = &tx.payload {
            self.precheck_chain(validator, chain)?;
        }
        let hash = tx.hash();
        // Money the kind itself sets free, money it keeps.
        let (mut freed, mut kept) = (0u64, 0u64);
        let mut created = Vec::new();
        if let Payload::Module { .. } = &tx.payload {
            (freed, kept, created) = self.module_tx(tx, &spent)?;
        } else {
            tx.check_signatures()?;
        }

        let id = Hash32(hash.0);
        match &tx.payload {
            Payload::Transfer | Payload::Module { .. } => {}
            Payload::Bond {
                validator,
                owner,
                amount,
                chain,
            } => {
                let keys = tx.signer_keys(validator).ok_or(Error::NotOwner)?;
                self.bond(keys, chain, *validator, *owner, amount.micro())?;
            }
            Payload::Unbond { validator, amount } => {
                self.unbond(&signers, id, validator, amount.micro())?
            }
            Payload::RotateKey {
                validator,
                new_validator,
                chain,
            } => {
                let keys = tx.signer_keys(new_validator).ok_or(Error::NotOwner)?;
                self.rotate(&signers, validator, keys, chain)?;
            }
            Payload::Stake { owner, amount } => self.stake(*owner, id, amount.micro())?,
            Payload::Unstake { id } => self.unstake(&signers, id)?,
            Payload::Withdraw { id } => freed = self.withdraw(&signers, id)?,
            Payload::DutyAnswer {
                stake,
                epoch,
                answer,
            } => self.duty_answer(&signers, stake, *epoch, answer)?,
            Payload::Evidence(pair) => self.evidence(&pair.0, &pair.1)?,
            Payload::Recover(r) => self.recover(r.owner(), r.new_owner)?,
            Payload::CancelRecovery { owner } => self.cancel_recovery(&signers, owner)?,
            Payload::RegisterChain { validator, chain } => {
                self.register_chain(validator, chain)?;
            }
            // Only on this branch, until the chain worker's own handling is
            // merged: refused, never half done.
            Payload::ChainCatchUp { .. } => {
                return Err(Error::Block("catching up is not built on this branch"));
            }
            Payload::CanaryClaim(_)
            | Payload::EmergencyVote { .. }
            | Payload::BackupTransfer(_) => {
                return Err(Error::Block("the emergency lock is not built yet"));
            }
            #[cfg(feature = "testnet")]
            Payload::Faucet { to, amount, nonce } => {
                self.draw_faucet(*to, *amount, *nonce)?;
                created.push(self.create_note(NoteId::from_tx(&hash, 0), *amount, *to, None)?);
                return Ok(TxReceipt {
                    hash,
                    spent,
                    created,
                });
            }
        }

        // The one balance rule, for every kind.
        let value_in = spent
            .iter()
            .try_fold(freed, |sum, n| add(sum, n.value.micro()))?;
        if value_in != add(tx.total_out()?.micro(), kept)? {
            return Err(Error::Unbalanced);
        }
        for n in tx.output_notes() {
            created.push(self.create_note(n.id, n.value, n.owner, n.lock)?);
        }
        self.totals.fees = add(self.totals.fees, tx.fee.micro())?;
        Ok(TxReceipt {
            hash,
            spent,
            created,
        })
    }

    /// Take every input note out of the ledger. This is the only
    /// function that removes a note, whatever the transaction kind, and
    /// the script gate decides for all of them, locked or not. (The
    /// caller verifies the signatures before anything is kept.)
    fn consume(&mut self, tx: &Tx) -> Result<Vec<Note>> {
        let spent: Vec<Note> = tx
            .inputs
            .iter()
            .map(|i| self.note(&i.note).ok_or(Error::UnknownNote(i.note)))
            .collect::<Result<_>>()?;
        let now = BlockContext {
            height: self.height,
            time_ms: self.time_ms,
        };
        check_spends(tx, &spent, &now, |who| self.heir(who))?;
        for note in &spent {
            self.notes.remove(&note.id);
            self.totals.notes = sub(self.totals.notes, note.value.micro(), "notes")?;
        }
        Ok(spent)
    }

    // ---- validators ----

    fn bond(
        &mut self,
        keys: &PublicKeys,
        chain: &LeaderChain,
        validator: OwnerCommit,
        owner: OwnerCommit,
        amount: u64,
    ) -> Result<()> {
        let mut name = validator;
        let mut v = match self.key_owner.get(&validator) {
            Some(known) => {
                name = *known;
                let v = self.validators.get(known).ok_or(Error::UnknownValidator)?;
                if v.banned {
                    return Err(Error::ValidatorBanned);
                }
                if self.heir(&v.owner) != self.heir(&owner) {
                    return Err(Error::NotOwner);
                }
                // More money on the same validator: its chain goes on.
                if v.chain.chain != *chain && v.next_chain.is_none_or(|c| c.chain != *chain) {
                    return Err(Error::LeaderChain("a bond cannot change it"));
                }
                v.clone()
            }
            None => {
                let chain = self.new_chain(chain)?;
                self.key_owner.insert(validator, validator);
                Validator {
                    owner,
                    keys: keys.clone(),
                    chain,
                    next_chain: None,
                    next_keys: None,
                    old_keys: Vec::new(),
                    bond: 0,
                    settled: 0,
                    unbonding: Vec::new(),
                    founding: false,
                    silent_epochs: 0,
                    dormant: false,
                    banned: false,
                }
            }
        };
        v.bond = add(v.bond, amount)?;
        // A founding validator that fell asleep may wake with any
        // amount; everyone else needs the minimum.
        // A starter may put in any amount while the start lasts.
        if v.bond < self.min_bond() && !(v.founding && self.starting()) {
            return Err(Error::TooSmall);
        }
        v.dormant = false;
        v.silent_epochs = 0;
        self.validators.insert(name, v);
        self.totals.bonded = add(self.totals.bonded, amount)?;
        Ok(())
    }

    /// The record behind any key this validator ever used, if its owner
    /// signed.
    fn own_validator(
        &self,
        signers: &[OwnerCommit],
        key: &OwnerCommit,
    ) -> Result<(OwnerCommit, Validator)> {
        let name = self.key_owner.get(key).ok_or(Error::UnknownValidator)?;
        let v = self.validators.get(name).ok_or(Error::UnknownValidator)?;
        if v.banned {
            return Err(Error::ValidatorBanned);
        }
        self.signed_by(signers, &v.owner)?;
        Ok((*name, v.clone()))
    }

    fn unbond(
        &mut self,
        signers: &[OwnerCommit],
        id: Hash32,
        key: &OwnerCommit,
        amount: u64,
    ) -> Result<()> {
        let (name, mut v) = self.own_validator(signers, key)?;
        v.bond = v.bond.checked_sub(amount).ok_or(Error::TooSmall)?;
        if v.bond != 0 && v.bond < self.min_bond() {
            return Err(Error::TooSmall);
        }
        if v.unbonding.len() >= MAX_UNBONDS_PER_VALIDATOR {
            return Err(Error::TooMany("releases waiting"));
        }
        let (ready_epoch, ready_ms) = self.release_at()?;
        v.unbonding.push(Unbonding {
            id,
            amount,
            ready_epoch,
            ready_ms,
        });
        self.validators.insert(name, v);
        self.unbond_of.insert(id, name);
        Ok(())
    }

    fn rotate(
        &mut self,
        signers: &[OwnerCommit],
        key: &OwnerCommit,
        new: &PublicKeys,
        chain: &LeaderChain,
    ) -> Result<()> {
        let (name, mut v) = self.own_validator(signers, key)?;
        if v.next_keys.is_some() || v.old_keys.len() >= MAX_OLD_KEYS {
            return Err(Error::TooMany("key changes"));
        }
        if self.key_owner.contains(&new.commit()) {
            return Err(Error::KeyInUse);
        }
        let chain = self.new_chain(chain)?;
        self.key_owner.insert(new.commit(), name);
        v.next_keys = Some((new.clone(), chain));
        self.validators.insert(name, v);
        Ok(())
    }

    // ---- leader chains ----

    /// The rules every chain obeys when it is registered.
    fn new_chain(&self, chain: &LeaderChain) -> Result<Leads> {
        if chain.first_height < add(self.height, CHAIN_LEAD_HEIGHTS)? {
            return Err(Error::LeaderChain("it starts too soon"));
        }
        if (chain.number >= ZONE_CHAIN_NUMBERS) != self.genesis.zone.is_some() {
            return Err(Error::LeaderChain("this number is for another network"));
        }
        Ok(Leads::new(*chain, add(self.epoch, CHAIN_LEAD_EPOCHS)?))
    }

    /// Free to send, so everything cheap comes before the signature.
    fn precheck_chain(&self, key: &OwnerCommit, chain: &LeaderChain) -> Result<OwnerCommit> {
        if self.chains_block >= MAX_CHAINS_PER_BLOCK {
            return Err(Error::BlockFull("leader chains"));
        }
        let name = *self.key_owner.get(key).ok_or(Error::UnknownValidator)?;
        let v = self.validators.get(&name).ok_or(Error::UnknownValidator)?;
        if v.banned {
            return Err(Error::ValidatorBanned);
        }
        if v.keys.commit() != *key {
            return Err(Error::NotOwner);
        }
        if v.bond == 0 && !v.founding {
            return Err(Error::LeaderChain("only with a bond"));
        }
        if v.next_chain.is_some() {
            return Err(Error::LeaderChain("one is waiting already"));
        }
        let old = &v.chain.chain;
        if chain.number <= old.number {
            return Err(Error::LeaderChain("numbers count up"));
        }
        // Without a gap, unless the old one is too short for that.
        let follows = Some(chain.first_height) == old.last_height().checked_add(1);
        if !follows && old.last_height() > add(self.height, CHAIN_LEAD_HEIGHTS)? {
            return Err(Error::LeaderChain("it must follow the old one"));
        }
        self.new_chain(chain)?;
        Ok(name)
    }

    fn register_chain(&mut self, key: &OwnerCommit, chain: &LeaderChain) -> Result<()> {
        let name = self.precheck_chain(key, chain)?;
        let next = self.new_chain(chain)?;
        if let Some(mut v) = self.validators.get(&name).cloned() {
            v.next_chain = Some(next);
            self.validators.insert(name, v);
        }
        self.chains_block = self.chains_block.saturating_add(1);
        Ok(())
    }

    /// Epoch and time at which money asked for now can leave.
    fn release_at(&self) -> Result<(u64, u64)> {
        let wait = unbonding_ms(self.genesis.epoch_ms);
        Ok((add(self.epoch, UNBONDING_EPOCHS)?, add(self.time_ms, wait)?))
    }
    fn ready(&self, (epoch, at_ms): (u64, u64)) -> Result<()> {
        if self.epoch < epoch {
            return Err(Error::NotYet { epoch });
        }
        if self.time_ms < at_ms {
            return Err(Error::NotYetTime { at_ms });
        }
        Ok(())
    }

    /// Whoever holds the rights of `owner` now must have signed.
    fn signed_by(&self, signers: &[OwnerCommit], owner: &OwnerCommit) -> Result<()> {
        if signers.contains(&self.heir(owner)) {
            Ok(())
        } else {
            Err(Error::NotOwner)
        }
    }

    /// No signature is looked at here.
    fn precheck_evidence(&self, vote: &Vote) -> Result<(OwnerCommit, Validator, PublicKeys)> {
        if self.evidence_block >= MAX_EVIDENCE_PER_BLOCK {
            return Err(Error::BlockFull("evidence"));
        }
        let name = self
            .key_owner
            .get(&vote.validator)
            .ok_or(Error::UnknownValidator)?;
        let v = self.validators.get(name).ok_or(Error::UnknownValidator)?;
        if v.banned {
            return Err(Error::ValidatorBanned);
        }
        // Something must be at stake: a bond, a release still waiting,
        // or a founding validator's seat.
        let seated = [&self.last_set, &self.next_set]
            .iter()
            .any(|s| s.get(&v.keys.commit()).is_some());
        if v.bond == 0 && v.unbonding.is_empty() && !seated {
            return Err(Error::Evidence("nothing left to take"));
        }
        if vote.height == 0 || vote.height > self.height {
            return Err(Error::Evidence("height not reached yet"));
        }
        if vote.height < self.oldest_evidence() {
            return Err(Error::Evidence("too old"));
        }
        // An old key only counts for the heights it was in use.
        let keys = if v.keys.commit() == vote.validator {
            v.keys.clone()
        } else {
            v.old_keys
                .iter()
                .find(|(last, k)| vote.height <= *last && k.commit() == vote.validator)
                .map(|(_, k)| k.clone())
                .ok_or(Error::Evidence("key was not in use then"))?
        };
        Ok((*name, v.clone(), keys))
    }

    /// Two genuine votes by one validator for the same kind, height and
    /// round but different blocks (`Vote::check_conflict`, already run
    /// by `check_shape`). Nothing else counts. The genesis hash is
    /// inside every vote signature, so votes of another chain fail.
    fn evidence(&mut self, a: &Vote, b: &Vote) -> Result<()> {
        let (name, _, keys) = self.precheck_evidence(a)?;
        Vote::verify_conflict(a, b, &self.genesis_hash, &keys)?;
        self.slash(&name)?;
        self.evidence_block = self.evidence_block.saturating_add(1);
        Ok(())
    }

    pub(crate) fn slash(&mut self, name: &OwnerCommit) -> Result<()> {
        let mut v = self
            .validators
            .get(name)
            .cloned()
            .ok_or(Error::UnknownValidator)?;
        // The bond and every release that has not been paid out yet.
        let mut lost = v.bond;
        for u in &v.unbonding {
            lost = add(lost, u.amount)?;
            self.unbond_of.remove(&u.id);
        }
        v.bond = 0;
        v.unbonding.clear();
        v.banned = true;
        self.validators.insert(*name, v);
        self.totals.bonded = sub(self.totals.bonded, lost, "bonded")?;
        self.totals.burned = add(self.totals.burned, lost)?;
        Ok(())
    }

    /// First height evidence is still accepted for.
    pub(crate) fn oldest_evidence(&self) -> u64 {
        let epoch = self.epoch.saturating_sub(EVIDENCE_EPOCHS);
        let since = self.time_ms.saturating_sub(EVIDENCE_MS);
        // An epoch counts whole if any of it is young enough: it lasted
        // until the next one opened.
        let mut next_opened = self.epoch_opened_ms;
        let mut oldest = self.epoch_first;
        for (_, e) in self.epochs.iter().rev() {
            if e.epoch < epoch && next_opened < since {
                break;
            }
            next_opened = e.opened_ms;
            oldest = e.first_height;
        }
        oldest
    }

    // ---- stakes ----

    fn stake(&mut self, owner: OwnerCommit, id: Hash32, amount: u64) -> Result<()> {
        if amount < MIN_STAKE {
            return Err(Error::TooSmall);
        }
        self.stakes.insert(
            id,
            Stake {
                owner,
                amount,
                from_epoch: add(self.epoch, 1)?,
                ready: None,
            },
        );
        self.totals.staked = add(self.totals.staked, amount)?;
        Ok(())
    }

    fn own_stake(&self, signers: &[OwnerCommit], id: &Hash32) -> Result<Stake> {
        let s = self.stakes.get(id).ok_or(Error::UnknownRecord)?;
        self.signed_by(signers, &s.owner)?;
        Ok(s.clone())
    }

    fn unstake(&mut self, signers: &[OwnerCommit], id: &Hash32) -> Result<()> {
        let mut s = self.own_stake(signers, id)?;
        if s.ready.is_some() {
            return Err(Error::AlreadyLeaving);
        }
        s.ready = Some(self.release_at()?);
        self.stakes.insert(*id, s);
        Ok(())
    }

    fn duty_answer(
        &mut self,
        signers: &[OwnerCommit],
        id: &Hash32,
        epoch: u64,
        answer: &[u8],
    ) -> Result<()> {
        let s = self.own_stake(signers, id)?;
        if epoch != self.epoch {
            return Err(Error::Duty("wrong epoch"));
        }
        if self.answered.contains(id) {
            return Err(Error::Duty("already answered"));
        }
        // In the block that opens an epoch the question does not exist
        // yet: it depends on that block's own hash.
        let c = self
            .seed
            .and_then(|_| self.challenge(id))
            .ok_or(Error::Duty("no challenge for this stake now"))?;
        c.check(answer)?;
        self.answered.insert(*id, s.amount);
        Ok(())
    }

    /// End a finished release; its money goes to the outputs.
    fn withdraw(&mut self, signers: &[OwnerCommit], id: &Hash32) -> Result<u64> {
        if let Some(val) = self.unbond_of.get(id).copied() {
            let (name, mut v) = self.own_validator(signers, &val)?;
            let at = v
                .unbonding
                .iter()
                .position(|u| u.id == *id)
                .ok_or(Error::UnknownRecord)?;
            let u = v.unbonding.remove(at);
            self.ready((u.ready_epoch, u.ready_ms))?;
            self.validators.insert(name, v);
            self.unbond_of.remove(id);
            self.totals.bonded = sub(self.totals.bonded, u.amount, "bonded")?;
            Ok(u.amount)
        } else {
            let s = self.own_stake(signers, id)?;
            self.ready(s.ready.ok_or(Error::NotYet { epoch: u64::MAX })?)?;
            self.stakes.remove(id);
            self.totals.staked = sub(self.totals.staked, s.amount, "staked")?;
            Ok(s.amount)
        }
    }

    // ---- faucet ----

    #[cfg(feature = "testnet")]
    fn draw_faucet(&mut self, to: OwnerCommit, amount: Amount, nonce: u64) -> Result<()> {
        use crate::params::faucet::*;
        let amount = amount.micro();
        let mut f = self.faucet.get(&to).copied().unwrap_or_default();
        if nonce > f.count {
            return Err(Error::EarlierClaimMissing);
        }
        if nonce != f.count {
            return Err(Error::Faucet("wrong claim number"));
        }
        f.count = add(f.count, 1)?;
        f.drawn = add(f.drawn, amount)?;
        self.faucet_block = add(self.faucet_block, amount)?;
        if amount > PER_DRAW {
            return Err(Error::Faucet("more than one claim may take"));
        }
        if f.drawn > PER_ADDRESS {
            return Err(Error::Faucet("limit of this address"));
        }
        if self.faucet_block > PER_BLOCK {
            return Err(Error::BlockFull("faucet claims"));
        }
        self.totals.issued = add(self.totals.issued, amount)?;
        if self.totals.issued > SUPPLY_CAP_MICRO {
            return Err(Error::Faucet("supply cap"));
        }
        self.faucet.insert(to, f);
        Ok(())
    }
}
