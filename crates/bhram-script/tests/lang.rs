//! The language on its own, then compared with the gate.
use bhram_core::hash::{sha3_256, to_hex};
use bhram_core::*;
use bhram_script::lang::*;
use bhram_script::*;
use proptest::prelude::*;
use std::result::Result;

const NET: GenesisHash = GenesisHash([7; 32]);

fn host() -> HostInputs {
    HostInputs {
        block_time_ms: 5_000,
        block_height: 42,
        note_id: [0xab; 32],
        note_micro: 100,
        signers: vec!["me".into()],
        secret_hash: None,
    }
}
fn exec(src: &str) -> Result<Outcome, String> {
    let p = check_program(src).map_err(|e| e.to_string())?;
    run(&p, &host()).map_err(|e| e.to_string())
}
/// Run `body` in a main that sends the note on; `body` must assert.
fn ok(body: &str) {
    exec(&format!(
        "fn main(note: coin) {{ {body} transfer(note, \"x\"); }}"
    ))
    .unwrap();
}
fn err(body: &str) -> String {
    exec(&format!(
        "fn main(note: coin) {{ {body} transfer(note, \"x\"); }}"
    ))
    .unwrap_err()
}
/// The whole body of main, which must be refused before running.
fn refused(body: &str) -> String {
    let e = check_program(&format!("fn main(note: coin) {{ {body} }}")).unwrap_err();
    assert_ne!(e.stage, Stage::Run);
    e.message
}

#[test]
fn coins_are_never_copied() {
    assert!(refused("transfer(note, \"a\"); transfer(note, \"b\");").contains("already used"));
    assert!(refused("let c = note; burn(note); burn(c);").contains("already used"));
    assert!(refused("burn(merge(note, note));").contains("already used"));
    assert!(refused("assert(note == note); burn(note);").contains("compared"));
    assert!(refused("burn(note); assert(amount(note) > 0);").contains("still hold"));
}

#[test]
fn coins_are_never_lost() {
    assert!(refused("").contains("lost"));
    assert!(refused("return;").contains("lost"));
    assert!(refused("if true { burn(note); }").contains("one branch"));
    assert!(refused("if true { return; } burn(note);").contains("lost"));
    assert!(refused("let (a, b) = split(note, 1); burn(a);").contains("lost"));
    assert!(refused("if true { let c = note; } else { burn(note); }").contains("lost"));
    assert!(refused("let c = note; c = c;").contains("reassigned"));
    assert!(refused("let n = 1; n = note;").contains("expected int"));
    // Shadowing in an inner scope does not hide the outer coin.
    assert!(refused("if true { let note = 1; } else { }").contains("lost"));
    // A result thrown away.
    let src = "fn f(c: coin) -> coin { return c; } fn main(note: coin) { f(note); }";
    assert!(check_program(src).unwrap_err().message.contains("not used"));
}

#[test]
fn a_side_that_may_not_run_cannot_use_a_coin() {
    let f = "fn eat(c: coin) -> bool { burn(c); return true; }";
    for op in ["||", "&&"] {
        let src = format!("{f} fn main(note: coin) {{ assert(true {op} eat(note)); }}");
        assert!(check_program(&src)
            .unwrap_err()
            .message
            .contains("may not run"));
    }
    let src = format!("{f} fn main(note: coin) {{ assert(eat(note) && true); }}");
    assert_eq!(exec(&src).unwrap().burned, 100);
}

