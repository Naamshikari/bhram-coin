//! Final blocks from others.
//!
//! Nodes drop most certificates of old blocks. What is left proves the
//! blocks before it as well, through the hashes between them, as long as
//! one and the same validator set decided them all.

use bhram_core::{BlockHash, BlockHeader, Commit, GenesisHash};
use bhram_ledger::{verify_headers, Error, ValidatorSet};

/// Is this whole run final? `headers` follow each other without a gap,
/// `commit` is for the last one, and `set` is in force for the first.
/// Everything but the signatures is checked first, and nothing has been
/// applied when this returns an error.
pub fn verify_run(
    genesis: &GenesisHash,
    set: &ValidatorSet,
    commit: &Commit,
    headers: &[BlockHeader],
) -> Result<(), Error> {
    let (_, earlier) = headers.split_last().ok_or(Error::Commit("no headers"))?;
    // Otherwise a set that has been replaced could go on deciding.
    if !earlier.is_empty() {
        let same = set.hash();
        if earlier.iter().any(|h| h.next_validators != same) {
            return Err(Error::Commit("the validators changed inside the run"));
        }
    }
    verify_headers(genesis, set, commit, headers)
}

/// Does the first block of a verified run continue this chain?
pub fn follows(first: &BlockHeader, height: u64, tip: BlockHash) -> bool {
    height.checked_add(1) == Some(first.height) && first.parent == tip
}
