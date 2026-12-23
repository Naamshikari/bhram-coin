//! The emergency lock, for one case only: normal signatures can be
//! forged. From the lock on only backup keys and proofs authorise. The
//! design and its limits are in docs/KEYS.md.
//!
//! It comes from public proof (canaries opened) or from more than two
//! thirds of the bonded weight with a day's notice, and no transaction
//! ends it. It changes which signatures count and nothing else: it moves,
//! freezes and names no coin.

use crate::error::{Error, Result};
use crate::light::section_root;
use crate::params::*;
use crate::state::{add, sub, Ledger, LOCK_SECTION};
use bhram_core::canary::{Canary, CanaryScheme};
use bhram_core::encoding::{put_length, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, Decode, Encode, Hash32, Note, NoteId, OwnerCommit, Payload};
use bhram_core::{Reader, Tx, TxHash};
use std::collections::BTreeMap;

/// Canaries 0 to 3 of each scheme count.
pub const CANARIES_PER_SCHEME: u32 = 4;
/// The first to open a canary is paid one part in this many of the
/// insurance pool.
pub const CANARY_REWARD_PART: u64 = 4;
/// Between the vote that completes the two thirds and the lock.
pub const LOCK_NOTICE_MS: u64 = DAY_MS;
/// No vote for a time further away than this.
pub const LOCK_LATEST_MS: u64 = 30 * DAY_MS;
/// As the time of a vote: the validator takes its vote of this epoch back.
pub const LOCK_WITHDRAWN: u64 = 0;
/// Votes and claims are free, so few per block.
pub const MAX_EMERGENCY_PER_BLOCK: u32 = 16;

/// When it locks and which canaries were opened. A section of the state
/// root of its own, so a wallet can be shown it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockRecord {
    /// In force in every block with this time or a later one.
    pub locks_at_ms: Option<u64>,
    /// Canaries somebody opened, and who was paid.
    pub opened: BTreeMap<Canary, OwnerCommit>,
}
const MOST_CANARIES: usize = CANARIES_PER_SCHEME as usize * CanaryScheme::ALL.len();
impl LockRecord {
    pub(crate) fn leaf(&self) -> [u8; 32] {
        tagged_hash("state-lock", &[&self.to_bytes()])
    }
    /// Do only backup keys and proofs count in a block of this time?
    pub fn locked(&self, time_ms: u64) -> bool {
        self.locks_at_ms.is_some_and(|t| t <= time_ms)
    }
}
impl Encode for LockRecord {
    fn encode(&self, o: &mut Vec<u8>) {
        put_option(o, &self.locks_at_ms);
        put_length(o, self.opened.len());
        for (c, who) in &self.opened {
            c.encode(o);
            who.encode(o);
        }
    }
}
impl Decode for LockRecord {
    const MAX_BYTES: usize = 9 + 4 + MOST_CANARIES * (Canary::MAX_BYTES + 32);
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let locks_at_ms = r.option()?;
        let mut opened = BTreeMap::new();
        for _ in 0..r.length(MOST_CANARIES, "canaries")? {
            let (c, who) = (Canary::decode(r)?, Decode::decode(r)?);
            // One encoding for one record.
            if opened.last_key_value().is_some_and(|(last, _)| *last >= c) {
                return Err(CoreError::Invalid("canaries"));
            }
            opened.insert(c, who);
        }
        Ok(Self {
            locks_at_ms,
            opened,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Emergency {
    pub lock: LockRecord,
    /// Votes of this epoch: validator, by name, and the time it wants, or
    /// [`LOCK_WITHDRAWN`].
    pub votes: BTreeMap<OwnerCommit, u64>,
}
impl Encode for Emergency {
    fn encode(&self, o: &mut Vec<u8>) {
        self.lock.encode(o);
        put_length(o, self.votes.len());
        for (v, at) in &self.votes {
            v.encode(o);
            at.encode(o);
        }
    }
}
impl Emergency {
    /// From a snapshot, whose root proves it.
    pub(crate) fn read(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        let lock = Decode::decode(r)?;
        let mut votes = BTreeMap::new();
        for _ in 0..r.length(1 << 20, "votes")? {
            votes.insert(Decode::decode(r)?, r.u64()?);
        }
        Ok(Self { lock, votes })
    }
}

/// The lock as the ledger has it, for wallets that hold only a header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockProof {
    pub lock: LockRecord,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}
impl LockProof {
    /// `state_root` from a header whose commit was verified. The answer
    /// is as fresh as that header.
    pub fn verify(&self, state_root: &Hash32) -> Result<&LockRecord> {
        let leaf = Hash32(self.lock.leaf());
        if section_root(self.sections, LOCK_SECTION, &leaf, &self.path)? != *state_root {
            return Err(Error::StateRootMismatch);
        }
        Ok(&self.lock)
    }
}
impl Encode for LockProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.lock.encode(o);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for LockProof {
    const MAX_BYTES: usize = LockRecord::MAX_BYTES + 16 + 16 * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            lock: Decode::decode(r)?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}

/// Validators that ask for the same time of the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockAsk {
    pub at_ms: u64,
    pub votes: u32,
    pub weight: u64,
}

impl Ledger {
    /// The votes of this epoch by time, the heaviest first, and the weight
    /// of all validators. More than two thirds of it decide.
    pub fn lock_asks(&self) -> (Vec<LockAsk>, u64) {
        let mut by_time: BTreeMap<u64, LockAsk> = BTreeMap::new();
        let mut all = 0u64;
        for (name, v) in self.validators.iter().filter(|(_, v)| !v.banned) {
            all = all.saturating_add(v.settled);
            let Some(at_ms) = self.emergency.votes.get(name).filter(|t| **t != LOCK_WITHDRAWN) else {
                continue;
            };
            let a = by_time.entry(*at_ms).or_insert(LockAsk { at_ms: *at_ms, votes: 0, weight: 0 });
            a.votes = a.votes.saturating_add(1);
            a.weight = a.weight.saturating_add(v.settled);
        }
        let mut asks: Vec<_> = by_time.into_values().collect();
        asks.sort_by_key(|a| std::cmp::Reverse(a.weight));
        (asks, all)
    }

