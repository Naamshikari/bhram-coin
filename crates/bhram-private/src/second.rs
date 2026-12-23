//! Both verifiers on every proof. [`crate::proof`] checks with Plonky3;
//! `bhram-verify2` was written from docs/PRIVATE-SPEC.md by someone who had
//! seen neither. A payment needs both. If they differ, one of them is
//! wrong: the payment is refused, and the proof itself, put on the chain
//! as a [`Dispute`], stops the pool at every node in the same block.
//!
//! Stopping must go through the chain. A node that stopped by itself
//! would refuse blocks that others accept, and a proof sent to half of
//! the network could split it.

use crate::body;
use crate::circuit::Statement;
use crate::error::PoolError;
use crate::halves::{self, SpendPublic, Statement2};
use crate::hash::Digest;
use crate::proof::{self, Proof, Reason};
use bhram_core::{Amount, CoreError, Decode, Encode, ModuleProof, Payload, Reader, Tx};

/// The kind of transaction that carries a [`Dispute`]. Free, unsigned,
/// anyone may send it; it is valid only if the verifiers really differ.
pub const DISPUTE: u8 = 35;

/// Which verifier accepted, while the other refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Accepted {
    First = 1,
    Second = 2,
}

/// The payment needs both. Both always run, so a proof that only the
/// second accepts is noticed as well.
pub fn verify(statement: &Statement, proof: &Proof) -> Result<(), PoolError> {
    both(proof::explain(statement, proof), accepts(statement, proof))
}

/// The same for the first half of a payment with one-time keys, which is
/// made before there is a payment, see [`crate::halves`].
pub fn verify_spend(public: &SpendPublic, proof: &Proof) -> Result<(), PoolError> {
    let second = second(|| {
        bhram_verify2::verify_spend(&public.root, &public.numbers, &public.taps, &proof.0).is_ok()
    });
    both(halves::explain_spend(public, proof), second)
}
/// And for the second half.
pub fn verify_tap(s: &Statement2, proof: &Proof) -> Result<(), PoolError> {
    let statement = bhram_verify2::HalvesStatement {
        root: s.root,
        tree: s.tree,
        numbers: s.numbers,
        taps: s.taps,
        commitments: s.commitments,
        value_in: s.value_in,
        value_out: s.value_out,
        context: s.context,
    };
    let second = second(|| bhram_verify2::verify_tap(&statement, &proof.0).is_ok());
    both(halves::explain_tap(s, proof), second)
}
/// Both halves of one payment, the spend half first.
pub fn verify_halves(s: &Statement2, spend: &Proof, tap: &Proof) -> Result<(), PoolError> {
    verify_spend(&s.spend_half(), spend)?;
    verify_tap(s, tap)
}

fn both(first: Result<(), Reason>, second: bool) -> Result<(), PoolError> {
    match (first, second) {
        (Ok(()), true) => Ok(()),
        (Err(why), false) => Err(why.into()),
        (Ok(()), false) => Err(PoolError::Disagreement(Accepted::First)),
        (Err(_), true) => Err(PoolError::Disagreement(Accepted::Second)),
    }
}
/// A panic of the second verifier is a refusal, as with the first.
fn second(check: impl FnOnce() -> bool) -> bool {
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).unwrap_or(false);
    #[cfg(test)]
    let answer = answer != lie::told();
    answer
}

/// The second verifier's answer. It is not known to panic; if it does,
/// that is a refusal, as with the first.
fn accepts(s: &Statement, proof: &Proof) -> bool {
    #[cfg(test)]
    if lie::told() {
        return !lie::truth(s, proof);
    }
    let statement = bhram_verify2::Statement {
        root: s.root,
        tree: s.tree,
        nullifiers: s.nullifiers,
        commitments: s.commitments,
        value_in: s.value_in,
        value_out: s.value_out,
        context: s.context,
    };
    std::panic::catch_unwind(|| bhram_verify2::verify(&statement, &proof.0).is_ok())
        .unwrap_or(false)
}

