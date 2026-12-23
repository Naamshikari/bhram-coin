//! What a pool transaction carries, and how it is tied to the rest of it.

use crate::circuit::Statement;
use crate::error::PoolError;
use crate::hash::{self, Digest, Role};
use crate::proof::{Proof, MAX_PROOF_BYTES};
use crate::sealed::{NoteSecret, Sealed};
use crate::state::END_MS;
use bhram_core::encoding::put_bytes;
use bhram_core::{Amount, CoreError, Decode, Encode, ModuleProof, Payload, Reader, Tx};

/// Public notes in, private notes out. The transaction's ordinary inputs
/// pay the amount and the fee, and their owners sign.
pub const SHIELD: u8 = 32;
/// Private to private. Only the fee is public, and the pool pays it.
pub const TRANSFER: u8 = 33;
/// Private to public: the transaction's outputs and fee come out.
pub const UNSHIELD: u8 = 34;
/// Private to another part of the ledger, which is told what the money is
/// for and may need a proof of its own ([`Forward`]). Only the fee and the
/// amount are public.
pub const FORWARD: u8 = 36;
pub const KINDS: [u8; 4] = [SHIELD, TRANSFER, UNSHIELD, FORWARD];

/// The only fees a pool transaction may pay, each four times the one before.
/// A fee is public, so one of anybody's own choice would tell wallets apart.
/// The chain states the step to use, the same for all
/// ([`crate::state::Meta::fee`]).
pub const FEE_STEPS: [u64; 4] = [10_000, 40_000, 160_000, 640_000];
/// The lowest: a pool transaction costs every node a proof check and 160 KB.
pub const MIN_POOL_FEE_MICRO: u64 = FEE_STEPS[0];
/// The lowest for a [`FORWARD`], which costs them two proofs.
pub const MIN_FORWARD_FEE_MICRO: u64 = FEE_STEPS[1];
/// Most a [`FORWARD`] may tell the module it pays, beside a proof.
pub const MAX_FORWARD_DATA: usize = 1024;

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
    }
}
impl Decode for Body {
    const MAX_BYTES: usize = 5 * 32 + 4 + 2 * Sealed::BYTES + 8;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            root: r.array()?,
            tree: r.u32()?,
            nullifiers: [r.array()?, r.array()?],
            commitments: [r.array()?, r.array()?],
            sealed: [sealed(r)?, sealed(r)?],
            deposit: Decode::decode(r)?,
        })
    }
}

/// The body of a [`FORWARD`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    pub body: Body,
    /// Number of the ledger module that is paid.
    pub to: u8,
    pub amount: Amount,
    /// For that module. Part of the transaction id, so the pool's proof is
    /// good for exactly this.
    pub data: Vec<u8>,
}
impl Encode for Forward {
    fn encode(&self, out: &mut Vec<u8>) {
        self.body.encode(out);
        out.push(self.to);
        self.amount.encode(out);
        put_bytes(out, &self.data);
    }
}
impl Decode for Forward {
    const MAX_BYTES: usize = Body::MAX_BYTES + 1 + 8 + 4 + MAX_FORWARD_DATA;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            body: Decode::decode(r)?,
            to: r.u8()?,
            amount: Decode::decode(r)?,
            data: r.bytes(MAX_FORWARD_DATA, "data for a module")?,
        })
    }
}

/// What a wallet needs of a payment to find its notes: everything but the
/// proof, 2.5 KB instead of 137. Nodes serve these in chain order; the
/// pool's record keeps a running hash of them ([`Compact::chain`]), so a
/// wallet notices if one was left out, reordered or altered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compact {
    pub nullifiers: [Digest; 2],
    pub commitments: [Digest; 2],
    pub sealed: [Sealed; 2],
}

impl Compact {
    pub const BYTES: usize = 4 * 32 + 2 * Sealed::BYTES;

    pub fn of(body: &Body) -> Self {
        Self {
            nullifiers: body.nullifiers,
            commitments: body.commitments,
            sealed: body.sealed.clone(),
        }
    }
    /// A deposit whose owner and value are public, see
    /// [`crate::state::deposit_public`]. It has the same form: no
    /// nullifiers, the note's commitment, an empty leaf where the second
    /// would be, and in place of the first encrypted note its contents in
    /// the clear.
    pub fn public(owner: &Digest, value: Amount, blinding: &[u8; 24]) -> Self {
        let mut open = Box::new([0u8; Sealed::BYTES]);
        for (to, from) in open.iter_mut().zip(
            owner
                .iter()
                .chain(&value.micro().to_le_bytes())
                .chain(blinding),
        ) {
            *to = *from;
        }
        let commitment = hash::hash(
            Role::Note,
            &hash::note_block(owner, value.micro(), blinding),
        );
        Self {
            nullifiers: [[0; 32]; 2],
            commitments: [commitment, [0; 32]],
            sealed: [Sealed(open), Sealed(Box::new([0; Sealed::BYTES]))],
        }
    }
    /// Owner and note, if this is exactly what [`Self::public`] makes. A
    /// proven payment never is: nobody knows a note that hashes to zero.
    pub fn as_public(&self) -> Option<(Digest, NoteSecret)> {
        let (owner, rest) = self.sealed[0].as_bytes().split_first_chunk()?;
        let (value, rest) = rest.split_first_chunk()?;
        let (blinding, _) = rest.split_first_chunk()?;
        let value = Amount::from_micro(u64::from_le_bytes(*value)).ok()?;
        (*self == Self::public(owner, value, blinding)).then(|| {
            let note = NoteSecret {
                value: value.micro(),
                blinding: *blinding,
            };
            (*owner, note)
        })
    }
    /// The running hash after this payment, given the one before it. It
    /// starts at zero.
    pub fn chain(&self, before: &Digest) -> Digest {
        bhram_core::hash::tagged_hash("pool-feed", &[before, &self.to_bytes()])
    }
}
impl Encode for Compact {
    fn encode(&self, out: &mut Vec<u8>) {
        for d in self.nullifiers.iter().chain(&self.commitments) {
            out.extend_from_slice(d);
        }
        for s in &self.sealed {
            out.extend_from_slice(s.as_bytes());
        }
    }
}
pub(crate) fn sealed(r: &mut Reader<'_>) -> Result<Sealed, CoreError> {
    Sealed::from_bytes(r.take(Sealed::BYTES)?).map_err(|_| CoreError::Invalid("note"))
}
impl Decode for Compact {
    const MAX_BYTES: usize = Self::BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            nullifiers: [r.array()?, r.array()?],
            commitments: [r.array()?, r.array()?],
            sealed: [sealed(r)?, sealed(r)?],
        })
    }
}

