//! What a pool transaction carries, and how it is tied to the rest of it.

use crate::circuit::Statement;
use crate::error::PoolError;
use crate::hash::Digest;
use crate::proof::{Proof, MAX_PROOF_BYTES};
use crate::sealed::Sealed;
use bhram_core::encoding::put_bytes;
use bhram_core::{Amount, CoreError, Decode, Encode, Payload, Reader, Tx};

/// Public notes in, private notes out. The transaction's ordinary inputs
/// pay the amount and the fee, and their owners sign.
pub const SHIELD: u8 = 32;
/// Private to private. Only the fee is public, and the pool pays it.
pub const TRANSFER: u8 = 33;
/// Private to public: the transaction's outputs and fee come out.
pub const UNSHIELD: u8 = 34;
pub const KINDS: [u8; 3] = [SHIELD, TRANSFER, UNSHIELD];

/// A pool transaction costs every node a proof check and 120 KB.
pub const MIN_POOL_FEE_MICRO: u64 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    /// Which past state of the pool the spent notes are shown in.
    pub root: Digest,
    pub tree: u32,
    pub nullifiers: [Digest; 2],
    pub commitments: [Digest; 2],
    pub sealed: [Sealed; 2],
    /// Entering the pool. Zero except in [`SHIELD`].
    pub deposit: Amount,
    pub proof: Proof,
}

impl Encode for Body {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.root);
        self.tree.encode(out);
        for d in self.nullifiers.iter().chain(&self.commitments) {
            out.extend_from_slice(d);
        }
        for s in &self.sealed {
            out.extend_from_slice(s.as_bytes());
        }
        self.deposit.encode(out);
        put_bytes(out, &self.proof.0);
    }
}
impl Decode for Body {
    const MAX_BYTES: usize = 5 * 32 + 4 + 2 * Sealed::BYTES + 8 + 4 + MAX_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        fn sealed(r: &mut Reader<'_>) -> Result<Sealed, CoreError> {
            Sealed::from_bytes(r.take(Sealed::BYTES)?).map_err(|_| CoreError::Invalid("note"))
        }
        Ok(Self {
            root: r.array()?,
            tree: r.u32()?,
            nullifiers: [r.array()?, r.array()?],
            commitments: [r.array()?, r.array()?],
            sealed: [sealed(r)?, sealed(r)?],
            deposit: Decode::decode(r)?,
            proof: Proof(r.bytes(MAX_PROOF_BYTES, "proof")?),
        })
    }
}

/// Money moves of a transaction, as the pool's turnstile sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moves {
    pub into_pool: Amount,
    /// Outputs and fee.
    pub out_of_pool: Amount,
}

/// Decode the body and check the shape of the whole transaction.
pub fn parse(tx: &Tx) -> Result<(Body, Moves), PoolError> {
    let Payload::Module { kind, body } = &tx.payload else {
        return Err(PoolError::Rule("not a pool transaction"));
    };
    let body = Body::from_bytes(body)?;
    let rule = |ok: bool, why| {
        if ok {
            Ok(())
        } else {
            Err(PoolError::Rule(why))
        }
    };
    rule(
        tx.fee.micro() >= MIN_POOL_FEE_MICRO,
        "a private payment costs at least 0.01 BHRAM",
    )?;
    let moves = match *kind {
        SHIELD => {
            rule(!tx.inputs.is_empty(), "nothing is paid into the pool")?;
            rule(!body.deposit.is_zero(), "nothing is paid into the pool")?;
            Moves {
                into_pool: body.deposit,
                out_of_pool: Amount::ZERO,
            }
        }
        TRANSFER | UNSHIELD => {
            // Anything public here would point at the sender.
            rule(
                tx.inputs.is_empty() && tx.signers.is_empty() && body.deposit.is_zero(),
                "a payment from the pool shows no inputs or signers",
            )?;
            rule(
                tx.outputs.is_empty() == (*kind == TRANSFER),
                "only a payment out of the pool has public outputs",
            )?;
            Moves {
                into_pool: Amount::ZERO,
                out_of_pool: tx.total_out()?,
            }
        }
        _ => return Err(PoolError::Rule("not a pool transaction")),
    };
    rule(
        body.nullifiers[0] != body.nullifiers[1],
        "the same private note is spent twice",
    )?;
    Ok((body, moves))
}

/// The transaction id it would have with an empty proof: chain, kind,
/// inputs, outputs, fee, height limit, notes, everything but the proof
/// itself and the signatures. The proof is made for exactly this.
pub fn context(tx: &Tx, body: &Body) -> Digest {
    let kind = tx.kind().number();
    let mut bare = tx.clone();
    bare.signers.clear();
    bare.payload = Payload::Module {
        kind,
        body: Body {
            proof: Proof(Vec::new()),
            ..body.clone()
        }
        .to_bytes(),
    };
    bhram_core::hash::tagged_hash("pool-context", &[&bare.hash().0])
}

pub fn statement(tx: &Tx, body: &Body, moves: &Moves) -> Statement {
    Statement {
        root: body.root,
        tree: body.tree,
        nullifiers: body.nullifiers,
        commitments: body.commitments,
        value_in: moves.into_pool.micro(),
        value_out: moves.out_of_pool.micro(),
        context: context(tx, body),
    }
}
