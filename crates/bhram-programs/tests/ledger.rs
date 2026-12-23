//! Programs on a real ledger: money, assets, guarantees, upgrades.
mod common;
use bhram_core::params::*;
use bhram_core::*;
use bhram_ledger::module::ModuleId;
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_ledger::{Error, Ledger};
use bhram_programs::*;
use bhram_vm::{fees, Value};
use common::*;
use std::sync::Arc;

const DAY: u64 = 86_400_000;

const ARMED_SOURCE: &str = include_str!("../../bhram-slip/contracts/armed.bhs");
/// No contract: the coins go to the person.
const NONE: Value = Value::Hash([0; 32]);

fn people() -> (Arc<KeyPair>, Arc<KeyPair>, Arc<KeyPair>) {
    (key(3, 0), key(3, 1), key(3, 2))
}

#[test]
fn an_escrow_from_publication_to_payment() {
    let mut w = World::new(DAY);
    let (ana, shop, judge) = people();
    w.c.fund(&ana, 2);
    let p = w.publish(&ana, &example("escrow"));
    w.refused_tx(&w.publish_tx(&ana, &p.bytes), "already published");
    let before = w.c.balance(&ana);
    let deadline = Value::Time(w.c.ledger.time_ms() + DAY);
    let args = vec![k(&ana), k(&shop), k(&judge), deadline, coin(5 * M)];
    let id = w.start(&[&ana], 6 * M, create(&p, vec![], &[], args));
    let c = contract(w.store(), &id).unwrap();
    assert_eq!(c.holds, vec![5 * M]);
    assert_eq!(c.commitment, commitment(&c.terms, &c.state));
    // What was not needed came back.
    assert_eq!(w.bucket(), 5 * M + c.deposit);
    let paid = before - w.c.balance(&ana);
    assert!(paid > 5 * M + c.deposit && paid < 5 * M + c.deposit + 10_000);

    // The shop cannot release; an unlent signature does not count; the
    // buyer can.
    w.c.fund(&shop, 1);
    let release = |lend: &[&KeyPair]| plan(0, vec![call(&p, id, "release", lend, vec![])]);
    w.refused(&[&shop], release(&[&shop]), "signed(buyer)");
    w.refused(&[&ana], release(&[]), "signed(buyer)");
    w.refused(&[&shop], release(&[&ana]), "NotOwner");
    let had = w.c.balance(&shop);
    let tx = w.run_tx(&[&ana], release(&[&ana]));
    w.go(tx.clone());
    assert_eq!(w.c.balance(&shop), had + 5 * M);
    assert_eq!(w.bucket(), 0, "the storage money went back too");
    assert!(contract(w.store(), &id).is_none());
    assert!(w.c.ledger.check_tx(&tx).is_err(), "not twice");
}

/// Promises a present, takes everything.
const TRAP: &str = r#"language 1;
contract Present {
  terms { thief: Key }
  holds { pot: Coin<BHRAM> }
  create(thief: Key) { pot = zero<BHRAM>(); keep; }
  action claim(ticket: Coin<BHRAM>, who: Key) {
    pay(ticket, thief);
    keep;
  }
}
"#;

#[test]
fn a_guarantee_stops_a_lying_program() {
    let mut w = World::new(DAY);
    let (ana, eve, _) = people();
    w.c.fund(&ana, 1);
    w.c.fund(&eve, 1);
    let p = w.publish(&eve, TRAP);
    let id = w.start(&[&eve], M, create(&p, vec![], &[], vec![k(&eve)]));
    let mut claim = plan(
        3 * M,
        vec![call(&p, id, "claim", &[], vec![coin(3 * M), k(&ana)])],
    );
    let fee = 10_000;
    claim.fee = Some(fee);
    let said = |gives: u64, gets: Vec<Limit>| {
        Some(vec![guarantee(&ana, vec![limit(NATIVE, gives)], gets)])
    };
    // Nothing said: nothing may leave.
    claim.guarantees = Some(vec![]);
    w.refused(&[&ana], claim.clone(), "more than the 0 it agreed to");
    claim.guarantees = said(3 * M + fee - 1, vec![]);
    w.refused(&[&ana], claim.clone(), "more than the");
    // She expects something back.
    claim.guarantees = said(3 * M + fee, vec![limit(Hash32([9; 32]), 1)]);
    w.refused(&[&ana], claim.clone(), "instead of at least 1");
    // A guarantee cannot be given in another's name, or twice.
    claim.guarantees = Some(vec![guarantee(&eve, vec![], vec![])]);
    w.refused(&[&ana], claim.clone(), "did not sign");
    let g = guarantee(&ana, vec![limit(NATIVE, 9 * M)], vec![]);
    claim.guarantees = Some(vec![g.clone(), g]);
    w.refused(&[&ana], claim.clone(), "two guarantees");
    // Agreed to with open eyes, it works: a bad deal is still a deal.
    claim.guarantees = said(3 * M + fee, vec![]);
    let had = w.c.balance(&eve);
    w.run(&[&ana], claim.clone());
    assert_eq!(w.c.balance(&eve), had + 3 * M);

    // Time limits.
    claim.ahead = 8 * DAY;
    w.refused(&[&ana], claim.clone(), "7 days");
    claim.ahead = 0;
    w.refused(&[&ana], claim.clone(), "Expired");
    claim.ahead = 30_000;
    let tx = w.run_tx(&[&ana], claim);
    w.c.ledger.check_tx(&tx).unwrap();
    w.wait(60_000);
    w.refused_tx(&tx, "Expired");
}