/// No proof is known on which the two differ, so tests of what happens
/// then must make the second one lie.
#[cfg(test)]
pub(crate) mod lie {
    use super::*;
    use std::cell::Cell;
    thread_local!(static LIE: Cell<bool> = const { Cell::new(false) });

    pub fn told() -> bool {
        LIE.get()
    }
    pub fn truth(s: &Statement, proof: &Proof) -> bool {
        LIE.set(false);
        let answer = accepts(s, proof);
        LIE.set(true);
        answer
    }
    /// On this thread, while `f` runs. Its users make real proofs, which
    /// only the release build does.
    #[cfg(not(debug_assertions))]
    pub fn during<R>(f: impl FnOnce() -> R) -> R {
        LIE.set(true);
        let r = f();
        LIE.set(false);
        r
    }
}

/// A statement whose proof (beside the transaction, as in a payment) the
/// verifiers answer differently. The statement is all they look at, so
/// it need not belong to a payment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dispute(pub Statement);

impl Encode for Dispute {
    fn encode(&self, out: &mut Vec<u8>) {
        let s = &self.0;
        out.extend_from_slice(&s.root);
        s.tree.encode(out);
        for d in s.nullifiers.iter().chain(&s.commitments) {
            out.extend_from_slice(d);
        }
        s.value_in.encode(out);
        s.value_out.encode(out);
        out.extend_from_slice(&s.context);
    }
}
impl Decode for Dispute {
    const MAX_BYTES: usize = 6 * 32 + 4 + 16;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        let digest = |r: &mut Reader<'_>| -> Result<Digest, CoreError> { r.array() };
        Ok(Self(Statement {
            root: digest(r)?,
            tree: r.u32()?,
            nullifiers: [digest(r)?, digest(r)?],
            commitments: [digest(r)?, digest(r)?],
            value_in: r.u64()?,
            value_out: r.u64()?,
            context: digest(r)?,
        }))
    }
}

impl Dispute {
    /// If the verifiers differ about this payment, the transaction that
    /// shows it to everyone. For nodes that refused a payment with
    /// [`PoolError::Disagreement`]: send it at once.
    pub fn about(payment: &Tx) -> Option<Tx> {
        let (body, moves) = body::parse(payment).ok()?;
        let statement = body::statement(payment, &body, &moves);
        let proof = body::proof(payment).ok()?;
        if !matches!(verify(&statement, &proof), Err(PoolError::Disagreement(_))) {
            return None;
        }
        let payload = Payload::Module {
            kind: DISPUTE,
            body: Self(statement).to_bytes(),
        };
        let mut tx = Tx::new(payment.network, payload, vec![], vec![], Amount::ZERO, 0);
        tx.proof = ModuleProof::Raw(proof.0);
        Some(tx)
    }
    /// Read one, without checking the proof.
    pub fn parse(tx: &Tx) -> Result<Self, PoolError> {
        match &tx.payload {
            Payload::Module {
                kind: DISPUTE,
                body,
            } => {
                let bare = tx.inputs.is_empty()
                    && tx.outputs.is_empty()
                    && tx.signers.is_empty()
                    && tx.fee.is_zero()
                    && tx.valid_until_ms == 0;
                if !bare {
                    return Err(PoolError::Rule("a dispute carries only its proof"));
                }
                Ok(Self::from_bytes(body)?)
            }
            _ => Err(PoolError::Rule("not a dispute")),
        }
    }
    /// Which verifier accepts, if exactly one does.
    pub fn settle(&self, tx: &Tx) -> Result<Accepted, PoolError> {
        match verify(&self.0, &body::proof(tx)?) {
            Err(PoolError::Disagreement(which)) => Ok(which),
            _ => Err(PoolError::Rule(
                "both verifiers give the same answer about this proof",
            )),
        }
    }
}
