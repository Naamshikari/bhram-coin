//! The ledger side: every rule once, then random sequences.
mod common;
use bhram_core::{Hash32, OwnerCommit};
use bhram_island::module::*;
use bhram_island::*;
use common::*;
use proptest::prelude::*;

type W = World<Toy>;
fn world() -> W {
    W::new(
        Params::V1,
        Toy,
        (0..7).map(Key::keeper).collect(),
        100,
        1_000,
    )
}
/// A wallet with money, old enough for a fallback.
fn payer(w: &mut W, n: u64) -> Key {
    let k = Key::toy(n);
    w.fund(k.id(), 10_000);
    w.lock(&k, bhr(1), false, 1).unwrap();
    w.wait(7 * DAY);
    k
}
fn shop(n: u64) -> OwnerCommit {
    Key::toy(n).id()
}
const V: u64 = 20 * BHR;

#[test]
fn a_certificate_is_paid_at_once_and_the_bond_comes_back() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let start = w.balance(&a.id());
    let l = w.lock(&a, bhr(20), true, DAY).unwrap();
    assert_eq!(l.bonded_until_ms, l.locked_ms + 30 * MIN);
    let (s, r) = spend(&a, &l, shop(30), 1);
    let v = w.votes(&l, &s, &[6, 0, 2, 3, 5, 1]);
    assert!(Certificate::of(&v[..4]).is_none());
    let c = Certificate::of(&v).unwrap();
    assert_eq!(w.balance(&shop(30)), 0);
    w.claim(&s, &r, Some(&c)).unwrap();
    assert_eq!(w.balance(&shop(30)), V);
    assert!(w.claim(&s, &r, Some(&c)).is_err(), "twice");
    assert!(w.claim(&s, &r, None).is_err(), "twice");
    // The fee, 0.1%, went to the five who signed.
    let k = w.keepers[c.seats()[0] as usize].id();
    let rec: KeeperRec = read(&w.host, &keeper_key(&k)).unwrap().unwrap();
    assert_eq!(rec.earned.micro(), V / 1_000 / 5);
    w.wait(4 * DAY);
    assert_eq!(w.balance(&a.id()), start - V - V / 1_000);
    assert!(w.note(&l).is_none());
    assert_eq!((w.host.insurance, w.host.burned), (0, 0));
    let o = w.owners[c.seats()[0] as usize].id();
    w.run(&[o], &Call::Collect { keeper: k }).unwrap();
    assert_eq!(w.balance(&o), V / 5_000);
}

#[test]
fn a_certificate_beats_an_earlier_bonded_claim() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let l = w.lock(&a, bhr(20), true, DAY).unwrap();
    let (s1, r1) = spend(&a, &l, shop(30), 1);
    let (s2, r2) = spend(&a, &l, shop(31), 2);
    w.claim(&s2, &r2, None).unwrap();
    assert_eq!(w.balance(&shop(31)), 0, "it waits");
    w.wait(4 * DAY - MIN);
    let c = Certificate::of(&w.votes(&l, &s1, &[0, 1, 2, 3, 4])).unwrap();
    w.claim(&s1, &r1, Some(&c)).unwrap();
    assert_eq!(w.balance(&shop(30)), V);
    w.wait(2 * MIN);
    assert_eq!(w.balance(&shop(31)), V, "out of the bond");
    // Bond 5: one part paid the shop, one is the penalty, three nobody
    // asked for.
    assert_eq!(w.host.insurance + w.host.burned, 4 * V);
    assert!(w.lock(&a, bhr(1), false, DAY).is_err(), "flagged for good");
}

#[test]
fn nobody_claims_all_goes_back_and_one_claim_gets_the_note() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let start = w.balance(&a.id());
    let _forgotten = w.lock(&a, bhr(20), true, DAY).unwrap();
    let l = w.lock(&a, bhr(20), false, DAY).unwrap();
    // Two votes only, no fallback: signing was paying all the same.
    let (s, r) = spend(&a, &l, shop(30), 1);
    w.claim(&s, &r, None).unwrap();
    w.wait(4 * DAY);
    assert_eq!(w.balance(&shop(30)), V);
    assert_eq!(w.balance(&a.id()), start - V);
}

