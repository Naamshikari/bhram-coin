//! The laws, on one block.

use crate::exit::{allowance, DAY_MS};
use crate::spend::{allowed, Who};
use crate::{Breach, CAP};
use bhram_core::params::RECOVERY_WAIT_MS;
use bhram_core::{BlockHash, GenesisHash, Hash32, Note, NoteId, OwnerCommit, Payload};
use bhram_core::{PublicKeys, Tx, TxHash, Vote};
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BucketBook {
    pub id: u8,
    pub bucket: u64,
    /// Paid out by the module, waiting for a later day. Part of `bucket`.
    pub waiting: u64,
    pub meter: crate::exit::Meter,
    /// Transaction kinds by which money inside can be asked back.
    pub exits: Vec<u8>,
}

/// Why coins were burned, and what went in and out of the insurance pool. The
/// rules say it; every part is held against the books, and none may be left
/// unexplained or used twice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Flows {
    /// Of the fees of the epoch that ended.
    pub fees_burned: u64,
    pub fees_insured: u64,
    /// Out of buckets, for nobody.
    pub modules_burned: u64,
    pub modules_insured: u64,
    /// From the insurance pool, to whoever opened a canary or a trap.
    pub rewards: u64,
    /// From the insurance pool into buckets.
    pub to_modules: u64,
    /// Validators caught cheating and all they had at stake.
    pub punished: Vec<Punished>,
}
/// A validator that signed two votes against each other, and what that cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Punished {
    /// Permanent name.
    pub name: OwnerCommit,
    pub lost: u64,
    /// The chain it voted on: this one or a zone.
    pub network: GenesisHash,
    pub keys: PublicKeys,
    pub votes: Box<(Vote, Vote)>,
}
/// All one validator has at stake, or one stake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holding {
    /// The validator's name or the stake's id.
    pub id: Hash32,
    pub owner: OwnerCommit,
    pub amount: u64,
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
    /// The validator that ever used this key.
    fn validator(&self, key: &OwnerCommit) -> Option<OwnerCommit>;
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
    /// Bonds and stakes that changed, as they were and as they are, found the
    /// same way.
    pub held_before: &'a [Holding],
    pub held_after: &'a [Holding],
    pub flows: &'a Flows,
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
    let minted = sums(c)?;
    let (lost, fees_paid) = flows(c)?;
    let withdrawn = notes(c)?;
    let earned = u128::from(minted) + fees_paid;
    let into_bonds = locked_up(c, lost, earned, &withdrawn)?;
    crossed(c, earned, into_bonds)?;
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
/// Returns what was minted.
fn sums(c: &Change<'_>) -> Result<u64, Breach> {
    let (b, a) = (c.before, c.after);
    or(a.issued <= CAP, Breach::AboveTheCap)?;
    or(
        b.sum() == u128::from(b.issued) && a.sum() == u128::from(a.issued),
        Breach::FromNothing("the parts are not the whole"),
    )?;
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
    Ok(minted)
}

