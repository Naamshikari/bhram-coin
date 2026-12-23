//! Random programs and random bodies against a real ledger. Whatever they
//! do, every asset adds up after every block and money that was not put
//! into them stays where it is.
mod common;
#[path = "../../bhram-lang/tests/gen/mod.rs"]
mod gen;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::*;
use bhram_ledger::Error;
use bhram_programs::*;
use bhram_vm::{Type, Value};
use common::*;
use gen::Rng;

const DAY: u64 = 86_400_000;

fn rounds(default: u64) -> u64 {
    std::env::var("ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(default)
}

#[test]
fn random_programs_cannot_harm_the_ledger() {
    let mut w = World::new(DAY);
    let (eve, ana) = (key(3, 0), key(3, 1));
    w.c.fund(&eve, 9);
    w.c.fund(&ana, 1);
    // An asset for the open place, and somebody with money and assets
    // who never takes part.
    let l = w.publish(&eve, &example("loyalty"));
    let shop = w.start(&[&eve], M, create(&l, vec![], &[], vec![k(&eve)]));
    let points = asset_id(&shop, 0);
    for to in [&eve, &ana] {
        let args = vec![Value::Amount(50_000_000), k(to)];
        w.run(
            &[&eve],
            plan(0, vec![call(&l, shop, "issue", &[&eve], args)]),
        );
    }
    let hers = (w.c.balance(&ana), w.units(&ana, points));

    let (mut accepted, mut refused, mut programs) = (0, 0, 0);
    for seed in 0..rounds(12) {
        let mut r = Rng(seed ^ 0xC4A05);
        let Ok(c) = compile(&gen::program(&mut r)) else {
            continue;
        };
        let tx = w.publish_tx(&eve, &c.bytes);
        if w.c.ledger.check_tx(&tx).is_err() {
            continue;
        }
        w.go(tx);
        programs += 1;
        let mut at: Option<Hash32> = None;
        for _ in 0..14 {
            let action = r.below(c.package.actions.len() as u64) as u8;
            let f = match at {
                None => &c.package.create,
                Some(_) => &c.package.actions[usize::from(action)],
            };
            let g = at.map(|i| asset_id(&i, 2));
            let mut g_left = g.map_or(0, |g| w.units(&eve, g));
            let args: Vec<Value> = f
                .params
                .iter()
                .map(|q| match (&q.ty, gen::value(&c.package, &q.ty, &mut r)) {
                    // Asset 2 is the program's own.
                    (Type::Coin(2), Value::Coin { amount, .. }) => {
                        let amount = amount.min(g_left);
                        g_left -= amount;
                        coin(amount)
                    }
                    // Some payments come back to Eve.
                    (Type::Key, v) => {
                        if r.chance(50) {
                            k(&eve)
                        } else {
                            v
                        }
                    }
                    (_, v) => v,
                })
                .collect();
            let step = match at {
                None => create(&c, vec![points], &[&eve], args),
                Some(i) => Step::Call {
                    instance: i,
                    package: Hash32(c.hash),
                    action,
                    seq: None,
                    lend: vec![eve.commit()],
                    args: encode_args(&args),
                },
            };
            let mut p = plan(3 * M, vec![step]);
            let notes = notes_of(w.store(), &eve.commit());
            p.notes = notes
                .iter()
                .filter(|n| n.1.asset == points || Some(n.1.asset) == g)
                .map(|n| n.0)
                .take(MAX_ASSET_NOTES)
                .collect();
            let mut gives = vec![limit(NATIVE, 9 * M), limit(points, u64::MAX)];
            gives.extend(g.map(|g| limit(g, u64::MAX)));
            gives.sort_by_key(|l| l.asset);
            p.guarantees = Some(vec![guarantee(&eve, gives, vec![])]);
            let tx = w.run_tx(&[&eve], p);
            match w.c.ledger.check_tx(&tx) {
                Ok(()) => {
                    accepted += 1;
                    // Audits the whole ledger afterwards.
                    let h = w.go(tx);
                    match at {
                        None => at = Some(instance_id(&h, 0)),
                        Some(i) if contract(w.store(), &i).is_none() => at = None,
                        _ => {}
                    }
                }
                Err(Error::Module(_)) => refused += 1,
                Err(e) => panic!("seed {seed}: {e:?}"),
            }
            assert_eq!((w.c.balance(&ana), w.units(&ana, points)), hers);
        }
    }
    println!("{programs} programs, {accepted} accepted, {refused} refused");
    assert!(programs > 5 && accepted > 40 && refused > 10);
}

#[test]
fn broken_bodies_are_refused_without_a_crash() {
    let mut w = World::new(DAY);
    let ana = key(3, 0);
    w.c.fund(&ana, 3);
    let p = w.publish(&ana, &example("vault"));
    let list = Value::List(vec![k(&ana)]);
    let id = w.start(
        &[&ana],
        2 * M,
        create(&p, vec![], &[], vec![list, Value::Int(1), coin(M)]),
    );
    let good = w.run_tx(
        &[&ana],
        plan(M, vec![call(&p, id, "deposit", &[&ana], vec![coin(M)])]),
    );
    w.c.ledger.check_tx(&good).unwrap();
    let Payload::Module { kind, body } = good.payload.clone() else {
        panic!()
    };
    // The largest: which one comes first depends on their hashes.
    let mine = w.c.ledger.notes_of(&ana.commit());
    let note = mine.into_iter().max_by_key(|n| n.value).unwrap();
    let send = |kind: u8, body: Vec<u8>, absorb: u64| {
        let fee = M;
        let left = note.value.micro() - absorb - fee;
        w.c.signed(
            Payload::Module { kind, body },
            vec![note.id],
            vec![(ana.commit(), left)],
            fee,
            &[&ana],
        )
    };
    let mut r = Rng(7);
    let mut decoded = 0;
    for i in 0..rounds(400) {
        let mut b = body.clone();
        if i < 60 {
            b.truncate(b.len() - 1 - i as usize);
        } else {
            for _ in 0..1 + r.below(2) {
                let at = r.below(b.len() as u64) as usize;
                match r.below(3) {
                    0 => b[at] ^= 1 << r.below(8),
                    1 => b[at] = r.next() as u8,
                    _ => {
                        b.remove(at);
                    }
                }
            }
        }
        if b == body {
            continue;
        }
        if let Ok(x) = Run::from_bytes(&b) {
            decoded += 1;
            assert_eq!(x.to_bytes(), b, "two encodings of one body");
        } else {
            assert!(w.c.ledger.check_tx(&send(kind, b.clone(), M)).is_err());
            continue;
        }
        // Accepted or not: no crash, and the books are right.
        let tx = send(kind, b, M);
        if w.c.ledger.check_tx(&tx).is_ok() {
            let (block, _) = w.c.build(1_000, &[tx]);
            let sigs = w.c.sigs();
            let parent = bhram_ledger::Parent::Signed(sigs.as_ref());
            let (after, _) = w.c.ledger.after_block(&block.unwrap(), parent, &w.c.built.borrow()).unwrap();
            after.audit().unwrap();
        }
    }
    assert!(decoded > 50, "{decoded}");
    // The other kinds, with noise.
    for kind in [PUBLISH, UPGRADE] {
        for n in [0usize, 1, 33, 65, 300] {
            let b: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
            assert!(w.c.ledger.check_tx(&send(kind, b, 0)).is_err());
        }
    }
    // Reserved numbers are nobody's.
    for kind in 59..=63 {
        let tx = send(kind, vec![], 0);
        assert_eq!(w.c.why(&tx), Error::Core(CoreError::UnknownTxKind(kind)));
    }
    // Without a spent note nothing would stop a second copy.
    let tx =
        w.c.signed(good.payload.clone(), vec![], vec![], MIN_FEE_MICRO, &[&ana]);
    w.refused_tx(&tx, "at least one BHRAM note");
}

/// The worst case of a call: 64 payments and 64 map changes. Its real
/// time against what it is charged for; read the number in release.
#[test]
fn a_heavy_call_takes_no_longer_than_it_pays_for() {
    let src = r#"language 1;
contract Heavy {
  state { n: Int }
  map m: Int => Bytes<1000>;
  holds { c: Coin<BHRAM> }
  create(c: Coin<BHRAM>) { n = 0; keep; }
  action go(to: Key, b: Bytes<1000>) {
    for i in 0..64 {
      m[n + i] = b;
      pay(take(c, 0.000001 BHRAM), to);
    }
    n += 64;
    keep;
  }
}
"#;
    let mut w = World::new(DAY);
    let (ana, ben) = (key(3, 0), key(3, 1));
    w.c.fund(&ana, 5);
    let p = w.publish(&ana, src);
    let id = w.start(&[&ana], 2 * M, create(&p, vec![], &[], vec![coin(M)]));
    let args = vec![k(&ben), Value::Bytes(vec![7; 1_000])];
    let steps = vec![call(&p, id, "go", &[], args)];
    let tx = w.run_tx(&[&ana], plan(9 * M, steps));
    let Payload::Module { body, .. } = &tx.payload else {
        panic!()
    };
    let units = price(w.store(), &Run::from_bytes(body).unwrap())
        .unwrap()
        .units;
    // Signatures cost the same everywhere; take them off.
    let plain = w.c.pay(&ana, &ben, 5);
    let time = |t: &Tx| {
        (0..12)
            .map(|_| {
                let s = std::time::Instant::now();
                w.c.ledger.check_tx(t).unwrap();
                s.elapsed()
            })
            .min()
            .unwrap()
    };
    let took = time(&tx).saturating_sub(time(&plain));
    println!("{units} units took {took:?}");
    if !cfg!(debug_assertions) {
        assert!(took.as_millis() < u128::from(units) * 5);
    }
    w.go(tx);
    assert_eq!(w.c.balance(&ben), 64);
    assert_eq!(entries(w.store(), &id).len(), 64);
}