/// Money moves of a transaction, as the pool's turnstile sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moves {
    pub into_pool: Amount,
    /// Outputs, fee and what another module gets.
    pub out_of_pool: Amount,
}

/// Decode the body and check the shape of the whole transaction.
pub fn parse(tx: &Tx) -> Result<(Body, Moves), PoolError> {
    let Payload::Module { kind, body } = &tx.payload else {
        return Err(PoolError::Rule("not a pool transaction"));
    };
    let (body, forwarded) = if *kind == FORWARD {
        let f = Forward::from_bytes(body)?;
        (f.body, f.amount)
    } else {
        (Body::from_bytes(body)?, Amount::ZERO)
    };
    let rule = |ok: bool, why| {
        if ok {
            Ok(())
        } else {
            Err(PoolError::Rule(why))
        }
    };
    rule(
        FEE_STEPS.contains(&tx.fee.micro()),
        "a private payment costs 0.01, 0.04, 0.16 or 0.64 BHRAM",
    )?;
    rule(
        tx.valid_until_ms != 0 && tx.valid_until_ms % END_MS == 0,
        "a private payment ends at a full hour",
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
        TRANSFER | UNSHIELD | FORWARD => {
            // Anything public here would point at the sender.
            rule(
                tx.inputs.is_empty() && tx.signers.is_empty() && body.deposit.is_zero(),
                "a payment from the pool shows no inputs or signers",
            )?;
            rule(
                tx.outputs.is_empty() == (*kind != UNSHIELD),
                "only a payment out of the pool has public outputs",
            )?;
            if *kind == FORWARD {
                rule(!forwarded.is_zero(), "nothing is paid to the module")?;
                rule(
                    tx.fee.micro() >= MIN_FORWARD_FEE_MICRO,
                    "a payment to a module costs at least 0.04 BHRAM",
                )?;
            }
            Moves {
                into_pool: Amount::ZERO,
                out_of_pool: tx.total_out()?.checked_add(forwarded)?,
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

/// The proof beside the signers (`Tx::proof`), which a pool transaction
/// must carry. It is outside the transaction id.
pub fn proof(tx: &Tx) -> Result<Proof, PoolError> {
    proofs(tx).map(|(ours, _)| ours)
}

/// The pool's proof, and in a [`FORWARD`] what follows it: a proof for the
/// module that is paid. There the pool's own comes with its length in front.
pub fn proofs(tx: &Tx) -> Result<(Proof, &[u8]), PoolError> {
    let ModuleProof::Raw(bytes) = &tx.proof else {
        return Err(PoolError::Rule("a private payment carries its proof"));
    };
    if matches!(&tx.payload, Payload::Module { kind: FORWARD, .. }) {
        let mut r = Reader::new(bytes);
        let ours = r
            .bytes(MAX_PROOF_BYTES, "proof")
            .map_err(|_| PoolError::BadProof)?;
        let theirs = r.take(r.remaining()).map_err(|_| PoolError::BadProof)?;
        Ok((Proof(ours), theirs))
    } else if bytes.len() <= MAX_PROOF_BYTES {
        Ok((Proof(bytes.clone()), &[]))
    } else {
        Err(PoolError::BadProof)
    }
}

/// The transaction id: chain, kind, inputs, outputs, fee, height limit,
/// notes, everything but the signatures and the proof, which is made for
/// exactly this.
pub fn context(tx: &Tx) -> Digest {
    bhram_core::hash::tagged_hash("pool-context", &[&tx.hash().0])
}

pub fn statement(tx: &Tx, body: &Body, moves: &Moves) -> Statement {
    Statement {
        root: body.root,
        tree: body.tree,
        nullifiers: body.nullifiers,
        commitments: body.commitments,
        value_in: moves.into_pool.micro(),
        value_out: moves.out_of_pool.micro(),
        context: context(tx),
    }
}
