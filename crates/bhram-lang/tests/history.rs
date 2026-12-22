//! Famous losses, built again, and refused.
use bhram_lang::compile;
use bhram_vm::*;

fn problem(source: &str, words: &str) -> Option<String> {
    match compile(source) {
        Ok(_) => Some(format!("accepted, expected `{words}`:\n{source}")),
        Err(e) => {
            let all = format!("{} | {}", e.message, e.help.clone().unwrap_or_default());
            let fine = all.contains(words) && e.pos.line > 0 && e.pos.col > 0;
            (!fine).then(|| format!("expected `{words}`\n{}", e.show(source)))
        }
    }
}
fn refused(source: &str, words: &str) {
    all_refused([(source.to_string(), words)]);
}
fn all_refused<'a>(cases: impl IntoIterator<Item = (String, &'a str)>) {
    let bad: Vec<String> = cases
        .into_iter()
        .filter_map(|(s, w)| problem(&s, w))
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
/// A contract with this action body and nothing else of interest.
fn with(params: &str, body: &str) -> String {
    format!(
        "language 1;
contract T<X> {{
  asset G {{ decimals 2, cap 100.00 }}
  struct P {{ a: Int }}
  enum E {{ A, B }}
  terms {{ owner: Key }}
  state {{ n: Int, xs: List<Int, 4> }}
  map m: Int => Int;
  holds {{ pot: Coin<BHRAM>, other: Coin<X>, right: MintRight<G> }}
  create(owner: Key) {{ n = 0; xs = []; pot = zero<BHRAM>(); other = zero<X>(); keep; }}
  action go({params}) {{ {body} }}
}}"
    )
}
struct Call {
    pkg: Package,
    inst: Instance,
}
fn opened(source: &str, params: Vec<Value>, signers: &[[u8; 32]]) -> Call {
    let c = compile(source).unwrap_or_else(|e| panic!("{}", e.show(source)));
    let o = run(
        &c.package,
        Entry::Create,
        params,
        &env(signers, &vec![0; 8]),
    )
    .unwrap();
    Call {
        pkg: c.package,
        inst: o.instance.unwrap(),
    }
}
fn env<'a>(signers: &'a [[u8; 32]], supply: &'a [u64]) -> Env<'a> {
    Env {
        now_ms: 1_000,
        id: [1; 32],
        signers,
        supply,
        storage: &NoStorage,
    }
}
impl Call {
    fn go(&self, action: &str, args: Vec<Value>) -> Result<Outcome, Trap> {
        let i = self.pkg.action(action).unwrap();
        run(
            &self.pkg,
            Entry::Action(i, &self.inst),
            args,
            &env(&[[2; 32]], &[0; 8]),
        )
    }
}

/// Cetus, May 2025, 223 M$. The liquidity formula needs
/// `(liquidity * delta) << 64`. The guard compared with the wrong limit,
/// high bits were cut off, and the price of a huge position came out as
/// one coin. Here the shift itself refuses.
#[test]
fn cetus_the_shift_that_lost_bits() {
    let src = with(
        "liquidity: Wide, delta: Wide, wanted: Amount<BHRAM>",
        "let price = narrow(div_up(shl(liquidity * delta, 64), wide(1_000_000)));
         check amount<BHRAM>(price) <= wanted; keep;",
    );
    let c = opened(&src, vec![Value::Key([2; 32])], &[]);
    let go = |l: u128, d: u128| {
        c.go(
            "go",
            vec![Value::Wide(l), Value::Wide(d), Value::Amount(u64::MAX)],
        )
    };
    // An honest, small one.
    go(1_000, 1).unwrap();
    // The attack: the product needs more than 64 bits, so shifting it by
    // 64 would leave only its low part.
    let (l, d) = ((1u128 << 70) + 1, 4u128);
    assert_eq!(
        (l * d).wrapping_shl(64),
        4u128 << 64,
        "what a careless machine computes"
    );
    assert_eq!(go(l, d), Err(Trap::Shift));
    // At the very edge: the last bit that fits, and the first that does
    // not.
    let edge = with("a: Wide, k: Int", "check shl(a, k) > wide(0); keep;");
    let c = opened(&edge, vec![Value::Key([2; 32])], &[]);
    let s = |a: u128, n: u64| c.go("go", vec![Value::Wide(a), Value::Int(n)]);
    s((1 << 64) - 1, 64).unwrap();
    assert_eq!(s(1 << 64, 64), Err(Trap::Shift));
    assert_eq!(s(1, 128), Err(Trap::Shift));
    assert_eq!(s(1, u64::MAX), Err(Trap::Shift));
    // The product itself is checked as well.
    assert_eq!(go(u128::MAX, 2), Err(Trap::Overflow));
}

/// Flow, December 2025: the runtime took a resource for another type and
/// copied it. In source there is no way to say it; the same in bytecode
/// is in `hostile.rs`, first cases.
#[test]
fn flow_a_coin_cannot_be_copied() {
    let coin = "c: Coin<BHRAM>";
    all_refused(
        [
        ("put(pot, c); put(pot, c); keep;", "already used"),
        ("let d = c; put(pot, c); put(pot, d); keep;", "already used"),
        ("pay(c, owner); pay(c, owner); keep;", "already used"),
        ("for i in 0..2 { put(pot, c); } keep;", "inside the loop"),
        ("if n > 0 { put(pot, c); } keep;", "only one side"),
        ("keep;", "would be lost"),
        ("check c == c; put(pot, c); keep;", "already used"),
        ("pot = c; keep;", "would overwrite"),
        ("put(c, c); keep;", "into itself"),
        ("let xs2: List<Coin<BHRAM>, 2> = [c]; keep;", "cannot contain coins"),
        ("let p = P(a: c); keep;", "expected Int, found Coin<BHRAM>"),
        ("put(other, c); keep;", "expected Coin<X>, found Coin<BHRAM>"),
        ("pay(c, owner); let d = pot; pay(d, owner); keep;", "no value at the end"),
        ("put(pot, c); close;", "would be lost here"),
        ("var d = zero<BHRAM>(); d = c; put(pot, d); keep;", "would overwrite"),
        ("let ok = value(c) > 1.0 BHRAM and value(take(c, 1.0 BHRAM)) > 0.0 BHRAM; put(pot, c); keep;", "coin variable"),
        ("let r2 = right; put(pot, c); keep;",
                "`right` has no value at the end"),
        ]
        .map(|(body, words)| (with(coin, body), words)),
    );
    // Coins from nothing.
    all_refused(
        [
            (
                "let c: Coin<BHRAM> = 5.0 BHRAM; put(pot, c); keep;",
                "take(coin, amount)",
            ),
            (
                "put(pot, mint(right, 1.00 G)); keep;",
                "expected Coin<BHRAM>, found Coin<G>",
            ),
            (
                "let c = mint(other, amount<X>(1)); put(other, c); keep;",
                "mint right",
            ),
            (
                "pay(mint(right, 1.0 BHRAM), owner); keep;",
                "expected Amount<G>, found Amount<BHRAM>",
            ),
        ]
        .map(|(body, words)| (with("", body), words)),
    );
}

/// Vyper, July 2023, 47 M$: the compiler broke the reentrancy lock. Here
/// there is no lock to break: paying runs no code, a contract cannot be
/// named inside another, and functions only call upwards.
#[test]
fn vyper_nothing_can_call_back() {
    // The state is written after paying, the classic mistake. The
    // payments are only a list; nobody hears of them before the end.
    let src = with(
        "to: Key",
        "check n == 0; let c = mint(right, 1.00 G); pay(c, to); n = 1; keep;",
    );
    let c = opened(&src, vec![Value::Key([2; 32])], &[]);
    let o = c.go("go", vec![Value::Key([3; 32])]).unwrap();
    assert_eq!(o.payments.len(), 1);
    let i = o.instance.unwrap();
    assert_eq!(i.state[0], Value::Int(1));
    let again = run(
        &c.pkg,
        Entry::Action(0, &i),
        vec![Value::Key([3; 32])],
        &env(&[], &[0; 8]),
    );
    assert!(matches!(again, Err(Trap::Failed(_))));

    let rec =
        |fns: &str| with("", "n = f(n); keep;").replace("  create", &format!("{fns}\n  create"));
    refused(
        &rec("fn f(x: Int) -> Int { return f(x); }"),
        "unknown name `f`",
    );
    refused(
        &rec("fn f(x: Int) -> Int { return g(x); }\n fn g(x: Int) -> Int { return f(x); }"),
        "unknown name `g`",
    );
}

/// Cardano's double satisfaction: one payment counted by two promises.
/// Across contracts it is tested in `bhram-programs`; this is the same
/// inside one call.
#[test]
fn one_payment_cannot_settle_two_debts() {
    let head = "language 1;
contract Orders {
  terms { shop: Key }
  holds { spare: Coin<BHRAM> }
  create(shop: Key) { spare = zero<BHRAM>(); keep; }\n";
    // The careless way. Both promises are about the same payment.
    let careless = format!(
        "{head}
  action settle_two(a: Int, b: Int, money: Coin<BHRAM>)
    ensures paid(shop) >= amount<BHRAM>(a) and paid(shop) >= amount<BHRAM>(b)
  {{ pay(money, shop); keep; }}
}}"
    );
    let c = opened(&careless, vec![Value::Key([2; 32])], &[]);
    let coin = |amount| Value::Coin { asset: 0, amount };
    c.go("settle_two", vec![Value::Int(5), Value::Int(7), coin(7)])
        .unwrap();

    // With debts it cannot be written: each needs its own coin.
    let owed = |body: &str| {
        format!(
            "{head}
  action settle_two(ida: Int, idb: Int, money: Coin<BHRAM>)
    ensures paid(shop, ida) == 5.0 BHRAM and paid(shop, idb) == 7.0 BHRAM
  {{
    let first = owe(shop, 5.0 BHRAM, ida);
    let second = owe(shop, 7.0 BHRAM, idb);
    {body}
    put(spare, money);
    keep;
  }}
}}"
        )
    };
    refused(&owed("settle(first, take(money, 7.0 BHRAM));"), "`second`");
    refused(
        &owed("let c1 = take(money, 7.0 BHRAM); settle(first, c1); settle(second, c1);"),
        "already used",
    );
    let c = opened(
        &owed("settle(first, take(money, 5.0 BHRAM)); settle(second, take(money, 7.0 BHRAM));"),
        vec![Value::Key([2; 32])],
        &[],
    );
    let m = 1_000_000;
    c.go(
        "settle_two",
        vec![Value::Int(1), Value::Int(2), coin(12 * m)],
    )
    .unwrap();
    assert_eq!(
        c.go(
            "settle_two",
            vec![Value::Int(1), Value::Int(2), coin(7 * m)]
        ),
        Err(Trap::NotEnough)
    );
    // The same order named twice.
    assert_eq!(
        c.go(
            "settle_two",
            vec![Value::Int(1), Value::Int(1), coin(12 * m)]
        ),
        Err(Trap::TagUsed)
    );
    // Too much or too little is no settlement.
    let c = opened(
        &owed("settle(first, take(money, 6.0 BHRAM)); settle(second, take(money, 6.0 BHRAM));"),
        vec![Value::Key([2; 32])],
        &[],
    );
    assert_eq!(
        c.go(
            "settle_two",
            vec![Value::Int(1), Value::Int(2), coin(12 * m)]
        ),
        Err(Trap::WrongSettlement)
    );
}

