//! Money rules of the contracts with many ways through them, proven
//! action by action.
//!
//! Each rule is written into a copy of the contract as one more promise
//! and proven alone, for every state that keeps the contract's invariants
//! and every call. The machine adds up all money on its own, so "what the
//! named ones got and what is kept is what was there and what came" also
//! says that nobody else got anything.
//!
//! A copy may be changed only so that it allows MORE than the contract:
//! a condition left out, a value taken from anywhere instead of computed.
//! What holds for the copy then holds for the contract.
//!
//! [`OPEN`] says what is not proven, and why. Needs z3, so most tests
//! here are ignored unless asked for; see `prove.rs`.
mod gen;
use bhram_lang::prove::{judge, Verdict};
use bhram_lang::{compile, TEMPLATES};
use bhram_vm::{run, Entry, Env, Instance, NoStorage, Value};
use std::collections::BTreeSet;
use std::io::Write;
use std::process::{Command, Stdio};

struct Rule {
    of: &'static str,
    action: &'static str,
    /// Rounds that are followed.
    rounds: u32,
    /// Changes that allow more. Applied to the text of the action.
    wider: &'static [(&'static str, &'static str)],
    says: &'static str,
}
const fn rule(of: &'static str, action: &'static str, says: &'static str) -> Rule {
    Rule {
        of,
        action,
        rounds: 3,
        wider: &[],
        says,
    }
}
/// `other` is anybody: a parameter only the copy has.
const OTHERS: &str = "other == who or has(loans, other) == old(has(loans, other))";
const OTHERS_SAME: &str = "other == who or loans[other] == old(loans[other])";
const NO_COUNT: &[(&str, &str)] = &[("    needs count_signed(owners) >= needed\n", "")];
/// The sum to cancel is anything, not only what the first loop finds.
const ANY_SUM: &[(&str, &str)] = &[
    ("most: Amount<BHRAM>)", "most: Amount<BHRAM>, sum: Amount<BHRAM>)"),
    ("var n = most;", "let n = sum;"),
    ("      if d.left < n { n = d.left; }\n", ""),
];

