//! Votes without signatures, for tests and the network simulator only.
//! The feature `sim` must never be on in a node.

use crate::count::{Count, Opened};
use crate::member::Ballot;
use crate::types::Slip;
use crate::vote::{SignedVote, TrueVote, VoteMsg};
use alloc::sync::Arc;
use bhram_core::encoding::Decode;
use bhram_core::HybridSig;

/// A signature of the right size that is none.
pub fn no_signature() -> bhram_core::Result<HybridSig> {
    let mut bytes = alloc::vec![0u8; HybridSig::VALIDATOR_BYTES];
    if let Some(role) = bytes.first_mut() {
        *role = 1;
    }
    HybridSig::from_bytes(&bytes)
}
/// The lists are checked, the signature is not.
pub fn unsigned(ballot: &Ballot) -> bhram_core::Result<TrueVote> {
    let msg = VoteMsg {
        signed: SignedVote {
            vote: ballot.vote.clone(),
            sig: no_signature()?,
        },
        heads: ballot.heads.clone(),
        exceptions: ballot.exceptions.clone(),
    };
    msg.verify_with(|_| Ok(()))
}
/// The paths are checked, the signatures are not.
pub fn open_unsigned(count: &Count, slip: &Arc<Slip>) -> bhram_core::Result<Opened> {
    count.open_with(slip, |_| Ok(()))
}
