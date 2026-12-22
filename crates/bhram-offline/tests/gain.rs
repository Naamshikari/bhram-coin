//! From how many real victims copying pays, on the real rules. The gang
//! asks for compensation under 30 names of its own. These numbers stand in
//! docs/OFFLINE.md; if a rule changes them, the document is wrong.
use bhram_offline::testbed::gang;
use bhram_offline::{Params, Tier};

#[test]
fn copying_pays_from_three_and_five_victims() {
    let p = Params::V1;
    for (tier, last_loss) in [(Tier::Chip, 2), (Tier::Plain, 4)] {
        let v = p.tier(tier).limit;
        let loses = gang(&p, tier, v, last_loss, 30, 0);
        let gains = gang(&p, tier, v, last_loss + 1, 30, 0);
        println!("{tier:?}: {last_loss} victims {loses:?}, one more {gains:?}");
        assert!(loses.gang < 0 && gains.gang > 0);
    }
}

/// Without names of its own the gang breaks even later.
#[test]
fn without_own_names_it_takes_more_than_four_and_six() {
    let p = Params::V1;
    for (tier, even) in [(Tier::Chip, 4), (Tier::Plain, 6)] {
        let v = p.tier(tier).limit;
        assert_eq!(gang(&p, tier, v, even, 0, 0).gang, 0);
        assert!(gang(&p, tier, v, even + 1, 0, 0).gang > 0);
    }
}