const RULES: &[Rule] = &[
    // ---- vault ----
    Rule { wider: &[("needs needed >= 1 and needed <= len(owners)", ""), ("        check owners[i] != owners[j], \"an owner is listed twice\";\n", "")],
        ..rule("vault", "create", "value(money) == old(value(money))") },
    rule("vault", "deposit", "value(money) == old(value(money)) + old(value(more)) and paid(other) == 0.0 BHRAM"),
    Rule { wider: NO_COUNT, ..rule("vault", "spend", "paid(to) == amount1 and value(money) + amount1 == old(value(money))") },
    Rule { wider: NO_COUNT, ..rule("vault", "spend", "other == to or paid(other) == 0.0 BHRAM") },
    // ---- clearing ----
    rule("clearing", "create", "value(nothing) == 0.0 BHRAM and paid(other) == 0.0 BHRAM"),
    rule("clearing", "owe_to", "paid(other) == 0.0 BHRAM and value(nothing) == 0.0 BHRAM"),
    rule("clearing", "owe_to", "debts[old(next)] == Debt(from: from, to: to, left: n) and next == old(next) + 1"),
    rule("clearing", "owe_to", "id2 == old(next) or debts[id2] == old(debts[id2])"),
    rule("clearing", "forgive", "paid(other) == 0.0 BHRAM and not has(debts, id)"),
    rule("clearing", "forgive", "id2 == id or debts[id2] == old(debts[id2])"),
    rule("clearing", "settle_debt", "paid(old(debts[id].to)) == old(value(money)) and (other == old(debts[id].to) or paid(other) == 0.0 BHRAM)"),
    rule("clearing", "settle_debt", "(has(debts, id) and debts[id].left + old(value(money)) == old(debts[id].left)) or (not has(debts, id) and old(value(money)) == old(debts[id].left))"),
    rule("clearing", "settle_debt", "id2 == id or debts[id2] == old(debts[id2])"),
    Rule { rounds: 8, wider: ANY_SUM, ..rule("clearing", "clear", "paid(other) == 0.0 BHRAM and value(nothing) == 0.0 BHRAM") },
    // Circles of two and three: each debt shrinks by one and the same sum,
    // to exactly nothing or not at all below it, and no other changes.
    Rule { rounds: 2, wider: ANY_SUM, ..rule("clearing", "clear", "id2 != circle[0] or (has(debts, id2) and debts[id2].left + sum == old(debts[id2].left)) or (not has(debts, id2) and sum == old(debts[id2].left))") },
    Rule { rounds: 2, wider: ANY_SUM, ..rule("clearing", "clear", "id2 != circle[1] or (has(debts, id2) and debts[id2].left + sum == old(debts[id2].left)) or (not has(debts, id2) and sum == old(debts[id2].left))") },
    Rule { rounds: 2, wider: ANY_SUM, ..rule("clearing", "clear", "id2 == circle[0] or id2 == circle[1] or debts[id2] == old(debts[id2])") },
    Rule { rounds: 3, wider: ANY_SUM, ..rule("clearing", "clear", "len(circle) < 3 or id2 != circle[2] or (has(debts, id2) and debts[id2].left + sum == old(debts[id2].left)) or (not has(debts, id2) and sum == old(debts[id2].left))") },
    // Whoever owes one of the debts signed.
    Rule { rounds: 3, wider: ANY_SUM, ..rule("clearing", "clear", "signed(old(debts[circle[0]].from)) and signed(old(debts[circle[1]].from)) and old(debts[circle[0]].to) == old(debts[circle[1]].from)") },
    // ---- lending: money ----
    rule("lending", "create", "value(cash) == old(value(cash)) and paid<BHRAM>(other) == 0.0 BHRAM and value(deposits) == amount<C>(0)"),
    rule("lending", "create", "units(supply(LoanShare)) == units(value(cash)) and paid<LoanShare>(to) + value(locked) == supply(LoanShare)"),
    rule("lending", "name_oracle", "value(cash) == old(value(cash)) and value(deposits) == old(value(deposits)) and oracle == old(oracle) and price == old(price)"),
    rule("lending", "start_oracle", "value(cash) == old(value(cash)) and value(deposits) == old(value(deposits)) and oracle == old(next) and price == old(price)"),
    rule("lending", "set_price", "value(cash) == old(value(cash)) and value(deposits) == old(value(deposits)) and debt == old(debt)"),
    rule("lending", "set_price", "wide(price) * 10 >= wide(old(price)) * 8 and wide(price) * 10 <= wide(old(price)) * 12"),
    rule("lending", "lend", "value(cash) == old(value(cash)) + old(value(money)) and paid<BHRAM>(other) == 0.0 BHRAM and value(deposits) == old(value(deposits))"),
    rule("lending", "lend", "supply(LoanShare) == old(supply(LoanShare)) + paid<LoanShare>(to) and parts == old(parts)"),
    rule("lending", "withdraw", "value(cash) + paid<BHRAM>(to) == old(value(cash)) and (other == to or paid<BHRAM>(other) == 0.0 BHRAM)"),
    rule("lending", "withdraw", "supply(LoanShare) + old(value(shares)) == old(supply(LoanShare)) and value(deposits) == old(value(deposits))"),
    rule("lending", "deposit", "value(deposits) == old(value(deposits)) + old(value(more)) and value(cash) == old(value(cash)) and paid<C>(other) == amount<C>(0)"),
    rule("lending", "deposit", "loans[who].deposit == old(loans[who].deposit) + old(value(more)) and loans[who].parts == old(loans[who].parts)"),
    rule("lending", "deposit", "old(has(loans, who)) or (loans[who].deposit == old(value(more)) and loans[who].parts == 0)"),
    rule("lending", "deposit", OTHERS),
    rule("lending", "deposit", OTHERS_SAME),
    rule("lending", "borrow", "value(cash) + n == old(value(cash)) and paid<BHRAM>(who) == n and (other == who or paid<BHRAM>(other) == 0.0 BHRAM)"),
    rule("lending", "borrow", "value(deposits) == old(value(deposits)) and loans[who].deposit == old(loans[who].deposit)"),
    rule("lending", "borrow", "parts - old(parts) == loans[who].parts - old(loans[who].parts)"),
    rule("lending", "borrow", "debt >= old(debt) + n"),
    rule("lending", "borrow", OTHERS),
    rule("lending", "borrow", OTHERS_SAME),
    rule("lending", "repay", "value(cash) + paid<BHRAM>(change) == old(value(cash)) + old(value(money)) and (other == change or paid<BHRAM>(other) == 0.0 BHRAM)"),
    rule("lending", "repay", "value(deposits) == old(value(deposits)) and loans[who].deposit == old(loans[who].deposit)"),
    rule("lending", "repay", "old(parts) - parts == old(loans[who].parts) - loans[who].parts"),
    rule("lending", "repay", OTHERS),
    rule("lending", "repay", OTHERS_SAME),
    rule("lending", "take_back", "value(deposits) + n == old(value(deposits)) and value(cash) == old(value(cash)) and (other == who or paid<C>(other) == amount<C>(0))"),
    rule("lending", "take_back", "not has(loans, who) or (loans[who].deposit + n == old(loans[who].deposit) and loans[who].parts == old(loans[who].parts))"),
    rule("lending", "take_back", "has(loans, who) or (old(loans[who].deposit) == n and old(loans[who].parts) == 0)"),
    rule("lending", "take_back", "parts == old(parts) and debt >= old(debt)"),
    rule("lending", "take_back", OTHERS),
    rule("lending", "take_back", OTHERS_SAME),
    rule("lending", "liquidate", "value(cash) + paid<BHRAM>(to) == old(value(cash)) + old(value(money)) and (other == to or paid<BHRAM>(other) == 0.0 BHRAM)"),
    rule("lending", "liquidate", "value(deposits) + paid<C>(to) == old(value(deposits)) and (other == to or paid<C>(other) == amount<C>(0))"),
    rule("lending", "liquidate", "not has(loans, who) or (loans[who].deposit + paid<C>(to) == old(loans[who].deposit) and loans[who].parts == 0)"),
    rule("lending", "liquidate", "has(loans, who) or paid<C>(to) == old(loans[who].deposit)"),
    rule("lending", "liquidate", "parts + old(loans[who].parts) == old(parts)"),
    rule("lending", "liquidate", OTHERS),
    rule("lending", "liquidate", OTHERS_SAME),
    // ---- lending: worth of a share, interest or not ----
    rule("lending", "lend", WORTH),
    rule("lending", "withdraw", WORTH),
    rule("lending", "borrow", WORTH),
    rule("lending", "repay", WORTH),
    // ---- pool: money ----
    rule("pool", "create", "value(a) == old(value(a)) and value(b) == old(value(b)) and paid<PoolShare>(to) + value(locked) == supply(PoolShare)"),
    rule("pool", "add", "value(a) + paid<A>(to) == old(value(a)) + old(value(da)) and value(b) + paid<B>(to) == old(value(b)) + old(value(db))"),
    rule("pool", "add", "supply(PoolShare) == old(supply(PoolShare)) + paid<PoolShare>(to)"),
    rule("pool", "leave", "value(a) + paid<A>(to) == old(value(a)) and value(b) + paid<B>(to) == old(value(b)) and supply(PoolShare) + old(value(shares)) == old(supply(PoolShare))"),
    rule("pool", "buy_b", "value(a) == old(value(a)) + old(value(x)) and value(b) + paid<B>(to) == old(value(b)) and supply(PoolShare) == old(supply(PoolShare))"),
    rule("pool", "buy_a", "value(b) == old(value(b)) + old(value(x)) and value(a) + paid<A>(to) == old(value(a)) and supply(PoolShare) == old(supply(PoolShare))"),
];
const NAMES: [&str; 4] = ["vault", "clearing", "lending", "pool"];