/// A tag is a value of its type. Two orders of different kinds that
/// happen to have the same number are two debts.
#[test]
fn equal_numbers_of_different_types_are_different_tags() {
    let source = |body: &str| {
        format!(
            "language 1;
contract Kinds {{
  enum Colour {{ Red, Blue }}
  enum Phase {{ Open, Shut }}
  terms {{ shop: Key }}
  holds {{ spare: Coin<BHRAM> }}
  create(shop: Key) {{ spare = zero<BHRAM>(); keep; }}
  action go(money: Coin<BHRAM>, i: Int, t: Time)
    ensures paid(shop, Colour.Red) == 5.0 BHRAM
    ensures paid(shop, Phase.Open) == 5.0 BHRAM
    ensures paid(shop, i) == paid(shop, t)
  {{ {body} put(spare, money); keep; }}
}}"
        )
    };
    let coin = Value::Coin {
        asset: 0,
        amount: 40_000_000,
    };
    let one = "settle(owe(shop, 5.0 BHRAM, Colour.Red), take(money, 5.0 BHRAM));";
    let two = "settle(owe(shop, 5.0 BHRAM, Phase.Open), take(money, 5.0 BHRAM));";
    let int = "settle(owe(shop, 1.0 BHRAM, i), take(money, 1.0 BHRAM));";
    let time = "settle(owe(shop, 1.0 BHRAM, t), take(money, 1.0 BHRAM));";
    for (body, fine) in [
        (one.to_string(), false),
        (two.to_string(), false),
        ([one, two].concat(), true),
        ([one, two, int].concat(), false),
        ([one, two, int, time].concat(), true),
    ] {
        let c = opened(&source(&body), vec![Value::Key([2; 32])], &[]);
        // Red, Open, the number 0 and the time 0 are all written as 0.
        let r = c.go("go", vec![coin.clone(), Value::Int(0), Value::Time(0)]);
        assert_eq!(r.is_ok(), fine, "{body}: {r:?}");
    }
}