/// Attack L1: notes that stay are paid for, whoever makes them.
#[test]
fn many_notes_cost_more_and_the_preview_says_so() {
    let mut w = World::new(600_000);
    let (ana, ben, _) = people();
    w.c.fund(&ana, 1);
    let to = ben.commit();
    let send = |n: usize| {
        let step = Step::Send { asset: NATIVE, units: 1, to };
        Plan { fee: Some(MIN_FEE_MICRO), ..plan(n as u64, vec![step; n]) }
    };
    for (n, extra) in [(4usize, 0u64), (5, 1), (8, 4)] {
        let mut p = send(n);
        let shown = |p: &Plan| {
            let tx = w.run_tx(&[&ana], p.clone());
            preview(&w.c.ledger, &tx, &[ana.commit()], w.c.ledger.time_ms()).unwrap().price.fee
        };
        let least = shown(&p);
        assert_eq!(least, shown(&send(1)) + (n as u64 - 1) * 30 + extra * 1_050);
        p.fee = Some(least - 1);
        assert!(w.c.ledger.check_tx(&w.run_tx(&[&ana], p.clone())).is_err());
        p.fee = Some(least);
        w.c.ledger.check_tx(&w.run_tx(&[&ana], p)).unwrap();
    }
}

#[test]
fn a_custom_asset_is_made_moved_and_counted() {
    let mut w = World::new(DAY);
    let (shop, ana, ben) = people();
    w.c.fund(&shop, 1);
    w.c.fund(&ana, 1);
    let p = w.publish(&shop, &example("loyalty"));
    let id = w.start(&[&shop], M, create(&p, vec![], &[], vec![k(&shop)]));
    let points = asset_id(&id, 0);
    let issue = |n, lend: &[&KeyPair]| {
        plan(
            0,
            vec![call(&p, id, "issue", lend, vec![Value::Amount(n), k(&ana)])],
        )
    };
    w.refused(&[&ana], issue(5, &[&ana]), "signed(shop)");
    w.refused(&[&shop], issue(100_000_001, &[&shop]), "cap");
    w.run(&[&shop], issue(1_000, &[&shop]));
    assert_eq!(w.units(&ana, points), 1_000);
    assert_eq!(asset(w.store(), &points).unwrap().supply, 1_000);

    // Ana sends some to Ben; the rest comes back as one note.
    let note = w.note(&ana, points);
    let send = |asset, units| Step::Send {
        asset,
        units,
        to: ben.commit(),
    };
    let mut p1 = plan(0, vec![send(points, 300)]);
    p1.notes = vec![note];
    p1.fee = Some(10_000);
    let fee = limit(NATIVE, 10_000);
    p1.guarantees = Some(vec![guarantee(&ana, vec![fee], vec![])]);
    w.refused(&[&ana], p1.clone(), "300 of");
    p1.guarantees = Some(vec![guarantee(&ana, vec![fee, limit(points, 300)], vec![])]);
    w.refused(&[&shop], p1.clone(), "NotOwner");
    let mut more = p1.clone();
    more.steps = vec![send(points, 1_001)];
    w.refused(&[&ana], more, "not enough");
    let mut twice = p1.clone();
    twice.notes = vec![note, note];
    w.refused(&[&ana], twice, "UnknownRecord");
    w.run(&[&ana], p1.clone());
    assert_eq!((w.units(&ana, points), w.units(&ben, points)), (700, 300));
    w.refused(&[&ana], p1, "UnknownRecord");

    // Redeeming takes them out of the world.
    let mut redeem = plan(0, vec![call(&p, id, "redeem", &[], vec![coin(200)])]);
    redeem.notes = vec![w.note(&ana, points)];
    redeem.guarantees = Some(vec![guarantee(
        &ana,
        vec![limit(NATIVE, M), limit(points, 200)],
        vec![],
    )]);
    w.run(&[&ana], redeem);
    assert_eq!(asset(w.store(), &points).unwrap().supply, 800);

    // The same code again is another asset, with its own right.
    let id2 = w.start(&[&ana], M, create(&p, vec![], &[], vec![k(&ana)]));
    assert_ne!(asset_id(&id2, 0), points);
    let foreign = plan(
        0,
        vec![call(
            &p,
            id2,
            "issue",
            &[&ana],
            vec![Value::Amount(5), k(&ana)],
        )],
    );
    w.run(&[&ana], foreign);
    assert_eq!(asset(w.store(), &points).unwrap().supply, 800);
    let mut wrong = plan(0, vec![call(&p, id2, "redeem", &[], vec![coin(6)])]);
    wrong.notes = vec![w.note(&ben, points)];
    w.refused(&[&ana, &ben], wrong, "not enough");
}

/// The network pays nobody at the zero key. A contract that stored it
/// could never pay out again: here the host's stake would be locked for
/// the price of a guess, and an auction by one bid.
#[test]
fn nobody_cannot_take_money_hostage() {
    let mut w = World::new(DAY);
    let (host, eve, _) = people();
    w.c.fund(&host, 1);
    w.c.fund(&eve, 1);
    let p = w.publish(&host, &example("flip"));
    let hidden = Value::Hash(bhram_core::hash::sha3_256(b"0123456789abcdef1"));
    let id = w.start(
        &[&host],
        2 * M,
        create(&p, vec![], &[], vec![k(&host), hidden, coin(M)]),
    );
    let guess = |who: Value| {
        let args = vec![who, Value::Bool(true), coin(M)];
        let mut p = plan(M, vec![call(&p, id, "guess", &[], args)]);
        p.fee = Some(100_000);
        p
    };
    w.refused(&[&eve], guess(Value::Key([0; 32])), "key of nobody");
    w.run(&[&eve], guess(k(&eve)));
    // Nor in the code itself.
    let zero = bhram_core::Address(OwnerCommit([0; 32]));
    let s = example("escrow").replace("pay(pot, seller);", &format!("pay(pot, @{zero});"));
    let e = compile(&s).err().unwrap();
    assert!(e.message.contains("not a valid BHRAM address"), "{e:?}");
}