/// Promises the contracts state that are not proven for every call:
/// contract, action, words of it, why.
const OPEN: &[(&str, &str, &str, &str)] = &[
    ("pool", "add", "least", LIMIT),
    ("pool", "leave", "least_a", LIMIT),
    ("pool", "buy_a", "least", LIMIT),
    ("pool", "buy_b", "least", LIMIT),
    ("lending", "lend", "least", LIMIT),
    ("lending", "withdraw", "least", LIMIT),
    ("pool", "leave", "value(a) > ", "a product of unknown numbers; z3 gives up. By hand: `n` is at most the supply less the 1,000 locked shares, so a * n / all is below a"),
];
const LIMIT: &str = "a limit the caller sets: it can be missed, and then the call is refused";
/// What no question here asks.
const NOT_ASKED: &[&str] = &[
    "that a call succeeds, or that money can always leave",
    "vault: that `count_signed` counts right for more owners than are followed; `the_vault_counts_every_set_of_signers` runs it instead",
    "clearing: that each debt shrinks by the same sum in circles of more than three; economy.rs runs those",
    "clearing: that the first loop finds the smallest debt; a larger sum is refused, a smaller one is still fair",
    "lending: that the deposits and parts of ALL loans add up to the totals. Proven is each step: the total changes as the one loan does, and no other loan changes. The sum over all steps is an argument by hand; economy.rs counts it in runs",
    "lending: that `liquidate` keeps the worth of a share; a loan that is not covered costs the lenders, as the file says",
    "lending: that the price is true",
];
/// Cash and debts for each share are no less than before.
const WORTH: &str = "(wide(units(value(cash))) + wide(units(debt))) * wide(units(old(supply(LoanShare)))) >= (wide(units(old(value(cash)))) + wide(units(old(debt)))) * wide(units(supply(LoanShare)))";

