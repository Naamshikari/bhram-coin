//! The ledger rule for notes with one-time keys: a payment that members
//! voted on by its slip (docs/SLIPS.md) and whose proof is checked
//! afterwards. Two steps, and the first can never be refused:
//!
//! 1. [`book`], as soon as a valid count exists: the note numbers are
//!    spent. **No money moves, not even the fee.** A slip shows nothing of
//!    whether its notes exist; a fee taken here could be paid by a note
//!    that was never there, out of everybody else's money.
//! 2. [`prove`], when anybody brings the proof, then or later: the new
//!    notes enter the tree and the fee leaves the pool. A payment without
//!    a good proof stays booked for ever and made nothing.
//!
//! **Switched off.** [`SECOND`] is the second, independent verifier of
//! PRIVATE-SPEC.md section 12. As long as it is `None`, [`prove`] refuses
//! everything, and [`crate::module::PrivatePool`] does not name the kind
//! [`PAY`], so for the ledger no such transaction exists.

use crate::body::{sealed, Compact, Moves, FEE_STEPS};
use crate::error::PoolError;
use crate::halves::{self, Statement2};
use crate::proof::Proof;
use crate::sealed::Sealed;
use crate::second::Accepted;
use crate::state::{self, Store};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, Decode, Encode, Hash32, Reader};
use bhram_slip::note::NoteSig;
use bhram_slip::slip::{Draft, Spent};
use bhram_slip::{Payment, Slip, SlipId};

/// Private to private, voted on by its slip. No inputs, outputs or
/// signers; only the fee is public, and the pool pays it.
pub const PAY: u8 = 36;

/// The second verifier: statement, spend half, tap half.
pub type SecondVerifier = fn(&Statement2, &[u8], &[u8]) -> bool;
/// Not here yet. It must come from somebody who has not seen the first.
pub const SECOND: Option<SecondVerifier> = None;

/// The body of the transaction: all that is public and fixed by the slip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pay {
    pub payment: Payment,
    pub last_epoch: u64,
    pub versions: [u8; 2],
    pub sealed: [Sealed; 2],
}

/// Hash of a sealed note, as the payment names it.
pub fn sealed_hash(s: &Sealed) -> [u8; 32] {
    tagged_hash("pool-sealed", &[s.as_bytes()])
}

impl Pay {
    pub fn draft(&self) -> Draft {
        let ([a, b], [va, vb]) = (self.payment.spent, self.versions);
        let spent = |note, version| Spent { note, version };
        Draft {
            payment: self.payment.id(),
            last_epoch: self.last_epoch,
            spent: [spent(a, va), spent(b, vb)],
        }
    }
    /// What the vote needs, from the bytes alone: the id that is voted on
    /// and the notes, their signatures checked. `None`: not to be voted on.
    ///
    /// A number belongs to one note for ever: the circuit makes the note
    /// out to the hash of the number, and only the owner of the one-time
    /// keys under the number can sign. The safety of the vote rests on
    /// that.
    pub fn vote_form(&self, evidence: &Evidence) -> Option<Slip> {
        let slip = Slip {
            draft: self.draft(),
            sigs: evidence.sigs.clone(),
        };
        slip.signed().ok().map(|_| slip)
    }
    /// What wallets need to find their notes, in the same form and the
    /// same order as every other payment of the pool.
    pub fn compact(&self) -> Compact {
        Compact {
            nullifiers: self.payment.spent.map(|t| t.0),
            commitments: self.payment.made,
            sealed: self.sealed.clone(),
        }
    }
    /// What a member checks besides the slip before he echoes, and what
    /// [`book`] writes down: may this ever make new notes? The proof is not
    /// looked at. `network` and `rules`: of this ledger, for the epoch of
    /// the payment.
    pub fn is_sound(&self, store: &impl Store, network: &[u8; 32], rules: &[u8; 32]) -> bool {
        let p = &self.payment;
        let [a, b] = &self.sealed;
        p.network == *network
            && p.rules == *rules
            && FEE_STEPS.contains(&p.fee)
            && [sealed_hash(a), sealed_hash(b)] == p.sealed
            && self.draft().check().is_ok()
            && state::knows_root(store, p.tree, &p.root)
    }
}
impl Encode for Pay {
    fn encode(&self, out: &mut Vec<u8>) {
        self.payment.encode(out);
        self.last_epoch.encode(out);
        out.extend_from_slice(&self.versions);
        for s in &self.sealed {
            out.extend_from_slice(s.as_bytes());
        }
    }
}
impl Decode for Pay {
    const MAX_BYTES: usize = Payment::BYTES + 8 + 2 + 2 * Sealed::BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            payment: Decode::decode(r)?,
            last_epoch: r.u64()?,
            versions: r.array()?,
            sealed: [sealed(r)?, sealed(r)?],
        })
    }
}

