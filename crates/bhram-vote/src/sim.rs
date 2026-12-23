//! Votes without signatures, for tests and the network simulator only.
//! The feature `sim` must never be on in a node.

use crate::count::{Count, Opened};
use crate::member::Ballot;
use crate::records::Records;
use crate::types::{PaymentId, Slip};
use crate::vote::{SignedVote, TrueVote, VoteMsg};
use alloc::{sync::Arc, vec::Vec};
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
/// A ballot as if it were signed.
pub fn unsigned(ballot: &Ballot) -> bhram_core::Result<TrueVote> {
    let sig = no_signature()?;
    let vote = ballot.vote.clone();
    Ok(ballot.with(SignedVote { vote, sig }))
}
/// Heads and bits are checked, the signature is not.
pub fn verify_unsigned(msg: VoteMsg, before: Option<&TrueVote>) -> bhram_core::Result<TrueVote> {
    msg.verify_with(before, |_| Ok(()))
}
/// The paths and the weight are checked, the signatures are not.
pub fn open_unsigned(
    count: &Count,
    slip: impl Fn(&PaymentId) -> Option<Arc<Slip>>,
    records: &Records,
) -> bhram_core::Result<Vec<Opened>> {
    count.open_with(slip, records, |_| Ok(()))
}