/// The rule is written into the one action, and `other` and `id2` become
/// parameters where they are used.
fn copy(r: &Rule) -> String {
    let source = TEMPLATES.iter().find(|t| t.0 == r.of).unwrap().1;
    let source = &source[..source.find("\ntest \"").unwrap()];
    let head = match r.action {
        "create" => "\n  create(".to_string(),
        a => format!("\n  action {a}("),
    };
    let from = source.find(&head).expect("the action") + 1;
    let to = source[from..].find("\n  }\n").unwrap() + from + 4;
    let mut a = source[from..to].to_string();
    for (x, y) in r.wider {
        assert_eq!(a.matches(x).count(), 1, "{}.{}: {x}", r.of, r.action);
        a = a.replacen(x, y, 1);
    }
    for (name, ty) in [("other", "Key"), ("id2", "Int")] {
        if r.says.contains(name) {
            let open = a.find('(').unwrap() + 1;
            let comma = if a[open..].starts_with(')') { "" } else { ", " };
            a.insert_str(open, &format!("{name}: {ty}{comma}"));
        }
    }
    // The promise stands after the parameters and before the body.
    let close = a.find(')').unwrap() + 1;
    a.insert_str(close, &format!("\n    ensures {}\n   ", r.says));
    format!("{}{a}{}", &source[..from], &source[to..])
}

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
    assert!(!first.contains("error"), "{first}\n{q}");
    Ok(first)
}
fn proven(r: &Rule) -> Verdict {
    let source = copy(r);
    let c = compile(&source).unwrap_or_else(|e| panic!("{}\n{source}", e.show(&source)));
    let all: Vec<_> = c
        .questions(r.rounds)
        .into_iter()
        .filter(|q| q.action == r.action)
        .collect();
    // The first promise is the rule; there is at least one way to its end.
    let first = all.first().expect("a way to the end").promise.clone();
    let ours: Vec<_> = all.into_iter().filter(|q| q.promise == first).collect();
    judge(&ours, |q| z3(q, 20)).unwrap().remove(0).2
}

