//! The laws, on one block.

use crate::exit::{allowance, DAY_MS};
use crate::spend::{allowed, Who};
use crate::{Breach, CAP};
use bhram_core::params::RECOVERY_WAIT_MS;
use bhram_core::{BlockHash, Hash32, Note, NoteId, OwnerCommit, Payload, Tx, TxHash};
use std::collections::{BTreeMap, BTreeSet};

type Checked = Result<(), Breach>;

const YEAR_MS: u128 = 365 * 24 * 3600 * 1000;
/// Links from an owner to the one who holds its rights, at most.
const MOST_HEIRS: usize = 64;

/// Every place a coin can be, as the state says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Books {
    pub height: u64,
    pub time_ms: u64,
    pub epoch: u64,
    pub issued: u64,
    /// Issued by the emission, not by a test faucet.
    pub minted: u64,
    pub burned: u64,
    pub notes: u64,
    pub bonded: u64,
    pub staked: u64,
    pub fees: u64,
    pub insurance: u64,
    pub modules: Vec<BucketBook>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BucketBook {
    pub id: u8,
    pub bucket: u64,
    /// Paid out by the module, waiting for a later day. Part of `bucket`.
    pub waiting: u64,
    pub meter: crate::exit::Meter,
}
impl Books {
    fn sum(&self) -> u128 {
        let own = [
            self.notes,
            self.bonded,
            self.staked,
            self.fees,
            self.insurance,
            self.burned,
        ];
        let modules = self.modules.iter().map(|m| u128::from(m.bucket));
        own.iter().map(|x| u128::from(*x)).chain(modules).sum()
    }
}

/// A bond or stake on its way back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Release {
    pub owner: OwnerCommit,
    pub amount: u64,
}

/// The state before the block, for looking things up.
pub trait Records {
    fn note(&self, id: &NoteId) -> Option<Note>;
    /// New owner, and from when.
    fn recovery(&self, owner: &OwnerCommit) -> Option<(OwnerCommit, u64)>;
    fn release(&self, id: &Hash32) -> Option<Release>;
}

/// What a block did.
pub struct Change<'a> {
    pub before: &'a Books,
    pub after: &'a Books,
    pub records: &'a dyn Records,
    /// The final block before, by the state and by the new block.
    pub tip: BlockHash,
    pub parent: BlockHash,
    /// Notes of the state before that the state after lacks, and the other
    /// way round. From comparing the two, not from a list the rules kept.
    pub gone: &'a [Note],
    pub come: &'a [Note],
    pub txs: &'a [Tx],
    /// Notes made outside transactions' outputs: pay, module payments,
    /// rewards. The ledger names them; the sums decide.
    pub made: &'a [Note],
    /// Module transactions whose outputs are paid on a later day, because
    /// the module's rate was used up. Their money is still in its bucket.
    pub later: &'a BTreeSet<TxHash>,
    /// When only backup keys count, as the state before knew it.
    pub locks_at_ms: Option<u64>,
    pub epoch_ms: u64,
    /// This chain is a zone: coins cross its border, and its modules only
    /// pass them on.
    pub zone: bool,
}

/// Does this block keep every law?
pub fn check_block(c: &Change<'_>) -> Checked {
    follows(c)?;
    let (burned, minted) = sums(c)?;
    let withdrawn = notes(c)?;
    locked_up(c, burned, minted, withdrawn)?;
    modules(c)
}

fn or(ok: bool, breach: Breach) -> Checked {
    if ok {
        Ok(())
    } else {
        Err(breach)
    }
}

/// The new state stands on the final one.
fn follows(c: &Change<'_>) -> Checked {
    let (b, a) = (c.before, c.after);
    or(c.tip == c.parent, Breach::NotFinal("another parent"))?;
    or(
        b.height.checked_add(1) == Some(a.height),
        Breach::NotFinal("the height"),
    )?;
    or(
        a.time_ms > b.time_ms && (b.epoch..=b.epoch.saturating_add(1)).contains(&a.epoch),
        Breach::NotFinal("time runs back"),
    )
}

