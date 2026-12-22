//! Real encoded sizes of headers and commits, and what they add up to.
use bhram_core::*;
use bhram_ledger::{Member, ValidatorSet};

fn main() {
    let keys: Vec<_> = (0..100u8)
        .map(|i| KeyPair::from_seed(&[i; 32]).expect("key"))
        .collect();
    let net = GenesisHash([1; 32]);
    println!("header {} bytes at most", BlockHeader::MAX_BYTES);
    println!("validators  signers  commit B  set B  | commits/day: 1 s blocks, heartbeat only | window 3 h, 1 s | one per hour, day");
    for n in [7usize, 67, 100] {
        let set = ValidatorSet::new(
            keys[..n]
                .iter()
                .map(|k| Member {
                    id: k.commit(),
                    keys: k.public().clone(),
                    lottery: k.lottery_key(),
                    weight: 1,
                })
                .collect(),
            Hash32::default(),
        )
        .expect("set");
        let q = set.quorum() as usize;
        for signers in [q, n] {
            let votes: Vec<_> = keys[..signers]
                .iter()
                .map(|k| {
                    Vote::sign(
                        k,
                        &net,
                        VoteKind::Precommit,
                        1_000_000,
                        0,
                        Some(BlockHash([2; 32])),
                        None,
                    )
                    .expect("vote")
                })
                .collect();
            let c = Commit::from_votes(1_000_000, 0, BlockHash([2; 32]), votes).expect("commit");
            set.verify_commit(&net, &c).expect("valid");
            let b = c.to_bytes().len() as f64;
            let mb = |n: f64| n / 1e6;
            println!(
                "{n:>10} {signers:>8} {b:>9} {:>6}  | {:>9.1} MB {:>8.1} MB | {:>8.1} MB | {:>6.2} MB",
                set.to_bytes().len(),
                mb(b * 86_400.0), mb(b * 1_440.0), mb(b * 10_800.0), mb(b * 24.0),
            );
        }
    }
}
