//! The pool's trap: a proof that takes one micro-BHRAM out of a tree
//! without a note in it, while nothing is paid in. No honest pool, now or
//! later, has such a payment, whatever is hidden in it. So a proof that
//! both verifiers accept shows that private money can be made from
//! nothing, and whoever has one could as well have taken the pool's coins.
//!
//! It is opened by a fault in the circuit's sums, in its tree check, in the
//! proof system or its hash. It is not opened by a fault that needs a real
//! note, such as two nullifiers for one note, nor by one verifier alone
//! being wrong: that is a [`crate::second::Dispute`].

use crate::circuit::{Statement, DEPTH};
use crate::error::PoolError;
use crate::hash::Digest;
use crate::proof::{Proof, MAX_PROOF_BYTES};
use crate::tree::empty;
use bhram_core::encoding::put_bytes;
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, GenesisHash, OwnerCommit, Reader};

/// What the finder still chooses; everything else is fixed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trap {
    pub nullifiers: [Digest; 2],
    pub commitments: [Digest; 2],
    pub proof: Vec<u8>,
}
impl Encode for Trap {
    fn encode(&self, o: &mut Vec<u8>) {
        for d in self.nullifiers.iter().chain(&self.commitments) {
            o.extend_from_slice(d);
        }
        put_bytes(o, &self.proof);
    }
}
impl Decode for Trap {
    const MAX_BYTES: usize = 4 * 32 + 4 + MAX_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            nullifiers: [r.array()?, r.array()?],
            commitments: [r.array()?, r.array()?],
            proof: r.bytes(MAX_PROOF_BYTES, "pool proof")?,
        })
    }
}
impl Trap {
    /// The claim that must be false. It names who is paid, so a proof seen
    /// on its way is worth nothing to anybody else.
    pub fn statement(&self, net: &GenesisHash, claimant: &OwnerCommit) -> Statement {
        Statement {
            root: empty()[DEPTH],
            tree: 0,
            nullifiers: self.nullifiers,
            commitments: self.commitments,
            value_in: 0,
            value_out: 1,
            context: tagged_hash("pool-trap", &[&net.0, &claimant.0]),
        }
    }
    pub fn open(&self, net: &GenesisHash, claimant: &OwnerCommit) -> Result<(), PoolError> {
        crate::second::verify(&self.statement(net, claimant), &Proof(self.proof.clone()))
    }
}