/// The supply equation, the cap, and that only the emission issues.
/// Returns what was burned and minted.
fn sums(c: &Change<'_>) -> Result<(u64, u64), Breach> {
    let (b, a) = (c.before, c.after);
    or(a.issued <= CAP, Breach::AboveTheCap)?;
    or(
        b.sum() == u128::from(b.issued) && a.sum() == u128::from(a.issued),
        Breach::FromNothing("the parts are not the whole"),
    )?;
    let burned = a
        .burned
        .checked_sub(b.burned)
        .ok_or(Breach::FromNothing("burned coins came back"))?;
    let minted = a
        .minted
        .checked_sub(b.minted)
        .ok_or(Breach::FromNothing("minted less than before"))?;
    let most = if a.epoch == b.epoch || c.zone {
        0
    } else {
        // 3.69 % a year of what is not issued yet; one more for the
        // remainder carried over.
        let left = u128::from(CAP.saturating_sub(b.issued));
        left * 369 * u128::from(c.epoch_ms) / (10_000 * YEAR_MS) + 1
    };
    or(
        u128::from(minted) <= most,
        Breach::FromNothing("more than the emission"),
    )?;
    if !c.zone {
        let given: u128 = c.txs.iter().map(faucet).sum();
        or(
            u128::from(a.issued) == u128::from(b.issued) + u128::from(minted) + given,
            Breach::FromNothing("issued by no rule"),
        )?;
    }
    Ok((burned, minted))
}

#[cfg(feature = "testnet")]
fn faucet(tx: &Tx) -> u128 {
    match &tx.payload {
        Payload::Faucet { amount, .. } => u128::from(amount.micro()),
        _ => 0,
    }
}
#[cfg(not(feature = "testnet"))]
fn faucet(_: &Tx) -> u128 {
    0
}

/// Every note that is gone was spent by a transaction its owner's rule
/// allows; every other note is as it was. Returns what bonds and stakes
/// gave back.
fn notes(c: &Change<'_>) -> Result<u64, Breach> {
    let now = c.after.time_ms;
    let locked = c.locks_at_ms.is_some_and(|t| t <= now);
    // Recoveries as they stand at each transaction.
    let mut recoveries: BTreeMap<OwnerCommit, Option<(OwnerCommit, u64)>> = BTreeMap::new();
    let mut fresh: BTreeMap<NoteId, Note> = BTreeMap::new();
    for n in c.made {
        or(
            c.records.note(&n.id).is_none() && fresh.insert(n.id, n.clone()).is_none(),
            Breach::NotFinal("a note was replaced"),
        )?;
    }
    let mut spent: BTreeSet<NoteId> = BTreeSet::new();
    let mut withdrawn = 0u64;
    for tx in c.txs {
        let heir = |who: OwnerCommit| {
            let mut at = who;
            for _ in 0..MOST_HEIRS {
                let next = recoveries
                    .get(&at)
                    .copied()
                    .unwrap_or_else(|| c.records.recovery(&at));
                match next {
                    Some((new, from)) if locked || from <= now => at = new,
                    _ => break,
                }
            }
            at
        };
        let who = Who {
            signed: tx.signers.iter().map(|s| s.keys.commit()).collect(),
            heir: &heir,
        };
        let mut drawn = false;
        let mut money_in = 0u128;
        for i in &tx.inputs {
            let note = match fresh.remove(&i.note) {
                Some(n) => n,
                None => {
                    let old = c.records.note(&i.note);
                    or(
                        spent.insert(i.note),
                        Breach::FromNothing("a note was spent twice"),
                    )?;
                    old.ok_or(Breach::FromNothing("a note that does not exist was spent"))?
                }
            };
            or(
                allowed(tx, &note, &i.unlock, &who, now, locked, &mut drawn),
                Breach::WithoutItsOwner("a note"),
            )?;
            money_in += u128::from(note.value.micro());
        }
        let outputs: u128 = tx.outputs.iter().map(|o| u128::from(o.value.micro())).sum();
        let out = outputs
            + u128::from(tx.fee.micro())
            + u128::from(tx.payload.absorbs().micro());
        match &tx.payload {
            // The bucket pays or takes the difference; the sums and the
            // meter below hold it to what it has.
            Payload::Module { .. } => {}
            Payload::Withdraw { id } => {
                let r = c
                    .records
                    .release(id)
                    .ok_or(Breach::FromNothing("an unknown release was paid"))?;
                or(
                    who.by(&r.owner),
                    Breach::WithoutItsOwner("a bond or stake"),
                )?;
                or(
                    money_in + u128::from(r.amount) == out,
                    Breach::FromNothing("a withdrawal"),
                )?;
                withdrawn = withdrawn
                    .checked_add(r.amount)
                    .ok_or(Breach::AboveTheCap)?;
            }
            _ => or(
                money_in == out,
                Breach::FromNothing("a transaction gives more than it takes"),
            )?,
        }
        if c.later.contains(&tx.hash()) {
            or(
                matches!(tx.payload, Payload::Module { .. }) && tx.inputs.is_empty(),
                Breach::Exit("only a module pays later"),
            )?;
            continue;
        }
        for n in tx.output_notes() {
            or(
                c.records.note(&n.id).is_none() && fresh.insert(n.id, n).is_none(),
                Breach::NotFinal("a note was replaced"),
            )?;
        }
        match &tx.payload {
            Payload::Recover(r) => {
                let at = now.saturating_add(RECOVERY_WAIT_MS);
                recoveries.insert(r.owner(), Some((r.new_owner, at)));
            }
            Payload::CancelRecovery { owner } => {
                recoveries.insert(*owner, None);
            }
            _ => {}
        }
    }
    // What the state lost and gained is exactly that.
    let gone: BTreeSet<NoteId> = c.gone.iter().map(|n| n.id).collect();
    or(
        gone == spent && gone.len() == c.gone.len(),
        Breach::WithoutItsOwner("a note went without a transaction"),
    )?;
    let come: BTreeMap<NoteId, &Note> = c.come.iter().map(|n| (n.id, n)).collect();
    or(
        come.len() == fresh.len() && fresh.iter().all(|(id, n)| come.get(id) == Some(&n)),
        Breach::FromNothing("a note no transaction made"),
    )?;
    let value = |list: &[Note]| -> u128 { list.iter().map(|n| u128::from(n.value.micro())).sum() };
    or(
        u128::from(c.before.notes) + value(c.come)
            == u128::from(c.after.notes) + value(c.gone),
        Breach::FromNothing("the notes are not what the books say"),
    )?;
    Ok(withdrawn)
}