/// Things that must not compile, with the words the author reads.
#[test]
fn mistakes_are_refused_with_help() {
    all_refused(
        [
            // Rounding must be said.
            ("", "n = n / 2; keep;", "which way to round"),
            ("", "n = n % 2; keep;", "rem(a, b)"),
            ("", "n = -1; keep;", "no negative numbers"),
            ("", "n = 1.5; keep;", "needs its asset"),
            // Types.
            ("", "n = 5.0 BHRAM; keep;", "units(amount)"),
            (
                "a: Amount<X>",
                "let b = a + 1.0 BHRAM; keep;",
                "different assets",
            ),
            ("w: Wide", "n = w; keep;", "narrow(x)"),
            ("a: Amount<X>", "let b = a * a; keep;", "do not go together"),
            ("t: Time", "let b = t + t; keep;", "do not go together"),
            ("", "let b = 1.5 X; keep;", "decimals of `X` are not known"),
            ("", "let b = 1.0000001 BHRAM; keep;", "6 decimals only"),
            ("", "let b = 99999999999999999999; keep;", "too large"),
            ("", "if n { n = 1; } keep;", "expected Bool, found Int"),
            ("", "let b = 1 < n < 3; keep;", "cannot be chained"),
            ("", "check n == 0 && true; keep;", "`and`, `or`, `not`"),
            ("", "let e = E.C; keep;", "no variant `C`"),
            ("", "let p = P(b: 1); keep;", "give every field"),
            ("", "let p = P(a: 1); let q = p.aa; keep;", "no field `aa`"),
            // Names.
            ("", "check signed(ownr); keep;", "did you mean `owner`"),
            ("n: Int", "keep;", "already exists"),
            ("", "let n = 1; keep;", "already exists"),
            ("", "let pay = 1; keep;", "already exists"),
            ("", "owner = owner; keep;", "terms are fixed"),
            ("", "let b = 1; b = 2; keep;", "declare it with `var b"),
            ("q: Int", "q = 2; keep;", "parameters are fixed"),
            // Ends.
            ("", "n = 1;", "keep;` or `close;"),
            ("", "keep; n = 1;", "never run"),
            ("", "if n > 0 { keep; }", "keep;` or `close;"),
            ("", "return;", "an action does not return"),
            ("", "continue;", "keep;"),
            ("", "while true { } keep;", "known maximum"),
            // Loops.
            ("", "for i in 0..n { } keep;", "no known maximum"),
            ("", "for i in 0..n max n { } keep;", "plain number"),
            ("", "for i in 0..2000 { } keep;", "at most 1024"),
            ("", "for i in n { } keep;", "expected a list"),
            // Unused and unknown results.
            ("", "n + 1; keep;", "not used"),
            ("", "min(1, 2); keep;", "unknown name `min`"),
            ("", "supply(G); keep;", "not used"),
            ("", "take(pot, 1.0 BHRAM); keep;", "not used"),
            ("", "let s = supply(BHRAM); keep;", "own assets"),
            ("", "let o = old(n); keep;", "belongs in `ensures`"),
            ("", "m = 1; keep;", "is a map"),
            ("", "let x = m; keep;", "is a map"),
            ("", "let x: List<Int, 0> = []; keep;", "between 1 and"),
            ("", "let x = []; keep;", "type of this list is not known"),
            ("", "let x: Foo = 1; keep;", "unknown type"),
            ("", "let x: Amount = 1; keep;", "needs an asset"),
            ("r: MintRight<G>", "keep;", "data and coins only"),
            ("", "n = 1 keep;", "ends with `;`"),
            ("", "let x = @bhr1qqqq; keep;", "not a valid BHRAM address"),
            (
                "",
                "check signed(@bhr1qqqq); keep;",
                "not a valid BHRAM address",
            ),
        ]
        .map(|(params, body, words)| (with(params, body), words)),
    );
    let ok = with("", "keep;");
    compile(&ok).unwrap_or_else(|e| panic!("{}", e.show(&ok)));
    let edits = [
        ("language 1;", "", "language 1;"),
        ("language 1;", "language 2;", "language 1 only"),
        (
            "contract T<X>",
            "contract T<BHRAM>",
            "already has a meaning",
        ),
        ("right: MintRight<G>", "", "held exactly once"),
        ("cap 100.00", "cap 0.00", "zero or too large"),
        (
            "map m: Int => Int;",
            "map m: Int => Coin<X>;",
            "map cannot contain coins",
        ),
        ("map m: Int => Int;", "map m: P => Int;", "map key"),
        ("state {", "state { c: Coin<X>, ", "belong in `holds`"),
        ("action go() { keep; }", "", "no action"),
        ("pot = zero<BHRAM>(); ", "", "`pot` has no value at the end"),
        ("n = 0; ", "", "`n` has no value at the end"),
        (
            "other = zero<X>(); keep;",
            "other = zero<X>(); close;",
            "must end with `keep;`",
        ),
        (
            "map m",
            "upgrade by owner after 6 days; map m",
            "between 7 and 365 days",
        ),
        (
            "map m",
            "upgrade by n after 7 days; map m",
            "not a term of type Key",
        ),
        (
            "map m",
            "fn f(k: Key) -> Bool { return signed(k); } map m",
            "uses signers",
        ),
        (
            "map m",
            "fn f(k: Key) -> Bool uses time { return true; } map m",
            "touches nothing",
        ),
        (
            "map m",
            "fn f() -> Int { n = 1; } map m",
            "unknown name `n`",
        ),
        (
            "map m",
            "fn f(k: Int) -> Int { if k > 1 { return 1; } } map m",
            "without returning",
        ),
        ("map m", "struct Q { q: Q } map m", "unknown type `Q`"),
        (
            "action go()",
            "action go() ensures value(pot) > take(pot, 1.0 BHRAM)",
            "only looks",
        ),
        (
            "action go()",
            "action go(c: Coin<X>) ensures value(c) > amount<X>(0)",
            "old(value(c))",
        ),
    ];
    all_refused(edits.map(|(from, to, words)| {
        assert!(ok.contains(from), "{from}");
        (ok.replacen(from, to, 1), words)
    }));
}