/// Every burned coin has one cause, and the insurance pool and the fees are
/// what went in less what came out. Returns what cheaters lost and what was
/// paid out of the fees.
fn flows(c: &Change<'_>) -> Result<(u128, u128), Breach> {
    let (b, a, f) = (c.before, c.after, c.flows);
    let n = |x: u64| u128::from(x);
    let nothing = |ok, what| or(ok, Breach::FromNothing(what));
    // At an epoch's end a tenth of the fees is insured, at most two fifths
    // are paid out and the rest is burned.
    let ended = a.epoch != b.epoch;
    let fees = if ended { b.fees } else { 0 };
    let tenth = n(fees) / 10;
    let most_paid = n(fees) * 4 / 10;
    let gone = n(f.fees_insured) + n(f.fees_burned);
    nothing(
        n(f.fees_insured) == tenth && gone <= n(fees) && n(fees) - gone <= most_paid,
        "the fees were not shared as they must be",
    )?;
    let paid: u128 = c.txs.iter().map(|t| n(t.fee.micro())).sum();
    nothing(
        n(a.fees) == n(b.fees) - n(fees) + paid,
        "the fees are not what was paid",
    )?;

    // Keys that became a validator's in this very block: a cheater may bond
    // and be caught in the same one.
    let mut names_of: BTreeMap<OwnerCommit, OwnerCommit> = BTreeMap::new();
    for tx in c.txs {
        let known = |k: &OwnerCommit| {
            let new = names_of.get(k).copied();
            new.or_else(|| c.records.validator(k))
        };
        let new = match &tx.payload {
            Payload::Bond { validator, .. } if known(validator).is_none() => {
                Some((*validator, *validator))
            }
            Payload::RotateKey {
                validator,
                new_validator,
                ..
            } => known(validator).map(|name| (*new_validator, name)),
            _ => None,
        };
        names_of.extend(new);
    }
    let mut names = BTreeSet::new();
    let mut lost = 0u128;
    for p in &f.punished {
        let (x, y) = &*p.votes;
        let proved = p.keys.commit() == x.validator
            && names_of
                .get(&x.validator)
                .copied()
                .or_else(|| c.records.validator(&x.validator))
                == Some(p.name)
            && Vote::verify_conflict(x, y, &p.network, &p.keys).is_ok();
        or(
            proved && names.insert(p.name),
            Breach::WithoutItsOwner("a bond burned without a proof against it"),
        )?;
        lost += n(p.lost);
    }

    nothing(
        n(a.burned) == n(b.burned) + n(f.fees_burned) + n(f.modules_burned) + lost,
        "burned coins without a cause, or back again",
    )?;
    let into = n(b.insurance) + n(f.fees_insured) + n(f.modules_insured);
    nothing(
        n(a.insurance) + n(f.rewards) + n(f.to_modules) == into,
        "the insurance pool",
    )?;
    let claims = c
        .txs
        .iter()
        .filter(|t| matches!(t.payload, Payload::CanaryClaim(_) | Payload::TrapClaim(_)))
        .count();
    nothing(
        n(f.rewards) * 4 <= into * claims as u128,
        "a reward that nobody claimed",
    )?;
    // What a bucket lost for nobody is exactly what was burned or insured.
    let mut sunk = 0u128;
    for m in &a.modules {
        let old = b.modules.iter().find(|x| x.id == m.id);
        let start = old.map_or(0, |o| o.meter.at(a.time_ms, o.bucket).sunk);
        sunk += n(m.meter.sunk.saturating_sub(start));
    }
    or(
        sunk == n(f.modules_burned) + n(f.modules_insured),
        Breach::Exit("money called burned or insured that was not"),
    )?;
    Ok((lost, n(fees) - gone))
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
/// gave back, by owner.
fn notes(c: &Change<'_>) -> Result<BTreeMap<OwnerCommit, u128>, Breach> {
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
    let mut withdrawn = BTreeMap::new();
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
        let out = outputs + u128::from(tx.fee.micro()) + u128::from(tx.payload.absorbs().micro());
        match &tx.payload {
            // The bucket pays or takes the difference; the sums and the
            // meter below hold it to what it has.
            Payload::Module { .. } => {}
            Payload::Withdraw { id } => {
                let r = c
                    .records
                    .release(id)
                    .ok_or(Breach::FromNothing("an unknown release was paid"))?;
                or(who.by(&r.owner), Breach::WithoutItsOwner("a bond or stake"))?;
                or(
                    money_in + u128::from(r.amount) == out,
                    Breach::FromNothing("a withdrawal"),
                )?;
                *withdrawn.entry(heir_before(c, r.owner)).or_insert(0) += u128::from(r.amount);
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
        u128::from(c.before.notes) + value(c.come) == u128::from(c.after.notes) + value(c.gone),
        Breach::FromNothing("the notes are not what the books say"),
    )?;
    Ok(withdrawn)
}

/// Who held the rights of `who` when this block began, at its time.
fn heir_before(c: &Change<'_>, who: OwnerCommit) -> OwnerCommit {
    let now = c.after.time_ms;
    let locked = c.locks_at_ms.is_some_and(|t| t <= now);
    let mut at = who;
    for _ in 0..MOST_HEIRS {
        match c.records.recovery(&at) {
            Some((new, from)) if locked || from <= now => at = new,
            _ => break,
        }
    }
    at
}

/// Every owner's bonds and stakes shrink only by what he withdrew and what he
/// lost for cheating. Together they grow only by what was put in or earned.
/// Returns what was earned into them.
fn locked_up(
    c: &Change<'_>,
    lost: u128,
    earned: u128,
    withdrawn: &BTreeMap<OwnerCommit, u128>,
) -> Result<u128, Breach> {
    let mine = Breach::WithoutItsOwner("bonds or stakes");
    // What each owner should have, and what he has, of those that changed.
    let mut due: BTreeMap<OwnerCommit, (u128, u128)> = BTreeMap::new();
    let mut listed = (0u128, 0u128);
    for h in c.held_before {
        due.entry(heir_before(c, h.owner)).or_default().0 += u128::from(h.amount);
        listed.0 += u128::from(h.amount);
    }
    for h in c.held_after {
        due.entry(heir_before(c, h.owner)).or_default().1 += u128::from(h.amount);
        listed.1 += u128::from(h.amount);
    }
    let all = |b: &Books| u128::from(b.bonded) + u128::from(b.staked);
    or(
        all(c.before) + listed.1 == all(c.after) + listed.0,
        Breach::FromNothing("the bonds are not what the books say"),
    )?;
    let mut put = 0u128;
    for tx in c.txs {
        if let Payload::Bond { owner, amount, .. } | Payload::Stake { owner, amount } = &tx.payload
        {
            due.entry(heir_before(c, *owner)).or_default().0 += u128::from(amount.micro());
            put += u128::from(amount.micro());
        }
    }
    for (who, amount) in withdrawn {
        due.entry(*who).or_default().1 += amount;
    }
    for p in &c.flows.punished {
        let id = Hash32(p.name.0);
        // One that bonded in this block is only in the second list. A wrong
        // owner there leaves the right one short.
        let mut held = c.held_before.iter().chain(c.held_after);
        let h = held.find(|h| h.id == id).ok_or(mine)?;
        due.entry(heir_before(c, h.owner)).or_default().1 += u128::from(p.lost);
    }
    or(due.values().all(|(should, has)| has >= should), mine)?;
    let back: u128 = withdrawn.values().sum();
    let grown = (all(c.after) + back + lost).checked_sub(all(c.before) + put);
    let grown = grown.ok_or(mine)?;
    or(grown <= earned, Breach::FromNothing("bonds or stakes"))?;
    Ok(grown)
}

/// What the meters call come and left is what crossed the modules' border:
/// transactions, payments the modules made, the insurance pool and, in a zone,
/// coins from and to the main network. What is over went from one module to
/// another and stands on both sides.
fn crossed(c: &Change<'_>, earned: u128, into_bonds: u128) -> Checked {
    let n = |x: u64| u128::from(x);
    let (mut came, mut left) = (0u128, 0u128);
    for m in &c.after.modules {
        let old = c.before.modules.iter().find(|x| x.id == m.id);
        let start = old.map_or_else(Default::default, |o| o.meter.at(c.after.time_ms, o.bucket));
        came += n(m.meter.had.saturating_sub(start.had));
        left += n(m.meter.left.saturating_sub(start.left));
    }
    let mut values: BTreeMap<NoteId, u128> = BTreeMap::new();
    for x in c.made {
        values.insert(x.id, n(x.value.micro()));
    }
    let (mut into, mut out) = (n(c.flows.to_modules), 0u128);
    for tx in c.txs {
        for x in tx.output_notes() {
            values.insert(x.id, n(x.value.micro()));
        }
        if !matches!(tx.payload, Payload::Module { .. }) {
            continue;
        }
        let value = |id: &NoteId| {
            let old = || c.records.note(id).map(|x| n(x.value.micro()));
            values.get(id).copied().or_else(old).unwrap_or(0)
        };
        let gave: u128 = tx.inputs.iter().map(|i| value(&i.note)).sum();
        let mut took = n(tx.fee.micro());
        if !c.later.contains(&tx.hash()) {
            took += tx.outputs.iter().map(|o| n(o.value.micro())).sum::<u128>();
        }
        into += gave.saturating_sub(took);
        out += took.saturating_sub(gave);
    }
    // Notes made by the rules that are neither pay, reward nor faucet are
    // payments of modules.
    let given: u128 = c.txs.iter().map(faucet).sum();
    let made: u128 = c.made.iter().map(|x| n(x.value.micro())).sum();
    let other = (earned + n(c.flows.rewards) + given)
        .checked_sub(into_bonds)
        .and_then(|other| made.checked_sub(other))
        .ok_or(Breach::WithoutItsOwner("somebody was not paid"))?;
    out += other;
    if c.zone {
        let (was, is) = (n(c.before.issued) + given, n(c.after.issued));
        into += is.saturating_sub(was);
        out += was.saturating_sub(is);
    }
    let over = came.checked_sub(into);
    or(
        over.is_some() && over == left.checked_sub(out),
        Breach::Exit("what came or left is not what the meters say"),
    )
}

/// Every bucket is what it was, plus what came in, less what left at its
/// rate or was burned or insured. No module disappears.
fn modules(c: &Change<'_>) -> Checked {
    let today = c.after.time_ms / DAY_MS;
    for a in &c.after.modules {
        let old = c.before.modules.iter().find(|m| m.id == a.id);
        let b = old.cloned().unwrap_or_default();
        or(
            b.exits.iter().all(|k| a.exits.contains(k)),
            Breach::Exit("an exit was closed"),
        )?;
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