/// Bonds and stakes shrink only by what their owners withdrew and what was
/// burned for cheating, and grow only by what was put in or earned: new coins
/// and, at an epoch's end, its fees.
fn locked_up(c: &Change<'_>, burned: u64, minted: u64, withdrawn: u64) -> Checked {
    let put: u128 = c
        .txs
        .iter()
        .map(|t| u128::from(t.payload.absorbs().micro()))
        .sum();
    let fees = if c.after.epoch == c.before.epoch {
        0
    } else {
        u128::from(c.before.fees)
    };
    let before = u128::from(c.before.bonded) + u128::from(c.before.staked) + put;
    let after = u128::from(c.after.bonded) + u128::from(c.after.staked) + u128::from(withdrawn);
    or(
        after + u128::from(burned) >= before,
        Breach::WithoutItsOwner("bonds or stakes"),
    )?;
    or(
        after <= before + u128::from(minted) + fees,
        Breach::FromNothing("bonds or stakes"),
    )
}

/// Every bucket is what it was, plus what came in, less what left at its
/// rate or was burned or insured. No module disappears.
fn modules(c: &Change<'_>) -> Checked {
    let today = c.after.time_ms / DAY_MS;
    for a in &c.after.modules {
        let old = c.before.modules.iter().find(|m| m.id == a.id);
        let b = old.copied().unwrap_or_default();
        or(
            a.waiting <= a.bucket,
            Breach::Exit("more is waiting than is there"),
        )?;
        or(
            a.meter.day == today && a.meter.rest() == Some(a.bucket),
            Breach::Exit("the bucket is not what the day's meter says"),
        )?;
        // The meter itself goes on from the one before.
        let start = b.meter.at(c.after.time_ms, b.bucket);
        or(
            a.meter.had >= start.had && a.meter.left >= start.left && a.meter.sunk >= start.sunk,
            Breach::Exit("the meter ran back"),
        )?;
        or(
            c.zone || a.meter.left <= allowance(a.meter.had),
            Breach::Exit("above the day's rate"),
        )?;
    }
    let kept = c
        .before
        .modules
        .iter()
        .all(|b| c.after.modules.iter().any(|a| a.id == b.id));
    or(kept, Breach::Exit("a module is gone"))
}