/// A chain that halts must not eat a certificate.
#[test]
fn a_halt_over_the_deadline_does_not_help_the_refund() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let l = w.lock(&a, bhr(20), true, DAY).unwrap();
    let (s, r) = spend(&a, &l, shop(30), 1);
    let c = Certificate::of(&w.votes(&l, &s, &[0, 1, 2, 3, 4])).unwrap();
    w.wait(3 * DAY);
    w.halt(5 * DAY);
    assert!(w.host.time_ms > l.claim_until_ms);
    w.claim(&s, &r, Some(&c)).unwrap();
    assert_eq!(w.balance(&shop(30)), V);
}

#[test]
fn copies_share_the_bond_within_its_limit() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let l = w.lock(&a, bhr(20), true, DAY).unwrap();
    for i in 0..6u8 {
        let (s, r) = spend(&a, &l, shop(30 + u64::from(i)), i);
        w.claim(&s, &r, None).unwrap();
    }
    w.wait(5 * DAY);
    for i in 0..6 {
        // Five would be whole; with six each gets half.
        assert_eq!(w.balance(&shop(30 + i)), V / 2);
    }
}

#[test]
fn a_cheating_keeper_is_slashed_and_nobody_else_can_be() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let l = w.lock(&a, bhr(20), false, DAY).unwrap();
    let (s1, _) = spend(&a, &l, shop(30), 1);
    let (s2, _) = spend(&a, &l, shop(31), 2);
    let (v1, v2) = (
        w.votes(&l, &s1, &[3])[0].clone(),
        w.votes(&l, &s2, &[3])[0].clone(),
    );
    let (k3, k4) = (w.keepers[3].id(), w.keepers[4].id());
    assert!(KeeperProof::new(k3, v1.clone(), v1.clone()).is_err());
    // The same two votes said to be another keeper's.
    let p = KeeperProof::new(k4, v1.clone(), v2.clone()).unwrap();
    assert!(w.run(&[], &Call::KeeperProof(Box::new(p))).is_err());
    // A vote changed to contradict.
    let mut bent = v1.clone();
    bent.challenge = s2.challenge;
    let p = KeeperProof::new(k3, v1.clone(), bent).unwrap();
    assert!(w.run(&[], &Call::KeeperProof(Box::new(p))).is_err());
    let p = Call::KeeperProof(Box::new(KeeperProof::new(k3, v2, v1).unwrap()));
    w.run(&[], &p).unwrap();
    assert!(w.run(&[], &p).is_err(), "once");
    assert_eq!(w.host.insurance, 333 * BHR / 10);
    // No new notes with an empty seat, old ones live on.
    assert!(w.lock(&a, bhr(20), false, DAY).is_err());
    let c = Certificate::of(&w.votes(&l, &s1, &[0, 1, 2, 4, 5])).unwrap();
    let (_, r) = spend(&a, &l, shop(30), 1);
    w.claim(&s1, &r, Some(&c)).unwrap();
    // Two thirds of the bond wait for people he harmed; then they go too.
    w.wait(11 * DAY);
    assert_eq!(w.host.insurance, 100 * BHR);
}

#[test]
fn a_copy_proof_cuts_the_bond_and_cannot_be_made_up() {
    let mut w = world();
    let (a, b) = (payer(&mut w, 20), Key::toy(21));
    let l = w.lock(&a, bhr(20), true, DAY).unwrap();
    let (s1, _) = spend(&a, &l, shop(30), 1);
    let (s2, _) = spend(&a, &l, shop(31), 2);
    assert!(CopyProof::new(s1.clone(), s1.clone()).is_err());
    // Another key about the same note.
    let fake = Lock {
        spend_key: b.id(),
        ..l
    };
    let (x, _) = spend(&b, &fake, shop(32), 3);
    let p = CopyProof::new(s1.clone(), x).unwrap();
    assert!(w.run(&[], &Call::CopyProof(Box::new(p))).is_err());
    let p = CopyProof::new(s2, s1).unwrap();
    w.run(&[], &Call::CopyProof(Box::new(p))).unwrap();
    assert_eq!(
        w.host.insurance, V,
        "the penalty; the rest waits for the harmed"
    );
}