fn need_z3() {
    let there = Command::new("z3").arg("--version").output();
    assert!(
        there.is_ok_and(|o| o.status.success()),
        "NOT CHECKED: the solver z3 is not installed here, so no promise was proven"
    );
}

#[test]
#[ignore = "needs z3"]
fn money_goes_only_where_the_rules_say() {
    need_z3();
    let mut bad = vec![];
    let mut limited = vec![];
    for r in RULES {
        match proven(r) {
            Verdict::Proven { bounded: false } => {}
            Verdict::Proven { bounded: true } => {
                limited.push(format!("{}.{} up to {} rounds: {}", r.of, r.action, r.rounds, r.says));
            }
            v => bad.push(format!("{}.{}: {}: {v:?}", r.of, r.action, r.says)),
        }
    }
    println!("{} rules proven, of these only for short lists:", RULES.len() - bad.len());
    limited.iter().for_each(|l| println!("  {l}"));
    println!("Not asked:");
    NOT_ASKED.iter().for_each(|l| println!("  {l}"));
    assert!(bad.is_empty(), "{bad:#?}");
    // Every action of the four has at least one rule.
    for name in NAMES {
        let c = compile(TEMPLATES.iter().find(|t| t.0 == name).unwrap().1).unwrap();
        for a in std::iter::once("create").chain(c.package.actions.iter().map(|a| a.name.as_str())) {
            assert!(RULES.iter().any(|r| (r.of, r.action) == (name, a)), "{name}.{a} has no rule");
        }
    }
}

/// The promises the contracts state themselves.
#[test]
#[ignore = "needs z3"]
fn what_is_stated_is_proven_or_listed_as_open() {
    need_z3();
    let mut met = BTreeSet::new();
    for name in NAMES {
        let c = compile(TEMPLATES.iter().find(|t| t.0 == name).unwrap().1).unwrap();
        for (action, promise, v) in judge(&c.questions(3), |q| z3(q, 5)).unwrap() {
            let open = OPEN.iter().position(|o| {
                (o.0, o.1) == (name, action.as_str()) && promise.contains(o.2)
            });
            match (v, open) {
                (Verdict::Proven { .. }, None) => {}
                (Verdict::Proven { .. }, Some(_)) => {
                    panic!("{name}.{action}: {promise}: proven now, take it off the list")
                }
                (v, None) => panic!("{name}.{action}: {promise}: {v:?}, and not on the list"),
                (v, Some(i)) => {
                    println!("open: {name}.{action}: {promise}: {v:?}: {}", OPEN[i].3);
                    met.insert(i);
                }
            }
        }
    }
    assert_eq!(met.len(), OPEN.len(), "the list names something that is not there");
}

/// "Proven" would mean nothing if no call could reach the end.
#[test]
#[ignore = "needs z3"]
fn the_rules_speak_of_calls_that_happen() {
    need_z3();
    let mut seen = BTreeSet::new();
    for r in RULES {
        if !seen.insert((r.of, r.action, r.rounds, r.wider.len())) {
            continue;
        }
        let never = Rule { says: "1 == 2", rounds: r.rounds, wider: r.wider, ..rule(r.of, r.action, "") };
        assert_eq!(proven(&never), Verdict::Broken, "{}.{}", r.of, r.action);
    }
}