/// What travels beside the transaction and is outside its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub sigs: [NoteSig; 2],
    pub spend: Proof,
    pub tap: Proof,
}
impl Encode for Evidence {
    fn encode(&self, out: &mut Vec<u8>) {
        for s in &self.sigs {
            s.encode(out);
        }
        bhram_core::encoding::put_bytes(out, &self.spend.0);
        bhram_core::encoding::put_bytes(out, &self.tap.0);
    }
}
impl Decode for Evidence {
    const MAX_BYTES: usize = 2 * NoteSig::BYTES + 8 + halves::MAX_SPEND + halves::MAX_TAP;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            sigs: [Decode::decode(r)?, Decode::decode(r)?],
            spend: Proof(r.bytes(halves::MAX_SPEND, "spend half")?),
            tap: Proof(r.bytes(halves::MAX_TAP, "tap half")?),
        })
    }
}

/// "More than two thirds have voted for this slip." Whoever makes one
/// vouches for a valid count (P1 to P3 of the vote); nothing here can
/// check it. Without a count, anybody who has seen a note number could
/// book it with a worthless note and so block the real one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted(SlipId);
impl Counted {
    pub fn by_vote(slip: SlipId) -> Self {
        Self(slip)
    }
}

fn booked_key(slip: &SlipId) -> Hash32 {
    Hash32(tagged_hash("pool-booked", &[&slip.0]))
}
/// Is the proof of this booked payment still awaited? `Some(false)`: it
/// was booked, but can never make notes.
pub fn awaited(store: &impl Store, slip: &SlipId) -> Option<bool> {
    store.get(&booked_key(slip)).map(|b| b == [1])
}

/// Step 1. An error means that the vote was wrong (another payment of the
/// same note is final) or that the store cannot write; both are errors of
/// the node, never of the payment. The root is looked up now: the proof
/// may come after it has left the window.
pub fn book(
    store: &mut impl Store,
    pay: &Pay,
    counted: Counted,
    network: &[u8; 32],
    rules: &[u8; 32],
) -> Result<(), PoolError> {
    if pay.draft().id() != counted.0 {
        return Err(PoolError::Rule("the count of another payment"));
    }
    if pay
        .payment
        .spent
        .iter()
        .any(|t| state::is_spent(store, &t.0))
    {
        return Err(PoolError::Spent);
    }
    let sound = pay.is_sound(store, network, rules);
    for t in &pay.payment.spent {
        state::mark_spent(store, &t.0)?;
    }
    store.put(booked_key(&counted.0), vec![u8::from(sound)])
}

/// A booked payment whose proof holds. Only [`prove`] makes one.
#[derive(Debug, Clone)]
pub struct Proven {
    slip: SlipId,
    payment: Compact,
    moves: Moves,
}
impl Proven {
    /// Only the fee leaves the pool.
    pub fn moves(&self) -> Moves {
        self.moves
    }
}

/// Step 2, first part: both verifiers on both halves. Changes nothing, so
/// after a bad proof somebody else may bring the good one.
pub fn prove(store: &impl Store, pay: &Pay, evidence: &Evidence) -> Result<Proven, PoolError> {
    let second = SECOND.ok_or(PoolError::Rule("the new private notes are not switched on"))?;
    prove_with(store, pay, evidence, second)
}
fn prove_with(
    store: &impl Store,
    pay: &Pay,
    evidence: &Evidence,
    second: SecondVerifier,
) -> Result<Proven, PoolError> {
    state::running(store)?;
    let slip = pay.draft().id();
    if awaited(store, &slip) != Some(true) {
        return Err(PoolError::Rule("no proof of this payment is awaited"));
    }
    let moves = Moves {
        into_pool: Amount::ZERO,
        out_of_pool: Amount::from_micro(pay.payment.fee)?,
    };
    state::balance_after(state::meta(store)?.balance, &moves)?;
    // The slip covers the payment and the hashes of the sealed notes, but
    // the bytes here may be another copy.
    let [a, b] = &pay.sealed;
    if [sealed_hash(a), sealed_hash(b)] != pay.payment.sealed {
        return Err(PoolError::Rule("other sealed notes than the payment names"));
    }
    let s = Statement2::from(&pay.payment);
    let (spend, tap) = (&evidence.spend, &evidence.tap);
    let first = halves::explain(&s, spend, tap);
    // Both always run, so that one that accepts alone is noticed too.
    let second = std::panic::catch_unwind(|| second(&s, &spend.0, &tap.0)).unwrap_or(false);
    match (first, second) {
        (Ok(()), true) => Ok(Proven {
            slip,
            payment: pay.compact(),
            moves,
        }),
        (Err(why), false) => Err(why.into()),
        (Ok(()), false) => Err(PoolError::Disagreement(Accepted::First)),
        (Err(_), true) => Err(PoolError::Disagreement(Accepted::Second)),
    }
}

/// Step 2, second part: the new notes enter the tree, once.
pub fn enter(store: &mut impl Store, proven: &Proven) -> Result<(), PoolError> {
    if awaited(store, &proven.slip) != Some(true) {
        return Err(PoolError::Rule("no proof of this payment is awaited"));
    }
    state::add_leaves(store, &proven.payment, &proven.moves)?;
    store.delete(&booked_key(&proven.slip));
    Ok(())
}

#[cfg(all(test, not(debug_assertions)))]
mod tests;
