//! From how many real victims copying pays, on the real rules, with own
//! names among the harmed. These numbers stand in docs/OFFLINE.md; if a rule
//! changes them, the document is wrong.
use bhram_offline::testbed::{gang, Plan, HOUR};
use bhram_offline::{Params, Tier};

/// What the same gang had under the rule that stood here until 22 Dec 2026:
/// of the bond, 2 (chip) or 4 (plain) notes were penalty; note and rest,
/// two notes in both cases, were shared equally.
fn before(tier: Tier, value: u64, real: u64, own: u64) -> i128 {
    let bond = Params::V1.tier(tier).bond_ratio;
    let share = (2 * value / (real + own)).min(value);
    i128::from(real * value + own * share) - i128::from((1 + bond) * value)
}
fn plan(real: u64, own: u64) -> Plan {
    Plan {
        real,
        own,
        ..Plan::default()
    }
}

/// Grok's first claim was right: 3 victims with a chip paid 81.8 BHRAM, 5
/// without a chip 17.9.
#[test]
fn copying_paid_from_three_and_five_and_no_longer_does() {
    let p = Params::V1;
    for (tier, k, was) in [(Tier::Chip, 3, 81_818_160), (Tier::Plain, 5, 17_857_130)] {
        let v = p.tier(tier).limit;
        assert_eq!(p.tier(tier).bond_ratio, k);
        assert_eq!(before(tier, v, k, 30) / 1_000, was / 1_000);
        for own in [0, 1, 2, 5, 30] {
            for real in 0..=k {
                if real + own < 2 {
                    continue;
                }
                let g = gang(&p, tier, v, plan(real, own));
                assert!(g.gang < 0, "{tier:?} {real} real, {own} own: {g:?}");
            }
        }
    }
}

/// The bond's worth of receivers is paid in full, late ones too. Before,
/// three with a chip missed a whole note together, and whoever came online
/// after the payout got nothing.
#[test]
fn as_many_as_the_bond_covers_are_paid_in_full() {
    let p = Params::V1;
    for tier in [Tier::Chip, Tier::Plain] {
        let (v, b) = (p.tier(tier).limit, p.tier(tier).bond_ratio);
        for real in 1..=b {
            for late in 0..=real {
                let how = Plan {
                    late,
                    ..plan(real, 0)
                };
                assert_eq!(gang(&p, tier, v, how).victims_lost, 0, "{how:?}");
            }
        }
    }
}

/// What no payout rule can stop: one victim more than the bond has notes,
/// and the goods alone are worth all the gang put up. Own names bring at
/// most one note on top.
#[test]
fn where_it_still_pays() {
    let p = Params::V1;
    for tier in [Tier::Chip, Tier::Plain] {
        let (v, b) = (p.tier(tier).limit, p.tier(tier).bond_ratio);
        assert_eq!(gang(&p, tier, v, plan(b + 1, 0)).gang, 0);
        let g = gang(&p, tier, v, plan(b + 1, 30)).gang;
        assert!(0 < g && g < i128::from(v) && g < before(tier, v, b + 1, 30));
        assert!(gang(&p, tier, v, plan(b + 2, 0)).gang > 0);
    }
}

/// The six hours of an undisputed claim: a friend of the cheat claims
/// first and is paid before the victims are online. That costs the rule one
/// victim. If the first claim, too, waited for the end of the claim time,
/// it would not: this is for the owner to decide.
#[test]
fn a_friend_who_is_paid_first() {
    let p = Params::V1;
    let patient = Params {
        settle_ms: 79 * HOUR,
        ..p
    };
    for tier in [Tier::Chip, Tier::Plain] {
        let (v, b) = (p.tier(tier).limit, p.tier(tier).bond_ratio);
        for own in [1, 2, 5, 30] {
            let how = |real| Plan {
                first_paid: true,
                ..plan(real, own)
            };
            for real in 1..b {
                assert!(
                    gang(&p, tier, v, how(real)).gang < 0,
                    "{tier:?} {real} {own}"
                );
            }
            let g = gang(&p, tier, v, how(b)).gang;
            assert!((g == 0 && own == 1) || (0 < g && g < i128::from(v)));
            assert!(gang(&patient, tier, v, how(b)).gang < 0);
        }
    }
}

/// Payouts never exceed what is there, for any number of claims, and the
/// sums behind the rule hold for every number of names, not only those run
/// above.
#[test]
fn the_rule_itself() {
    let p = Params::V1;
    for tier in [Tier::Chip, Tier::Plain] {
        let (v, b) = (p.tier(tier).limit, p.tier(tier).bond_ratio);
        for n in 1..=1_024u32 {
            let out = p.share(tier, v, n) * u64::from(n);
            assert!(out <= (1 + b - p.tier(tier).penalty_ratio) * v);
            for real in 0..=b.min(u64::from(n)) {
                let own = (u64::from(n) - real) * p.share(tier, v, n);
                assert!(real * v + own < (1 + b) * v, "{n} claims, {real} real");
            }
        }
    }
}
