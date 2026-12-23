//! Both verifiers on every arming proof, as in the private pool.
//! [`crate::proof`] checks with Plonky3; `bhram_verify2::selfname` was
//! written from docs/SELFNAME-SPEC.md by someone who had seen neither. If
//! they differ, one of them is wrong: the arming is refused, and the proof
//! itself, put on the chain as a [`Dispute`], stops arming at every node in
//! the same block. A node may not stop by itself: it would refuse blocks
//! that others accept. Notes that are armed already go on.

use crate::circuit::{Shape, Statement};
use crate::error::{Error, Result};
use crate::proof::{self, Proof};
use crate::state::ProofCheck;
use crate::wallet::Arming;
use bhram_core::{Amount, CoreError, Decode, Encode, ModuleProof, Payload, Reader, Tx};
use bhram_ledger::ModuleId;
use bhram_private::body::{proofs, Forward};
use bhram_private::second::Accepted;
use bhram_private::FORWARD;

/// Both always run, so a proof that only the second accepts is noticed as
/// well.
pub fn verify(statement: &Statement, proof: &Proof) -> Result<()> {
    let first = proof::explain(Shape::V1, statement, proof).is_ok();
    match (first, accepts(statement, proof)) {
        (true, true) => Ok(()),
        (false, false) => Err(Error::BadProof),
        (true, false) => Err(Error::Disagreement(Accepted::First)),
        (false, true) => Err(Error::Disagreement(Accepted::Second)),
    }
}
/// The second verifier's answer; should it panic, that is a refusal.
fn accepts(s: &Statement, proof: &Proof) -> bool {
    let statement = bhram_verify2::selfname::SelfnameStatement {
        r: s.r,
        bond_root: s.bond_root,
        tag: s.tag,
        epoch: s.epoch,
        context: s.context,
    };
    std::panic::catch_unwind(|| {
        bhram_verify2::selfname::verify_selfname(&statement, &proof.0).is_ok()
    })
    .unwrap_or(false)
}

/// A statement whose proof, beside the transaction, the verifiers answer
/// differently. Free, unsigned, anyone may send it; valid only if they
/// really differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dispute(pub Statement);
impl Encode for Dispute {
    fn encode(&self, o: &mut Vec<u8>) {
        let s = &self.0;
        for d in [&s.r, &s.bond_root, &s.tag] {
            o.extend_from_slice(d);
        }
        s.epoch.encode(o);
        o.extend_from_slice(&s.context);
    }
}
impl Decode for Dispute {
    const MAX_BYTES: usize = 4 * 32 + 4;
    fn decode(r: &mut Reader<'_>) -> core::result::Result<Self, CoreError> {
        Ok(Self(Statement {
            r: r.array()?,
            bond_root: r.array()?,
            tag: r.array()?,
            epoch: r.u32()?,
            context: r.array()?,
        }))
    }
}
impl Dispute {
    /// If the verifiers differ about the note this transaction arms, the
    /// transaction that shows it to everyone. A node that refused an arming
    /// with [`Error::Disagreement`] sends it at once.
    pub fn about(arming: &Tx, proofs_by: &dyn ProofCheck) -> Option<Tx> {
        let Payload::Module {
            kind: FORWARD,
            body,
        } = &arming.payload
        else {
            return None;
        };
        let f = Forward::from_bytes(body).ok()?;
        if ModuleId::from_u8(f.to) != Some(ModuleId::SelfName) {
            return None;
        }
        let (_, theirs) = proofs(arming).ok()?;
        let a = Arming::from_bytes(&[&f.data, theirs].concat()).ok()?;
        let statement = a.statement(&arming.network.0);
        if !matches!(
            proofs_by.check(&statement, &a.proof),
            Err(Error::Disagreement(_))
        ) {
            return None;
        }
        let payload = crate::module::Call::Dispute(Self(statement)).payload();
        let mut tx = Tx::new(arming.network, payload, vec![], vec![], Amount::ZERO, 0);
        tx.proof = ModuleProof::Raw(a.proof.0);
        Some(tx)
    }
    /// Which verifier accepts, if exactly one does. The transaction must
    /// carry nothing else.
    pub fn settle(&self, tx: &Tx, proofs_by: &dyn ProofCheck) -> Result<Accepted> {
        let ModuleProof::Raw(proof) = &tx.proof else {
            return Err(Error::Rule("a dispute carries its proof"));
        };
        match proofs_by.check(&self.0, &Proof(proof.clone())) {
            Err(Error::Disagreement(which)) => Ok(which),
            _ => Err(Error::Rule(
                "both verifiers give the same answer about this proof",
            )),
        }
    }
    pub(crate) fn is_bare(tx: &Tx) -> Result<()> {
        let bare = tx.inputs.is_empty()
            && tx.outputs.is_empty()
            && tx.signers.is_empty()
            && tx.fee.is_zero()
            && tx.valid_until_ms == 0;
        if bare {
            Ok(())
        } else {
            Err(Error::Rule("a dispute carries only its proof"))
        }
    }
}
