//! A measurement, not a test:
//! `cargo test --release -p bhram-vote -- --ignored --nocapture million`

use super::*;
use std::time::Instant;

fn paying(n: u64) -> Arc<Slip> {
    let hash = |what: u64| {
        let bytes = [n.to_le_bytes(), what.to_le_bytes()].concat();
        Hash32(bhram_core::hash::tagged_hash("vote-size", &[&bytes]))
    };
    let mut p = payment(&[1], 0, 900, &[]);
    p.spends[0].note = NoteKey(hash(1));
    Arc::new(Slip::checked(PaymentId(hash(2)), p, &[key(0)], false).unwrap())
}

#[test]
#[ignore = "takes a while; run it in a release build"]
fn a_million_marks() {
    let mut c = Chain::new(4, &[]);
    let mut n = 0;
    for all in [0u64, 10_000, 100_000, 1_000_000] {
        let start = Instant::now();
        while n < all {
            c.r.book_final(&paying(n)).unwrap();
            n += 1;
        }
        let book = start.elapsed();
        let start = Instant::now();
        c.idle();
        let first = start.elapsed();
        // The next record has a thousand payments.
        for i in 0..1_000 {
            c.r.book_final(&paying((1 << 40) + all * 1_000 + i))
                .unwrap();
        }
        let start = Instant::now();
        c.idle();
        let record = start.elapsed();
        let start = Instant::now();
        let copies: Vec<Records> = (0..100).map(|_| c.r.clone()).collect();
        let copy = start.elapsed() / 100;
        let start = Instant::now();
        let roots: BTreeSet<Hash32> = copies.iter().map(Records::root).collect();
        let root = start.elapsed() / 100;
        assert_eq!(roots.len(), 1);
        std::println!(
            "{all} marks: book them {book:?}, record {first:?}, \
             record with 1,000 more {record:?}, copy {copy:?}, root() {root:?}"
        );
    }
}