    /// Do only backup keys and proofs count now?
    pub fn locked(&self) -> bool {
        self.emergency.lock.locked(self.time_ms)
    }
    /// Proof of the lock, or that there is none, against the state root
    /// of the last block.
    pub fn prove_lock(&self) -> Option<LockProof> {
        let (path, sections) = self.section_path(LOCK_SECTION)?;
        let lock = self.emergency.lock.clone();
        let proof = LockProof {
            lock,
            sections,
            path,
        };
        proof.verify(&self.root).ok()?;
        Some(proof)
    }
    /// For warnings: what was opened, who voted, when it locks.
    pub fn emergency(&self) -> &Emergency {
        &self.emergency
    }

    /// Which transactions may happen on this side of the lock.
    pub(crate) fn check_lock(&self, tx: &Tx) -> Result<()> {
        if !self.locked() {
            return if matches!(tx.payload, Payload::BackupTransfer(_)) {
                Err(Error::Emergency("backup payments need the lock"))
            } else {
                Ok(())
            };
        }
        let ok = match &tx.payload {
            Payload::Recover(_) | Payload::CanaryClaim(_) | Payload::BackupTransfer(_) => true,
            // Proof of a broken module needs nobody's signature.
            Payload::TrapClaim(_) => true,
            // Validators keep their keys: there is nothing else to vote
            // with, and without leader chains the network would stop.
            Payload::RegisterChain { .. } | Payload::ChainCatchUp { .. } => true,
            Payload::Module { kind, .. } => {
                let mut running = self.running.iter();
                tx.inputs.is_empty()
                    && tx.signers.is_empty()
                    && running
                        .find(|m| m.kinds().contains(kind))
                        .is_some_and(|m| m.survives_lock(*kind))
            }
            _ => false,
        };
        if ok {
            Ok(())
        } else {
            Err(Error::Emergency("only backup keys count now"))
        }
    }

    pub(crate) fn room_for_emergency(&self) -> Result<()> {
        if self.emergency_block >= MAX_EMERGENCY_PER_BLOCK {
            return Err(Error::BlockFull("emergency notices"));
        }
        Ok(())
    }

    pub(crate) fn precheck_canary(&self, c: &Canary) -> Result<()> {
        self.room_for_emergency()?;
        if c.index >= CANARIES_PER_SCHEME {
            return Err(Error::Emergency("not one of the canaries that count"));
        }
        if self.emergency.lock.opened.contains_key(c) {
            return Err(Error::Emergency("this canary was opened before"));
        }
        Ok(())
    }