/// The wallet's way: preview, take the numbers shown as guarantees, sign.
#[test]
fn what_the_preview_shows_is_exactly_what_happens() {
    let mut w = World::new(DAY);
    let (shop, ana, _) = people();
    w.c.fund(&shop, 1);
    w.c.fund(&ana, 1);
    let p = w.publish(&shop, SALE);
    let id = w.start(
        &[&shop],
        2 * M,
        create(&p, vec![], &[], vec![k(&shop), coin(M)]),
    );
    let mut buy = plan(
        5 * M,
        vec![call(&p, id, "buy", &[], vec![coin(5 * M), k(&ana)])],
    );
    // A draft without guarantees or a signature.
    buy.guarantees = Some(vec![]);
    let mut draft = w.run_tx(&[&ana], buy.clone());
    draft.signers.clear();
    let who = [ana.commit()];
    let root = w.c.ledger.state_root();
    let seen = preview(&w.c.ledger, &draft, &who, 0).unwrap();
    assert_eq!(w.c.ledger.state_root(), root);
    // Not one who did not agree to sign.
    let e = preview(&w.c.ledger, &draft, &[shop.commit()], 0).unwrap_err();
    assert_eq!(e, Error::NotOwner);
    let units = |k: &KeyPair| {
        let mut n = 0;
        for c in &seen.changes {
            assert_eq!(c.asset, NATIVE);
            if c.account == k.commit() {
                n = c.units;
            }
        }
        n
    };
    let before = (w.c.balance(&shop), w.c.balance(&ana));
    assert_eq!(
        units(&ana),
        i128::from(M) - i128::from(5 * M + draft.fee.micro())
    );

    let g = seen.guarantees(&who);
    // One less than shown is refused; exactly that is accepted.
    let mut tight = g.clone();
    tight[0].gives[0].units -= 1;
    buy.guarantees = Some(tight);
    w.refused(&[&ana], buy.clone(), "more than the");
    buy.guarantees = Some(g);
    let tx = w.run_tx(&[&ana], buy);
    assert_eq!(tx.fee, draft.fee);
    // Padding by a stranger: same id, still signed, but refused.
    let mut fat = tx.clone();
    fat.proof = ModuleProof::Raw(vec![0; 1_000]);
    assert_eq!(fat.hash(), tx.hash());
    w.refused_tx(&fat, "missing or not wanted");
    w.go(tx);
    let after = (w.c.balance(&shop), w.c.balance(&ana));
    assert_eq!(i128::from(after.0) - i128::from(before.0), units(&shop));
    assert_eq!(i128::from(after.1) - i128::from(before.1), units(&ana));
}

/// Sells goods for 5 BHRAM: the buyer pays the seller inside the call.
const SALE: &str = r#"language 1;
contract Sale {
  terms { seller: Key }
  holds { box: Coin<BHRAM> }
  create(seller: Key, box: Coin<BHRAM>) { keep; }
  action buy(money: Coin<BHRAM>, who: Key)
    ensures paid(seller) == 5.0 BHRAM
  {
    pay(money, seller);
    pay(box, who);
    close;
  }
}
"#;

#[test]
fn one_payment_cannot_satisfy_two_contracts() {
    let mut w = World::new(DAY);
    let (ana, shop, _) = people();
    w.c.fund(&ana, 1);
    w.c.fund(&shop, 1);
    let p = w.publish(&shop, SALE);
    let open = |w: &mut World| {
        w.start(
            &[&shop],
            3 * M,
            create(&p, vec![], &[], vec![k(&shop), coin(M)]),
        )
    };
    let (a, b) = (open(&mut w), open(&mut w));
    let buy = |id, n| call(&p, id, "buy", &[], vec![coin(n), k(&ana)]);
    // Paying the seller beside the calls, or once for both, is not seen.
    let send = Step::Send {
        asset: NATIVE,
        units: 5 * M,
        to: shop.commit(),
    };
    w.refused(
        &[&ana],
        plan(5 * M, vec![send, buy(a, 0), buy(b, 0)]),
        "paid(seller)",
    );
    w.refused(
        &[&ana],
        plan(5 * M, vec![buy(a, 5 * M), buy(b, 0)]),
        "paid(seller)",
    );
    let had = w.c.balance(&shop);
    w.run(&[&ana], plan(10 * M, vec![buy(a, 5 * M), buy(b, 5 * M)]));
    let deposits = 2 * (w.c.balance(&shop) - had - 10 * M) / 2;
    assert!(deposits > 0 && deposits < M);
}

#[test]
fn a_swap_and_its_use_in_one_transaction() {
    let mut w = World::new(DAY);
    let (ana, ben, shop) = people();
    w.c.fund(&ana, 3);
    w.c.fund(&ben, 1);
    let l = w.publish(&ana, &example("loyalty"));
    let p = w.publish(&ana, &example("pool"));
    let issuer = w.start(&[&ana], M, create(&l, vec![], &[], vec![k(&ana)]));
    let points = asset_id(&issuer, 0);
    w.run(
        &[&ana],
        plan(
            0,
            vec![call(
                &l,
                issuer,
                "issue",
                &[&ana],
                vec![Value::Amount(500_000), k(&ana)],
            )],
        ),
    );
    // One asset under two names would confuse the pool.
    w.refused(
        &[&ana],
        plan(
            9 * M,
            vec![create(
                &p,
                vec![NATIVE, NATIVE],
                &[],
                vec![coin(M), coin(M), k(&ana)],
            )],
        ),
        "given twice",
    );
    w.refused(
        &[&ana],
        plan(
            9 * M,
            vec![create(
                &p,
                vec![NATIVE, Hash32([5; 32])],
                &[],
                vec![coin(M), coin(M), k(&ana)],
            )],
        ),
        "unknown asset",
    );
    let mut start = plan(
        60 * M,
        vec![create(
            &p,
            vec![NATIVE, points],
            &[],
            vec![coin(50 * M), coin(400_000), k(&ana)],
        )],
    );
    start.notes = vec![w.note(&ana, points)];
    start.guarantees = Some(vec![guarantee(
        &ana,
        vec![limit(NATIVE, 60 * M), limit(points, 400_000)],
        vec![],
    )]);
    let h = w.run(&[&ana], start);
    let pool = instance_id(&h, 0);
    let share = asset_id(&pool, 2);
    assert_eq!(w.units(&ana, share), 4_472_135 - 1_000);

    // Ben swaps BHRAM for points and spends them at the shop at once.
    // The payment to himself stays in the purse for the next step.
    let buy = call(
        &p,
        pool,
        "buy_b",
        &[],
        vec![coin(M), Value::Amount(1), k(&ben)],
    );
    let send = Step::Send {
        asset: points,
        units: 7_000,
        to: shop.commit(),
    };
    let mut both = plan(M, vec![buy, send]);
    let gets = vec![limit(points, 800)];
    both.guarantees = Some(vec![guarantee(
        &ben,
        vec![limit(NATIVE, M + 100_000)],
        gets,
    )]);
    w.run(&[&ben], both.clone());
    assert_eq!(w.units(&shop, points), 7_000);
    let kept = w.units(&ben, points);
    assert_eq!(kept, 400_000 * 997_000 / (50 * M + 997_000) - 7_000);
    // Somebody was faster and the price is worse: refused, not worse.
    w.run(
        &[&ana],
        plan(
            20 * M,
            vec![call(
                &p,
                pool,
                "buy_b",
                &[],
                vec![coin(20 * M), Value::Amount(1), k(&ana)],
            )],
        ),
    );
    w.refused(&[&ben], both, "not enough");
}