type Fault = (&'static str, &'static str, &'static [(&'static str, &'static str)]);
const FAULTS: &[Fault] = &[
    ("vault", "spend", &[NO_COUNT[0], ("pay(take(money, amount1), to);", "pay(take(money, amount1), owners[0]);")]),
    ("vault", "deposit", &[("put(money, more);", "pay(more, owners[0]);")]),
    ("clearing", "settle_debt", &[("pay(money, d.to);", "pay(money, d.from);")]),
    ("clearing", "settle_debt", &[("d.left -= value(money);", "d.left -= 0.000001 BHRAM;")]),
    ("clearing", "clear", &[ANY_SUM[0], ANY_SUM[1], ANY_SUM[2], ("e.left -= n;", "if e.left > 5.0 BHRAM { e.left -= n; }")]),
    ("clearing", "clear", &[ANY_SUM[0], ANY_SUM[1], ANY_SUM[2], ("for id in circle {", "remove(debts, next);\n    for id in circle {")]),
    ("lending", "lend", &[("pay(mint(right, n), to);", "pay(mint(right, n + 1.0 LoanShare), to);")]),
    ("lending", "withdraw", &[("mul_div_down(value(cash) + debt", "mul_div_up(value(cash) + debt")]),
    ("lending", "deposit", &[("p.deposit += value(more);", "p.deposit += value(more) + value(more);")]),
    ("lending", "borrow", &[("parts += new;\n    loans[who].parts += new;", "parts += new;\n    loans[who].parts += new - 1;")]),
    ("lending", "borrow", &[("mul_div_up(parts, n, debt)", "mul_div_down(parts, n, debt)")]),
    ("lending", "repay", &[("mul_div_down(parts, value(money), debt)", "mul_div_up(parts, value(money), debt)")]),
    ("lending", "repay", &[("pay(money, change);", "pay(money, who);")]),
    ("lending", "take_back", &[("p.deposit -= n;", "p.deposit -= n - amount<C>(1);")]),
    ("lending", "liquidate", &[("p.deposit -= gets;", "p.deposit = amount<C>(0);")]),
    ("lending", "liquidate", &[("pay(take(deposits, gets), to);", "pay(take(deposits, gets), who);")]),
    ("pool", "add", &[("pay(da, to);", "put(a, da);"), ("pay(db, to);", "burn(db);")]),
    ("pool", "buy_b", &[("pay(take(b, out), to);", "burn(take(b, out));")]),
];

/// And it would mean little if faults were not found: each of these is
/// put into the contract, and a rule of that action must break.
#[test]
#[ignore = "needs z3"]
fn faults_put_in_on_purpose_break_a_rule() {
    need_z3();
    for (of, action, wider) in FAULTS {
        let found = RULES
            .iter()
            .filter(|r| (r.of, r.action) == (*of, *action))
            .any(|r| proven(&Rule { wider, says: r.says, rounds: r.rounds, ..rule(of, action, "") }) == Verdict::Broken);
        assert!(found, "{of}.{action}: nobody noticed {:?}", wider.last());
    }
}

/// The one thing about the vault that no proof here covers: every set of
/// signers of up to seven owners, and many of sixteen.
#[test]
fn the_vault_counts_every_set_of_signers() {
    let c = compile(TEMPLATES.iter().find(|t| t.0 == "vault").unwrap().1).unwrap();
    let p = &c.package;
    let spend = p.action("spend").unwrap();
    let who = |n: usize| [n as u8 + 1; 32];
    let check = |owners: usize, needed: usize, set: u32| {
        let inst = Instance {
            terms: vec![
                Value::List((0..owners).map(|n| Value::Key(who(n))).collect()),
                Value::Int(needed as u64),
            ],
            state: vec![],
            holds: vec![100],
        };
        // Strangers sign too, and one owner twice.
        let mut signers: Vec<_> = (0..owners).filter(|n| set >> n & 1 == 1).map(who).collect();
        signers.extend(signers.first().copied());
        signers.push([99; 32]);
        let env = Env { now_ms: 1, id: [0; 32], signers: &signers, supply: &[0], storage: &NoStorage };
        let args = vec![Value::Amount(1), Value::Key([50; 32])];
        let ok = run(p, Entry::Action(spend, &inst), args, &env).is_ok();
        assert_eq!(ok, set.count_ones() as usize >= needed, "{owners} {needed} {set:b}");
    };
    for owners in 1..=7 {
        for needed in 1..=owners {
            (0..1 << owners).for_each(|set| check(owners, needed, set));
        }
    }
    let mut r = gen::Rng(16);
    for _ in 0..3_000 {
        check(16, 1 + r.below(16) as usize, r.below(1 << 16) as u32);
    }
}