/// Text that looks like something else.
#[test]
fn deceiving_text_is_refused() {
    let ok = with("", "keep;");
    // A Cyrillic letter that looks like `o`.
    refused(&ok.replace("owner", "\u{43e}wner"), "ASCII");
    refused(
        &ok.replace("keep; }\n}", "keep; } // \u{202e} evil\n}"),
        "invisible",
    );
    refused(&ok.replace("n = 0;", "n = 0;\u{0}"), "no meaning");
    refused(&format!("{ok}\n// \u{7}"), "invisible");
    // Plain foreign letters in a comment are fine.
    compile(&format!("{ok}\n// यह ठीक है")).unwrap();
}

/// Source nobody would write must not break the compiler.
#[test]
fn deep_and_broken_source_is_refused_without_a_crash() {
    let ok = with("", "keep;");
    for deep in [
        "(".repeat(50_000),
        "not ".repeat(20_000),
        "[".repeat(50_000),
        "if true {".repeat(10_000),
        "P(a: ".repeat(10_000),
        "x.".repeat(10_000),
        "1 + (".repeat(10_000),
        format!("let v: {}", "List<".repeat(20_000)),
        "{".repeat(50_000),
        "else if true {}".repeat(8_000),
        format!("if true {{}} {}", "else if true {} ".repeat(8_000)),
    ] {
        assert!(compile(&ok.replace("keep; }\n}", &format!("{deep}"))).is_err());
    }
    // Long but flat is only slow or too large, never a crash.
    let long = ok.replace(
        "keep; }\n}",
        &format!("n = {}0; keep; }}\n}}", "1 + ".repeat(20_000)),
    );
    let _ = compile(&long);
    // Every prefix and every deleted piece.
    let source = include_str!("../examples/lending.bhs");
    for i in (0..source.len()).step_by(7) {
        let _ = compile(&source[..i]);
        let mut s = source.to_string();
        s.replace_range(i..(i + 5).min(source.len()), "");
        let _ = compile(&s);
    }
}