fn versioned(price: &str, up: &str, more: &str) -> String {
    format!(
        r#"language 1;
contract Shop {{
  terms {{ boss: Key }}
  state {{ sold: Int }}
  holds {{ till: Coin<BHRAM> }}
  {up}
  {more}
  create(boss: Key, till: Coin<BHRAM>) {{ sold = 0; keep; }}
  action buy(money: Coin<BHRAM>) needs value(money) == {price} BHRAM {{ put(till, money); sold += 1; keep; }}
  action leave() needs signed(boss) {{ pay(till, boss); close; }}
}}
"#
    )
}

#[test]
fn code_changes_only_as_declared_at_birth() {
    let mut w = World::new(DAY);
    let (boss, ana, ben) = people();
    w.c.fund(&boss, 3);
    w.c.fund(&ana, 1);
    w.c.fund(&ben, 1);
    let up = "upgrade by boss after 7 days;";
    let v1 = w.publish(&boss, &versioned("1.0", up, ""));
    let v2 = w.publish(&boss, &versioned("2.0", up, ""));
    let fixed = w.publish(&boss, &versioned("1.0", "", ""));
    let slow = w.publish(
        &boss,
        &versioned("2.0", "upgrade by boss after 8 days;", ""),
    );
    let other = w.publish(&boss, &versioned("2.0", up, "map x: Int => Int;"));
    let id = w.start(
        &[&boss],
        2 * M,
        create(&v1, vec![], &[], vec![k(&boss), coin(M)]),
    );
    let still = w.start(
        &[&boss],
        2 * M,
        create(&fixed, vec![], &[], vec![k(&boss), coin(M)]),
    );
    let change = |w: &World, by: &KeyPair, instance, change| {
        w.tx(
            UPGRADE,
            Upgrade { instance, change }.to_bytes(),
            0,
            MIN_FEE_MICRO,
            &[by],
        )
    };
    let to = |c: &Compiled| Change::Announce(Hash32(c.hash));
    w.refused_tx(&change(&w, &boss, still, to(&v2)), "never change");
    w.refused_tx(&change(&w, &ana, id, to(&v2)), "NotOwner");
    w.refused_tx(
        &change(&w, &boss, id, to(&slow)),
        "other data, assets or upgrade rules",
    );
    w.refused_tx(
        &change(&w, &boss, id, to(&other)),
        "other data, assets or upgrade rules",
    );
    w.refused_tx(
        &change(&w, &boss, id, Change::Announce(Hash32([1; 32]))),
        "UnknownRecord",
    );
    w.refused_tx(
        &change(&w, &boss, id, Change::Activate),
        "nothing is announced",
    );
    let tx = change(&w, &boss, id, to(&v2));
    w.go(tx);
    w.refused_tx(&change(&w, &boss, id, to(&v2)), "already announced");
    w.refused_tx(&change(&w, &boss, id, Change::Activate), "waiting time");

    // Until then the old rules hold, and a call for the new ones fails.
    let buy = |p: &Compiled, n| plan(n, vec![call(p, id, "buy", &[], vec![coin(n)])]);
    w.run(&[&ana], buy(&v1, M));
    w.refused(&[&ana], buy(&v2, 2 * M), "other code");
    w.wait(7 * DAY - 60_000);
    w.refused_tx(&change(&w, &boss, id, Change::Activate), "waiting time");
    w.run(&[&ana], buy(&v1, M));
    w.wait(60_000);
    // Anyone may do it now, and calls signed for the old code stop.
    let old = w.run_tx(&[&ana], buy(&v1, M));
    let late = change(&w, &boss, id, Change::Activate);
    let tx = change(&w, &ben, id, Change::Activate);
    w.go(tx);
    w.refused_tx(&old, "other code");
    w.refused_tx(&late, "nothing is announced");
    w.run(&[&ana], buy(&v2, 2 * M));
    assert_eq!(contract(w.store(), &id).unwrap().holds, vec![5 * M]);

    // Leaving under the old rules during the wait; a forgotten
    // announcement lapses; one can be withdrawn.
    let id = w.start(
        &[&boss],
        2 * M,
        create(&v1, vec![], &[], vec![k(&boss), coin(M)]),
    );
    for c in [to(&v2), Change::Withdraw, to(&v2)] {
        let tx = change(&w, &boss, id, c);
        w.go(tx);
    }
    w.wait(7 * DAY + ACTIVATION_WINDOW_MS);
    w.refused_tx(&change(&w, &ana, id, Change::Activate), "lapsed");
    w.run(
        &[&boss],
        plan(0, vec![call(&v1, id, "leave", &[&boss], vec![])]),
    );
}

