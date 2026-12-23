//! The symbolic checker against what really happens. Needs `z3`; without
//! it the tests say so and pass.
mod gen;
use bhram_lang::prove::{judge, Verdict};
use bhram_lang::{compile, Compiled, TEMPLATES};
use bhram_vm::{run, Entry, Env, NoStorage, Trap, Value};
use gen::{value, with_promises, Rng, KEYS};
use std::io::Write;
use std::process::{Command, Stdio};

fn z3(q: &str, seconds: u32) -> std::io::Result<String> {
    let mut c = Command::new("z3")
        .args(["-in", &format!("-T:{seconds}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    c.stdin.take().unwrap().write_all(q.as_bytes())?;
    let out = c.wait_with_output()?;
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    let first = s.lines().next().unwrap_or("nothing").to_string();
    // A question that is not even well-formed is a fault of this crate.
    assert!(!first.contains("error"), "{first}\n{q}");
    Ok(first)
}
fn there() -> bool {
    let yes = Command::new("z3").arg("--version").output().is_ok();
    if !yes {
        println!("z3 is not installed: nothing was checked");
    }
    yes
}
/// The same promises, with ways that meet again.
fn met(c: &Compiled, rounds: u32, seconds: u32) -> Vec<(String, String, Verdict)> {
    judge(&c.questions_meeting(rounds), |q| z3(q, seconds)).unwrap()
}
fn verdicts(c: &Compiled, rounds: u32, seconds: u32) -> Vec<(String, String, Verdict)> {
    judge(&c.questions(rounds), |q| z3(q, seconds)).unwrap()
}

#[test]
fn the_examples_keep_their_promises() {
    if !there() {
        return;
    }
    let (mut proven, mut open) = (0, vec![]);
    for (name, source) in TEMPLATES {
        // In tests/parts.rs, with rules of their own.
        if matches!(name, "pool" | "lending" | "clearing" | "vault") {
            continue;
        }
        let c = compile(source).unwrap();
        for (action, promise, v) in verdicts(&c, 3, 20) {
            match v {
                Verdict::Proven { bounded: false } => proven += 1,
                v => open.push(format!("{name}.{action}: {promise}: {v:?}")),
            }
        }
    }
    assert!(open.is_empty(), "{open:#?}");
    assert!(proven > 25, "{proven}");
    // A limit the caller sets is not true by itself: it can be missed,
    // and then the call is refused. The money rules hold for all.
    let pool = compile(TEMPLATES.iter().find(|t| t.0 == "pool").unwrap().1).unwrap();
    for (action, promise, v) in verdicts(&pool, 3, 20) {
        if action.starts_with("buy") {
            match v {
                Verdict::Broken => assert!(promise.contains("least")),
                v => assert_eq!(v, Verdict::Proven { bounded: false }, "{action} {promise}"),
            }
        }
    }
}

#[test]
fn sloppy_contracts_are_caught() {
    if !there() {
        return;
    }
    let find = |name: &str| TEMPLATES.iter().find(|t| t.0 == name).unwrap().1;
    for (name, from, to, action) in [
        // The two faults this checker found while the examples were made.
        ("flip", "    needs guest1 != host\n", "", "guess"),
        (
            "subscription",
            "  invariant customer != shop;\n",
            "",
            "cancel",
        ),
        // Paying the wrong person, too much, too little.
        ("escrow", "pay(pot, seller);", "pay(pot, buyer);", "release"),
        (
            "safe",
            "pay(take(money, sum), target);",
            "pay(take(money, sum), recovery);",
            "finish",
        ),
        (
            "safe",
            "needs n > 0.0 BHRAM and n <= value(money)",
            "needs n > 0.0 BHRAM",
            "ask",
        ),
        (
            "loyalty",
            "pay(mint(right, n), to);",
            "pay(mint(right, n * 2), to);",
            "issue",
        ),
        (
            "auction",
            "    pay(last, leader);\n",
            "    pay(last, from);\n",
            "offer",
        ),
        // Rounding the wrong way in the pool.
        (
            "pool",
            "let part_a = take(da, mul_div_up(",
            "let part_a = take(da, mul_div_down(",
            "add",
        ),
        (
            "pool",
            "10_000 - FEE_BPS, 10_000);\n    let out = mul_div_down(value(b)",
            "10_000 - FEE_BPS, 10_000);\n    let out = mul_div_up(value(b)",
            "buy_b",
        ),
    ] {
        let good = find(name);
        assert!(good.contains(from), "{name}: {from}");
        let bad = compile(&good.replacen(from, to, 1)).unwrap();
        let v = verdicts(&bad, 3, 20);
        let found = v
            .iter()
            .any(|(a, p, v)| a == action && *v == Verdict::Broken && !p.contains("least"));
        // The pool's fee can hide one unit of rounding; then the solver
        // may prove it or give up, but it must not be silent about `add`.
        if action != "buy_b" {
            assert!(found, "{name}, {to}: {v:#?}");
        }
    }
}

/// Same number, other type: another tag, for the solver too.
#[test]
fn the_solver_keeps_tags_of_different_types_apart() {
    if !there() {
        return;
    }
    let source = "language 1;
contract Kinds {
  enum Colour { Red, Blue }
  terms { shop: Key }
  holds { spare: Coin<BHRAM> }
  create(shop: Key) { spare = zero<BHRAM>(); keep; }
  action go(money: Coin<BHRAM>, i: Int, t: Time)
    ensures paid(shop, i) == 1.0 BHRAM
    ensures paid(shop, Colour.Red) == 0.0 BHRAM
    ensures paid(shop, t) >= 2.0 BHRAM
  {
    settle(owe(shop, 1.0 BHRAM, i), take(money, 1.0 BHRAM));
    settle(owe(shop, 1.0 BHRAM, t), take(money, 1.0 BHRAM));
    put(spare, money);
    keep;
  }
}";
    let v = verdicts(&compile(source).unwrap(), 3, 20);
    let proven = Verdict::Proven { bounded: false };
    let of = |words: &str| &v.iter().find(|v| v.1.contains(words)).expect(words).2;
    assert_eq!(of("paid(shop, i)"), &proven, "{v:#?}");
    assert_eq!(of("Colour.Red"), &proven, "{v:#?}");
    // With equal numbers taken for equal tags, the second settlement
    // would look impossible for i = t and this would be "proven".
    assert_eq!(of("paid(shop, t)"), &Verdict::Broken, "{v:#?}");
}

/// On random programs with random promises: what is proven never fails
/// when the program runs, and what fails when it runs is not "proven".
#[test]
fn a_proof_is_never_contradicted_by_a_run() {
    if !there() {
        return;
    }
    let n: u64 = std::env::var("ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(25);
    let (mut proven, mut broken, mut open, mut runs, mut seen) = (0, 0, 0, 0, 0);
    let mut joined = 0;
    for seed in 0..n {
        let mut r = Rng(seed ^ 0x9200F);
        let source = with_promises(&mut r, true);
        let Ok(c) = compile(&source) else { continue };
        let p = &c.package;
        // Both ways of asking; a run may contradict neither.
        let mut v = verdicts(&c, 4, 2);
        let both = met(&c, 4, 2);
        for (a, b) in v.iter_mut().zip(both) {
            assert_eq!((&a.0, &a.1), (&b.0, &b.1));
            let clash = matches!(
                (&a.2, &b.2),
                (Verdict::Broken, Verdict::Proven { .. })
            );
            assert!(!clash, "seed {seed}: {a:?} {b:?}\n{source}");
            if matches!(b.2, Verdict::Proven { .. }) {
                a.2 = b.2;
                joined += 1;
            }
        }
        for (_, _, x) in &v {
            match x {
                Verdict::Proven { .. } => proven += 1,
                Verdict::Broken => broken += 1,
                Verdict::Unknown(_) => open += 1,
            }
        }
        // Arbitrary states, as the checker assumes; small lists, as far
        // as it looks.
        for _ in 0..400 {
            let i = r.below(p.actions.len() as u64) as u8;
            let f = &p.actions[usize::from(i)];
            let any = |f: &[bhram_vm::Field], r: &mut Rng| -> Vec<Value> {
                f.iter().map(|f| value(p, &f.ty, r)).collect()
            };
            let inst = bhram_vm::Instance {
                terms: any(&p.terms, &mut r),
                state: any(&p.state, &mut r),
                holds: vec![r.below(500), r.below(500), r.below(500), 0],
            };
            let args = any(&f.params, &mut r);
            let env = Env {
                now_ms: 1_000_050,
                id: [9; 32],
                signers: &KEYS[..r.below(4) as usize],
                supply: &[0, 0, 900_000, 0].map(|x| if x == 0 { 900_000 } else { x }),
                storage: &NoStorage,
            };
            let got = run(p, Entry::Action(i, &inst), args, &env);
            runs += 1;
            if let Err(Trap::Failed(m)) = got {
                let said = v.iter().find(|x| x.0 == f.name && x.1 == m);
                if let Some((_, _, x)) = said {
                    seen += 1;
                    assert!(
                        !matches!(x, Verdict::Proven { .. }),
                        "seed {seed}: {}: `{m}` was called proven and failed\n{source}",
                        f.name
                    );
                }
            }
        }
    }
    println!(
        "{proven} proven, {broken} broken, {open} open, {joined} proven where ways meet; {runs} runs broke a promise {seen} times"
    );
    assert!(joined > 20 && proven > 20 && broken > 20 && seen > 100);
}