/// Three bad keepers: two certificates. The ledger pays the note once,
/// the second shop gets what the slashed bonds give.
#[test]
fn three_bad_keepers_cost_shops_and_not_the_ledger() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let mut shops_lost = 0;
    let mut sold = 0;
    for n in 0..8u8 {
        let l = w.lock(&a, bhr(25), false, DAY).unwrap();
        sold += l.value.micro();
        if n == 7 {
            for (i, honest) in [[0, 1], [2, 3]].iter().enumerate() {
                let (s, r) = spend(&a, &l, shop(100 + i as u64), i as u8);
                let seats = [&honest[..], &[4, 5, 6]].concat();
                let c = Certificate::of(&w.votes(&l, &s, &seats)).unwrap();
                w.claim(&s, &r, Some(&c)).unwrap();
            }
            shops_lost = 50 * BHR - w.balance(&shop(100)) - w.balance(&shop(101));
        }
    }
    assert!(sold <= 200 * BHR);
    assert_eq!(shops_lost, 0, "one copy is covered by three bonds");
    for i in [4, 5, 6] {
        let r: KeeperRec = read(&w.host, &keeper_key(&w.keepers[i].id()))
            .unwrap()
            .unwrap();
        assert!(r.slashed && r.bond.is_zero());
    }
    for i in 0..4 {
        let r: KeeperRec = read(&w.host, &keeper_key(&w.keepers[i].id()))
            .unwrap()
            .unwrap();
        assert!(!r.slashed);
    }
}

#[test]
fn a_keeper_is_replaced_and_old_notes_keep_their_seven() {
    let mut w = world();
    let a = payer(&mut w, 20);
    let l = w.lock(&a, bhr(20), false, 7 * DAY).unwrap();
    let old = w.roster_now();
    let (k0, o0) = (w.keepers[0].id(), w.owners[0].id());
    let leave = Call::Leave { keeper: k0 };
    assert!(w.run(&[w.owners[1].id()], &leave).is_err(), "not the owner");
    w.run(&[o0], &leave).unwrap();
    assert!(w.lock(&a, bhr(20), false, DAY).is_err(), "empty seat");
    let (new, owner) = (Key::keeper(50), Key::toy(51));
    w.fund(owner.id(), 100);
    let yes_until = |w: &W, seats: &[u8], until_ms: u64| -> Vec<Approval> {
        let mut d = Disk::default();
        seats
            .iter()
            .map(|i| {
                keeper(&w.keepers[*i as usize], w.island, *i, &mut d)
                    .approve(&old, 0, &new.id(), &owner.id(), until_ms)
                    .unwrap()
            })
            .collect()
    };
    let yes = |w: &W, seats: &[u8]| yes_until(w, seats, w.host.time_ms() + DAY);
    let all = [1, 2, 3, 4, 5];
    // Signed for ever, too long, or used too late.
    for end in [u64::MAX, w.host.time_ms() + 8 * DAY] {
        assert!(w.join(0, &new, &owner, yes_until(&w, &all, end)).is_err());
    }
    let mut stretched = yes_until(&w, &all, w.host.time_ms() + MIN);
    let stale = stretched.clone();
    w.wait(2 * MIN);
    assert!(w.join(0, &new, &owner, stale).is_err());
    for a in &mut stretched {
        a.until_ms += DAY;
    }
    assert!(w.join(0, &new, &owner, stretched).is_err(), "the end is signed too");
    let four = yes(&w, &[1, 2, 3, 4]);
    assert!(w.join(0, &new, &owner, four).is_err());
    let twice = yes(&w, &[1, 2, 3, 4, 4]);
    assert!(w.join(0, &new, &owner, twice).is_err());
    let back = yes(&w, &[1, 2, 3, 4, 5]);
    assert!(
        w.join(0, &Key::keeper(0), &owner, back.clone()).is_err(),
        "old key"
    );
    w.join(0, &new, &owner, back).unwrap();
    // New roster for new notes; the new keeper has no say on the old one.
    assert!(w.lock(&a, bhr(20), false, DAY).is_err(), "old number");
    w.roster = 2;
    let l2 = w.lock(&a, bhr(20), false, DAY).unwrap();
    let (s, r) = spend(&a, &l, shop(30), 1);
    let v = w.votes(&l, &s, &[0, 1, 2, 3, 4]);
    let mut d = Disk::default();
    let mut nk = keeper(&new, w.island, 0, &mut d);
    assert!(nk.answer(&Toy, &l, &old, &s, l.locked_ms, &mut d).is_err());
    let c = Certificate::of(&v).unwrap();
    assert!(c.verify(&Toy, &G, &l, &w.roster_now()).is_err());
    w.claim(&s, &r, Some(&c)).unwrap();
    let (s2, r2) = spend(&a, &l2, shop(30), 2);
    w.keepers[0] = Key::keeper(1);
    assert!(l2.roster == 2 && w.claim(&s2, &r2, Some(&c)).is_err());
    // His bond stays until the last note he counts for, and evidence
    // about it, are over: 10 + 7 days.
    let collect = Call::Collect { keeper: k0 };
    let earned = w.balance(&o0);
    let _ = w.run(&[o0], &collect);
    w.wait(17 * DAY - 3 * MIN);
    assert!(w.run(&[o0], &collect).is_err());
    w.wait(MIN);
    w.run(&[o0], &collect).unwrap();
    assert!(w.balance(&o0) >= earned + 100 * BHR);
}