    /// The canary's signature was checked (`Tx::check_signatures`).
    pub(crate) fn canary_opened(
        &mut self,
        c: Canary,
        claimant: OwnerCommit,
        tx: &TxHash,
    ) -> Result<Option<Note>> {
        self.precheck_canary(&c)?;
        if claimant.is_zero() {
            return Err(Error::Emergency("nobody to pay"));
        }
        self.emergency_block = self.emergency_block.saturating_add(1);
        self.emergency.lock.opened.insert(c, claimant);
        let open = |s| self.emergency.lock.opened.keys().any(|c| c.scheme == s);
        if open(CanaryScheme::Ed25519) && open(CanaryScheme::MlDsa87) {
            // From the next block on.
            let next = add(self.time_ms, 1)?;
            let at = self.emergency.lock.locks_at_ms.unwrap_or(next).min(next);
            self.emergency.lock.locks_at_ms = Some(at);
        }
        let reward = self.totals.insurance / CANARY_REWARD_PART;
        if reward == 0 {
            return Ok(None);
        }
        self.totals.insurance = sub(self.totals.insurance, reward, "insurance")?;
        self.flows.rewards = add(self.flows.rewards, reward)?;
        let id = NoteId::from_tx(tx, 0);
        self.create_note(id, Amount::from_micro(reward)?, claimant, None)
            .map(Some)
    }

    /// Everything cheap, before the signature.
    pub(crate) fn precheck_emergency_vote(
        &self,
        key: &OwnerCommit,
        at_ms: u64,
    ) -> Result<OwnerCommit> {
        self.room_for_emergency()?;
        let name = *self.key_owner.get(key).ok_or(Error::UnknownValidator)?;
        let v = self.validators.get(&name).ok_or(Error::UnknownValidator)?;
        if v.banned {
            return Err(Error::ValidatorBanned);
        }
        if v.keys.commit() != *key || v.settled == 0 {
            return Err(Error::Emergency("only who has weight this epoch votes"));
        }
        let mine = self.emergency.votes.get(&name).copied();
        if at_ms == LOCK_WITHDRAWN {
            // Once an epoch, like the vote: neither costs a fee.
            return match mine {
                None => Err(Error::Emergency("no vote to take back")),
                Some(LOCK_WITHDRAWN) => Err(Error::Emergency("taken back already")),
                Some(_) => Ok(name),
            };
        }
        // It can still be brought forward, never put off.
        if self.emergency.lock.locks_at_ms.is_some_and(|t| t <= at_ms) {
            return Err(Error::Emergency("it locks by then already"));
        }
        if mine.is_some() {
            return Err(Error::Emergency("one vote an epoch"));
        }
        let from = add(self.time_ms, LOCK_NOTICE_MS)?;
        if at_ms < from || at_ms > add(self.time_ms, LOCK_LATEST_MS)? {
            return Err(Error::Emergency("between a day and 30 days from now"));
        }
        Ok(name)
    }

