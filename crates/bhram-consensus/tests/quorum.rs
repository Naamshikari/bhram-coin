//! The ledger checks commits with its own quorum and Malachite decides
//! with its own threshold. If they ever differed, one would finalise a
//! block the other refuses.
use arc_malachitebft_core_types::ThresholdParams;
use bhram_core::{Hash32, KeyPair};
use bhram_ledger::{Member, ValidatorSet};

#[test]
fn malachite_and_the_ledger_mean_the_same_two_thirds() {
    let keys: Vec<_> = (0..100u8)
        .map(|i| KeyPair::from_seed(&[i; 32]).unwrap())
        .collect();
    let set = |weights: &[u64]| {
        let members = weights.iter().zip(&keys).map(|(w, k)| Member {
            id: k.commit(),
            keys: k.public().clone(),
            lottery: k.lottery_key(),
            weight: *w,
        });
        ValidatorSet::new(members.collect(), Hash32::default()).unwrap()
    };
    let t = ThresholdParams::default().quorum;
    let big = 369_000_000_000_000u64;
    for total in (1..500).chain([big - 2, big - 1, big]) {
        let need = set(&[total]).quorum();
        assert!(t.is_met(need, total), "{total}");
        assert!(!t.is_met(need - 1, total), "{total}");
    }
    assert_eq!(set(&[1; 7]).quorum(), 5);
    assert_eq!(set(&[1; 100]).quorum(), 67);
}