#[test]
fn limits() {
    let mut w = world();
    let a = Key::toy(20);
    w.fund(a.id(), 10_000);
    assert!(w.lock(&a, bhr(26), false, DAY).is_err());
    assert!(w.lock(&a, amt(999_999), false, DAY).is_err());
    assert!(w.lock(&a, bhr(1), false, 8 * DAY).is_err());
    assert!(w.lock(&a, bhr(1), true, DAY).is_err(), "seven days first");
    for _ in 0..8 {
        w.lock(&a, bhr(25), false, DAY).unwrap();
    }
    assert!(w.lock(&a, bhr(1), false, DAY).is_err(), "cap is 200");
    w.wait(4 * DAY);
    w.lock(&a, bhr(25), false, DAY).unwrap();
    let open = |bond, cap, fee_ppm| Call::Open {
        salt: Hash32([1; 32]),
        seats: std::array::from_fn(|i| shop(200 + i as u64)),
        bond: bhr(bond),
        cap: bhr(cap),
        fee_ppm,
    };
    assert!(w.run(&[], &open(99, 100, 0)).is_err());
    assert!(w.run(&[], &open(100, 201, 0)).is_err());
    assert!(w.run(&[], &open(100, 200, 5_001)).is_err());
    w.run(&[], &open(100, 200, 5_000)).unwrap();
}

/// More due notes than one block may close: the rest stays open and
/// still takes a certificate.
#[test]
fn a_full_block_does_not_eat_certificates() {
    let mut p = Params::V1;
    p.min_note = 1;
    let mut w = W::new(p, Toy, (0..7).map(Key::keeper).collect(), 100, 0);
    let a = payer(&mut w, 20);
    let l: Vec<Lock> = (0..100)
        .map(|_| w.lock(&a, bhr(1), true, DAY).unwrap())
        .collect();
    w.wait(4 * DAY);
    let open: Vec<&Lock> = l.iter().filter(|l| w.note(l).is_some()).collect();
    assert!(!open.is_empty() && open.len() < 100);
    let (s, r) = spend(&a, open[0], shop(30), 1);
    let c = Certificate::of(&w.votes(open[0], &s, &[0, 1, 2, 3, 4])).unwrap();
    w.claim(&s, &r, Some(&c)).unwrap();
    w.wait(5 * MIN);
    assert!(l.iter().all(|l| w.note(l).is_none()));
}