    pub(crate) fn emergency_vote(&mut self, key: &OwnerCommit, at_ms: u64) -> Result<()> {
        let name = self.precheck_emergency_vote(key, at_ms)?;
        self.emergency_block = self.emergency_block.saturating_add(1);
        self.emergency.votes.insert(name, at_ms);
        if at_ms == LOCK_WITHDRAWN {
            return Ok(());
        }
        // Of everybody's bonds, not of the seats drawn for today. The
        // notice holds: this vote, the last one needed, is at least a day
        // before the time it names.
        let (mut all, mut agree) = (0u128, 0u128);
        for (name, v) in self.validators.iter().filter(|(_, v)| !v.banned) {
            all += u128::from(v.settled);
            if self.emergency.votes.get(name) == Some(&at_ms) {
                agree += u128::from(v.settled);
            }
        }
        if agree > all * 2 / 3 {
            self.emergency.lock.locks_at_ms = Some(at_ms);
            self.emergency.votes.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Genesis, GenesisValidator};
    use bhram_core::{BackupKeyPair, KeyPair, KeyRole, TxIn, TxOut, Unlock};

    fn canary(scheme: CanaryScheme, index: u32) -> Canary {
        Canary { scheme, index }
    }

    /// In the first epoch no validator has weight and nobody can vote. The
    /// public proof needs neither weight nor an insurance pool.
    #[test]
    fn two_opened_canaries_lock_from_the_first_block_on() {
        let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
        let mut l = Ledger::genesis(&Genesis {
            time_ms: 1_800_000_000_000,
            epoch_ms: DAY_MS,
            validators: vec![GenesisValidator {
                keys: k.public().clone(),
                chain: bhram_core::LeaderChain { number: 30_000_000, first_height: 1, end: Hash32([9; 32]) },
                owner: k.commit(),
            }],
            modules: vec![],
            zone: None,
            outside: 0,
        })
        .unwrap();
        assert_eq!((l.height, l.epoch(), l.totals.insurance), (0, 0, 0));
        assert_eq!(
            l.precheck_emergency_vote(&k.commit(), l.time_ms + 2 * DAY_MS),
            Err(Error::Emergency("only who has weight this epoch votes"))
        );
        for (n, s) in [(1, CanaryScheme::Ed25519), (2, CanaryScheme::MlDsa87)] {
            assert!(!l.locked());
            let paid = l.canary_opened(canary(s, 0), k.commit(), &TxHash([n; 32])).unwrap();
            assert_eq!(paid, None, "nothing in the pool yet");
        }
        l.time_ms += MIN_BLOCK_MS;
        assert!(l.locked());
    }

    /// Nobody can sign for a real canary, so the step after the signature
    /// check is driven directly. The check itself: bhram-core.
    #[test]
    fn two_opened_canaries_lock_and_one_only_pays() {
        let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
        let w = KeyPair::from_seed(&[2; 32], KeyRole::Wallet).unwrap();
        let mut l = Ledger::genesis(&Genesis {
            time_ms: 1_800_000_000_000,
            epoch_ms: 3_600_000,
            validators: vec![GenesisValidator {
                keys: k.public().clone(),
                chain: bhram_core::LeaderChain {
                    number: 30_000_000,
                    first_height: 1,
                    end: Hash32([9; 32]),
                },
                owner: k.commit(),
            }],
            modules: vec![],
            zone: None,
            outside: 0,
        })
        .unwrap();
        let pool = 1_000_000;
        l.totals.insurance = pool;
        l.totals.issued = pool;
        l.height = 1;
        let me = w.commit();
        let id = |n: u8| TxHash([n; 32]);
        let ed = canary(CanaryScheme::Ed25519, 0);
        let note = l.canary_opened(ed, me, &id(1)).unwrap().unwrap();
        assert_eq!((note.owner, note.value.micro()), (me, pool / 4));
        assert_eq!(l.emergency.lock.locks_at_ms, None);
        assert_eq!(
            l.canary_opened(ed, me, &id(2)),
            Err(Error::Emergency("this canary was opened before"))
        );
        let far = canary(CanaryScheme::MlDsa87, CANARIES_PER_SCHEME);
        assert!(l.canary_opened(far, me, &id(3)).is_err());
        // The smaller sizes are a warning, not a lock.
        for (n, s) in [(4, CanaryScheme::MlDsa44), (5, CanaryScheme::MlDsa65)] {
            l.canary_opened(canary(s, 1), me, &id(n)).unwrap();
        }
        assert_eq!(l.emergency.lock.locks_at_ms, None);
        // A lock voted for later comes at once.
        l.emergency.lock.locks_at_ms = Some(l.time_ms + DAY_MS);
        l.canary_opened(canary(CanaryScheme::MlDsa87, 2), me, &id(9))
            .unwrap();
        assert!(!l.locked(), "not inside this block");
        l.check_supply().unwrap();
        l.time_ms += MIN_BLOCK_MS;
        assert!(l.locked());
        let bytes = l.emergency.to_bytes();
        let back = Emergency::read(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(back, l.emergency);

        // The reward can be spent with the backup key and no other way.
        let input = vec![TxIn {
            note: note.id,
            unlock: Unlock::Key,
        }];
        let pay = vec![TxOut {
            value: Amount::from_micro(note.value.micro() - MIN_FEE_MICRO).unwrap(),
            owner: k.commit(),
            lock: None,
        }];
        let fee = Amount::from_micro(MIN_FEE_MICRO).unwrap();
        let net = l.genesis_hash;
        let mut normal = Tx::new(net, Payload::Transfer, input.clone(), pay.clone(), fee, l.time_ms + 9_000);
        normal.sign(&w).unwrap();
        assert_eq!(
            l.clone().apply_tx(&normal),
            Err(Error::Emergency("only backup keys count now"))
        );
        let backup = BackupKeyPair::from_seed(&[2; 32], KeyRole::Wallet).unwrap();
        let normal_hash = w.public().normal_hash();
        let tx = Tx::backup_transfer(net, normal_hash, &backup, input, pay, fee, l.time_ms + 9_000).unwrap();
        l.apply_tx(&tx).unwrap();
        l.check_supply().unwrap();
    }
}