#[test]
fn work_is_paid_for_and_bounded() {
    let mut w = World::new(DAY);
    let (ana, _, _) = people();
    w.c.fund(&ana, 5);
    let p = compile(&example("escrow")).unwrap();
    let cheap = w.tx(
        PUBLISH,
        p.bytes.clone(),
        0,
        fees::publish(p.bytes.len()) - 1,
        &[&ana],
    );
    w.refused_tx(&cheap, "fee must be at least");
    // The longest loop there may be, doing nothing useful.
    let busy = r#"language 1;
contract Busy {
  state { n: Int }
  holds { c: Coin<BHRAM> }
  create(c: Coin<BHRAM>) { n = 0; keep; }
  action spin() {
    for i in 0..600 { for j in 0..50 { n = rem(n * 31 + i + j, 1_000_003); } }
    keep;
  }
}
"#;
    let b = w.publish(&ana, busy);
    let id = w.start(&[&ana], 2 * M, create(&b, vec![], &[], vec![coin(M)]));
    let spin = || call(&b, id, "spin", &[], vec![]);
    let mut p1 = plan(0, vec![spin()]);
    let run = w.run_tx(&[&ana], p1.clone());
    let fee = run.fee.micro();
    p1.fee = Some(fee - 1);
    w.refused(&[&ana], p1, "fee must be at least");
    let units = u32::try_from(b.package.actions[0].cost / fees::COST_PER_UNIT).unwrap();
    assert!(units >= 15, "{units}");
    w.refused(
        &[&ana],
        plan(0, vec![spin(), spin(), spin(), spin()]),
        "more work than one transaction",
    );
    // Many in one block: the rest waits, nobody is refused.
    let notes: Vec<Note> = w.c.ledger.notes_of(&ana.commit());
    let txs: Vec<Tx> = notes
        .iter()
        .take(5)
        .map(|n| {
            let Payload::Module { kind, body } = &run.payload else {
                panic!()
            };
            let mut body = Run::from_bytes(body).unwrap();
            body.steps = vec![spin(), spin()];
            let fee = price(w.store(), &body).unwrap().fee;
            body.guarantees = vec![guarantee(&ana, vec![limit(NATIVE, fee)], vec![])];
            let left = n.value.micro() - fee;
            let p = Payload::Module {
                kind: *kind,
                body: body.to_bytes(),
            };
            w.c.signed(p, vec![n.id], vec![(ana.commit(), left)], fee, &[&ana])
        })
        .collect();
    let (block, refused) = w.c.build(MIN_BLOCK_MS, &txs);
    let n = block.unwrap().txs.len() as u32;
    assert!(refused.is_empty(), "{refused:?}");
    assert!(n < 5 && n * 2 * units <= MAX_UNITS_PER_BLOCK, "{n}");
}

#[test]
fn map_entries_are_paid_for_and_given_back() {
    let mut w = World::new(DAY);
    let (a, b, _) = people();
    w.c.fund(&a, 1);
    let p = w.publish(&a, &example("clearing"));
    let id = w.start(&[&a], M, create(&p, vec![], &[], vec![]));
    let base = w.bucket();
    let owe = |x: &KeyPair, y: &KeyPair| {
        call(
            &p,
            id,
            "owe_to",
            &[x, y],
            vec![k(x), k(y), Value::Amount(4 * M)],
        )
    };
    w.refused(&[&a, &b], plan(10, vec![owe(&a, &b)]), "not enough");
    w.run(&[&a, &b], plan(M, vec![owe(&a, &b), owe(&b, &a)]));
    assert_eq!(entries(w.store(), &id).len(), 2);
    assert!(w.bucket() > base);
    // A circle of two disappears, and with it the storage money.
    let ids = Value::List(vec![Value::Int(0), Value::Int(1)]);
    let clear = call(&p, id, "clear", &[&a, &b], vec![ids, Value::Amount(9 * M)]);
    let had = w.c.balance(&a);
    w.run(&[&a, &b], plan(0, vec![clear]));
    assert!(w.c.balance(&a) > had);
    assert_eq!((entries(w.store(), &id).len(), w.bucket()), (0, base));
}

#[test]
fn a_snapshot_keeps_programs_and_epochs_recount_them() {
    let mut w = World::new(5 * HEARTBEAT_MS);
    let (ana, shop, judge) = people();
    w.c.fund(&ana, 1);
    let p = w.publish(&ana, &example("escrow"));
    let deadline = Value::Time(w.c.ledger.time_ms() + DAY);
    let args = vec![k(&ana), k(&shop), k(&judge), deadline, coin(5 * M)];
    let id = w.start(&[&ana], 6 * M, create(&p, vec![], &[], args));
    w.c.until_epoch(2);
    let head = w.c.blocks.last().unwrap().0.header.clone();
    let bytes = w.c.ledger.snapshot();
    w.c.ledger =
        Ledger::restore_with(&w.c.genesis, vec![Arc::new(Programs)], &bytes, &head).unwrap();
    w.run(
        &[&ana],
        plan(0, vec![call(&p, id, "release", &[&ana], vec![])]),
    );
    // A light client can check a contract from a header.
    let id = w.start(&[&ana], 6 * M, {
        let d = Value::Time(w.c.ledger.time_ms() + DAY);
        create(
            &p,
            vec![],
            &[],
            vec![k(&ana), k(&shop), k(&judge), d, coin(M)],
        )
    });
    let head = w.c.blocks.last().unwrap().0.header.clone();
    let proof = w.c.ledger.prove_module(ModuleId::Programs, &id).unwrap();
    let c = Contract::from_bytes(proof.verify(&head.state_root).unwrap()).unwrap();
    assert_eq!(c.holds, vec![M]);
}