#[derive(Debug, Clone)]
enum Op {
    Lock(u8, u8, bool),
    Claim(u8, u8),
    Certificate(u8, u8, u8),
    Copy(u8, u8, u8),
    Keeper(u8, u8, u8, u8),
    Leave(u8),
    Collect(u8),
    Wait(u16),
    Halt(u8),
}
fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (any::<u8>(), 1..26u8, any::<bool>()).prop_map(|(a, v, f)| Op::Lock(a, v, f)),
        4 => (any::<u8>(), 0..5u8).prop_map(|(l, c)| Op::Claim(l, c)),
        4 => (any::<u8>(), 0..5u8, any::<u8>()).prop_map(|(l, c, s)| Op::Certificate(l, c, s)),
        1 => (any::<u8>(), 0..5u8, 0..5u8).prop_map(|(l, a, b)| Op::Copy(l, a, b)),
        1 => (any::<u8>(), 0..7u8, 0..5u8, 0..5u8).prop_map(|(l, k, a, b)| Op::Keeper(l, k, a, b)),
        1 => (0..7u8).prop_map(Op::Leave),
        1 => (0..7u8).prop_map(Op::Collect),
        3 => (0..3000u16).prop_map(Op::Wait),
        1 => any::<u8>().prop_map(Op::Halt),
    ]
}
proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("ISLAND_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(48),
        ..ProptestConfig::default()
    })]
    /// Any keepers bad, any order. After every step the records add up
    /// to the bucket and nothing appears or vanishes (`audit`), a note
    /// never pays out more than was locked with it, and time closes all.
    #[test]
    fn money_is_conserved(ops in prop::collection::vec(op(), 1..60)) {
        let mut w = W::new(Params::V1, Toy, (0..7).map(Key::keeper).collect(), 200, 3_333);
        let payers: Vec<Key> = (20..23).map(|n| payer(&mut w, n)).collect();
        let mut locks: Vec<(usize, Lock)> = vec![];
        let pick = |locks: &Vec<(usize, Lock)>, i: u8| locks.get(i as usize % locks.len().max(1)).copied();
        for o in ops {
            match o {
                Op::Lock(a, v, f) => {
                    let a = a as usize % payers.len();
                    if let Ok(l) = w.lock(&payers[a], amt(u64::from(v) * BHR - u64::from(v) % 7), f, DAY) {
                        locks.push((a, l));
                    }
                }
                Op::Claim(l, c) => if let Some((a, l)) = pick(&locks, l) {
                    let (s, r) = spend(&payers[a], &l, shop(30 + u64::from(c)), c);
                    let _ = w.claim(&s, &r, None);
                },
                Op::Certificate(l, c, skip) => if let Some((a, l)) = pick(&locks, l) {
                    let (s, r) = spend(&payers[a], &l, shop(30 + u64::from(c)), c);
                    let mut seats: Vec<u8> = (0..7).collect();
                    seats.remove(skip as usize % 7);
                    seats.remove(skip as usize / 7 % 6);
                    let cert = Certificate::of(&w.votes(&l, &s, &seats)).unwrap();
                    let open = w.note(&l);
                    let (before, had) = (w.balance(&r.payee), w.claim(&s, &r, Some(&cert)));
                    if open.is_some_and(|n| n.certified.is_none()) {
                        // First certificate on an open note: always paid.
                        prop_assert!(had.is_ok());
                        prop_assert_eq!(w.balance(&r.payee), before + l.value.micro());
                    }
                },
                Op::Copy(l, a, b) => if let Some((p, l)) = pick(&locks, l) {
                    let (x, y) = (spend(&payers[p], &l, shop(30 + u64::from(a)), a).0, spend(&payers[p], &l, shop(30 + u64::from(b)), b).0);
                    if let Ok(p) = CopyProof::new(x, y) {
                        let _ = w.run(&[], &Call::CopyProof(Box::new(p)));
                    }
                },
                Op::Keeper(l, k, a, b) => if let Some((p, l)) = pick(&locks, l) {
                    let v = |n: u8| w.votes(&l, &spend(&payers[p], &l, shop(30 + u64::from(n)), n).0, &[k])[0].clone();
                    if let Ok(p) = KeeperProof::new(w.keepers[k as usize].id(), v(a), v(b)) {
                        let _ = w.run(&[], &Call::KeeperProof(Box::new(p)));
                    }
                },
                Op::Leave(k) => {
                    let _ = w.run(&[w.owners[k as usize].id()], &Call::Leave { keeper: w.keepers[k as usize].id() });
                }
                Op::Collect(k) => {
                    let _ = w.run(&[w.owners[k as usize].id()], &Call::Collect { keeper: w.keepers[k as usize].id() });
                }
                Op::Wait(m) => w.wait(u64::from(m) * MIN),
                Op::Halt(h) => w.halt(u64::from(h) * HOUR),
            }
        }
        w.wait(18 * DAY);
        prop_assert!(locks.iter().all(|(_, l)| w.note(l).is_none()));
        let i: IslandRec = read(&w.host, &island_key(&w.island)).unwrap().unwrap();
        prop_assert!(i.locked.is_zero() && i.pot.is_zero());
    }
}
