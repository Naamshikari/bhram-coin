//! Any bytes: no panic, bounded memory and time, one encoding only.
mod common;
mod hostile;
use bhram_core::*;
use bhram_hostile::{rounds, storm, Meter};
use bhram_ledger::Ledger;

#[global_allocator]
static METER: Meter = Meter;

#[test]
fn any_bytes() {
    storm(&hostile::readers(), rounds(300));
}

/// FUZZ-FOUND 2. The state root covers what a snapshot means, not how its
/// maps are written, so the reader itself must insist on one order.
#[test]
fn a_snapshot_has_one_encoding() {
    let c = hostile::world();
    let bytes = c.ledger.snapshot();
    let last = &c.blocks.last().unwrap().0.header;
    // The voters of the running epoch: two entries of name and count.
    let mut names: Vec<OwnerCommit> = c.signers[..3].iter().map(|k| k.commit()).collect();
    names.sort();
    let at = |n: &OwnerCommit| {
        // First mention in the file: they stand in its head.
        bytes.windows(32).position(|w| w == n.0).unwrap()
    };
    let (i, j) = (at(&names[0]), at(&names[1]));
    assert_eq!(j - i, 40, "the voters stand next to each other");
    let mut other = bytes.clone();
    other[i..i + 40].copy_from_slice(&bytes[j..j + 40]);
    other[j..j + 40].copy_from_slice(&bytes[i..i + 40]);
    assert!(
        Ledger::restore(&c.genesis, &other, last).is_err(),
        "the same state was accepted from other bytes"
    );
}