/// The app's vault, with real signatures and block times.
#[test]
fn savings_wait_a_day_and_nobody_opens_them_in_another_name() {
    let mut w = World::new(DAY);
    let (me, cold, thief) = people();
    w.c.fund(&me, 2);
    w.c.fund(&thief, 2);
    let p = w.publish(&me, &example("savings"));
    let new = |lend: &[&KeyPair]| {
        let args = vec![k(&me), k(&cold), coin(9 * M)];
        plan(10 * M, vec![create(&p, vec![], lend, args)])
    };
    w.refused(&[&thief], new(&[&thief]), "signed(owner)");
    w.refused(&[&thief], new(&[&me]), "NotOwner");
    let id = instance_id(&w.run(&[&me], new(&[&me])), 0);

    let press = |action: &str, by: &KeyPair, args: Vec<Value>| {
        plan(0, vec![call(&p, id, action, &[by], args)])
    };
    let ask = |n: u64| press("ask", &me, vec![Value::Amount(n), k(&thief)]);
    w.refused(&[&thief], ask(M), "NotOwner");
    w.run(&[&me], ask(4 * M));
    let end = w.c.ledger.time_ms() + DAY;
    // Two shortest blocks before the end it is refused, at the end not.
    let finish = || press("finish", &thief, vec![]);
    w.wait(end - w.c.ledger.time_ms() - 2 * MIN_BLOCK_MS);
    w.refused(&[&thief], finish(), "after(ready)");
    w.wait(2 * MIN_BLOCK_MS);
    let had = w.c.balance(&thief);
    w.run(&[&thief], finish());
    assert!(w.c.balance(&thief) > had + 3 * M);
    assert_eq!(contract(w.store(), &id).unwrap().holds, vec![5 * M]);

    // The recovery key alone: a no, but no money before its own wait.
    w.c.fund(&cold, 2);
    w.run(&[&me], ask(5 * M));
    w.refused(&[&cold], press("rescue", &cold, vec![]), "signed(owner)");
    w.run(&[&cold], press("refuse", &cold, vec![]));
    w.refused(&[&me], ask(M), "stage == Stage.Quiet");
    w.run(&[&cold], press("fetch", &cold, vec![]));
    w.wait(7 * DAY);
    w.refused(&[&cold], press("finish_all", &cold, vec![]), "after(ready)");
    // Both keys in one transaction end it, and only the owner can stop that.
    let both = |lend: &[&KeyPair]| plan(0, vec![call(&p, id, "agree", lend, vec![k(&thief)])]);
    w.refused(&[&me], both(&[&me]), "signed(recovery)");
    w.run(&[&me, &cold], both(&[&me, &cold]));
    w.refused(&[&cold], press("refuse", &cold, vec![]), "Stage.Owner");
    w.refused(&[&thief], press("rescue", &thief, vec![]), "signed");
    let had = w.c.balance(&cold);
    w.run(&[&me], press("rescue", &me, vec![]));
    assert_eq!(w.c.balance(&cold), had + 5 * M);
    assert!(contract(w.store(), &id).is_none());
}

#[test]
fn asset_notes_come_in_pages_without_reading_them_all() {
    let mut w = World::new(DAY);
    let (shop, ana, ben) = people();
    w.c.fund(&shop, 1);
    let p = w.publish(&shop, &example("loyalty"));
    let id = w.start(&[&shop], M, create(&p, vec![], &[], vec![k(&shop)]));
    for to in [&ana, &ben, &ana, &ben, &ana, &ana] {
        let args = vec![Value::Amount(5), k(to)];
        w.run(
            &[&shop],
            plan(0, vec![call(&p, id, "issue", &[&shop], args)]),
        );
    }
    for (who, n) in [(&ana, 4), (&ben, 2), (&key(9, 9), 0)] {
        let who = who.commit();
        let all = notes_of(w.store(), &who);
        assert_eq!(all.len(), n);
        assert!(all.windows(2).all(|w| w[0].0 < w[1].0));
        let (mut seen, mut after) = (vec![], None);
        while let Some(x) = notes_after(w.store(), &who, after).next() {
            after = Some(x.0);
            seen.push(x);
        }
        assert_eq!(seen, all);
        // A foreign place to start from shows nobody else's notes.
        assert_eq!(notes_after(w.store(), &who, Some(Hash32::ZERO)).count(), n);
        assert_eq!(
            notes_after(w.store(), &who, Some(Hash32([255; 32]))).count(),
            0
        );
    }
}

/// The pocket on the real ledger: the limit binds a signed transaction,
/// not only an app, and the recovery key closes it.
#[test]
fn a_pocket_holds_its_limit_against_whoever_has_the_key() {
    let mut w = World::new(DAY);
    let (me, cold, thief) = people();
    w.c.fund(&me, 2);
    w.c.fund(&cold, 2);
    let p = w.publish(&me, &example("pocket"));
    let args = vec![
        k(&me),
        k(&cold),
        k(&me),
        Value::Amount(3 * M),
        coin(9 * M),
    ];
    let new = plan(10 * M, vec![create(&p, vec![], &[&me], args)]);
    let id = instance_id(&w.run(&[&me], new), 0);
    let press = |action: &str, by: &KeyPair, args: Vec<Value>| {
        plan(0, vec![call(&p, id, action, &[by], args)])
    };
    let spend = |n: u64| press("spend", &me, vec![Value::Amount(n), k(&thief), NONE]);
    w.run(&[&me], spend(2 * M));
    w.refused(&[&me], spend(M + 1), "pocket");
    // Two calls in one transaction are added up like any others.
    let pay = || call(&p, id, "spend", &[&me], vec![Value::Amount(M), k(&thief), NONE]);
    w.refused(&[&me], plan(0, vec![pay(), pay()]), "pocket");
    w.run(&[&me], press("set_limit", &me, vec![Value::Amount(9 * M)]));
    w.refused(&[&me], spend(2 * M), "pocket");
    w.run(&[&me], spend(M));
    assert_eq!(w.c.balance(&thief), 3 * M);
    assert_eq!(contract(w.store(), &id).unwrap().holds, vec![6 * M]);

    w.run(&[&cold], press("refuse", &cold, vec![]));
    w.wait(2 * DAY);
    w.refused(&[&me], spend(1), "Stage.Owner");
    let had = w.c.balance(&cold);
    w.run(&[&me], press("rescue", &me, vec![]));
    assert_eq!(w.c.balance(&cold), had + 6 * M);
    assert!(contract(w.store(), &id).is_none());
}