#[test]
fn coins_in_equal_coins_out() {
    let out = exec(
        "fn half(c: coin) -> coin { let (a, b) = split(c, amount(c) / 2);
             transfer(b, \"savings\"); return a; }
         fn main(note: coin) { let (x, y) = split(half(note), 10);
             burn(x); transfer(y, \"shop\"); }",
    )
    .unwrap();
    assert_eq!(out.burned, 10);
    assert_eq!(out.transfers, [("savings".into(), 50), ("shop".into(), 40)]);
    for part in ["0", "-1", "100", "101"] {
        let src = format!(
            "fn main(note: coin) {{ let (a, b) = split(note, {part}); burn(a); burn(b); }}"
        );
        assert!(exec(&src).unwrap_err().contains("split amount"));
    }
}

#[test]
fn arithmetic() {
    ok("assert(7 / 2 == 3 && -7 / 2 == -3 && 7 % 2 == 1 && -7 % 2 == -1);");
    ok("assert(2 + 3 * 4 - 10 / 5 == 12); assert(!(1 > 2) || false);");
    assert!(err("assert(1 / 0 == 0);").contains("division by zero"));
    assert!(err("let z = 0; assert(1 / z == 0);").contains("division by zero"));
    assert!(err("let z = 0; assert(1 % z == 0);").contains("division by zero"));
    let min = "let m = -9_223_372_036_854_775_807 - 1; let n = -1;";
    for e in ["m / n", "m % n", "m * n", "m - 1", "-m"] {
        assert!(
            err(&format!("{min} assert({e} == 0);")).contains("too large"),
            "{e}"
        );
    }
    assert!(err("assert(9223372036854775808 > 0);").contains("64-bit"));
    assert!(err("assert(1 < 2 < 3);").contains("chain"));
}

#[test]
fn variables() {
    ok("let x = 1; x = x + 4; if x == 5 { x = 9; let y = x; y = 0; } assert(x == 9);");
    ok("let x = 1; if true { let x = 2; x = 3; assert(x == 3); } assert(x == 1);");
    ok("let hash = 3; assert(hash == 3);");
    assert!(err("x = 1;").contains("unknown name"));
    assert!(err("let x = 1; let x = 2;").contains("already exists"));
    assert!(err("let x = 1; x = true;").contains("expected int"));
    assert!(err("let let = 1;").contains("expected a name"));
}

#[test]
fn builtins_and_host_facts() {
    let h = to_hex(&sha3_256(b"open sesame"));
    ok(&format!("assert(hash(\"open sesame\") == \"{h}\");"));
    ok("assert(block_time() == 5000 && block_height() == 42 && amount(note) == 100);");
    ok(&format!("assert(note_id() == \"{}\");", "ab".repeat(32)));
    ok("assert(signed(\"me\") && !signed(\"you\") && secret_hash() == \"\");");
    assert!(err("block_time() = 1;").contains("expected `;`"));
    assert!(err("block_time();").contains("not used"));
    let src = "fn hash(s: string) -> string { return s; } fn main(note: coin) { burn(note); }";
    assert!(exec(src).unwrap_err().contains("already exists"));
}

#[test]
fn programs_always_end() {
    let main = "fn main(note: coin) { burn(note); }";
    for f in [
        "fn f() { f(); }",
        "fn f() { g(); } fn g() { }",
        "fn f() -> int { let x = 0; x = f(); return x; }",
    ] {
        assert!(exec(&format!("{f} {main}"))
            .unwrap_err()
            .contains("no recursion"));
    }
    // Each function calls the one above twice: 2^40 calls.
    let mut src = String::from("fn f0() { }");
    for i in 1..=40 {
        src += &format!(" fn f{i}() {{ f{0}(); f{0}(); }}", i - 1);
    }
    src += " fn main(note: coin) { f40(); burn(note); }";
    assert!(exec(&src).unwrap_err().contains("too many steps"));
}

#[test]
fn everything_at_its_limit_is_refused_not_crashed() {
    let deep = |n| format!("assert({}true{});", "(".repeat(n), ")".repeat(n));
    ok(&deep(20));
    assert!(err(&deep(2_000)).contains("nested too deeply"));
    assert!(err(&format!("assert({}true);", "!".repeat(5_000))).contains("nested too deeply"));
    assert!(err(&format!("let x = 1{};", "+1".repeat(3_000))).contains("too long"));
    let ifs = |n| format!("{}{}", "if true { ".repeat(n), "} ".repeat(n));
    ok(&ifs(11));
    assert!(err(&ifs(1_000)).contains("nested too deeply"));
    let elses = format!("if false {{ }} {}", "else if false { } ".repeat(700));
    assert!(err(&elses).contains("nested too deeply"));
    assert!(err(&" ".repeat(MAX_SOURCE_BYTES)).contains("too long"));
    // The deepest expression and block at every level of a call chain.
    let nest = |e: &str| format!("{}{e}{}", "(1 + ".repeat(20), ")".repeat(20));
    let mut src = String::from("fn f0() -> int { return 1; }");
    for i in 1..60 {
        src += &format!(
            " fn f{i}() -> int {{ if true {{ if true {{ return {}; }} else {{ return 0; }} }} \
             else {{ return 0; }} }}",
            nest(&format!("f{}()", i - 1))
        );
    }
    src += " fn main(note: coin) { assert(f59() > 0); burn(note); }";
    assert!(exec(&src).unwrap_err().contains("nested too deeply"));
}

#[test]
fn hashing_and_copying_long_strings_is_paid_for() {
    let long = "a".repeat(10_000);
    let src = format!(
        "fn f() {{ let s = \"{long}\"; let h = \"\"; {} }}
         fn main(note: coin) {{ {} burn(note); }}",
        "h = hash(s);".repeat(100),
        "f(); ".repeat(10)
    );
    assert!(exec(&src).unwrap_err().contains("too many steps"));
}

#[test]
fn main_has_one_form() {
    for src in [
        "",
        "fn main() { }",
        "fn main(a: coin, b: coin) { burn(a); burn(b); }",
        "fn main(n: coin) -> coin { return n; }",
        "fn main(n: coin) { burn(n); } fn f() { }",
    ] {
        assert!(exec(src).unwrap_err().contains("main"), "{src}");
    }
}

// ---- the language and the gate give the same answers ----------------

fn key(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap()
}
fn amt(m: u64) -> Amount {
    Amount::from_micro(m).unwrap()
}

/// Would the gate let `signers` spend `note` like this? The fee and
/// signatures are not the gate's business, so the transaction is only
/// as real as the gate can see.
fn gate_says(
    note: &Note,
    unlock: Unlock,
    signers: &[Signer],
    outputs: Vec<TxOut>,
    time_ms: u64,
) -> bool {
    let input = TxIn {
        note: note.id,
        unlock,
    };
    let mut tx = Tx::new(
        NET,
        Payload::Transfer,
        vec![input],
        outputs,
        Amount::ZERO,
        0,
    );
    tx.signers = signers.to_vec();
    let block = BlockContext { height: 1, time_ms };
    check_spends(&tx, std::slice::from_ref(note), &block, |c| *c).is_ok()
}

struct Cast {
    signers: Vec<Signer>,
    commits: Vec<OwnerCommit>,
}
fn cast() -> &'static Cast {
    static CAST: std::sync::OnceLock<Cast> = std::sync::OnceLock::new();
    CAST.get_or_init(|| {
        let mut signers: Vec<Signer> = (1..=4)
            .map(|n| {
                let k = key(n);
                Signer {
                    keys: k.public().clone(),
                    sig: k.sign(SigPurpose::Transaction, &[0; 32]).unwrap(),
                }
            })
            .collect();
        signers.sort_by_key(|s| s.keys.commit());
        let commits = signers.iter().map(|s| s.keys.commit()).collect();
        Cast { signers, commits }
    })
}

fn any_lock() -> impl Strategy<Value = Option<Lock>> {
    let who = 0..4usize;
    let secret = prop::sample::select(vec![&b"right"[..], b"other"]);
    prop_oneof![
        Just(None),
        (1..200u64).prop_map(|t| Some(Lock::Timelock { unlock_at_ms: t })),
        (secret, who.clone(), 1..200u64).prop_map(|(s, w, t)| Some(Lock::Hashlock {
            hash: sha3_256(s),
            refund_to: cast().commits[w],
            refund_at_ms: t,
        })),
        (1..4u8, 1..16u8).prop_filter_map("enough members", |(k, mask)| {
            let members: Vec<OwnerCommit> = (0..4)
                .filter(|i| mask >> i & 1 == 1)
                .map(|i| cast().commits[i])
                .collect();
            (members.len() >= usize::from(k)).then_some(Some(Lock::MultiKey {
                threshold: k,
                members,
            }))
        }),
        (
            (who, 1..50u64, 1..60u64, 1..100u64, 0..4u64, 0..50u64),
            prop::option::of(1..200u64),
        )
            .prop_map(
                |((w, limit, period_ms, start_ms, period, spent), life)| Some(Lock::Allowance(
                    Allowance {
                        spender: cast().commits[w],
                        limit: amt(limit),
                        period_ms,
                        start_ms,
                        expires_at_ms: life.map(|l| start_ms + l),
                        payees: vec![],
                        revocable: false,
                        period,
                        spent: amt(spent.min(limit)),
                    }
                ))
            ),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3_000))]

    #[test]
    fn language_and_gate_agree(
        lock in any_lock(),
        value in 1..100u64,
        mask in 0..16u8,
        random_time in 0..300u64,
        near_edge in 0..6u64,
        right_secret in any::<bool>(),
    ) {
        // Half of the cases sit on the moment a lock changes, one
        // before, or one after: that is where mistakes are.
        let edge = match &lock {
            Some(Lock::Timelock { unlock_at_ms: t })
            | Some(Lock::Hashlock { refund_at_ms: t, .. })
            | Some(Lock::Allowance(Allowance { start_ms: t, .. })) => *t,
            _ => 1,
        };
        let time = if near_edge < 3 { edge + near_edge - 1 } else { random_time };
        let note = Note {
            id: NoteId([1; 32]),
            value: amt(value),
            owner: cast().commits[0],
            lock,
        };
        let signers: Vec<Signer> = (0..4)
            .filter(|i| mask >> i & 1 == 1)
            .map(|i| cast().signers[i].clone())
            .collect();
        let secret: &[u8] = if right_secret { b"right" } else { b"wrong" };
        let program = check_program(&templates::source(&note)).unwrap();
        let result = run(&program, &HostInputs {
            block_time_ms: time,
            block_height: 1,
            note_id: note.id.0,
            note_micro: value,
            signers: signers.iter().map(|s| s.keys.address().to_string()).collect(),
            secret_hash: Some(sha3_256(secret)),
        });
        let out = |v| TxOut { value: amt(v), owner: cast().commits[3], lock: None };

        if let Some(Lock::Allowance(_)) = &note.lock {
            // The program draws the most it can; so may the gate, and
            // not one micro more.
            let most = drawable(&note, time).micro();
            let tried = most.max(1);
            let rest = draw(&note, amt(tried), time);
            let mut outs: Vec<TxOut> = rest.iter().flatten().cloned().collect();
            outs.push(out(tried));
            let gate = gate_says(&note, Unlock::Draw, &signers, outs, time);
            prop_assert_eq!(gate, result.is_ok());
            prop_assert!(draw(&note, amt(most + 1), time).is_err());
            if let Ok(outcome) = result {
                prop_assert_eq!(outcome.transfers[0].1, most);
                let left = rest.unwrap().map_or(0, |o| o.value.micro());
                prop_assert_eq!(outcome.transfers.get(1).map_or(0, |t| t.1), left);
            }
        } else {
            let ways = [
                Unlock::Key,
                Unlock::Claim { preimage: secret.to_vec() },
                Unlock::Refund,
            ];
            let gate = ways
                .into_iter()
                .any(|u| gate_says(&note, u, &signers, vec![out(value)], time));
            prop_assert_eq!(gate, result.is_ok(), "{:?}", result);
        }
    }

    #[test]
    fn any_text_is_answered_not_crashed(src in "\\PC{0,200}") {
        let _ = exec(&src);
    }

    #[test]
    fn token_soup_keeps_the_coins(
        words in prop::collection::vec(prop::sample::select(vec![
            "let", "a", "b", "note", "=", ";", "(", ")", "{", "}", ",", "if", "else", "true",
            "split", "merge", "burn", "transfer", "assert", "return", "amount", "1", "\"x\"",
            "+", "/", "==", "&&", "let (a, b) = split(note, 1);", "burn(a);", "burn(b);",
            "transfer(note, \"x\");", "if true {", "} else {", "let c = merge(a, b);", "burn(c);",
        ]), 0..25)
    ) {
        let src = format!("fn main(note: coin) {{ {} }}", words.join(" "));
        if let Ok(out) = exec(&src) {
            let sent: u64 = out.transfers.iter().map(|t| t.1).sum();
            prop_assert_eq!(sent + out.burned, 100);
        }
    }
}