#[test]
fn a_fresh_network_has_the_contracts_of_every_wallet() {
    let sources = [example("pocket"), example("savings"), ARMED_SOURCE.into()];
    let names = ["pocket", "savings", "armed"];
    for ((name, source), bytes) in names.into_iter().zip(sources).zip(BUILT_IN) {
        let c = compile(&source).unwrap_or_else(|_| panic!("{name}"));
        assert!(c.bytes == bytes, "packages/{name}.core is not its source");
        assert!(bhram_ledger::ModuleVersion::of(&Programs).params.windows(32).any(|w| w == c.hash));
    }
    // Nobody publishes anything.
    let mut w = World::new(DAY);
    let (me, cold, _) = people();
    w.c.fund(&me, 2);
    let p = compile(&example("pocket")).ok().unwrap();
    let args = vec![k(&me), k(&cold), k(&me), Value::Amount(M), coin(9 * M)];
    let id = instance_id(&w.run(&[&me], plan(10 * M, vec![create(&p, vec![], &[&me], args)])), 0);
    assert_eq!(contract(w.store(), &id).unwrap().holds, vec![9 * M]);
    // And nobody can publish it again.
    for b in BUILT_IN {
        w.refused_tx(&w.publish_tx(&me, b), "already published");
    }
}

/// Money armed for a shop, on a network where nobody published anything.
#[test]
fn a_shop_takes_what_was_shown_and_an_old_lock_goes_back() {
    let mut w = World::new(DAY);
    let (me, thief, shop) = people();
    for p in [&me, &thief, &shop] {
        w.c.fund(p, 2);
    }
    let p = compile(ARMED_SOURCE).ok().unwrap();
    let secrets = [[1u8; 32], [2; 32], [3; 32]];
    let marks = secrets.map(|s| Value::Hash(bhram_core::hash::sha3_256(&s))).to_vec();
    let arm = |w: &mut World| {
        let end = Value::Time(w.c.ledger.time_ms() + DAY);
        let args = vec![k(&me), k(&shop), Value::Amount(M), Value::List(marks.clone()), end, coin(7 * M)];
        w.start(&[&me], 8 * M, create(&p, vec![], &[], args))
    };
    let show = |id: Hash32, by: &KeyPair| {
        let shown = [secrets[0].to_vec(), vec![], secrets[2].to_vec()].map(Value::Bytes);
        plan(0, vec![call(&p, id, "collect", &[by], vec![Value::List(shown.to_vec())])])
    };
    let id = arm(&mut w);
    let had = (w.c.balance(&me), w.c.balance(&shop));
    w.refused(&[&thief], show(id, &thief), "signed(shop)");
    w.refused(&[&me], show(id, &me), "signed(shop)");
    w.run(&[&shop], show(id, &shop));
    let got = w.c.balance(&shop) - had.1;
    assert!(got > 5 * M - 10_000 && got <= 5 * M, "{got}");
    assert!(w.c.balance(&me) >= had.0 + 2 * M);
    assert!(contract(w.store(), &id).is_none());

    let id = arm(&mut w);
    let back = || plan(0, vec![call(&p, id, "give_back", &[], vec![])]);
    w.refused(&[&thief], back(), "after(end)");
    w.wait(DAY);
    w.refused(&[&shop], show(id, &shop), "before(end)");
    let had = w.c.balance(&me);
    w.run(&[&thief], back());
    assert!(w.c.balance(&me) >= had + 7 * M);
}

/// Two safes on one network: the payer's with a limit of 3, the shop's.
fn two_safes(w: &mut World) -> (Compiled, Hash32, Hash32) {
    let (me, cold, shop) = people();
    for p in [&me, &shop, &key(3, 4)] {
        w.c.fund(p, 2);
    }
    w.c.fund(&cold, 1);
    let p = w.publish(&me, &example("pocket"));
    let mut safe = |by: &KeyPair| {
        let args = vec![k(by), k(&cold), k(by), Value::Amount(3 * M), coin(9 * M)];
        w.start(&[by], 10 * M, create(&p, vec![], &[by], args))
    };
    let (mine, theirs) = (safe(&me), safe(&shop));
    (p, mine, theirs)
}
fn holds(w: &World, i: Hash32) -> u64 {
    contract(w.store(), &i).unwrap().holds[0]
}

#[test]
fn from_safe_to_safe_within_the_limit() {
    let mut w = World::new(DAY);
    let (p, mine, theirs) = two_safes(&mut w);
    let (me, _, shop) = people();
    let pay = |n: u64, to: &KeyPair, into: Hash32| {
        let args = vec![Value::Amount(n), k(to), Value::Hash(into.0)];
        plan(0, vec![call(&p, mine, "spend", &[&me], args)])
    };
    let had = (w.c.balance(&me), w.c.balance(&shop));
    w.run(&[&me], pay(2 * M, &shop, theirs));
    assert_eq!((holds(&w, mine), holds(&w, theirs)), (7 * M, 11 * M));
    assert!(had.0 - w.c.balance(&me) < 10_000, "only the fee");
    assert_eq!(w.c.balance(&shop), had.1, "nothing lies outside");
    w.refused(&[&me], pay(M + 1, &shop, theirs), "pocket");
    // Its own number is no door: what it says it paid has left it.
    let had = w.c.balance(&me);
    w.run(&[&me], pay(M, &me, mine));
    assert_eq!(holds(&w, mine), 6 * M);
    assert!(w.c.balance(&me) > had + M - 10_000);
    w.refused(&[&me], pay(1, &me, mine), "pocket");
}

/// The payer's request names the shop and its safe. A stranger finishes it.
#[test]
fn whoever_finishes_a_request_it_goes_into_the_safe_it_names() {
    let mut w = World::new(DAY);
    let (p, mine, theirs) = two_safes(&mut w);
    let ((me, _, shop), stranger) = (people(), key(3, 4));
    let args = vec![Value::Amount(6 * M), k(&shop), Value::Hash(theirs.0)];
    w.run(&[&me], plan(0, vec![call(&p, mine, "ask", &[&me], args.clone())]));
    let finish = || plan(0, vec![call(&p, mine, "finish", &[], vec![])]);
    w.refused(&[&stranger], finish(), "after(ready)");
    w.refused(&[&stranger], plan(0, vec![call(&p, mine, "ask", &[&stranger], args)]), "signed(owner)");
    w.wait(DAY);
    let had = [&me, &shop, &stranger].map(|x| w.c.balance(x));
    // Not even with a second step that would take what came out.
    let more = call(&p, theirs, "deposit", &[], vec![coin(6 * M)]);
    let greedy = plan(0, vec![call(&p, mine, "finish", &[], vec![]), more]);
    w.refused(&[&stranger], greedy, "purse");
    w.run(&[&stranger], finish());
    assert_eq!((holds(&w, mine), holds(&w, theirs)), (3 * M, 15 * M));
    assert_eq!([&me, &shop].map(|x| w.c.balance(x)), [had[0], had[1]]);
    assert!(had[2] - w.c.balance(&stranger) < 10_000, "he paid the fee");
    w.refused(&[&stranger], finish(), "Stage.Owner");
}

/// The safe is gone, or takes nothing because its keys disagree: the shop
/// gets the coins at its address, and the payer's safe goes on.
#[test]
fn a_safe_that_takes_nothing_leaves_the_coins_to_its_owner() {
    for gone in [true, false] {
        let mut w = World::new(DAY);
        let (p, mine, theirs) = two_safes(&mut w);
        let ((me, cold, shop), stranger) = (people(), key(3, 4));
        let args = vec![Value::Amount(6 * M), k(&shop), Value::Hash(theirs.0)];
        w.run(&[&me], plan(0, vec![call(&p, mine, "ask", &[&me], args)]));
        let (by, what) = if gone { (&shop, "rescue") } else { (&cold, "refuse") };
        w.run(&[by], plan(0, vec![call(&p, theirs, what, &[by], vec![])]));
        assert_eq!(contract(w.store(), &theirs).is_none(), gone);
        w.wait(DAY);
        let had = [&me, &shop].map(|x| w.c.balance(x));
        w.run(&[&stranger], plan(0, vec![call(&p, mine, "finish", &[], vec![])]));
        assert_eq!([&me, &shop].map(|x| w.c.balance(x)), [had[0], had[1] + 6 * M]);
        assert_eq!(holds(&w, mine), 3 * M);
        if !gone {
            assert_eq!(holds(&w, theirs), 9 * M);
        }
        // It is the shop's own money: it can spend it.
        let all = had[1] + M;
        let on = Step::Send { asset: NATIVE, units: all, to: stranger.commit() };
        w.run(&[&shop], plan(all, vec![on]));
        let args = vec![Value::Amount(M), k(&shop), Value::Hash(theirs.0)];
        w.run(&[&me], plan(0, vec![call(&p, mine, "spend", &[&me], args)]));
        assert_eq!(holds(&w, mine), 2 * M);
    }
}

/// Contracts made to disturb the payer: none can stop the payment, take
/// more than the coins, or lead them on.
#[test]
fn no_receiver_can_hold_up_the_payer() {
    let odd = |fields: &str, params: &str, needs: &str, body: &str| {
        format!(
            "language 1;\ncontract Odd {{\n  terms {{ owner: Key }}\n  state {{ times: Int }}\n  {fields}\n  \
             holds {{ money: Coin<BHRAM> }}\n  create(owner: Key, money: Coin<BHRAM>) {{ times = 0; keep; }}\n  \
             action deposit({params}) {needs} {{ {body} keep; }}\n  \
             action end() needs signed(owner) {{ pay(money, owner); close; }}\n}}\n"
        )
    };
    let one = "more: Coin<BHRAM>";
    let put = "put(money, more);";
    let cases = [
        // Takes it.
        (true, odd("", one, "", "times += 1; put(money, more);")),
        // Is full.
        (false, odd("", one, "needs value(money) + value(more) <= 1.0 BHRAM", put)),
        (false, odd("", one, "needs signed(owner)", put)),
        // Wants more than the coins, or something else.
        (false, odd("", "more: Coin<BHRAM>, n: Int", "", "times = n; put(money, more);")),
        // Would send them on, or write entries somebody has to pay for.
        (false, odd("", one, "", "pay(more, owner);")),
        (false, odd("map seen: Int => Int;", one, "", "times += 1; seen[times] = 1; put(money, more);")),
        // Costs more than the payer's program was charged for.
        (false, odd("", one, "", "for i in 0..200 { for j in 0..100 { times += 1; } } put(money, more);")),
    ];
    for (i, (takes, source)) in cases.iter().enumerate() {
        let mut w = World::new(DAY);
        let (p, mine, _) = two_safes(&mut w);
        let (me, _, shop) = people();
        let q = w.publish(&shop, source);
        let at = w.start(&[&shop], 2 * M, create(&q, vec![], &[], vec![k(&shop), coin(M)]));
        let had = w.c.balance(&shop);
        let args = vec![Value::Amount(2 * M), k(&shop), Value::Hash(at.0)];
        w.run(&[&me], plan(0, vec![call(&p, mine, "spend", &[&me], args)]));
        assert_eq!(holds(&w, mine), 7 * M, "case {i}");
        let got = (holds(&w, at), w.c.balance(&shop) - had);
        assert_eq!(got, if *takes { (3 * M, 0) } else { (M, 2 * M) }, "case {i}");
    }
}
