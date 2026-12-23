//! Attacks on the language, from docs/reviews/ATTACK-LANG.md. All of them
//! succeeded on lang c165814.
mod common;
use bhram_core::*;
use bhram_ledger::module::{Cx, Module, ModuleId, Quote, Store, View};
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_ledger::Error;
use bhram_programs::*;
use bhram_vm::verify::measure;
use bhram_vm::{fees, run, verify, Asset, Block, Entry, Env, Field, Func, Instance, Instr, NoStorage};
use bhram_vm::{Op, Package, StructDef, Type, Value};
use common::*;
use std::result::Result;
use std::time::Instant;

const DAY: u64 = 86_400_000;

fn entry(name: &str) -> String {
    let s = example(name);
    s[..s.find("\ntest \"").unwrap()].to_string()
}
fn fails(source: &str) -> Vec<String> {
    let c = compile(source).unwrap_or_else(|e| panic!("{}", e.show(source)));
    let bad = |r: bhram_lang::scenario::Report| r.failed.map(|f| f.1);
    c.test().into_iter().filter_map(bad).collect()
}

// L1
#[test]
fn a_promise_without_its_check_is_refused() {
    let mut p = compile(
        "language 1;
contract Vault { terms { owner: Key } holds { money: Coin<BHRAM> }
 create(owner: Key, money: Coin<BHRAM>) { keep; }
 action spend(to: Key) { pay(money, to); close; } }",
    )
    .unwrap()
    .package;
    p.claims = vec!["spend: signed(owner) and paid(owner) == old(value(money))".into()];
    // The network runs the code whatever is written beside it; who shows a
    // promise to a person reads it back from the code first.
    assert!(bhram_lang::promises(&p).is_err(), "a false promise is shown");
    let honest = compile(&example("escrow")).unwrap().package;
    let shown = bhram_lang::promises(&honest).unwrap();
    assert!(shown.contains(&"release: paid(seller) == old(value(pot))".into()));
    let (who, needs) = bhram_lang::conditions(&honest).swap_remove(1);
    assert_eq!((who.as_str(), needs), ("release", vec!["signed(buyer) or signed(judge)".into()]));
}

// L1, every way to cheat found while it was written
#[test]
fn code_that_only_looks_like_its_promise_is_found_out() {
    let source = "language 1;
contract Vault { terms { owner: Key } holds { money: Coin<BHRAM> }
 create(owner: Key, money: Coin<BHRAM>) { keep; }
 action spend(n: Amount<BHRAM>, to: Key)
  ensures paid(to) == n
  ensures value(money) == old(value(money)) - n
 { pay(take(money, n), to); keep; } }";
    let good = compile(source).unwrap().package;
    let bad = |what: &str, change: &dyn Fn(&mut Package)| {
        let mut p = good.clone();
        change(&mut p);
        measure(&mut p);
        verify(&p).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(bhram_lang::promises(&p).is_err(), "{what}");
    };
    let op = |op, regs: Vec<u16>| Instr::Op { op, imm: 0, regs };
    // Registers: 0 owner, 1 money, 2 n, 3 to, then the old value.
    let old = good.actions[0].body[0].clone();
    assert!(matches!(&old, Instr::Op { op: Op::ValueOf, regs, .. } if regs[1] == 1));
    let Instr::Op { regs, .. } = &old else { unreachable!() };
    let kept = regs[0];
    bad("the receiver is replaced", &|p| p.actions[0].body.insert(1, op(Op::Copy, vec![3, 0])));
    bad("the sum is replaced", &|p| p.actions[0].body.insert(1, op(Op::ValueOf, vec![2, 1])));
    bad("the old value is taken late", &|p| {
        let b = &mut p.actions[0].body;
        let first = b.remove(0);
        let at = b.iter().position(|x| matches!(x, Instr::Op { op: Op::Pay, .. })).unwrap();
        b.insert(at + 1, first);
    });
    bad("the old value is written again", &|p| {
        let b = &mut p.actions[0].body;
        let at = b.iter().position(|x| matches!(x, Instr::Op { op: Op::Pay, .. })).unwrap();
        b.insert(at + 1, op(Op::ValueOf, vec![kept, 1]));
    });
    bad("a way out without a check", &|p| {
        let f = &mut p.actions[0];
        let t = 4 + f.locals.len() as u16;
        f.locals.push(Type::Bool);
        f.body.insert(1, op(Op::Signed, vec![t, 0]));
        let way = Instr::If { cond: t, yes: vec![op(Op::Keep, vec![])], no: vec![] };
        f.body.insert(2, way);
    });
    bad("another message", &|p| p.messages[0] = "paid(to) >= n".into());
    bad("another name for a field", &|p| p.terms[0].name = "value".into());
    bad("names swapped", &|p| {
        p.actions[0].params[0].name = "m".into();
    });
}

// L2
#[test]
fn a_promise_is_shown_whole_or_visibly_cut() {
    let pad = " and paid(customer) >= 0.0 BHRAM".repeat(3);
    let source = format!(
        "language 1;
contract Keeper {{
  terms {{ customer: Key }}
  holds {{ pot: Coin<BHRAM> }}
  create(customer: Key, pot: Coin<BHRAM>) {{ keep; }}
  action pay_out(to: Key)
    ensures paid(customer) == old(value(pot)){pad} and old(value(pot)) >= 0.0 BHRAM and true and true and (true) or to != customer
  {{ pay(pot, to); close; }}
}}"
    );
    let e = compile(&source).err().expect("refused");
    assert!(e.message.contains("too long to be shown whole"), "{e}");
}

// L3
#[test]
fn no_asset_can_call_itself_bhram() {
    let source = "language 1;
contract Points { asset BHRAX { decimals 6, cap 1_000_000.0 } holds { right: MintRight<BHRAX> }
 create() { keep; }
 action issue(n: Amount<BHRAX>, to: Key) { pay(mint(right, n), to); keep; } }";
    let mut p = compile(source).unwrap().package;
    for a in &mut p.assets {
        if let Asset::Own { symbol, .. } = a {
            *symbol = "BHRAM".into();
        }
    }
    measure(&mut p);
    assert!(verify(&p).is_err());
}

// L4
#[test]
fn a_contract_with_entries_can_end_and_anybody_can_clear_up() {
    let source = r#"language 1;
contract Pot {
  terms { owner: Key }
  map gave: Key => Amount<BHRAM>;
  holds { pot: Coin<BHRAM> }
  create(owner: Key) { pot = zero<BHRAM>(); keep; }
  action give(from: Key, money: Coin<BHRAM>) { gave[from] = value(money); put(pot, money); keep; }
  action finish() needs signed(owner) { pay(pot, owner); close; }
}
test "end" {
  create(key("owner"));
  call give(key("ana"), 5.0 BHRAM);
  call finish() by key("owner");
  expect close;
}"#;
    assert_eq!(fails(source), Vec::<String>::new());
    let mut w = World::new(DAY);
    let (ana, eve, ben) = (key(3, 0), key(3, 1), key(3, 2));
    for who in [&ana, &eve, &ben] {
        w.c.fund(who, 1);
    }
    let p = w.publish(&ana, source);
    let id = w.start(&[&ana], M, create(&p, vec![], &[], vec![k(&ana)]));
    let give = |who| call(&p, id, "give", &[], vec![k(who), coin(M)]);
    w.run(&[&ana], plan(2 * M, vec![give(&ana)]));
    // Eve adds one, so that Ana's end would once have been refused.
    w.run(&[&eve], plan(2 * M, vec![give(&eve)]));
    let left = entries(w.store(), &id);
    let places: Vec<Hash32> = left.iter().map(|e| entry_key(&id, e.map, &e.key)).collect();
    let clear = |entries: Vec<Hash32>| plan(0, vec![Step::Clear { instance: id, entries }]);
    w.refused(&[&ben], clear(places.clone()), "has not ended");

    let had = w.c.balance(&ana);
    w.run(&[&ana], plan(0, vec![call(&p, id, "finish", &[&ana], vec![])]));
    assert!(w.c.balance(&ana) > had + 2 * M - 100_000);
    let c = contract(w.store(), &id).unwrap();
    assert_eq!((c.mode, c.entries, w.bucket()), (MODE_ENDED, 2, c.deposit + left[0].deposit + left[1].deposit));
    let again = plan(0, vec![call(&p, id, "finish", &[&ana], vec![])]);
    w.refused(&[&ana], again, "has ended");

    // A stranger clears up; the money goes to who paid it.
    w.refused(&[&ben], clear(vec![places[0], places[0]]), "UnknownRecord");
    w.refused(&[&ben], clear(vec![id]), "UnknownRecord");
    w.refused(&[&ben], clear(vec![]), "nothing to do");
    let (a, e) = (w.c.balance(&ana), w.c.balance(&eve));
    w.run(&[&ben], clear(vec![places[0]]));
    w.run(&[&ben], clear(vec![places[1]]));
    assert!(contract(w.store(), &id).is_none());
    assert_eq!(w.bucket(), 0);
    assert_eq!(w.c.balance(&ana), a + left[0].deposit + c.deposit);
    assert_eq!(w.c.balance(&eve), e + left[1].deposit);
}

// L5
#[test]
fn an_invariant_is_not_about_one_call() {
    for (promise, more) in [
        ("before(end)", ""),
        ("signed(owner)", ""),
        ("n == 0 or units(paid(owner)) == n", ""),
        ("open(end)", "fn open(t: Time) -> Bool uses time { return before(t); }"),
    ] {
        let e = compile(&format!(
            "language 1;
contract Timed {{ terms {{ owner: Key, end: Time }} state {{ n: Int }} holds {{ pot: Coin<BHRAM> }}
 invariant {promise};
 {more}
 create(owner: Key, end: Time, pot: Coin<BHRAM>) {{ n = 0; keep; }}
 action touch() {{ n += 1; keep; }} }}"
        ))
        .err()
        .expect(promise);
        assert!(e.message.contains("not about one call"), "{promise}: {e}");
    }
}

// L6
#[test]
fn a_host_who_sees_a_guess_cannot_leave() {
    let source = entry("flip")
        + r#"
test "the guess waits, the host leaves" {
  create(key("host"), sha3("0123456789abcdef1"), 1.0 BHRAM);
  fails call cancel() by key("host");
}"#;
    assert_eq!(fails(&source), Vec::<String>::new());
}

// L7
#[test]
fn every_price_can_fall_and_rise() {
    let source = entry("lending")
        + r#"
test "from 4 down and up" {
  fails create(key("feed"), key("keeper"), 0, 1_000_000, 4, now() + 9 days, 1_000.0 BHRAM, key("lender")) by key("feed");
  create(key("feed"), key("keeper"), 0, 1_000_000, 1_000_000, now() + 9 days, 1_000.0 BHRAM, key("lender")) by key("feed");
  wait 1 minutes;
  call set_price(800_000) by key("feed");
  wait 1 minutes;
  call set_price(960_000) by key("feed");
}"#;
    assert_eq!(fails(&source), Vec::<String>::new());
}

// L8
#[test]
fn what_stays_for_ever_is_paid_for() {
    let mut w = World::new(DAY);
    let ana = key(3, 0);
    w.c.fund(&ana, 5);
    let p = w.publish(
        &ana,
        "language 1;
contract Rain { asset D { decimals 0, cap 1_000_000_000 } holds { right: MintRight<D> }
 create() { keep; }
 action rain(to: Key) { for i in 0..64 { pay(mint(right, 1 D), to); } keep; } }",
    );
    let id = w.start(&[&ana], M, create(&p, vec![], &[], vec![]));
    let victim = key(3, 1);
    let step = call(&p, id, "rain", &[], vec![k(&victim)]);
    let mut p = plan(0, vec![step; 8]);
    let mut show = p.clone();
    show.fee = Some(100_000);
    let tried = w.run_tx(&[&ana], show);
    let fee = preview(&w.c.ledger, &tried, &[ana.commit()], w.c.ledger.time_ms())
        .unwrap()
        .price
        .fee;
    p.fee = Some(fee - 1);
    assert!(w.c.ledger.check_tx(&w.run_tx(&[&ana], p.clone())).is_err());
    p.fee = Some(fee);
    w.run(&[&ana], p);
    let notes = notes_of(w.store(), &victim.commit()).len() as u64;
    assert_eq!(notes, 512);
    // The ledger's price of a byte, for all but the few in every price.
    let bytes = (notes - FREE_NOTES) * 105;
    assert!(fee >= bytes * bhram_core::params::STATE_BYTE_MICRO, "{fee}");
}

// L9
#[test]
fn refused_work_does_not_push_out_honest_calls() {
    let mut w = World::new(DAY);
    let (eve, ana) = (key(3, 0), key(3, 1));
    w.c.fund(&eve, 2);
    w.c.fund(&ana, 2);
    let busy = "language 1;
contract Busy { state { n: Int } holds { c: Coin<BHRAM> }
  create(c: Coin<BHRAM>) { n = 0; keep; }
  action spin() { for i in 0..600 { for j in 0..50 { n = rem(n * 31 + i + j, 1_000_003); } } keep; }
}";
    let b = w.publish(&eve, busy);
    let id = w.start(&[&eve], 2 * M, create(&b, vec![], &[], vec![coin(M)]));
    let mut bad = plan(0, vec![call(&b, id, "spin", &[], vec![]); 3]);
    // Refused at the very end, after all the work; the same note each time.
    bad.guarantees = Some(vec![]);
    let mut txs = vec![];
    for i in 0..10 {
        bad.ahead = 60_000 + i;
        txs.push(w.run_tx(&[&eve], bad.clone()));
    }
    let honest = w.publish_tx(&ana, &compile(&example("escrow")).unwrap().bytes);
    txs.push(honest.clone());
    let inside = |txs: &[Tx]| {
        let (block, refused) = w.c.build(MIN_BLOCK_MS, txs);
        println!("{} refused: {:?}", refused.len(), refused.first().map(|r| r.1.to_string()));
        block.is_some_and(|b| b.txs.iter().any(|t| t.hash() == honest.hash()))
    };
    assert!(inside(&[honest.clone()]), "alone it goes in");
    assert!(
        inside(&txs),
        "ten free refusals shut every module out of the block"
    );
}

// L10
#[test]
fn loading_a_contract_costs_what_it_says() {
    let f = |name: &str, locals, body| Func {
        name: name.into(),
        effects: 0,
        params: vec![],
        results: vec![],
        locals,
        body,
        cost: 0,
    };
    let o = |op, regs: Vec<u16>| Instr::Op { op, imm: 0, regs };
    let list = Type::List(Box::new(Type::Bool), 1_020);
    let state: Vec<Field> = (0..11)
        .map(|i| Field {
            name: format!("f{i}"),
            ty: list.clone(),
        })
        .collect();
    let mut start: Block = vec![Instr::Const {
        d: 0,
        raw: [&1_020u32.to_le_bytes()[..], &[1; 1_020]].concat(),
    }];
    start.extend((1..11).map(|i| o(Op::Copy, vec![i, 0])));
    start.push(o(Op::Keep, vec![]));
    // The second case: a call with 1000 registers of a deep type.
    let deep = (0..8).fold(Type::Bool, |t, _| Type::List(Box::new(t), 1));
    let int = |d, n: u64| Instr::Const {
        d,
        raw: n.to_le_bytes().to_vec(),
    };
    let calls = vec![
        int(11, 1_000),
        Instr::Loop {
            i: 12,
            count: 11,
            max: 1_000,
            body: vec![o(Op::Call, vec![])],
        },
        o(Op::Keep, vec![]),
    ];
    let base = |state: Vec<Field>, create, actions, funcs| Package {
        name: "Heavy".into(),
        enums: vec![],
        structs: vec![],
        assets: vec![Asset::Native],
        terms: vec![],
        state,
        maps: vec![],
        holds: vec![],
        upgrade: None,
        messages: vec![],
        claims: vec![],
        funcs,
        create,
        actions,
    };
    let mut a = base(
        state,
        f("create", vec![], start),
        vec![f("poke", vec![], vec![o(Op::Keep, vec![])])],
        vec![],
    );
    let shift = |b: Block| -> Block {
        // No fixed registers in the second package.
        b.into_iter()
            .map(|i| match i {
                Instr::Const { d, raw } => Instr::Const { d: d - 11, raw },
                Instr::Loop { i, count, max, body } => Instr::Loop {
                    i: i - 11,
                    count: count - 11,
                    max,
                    body,
                },
                x => x,
            })
            .collect()
    };
    let mut b = base(
        vec![],
        f("create", vec![], vec![o(Op::Keep, vec![])]),
        vec![f("poke", vec![Type::Int, Type::Int], shift(calls))],
        vec![f("wide", vec![deep; 1_000], vec![o(Op::Return, vec![])])],
    );
    // Values without any bytes are gone.
    let mut free = b.clone();
    free.structs = vec![StructDef {
        name: "E".into(),
        fields: vec![],
    }];
    assert!(verify(&free).unwrap_err().to_string().contains("needs a field"));
    let env = Env {
        now_ms: 1,
        id: [0; 32],
        signers: &[],
        supply: &[0],
        storage: &NoStorage,
    };
    // This machine's speed: plain sums, whose price is measured in
    // `bhram-lang/tests/cost.rs`. Taken again before each try, so that
    // other work on the computer slows both.
    let sums = compile(
        "language 1;
contract Sums { state { n: Int } create() { n = 0; keep; }
 action go() { var a = 1; for i in 0..1000 { a = a + i; a = a + i; a = a + i; a = a + i; } n = a; keep; } }",
    )
    .unwrap()
    .package;
    let zero = Instance {
        terms: vec![],
        state: vec![Value::Int(0)],
        holds: vec![],
    };
    for (name, p) in [("many small values", &mut a), ("deep registers", &mut b)] {
        measure(p);
        verify(p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let bytes = p.to_bytes();
        let first = run(p, Entry::Create, vec![], &env).unwrap().instance.unwrap();
        let kept = encode_args(&first.state);
        let cost = fees::call_cost(p, &p.actions[0])
            + fees::step_cost(bytes.len() as u64, fees::load_cost(p), 0);
        let mut ratio = f64::MAX;
        for _ in 0..30 {
            let t = Instant::now();
            let out = run(&sums, Entry::Action(0, &zero), vec![], &env).unwrap();
            let plain = t.elapsed().as_nanos() as f64 / out.cost as f64;
            let t = Instant::now();
            let p = Package::from_bytes(&bytes).unwrap();
            let inst = Instance {
                terms: vec![],
                state: p.decode_values(&p.state, &kept).unwrap(),
                holds: vec![],
            };
            let out = run(&p, Entry::Action(0, &inst), vec![], &env).unwrap();
            let _ = encode_args(&out.instance.unwrap().state);
            ratio = ratio.min(t.elapsed().as_nanos() as f64 / cost as f64 / plain);
        }
        println!("{name}: a unit takes {ratio:.1} times as long as one of plain sums");
        if !cfg!(debug_assertions) {
            // It was about forty times when loading was not priced.
            assert!(ratio < 6.0, "{name}: {ratio:.1}");
        }
    }
}

/// The programs as they would be if the owner says that refused runs pay.
struct Paying;
impl Module for Paying {
    fn id(&self) -> ModuleId {
        Programs.id()
    }
    fn version(&self) -> u16 {
        3
    }
    fn kinds(&self) -> &[u8] {
        Programs.kinds()
    }
    fn refused_pays(&self, kind: u8) -> bool {
        kind != UPGRADE
    }
    fn refused(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<(), Error> {
        Programs.refused(cx, tx, kind, body)
    }
    fn quote(&self, v: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<Quote, Error> {
        Programs.quote(v, tx, kind, body)
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<(), Error> {
        Programs.apply(cx, tx, kind, body)
    }
    fn held(&self, store: &Store) -> Result<u128, Error> {
        Programs.held(store)
    }
}

// L9, the full cure, not switched on: `REFUSED_RUNS_PAY`
#[test]
fn a_refused_run_can_pay_its_fee_and_do_nothing_else() {
    let mut w = World::with(DAY, std::sync::Arc::new(Paying));
    let (eve, ana) = (key(3, 0), key(3, 1));
    w.c.fund(&eve, 3);
    w.c.fund(&ana, 2);
    let half = "language 1;
contract Half { state { n: Int } holds { pot: Coin<BHRAM> }
 create(pot: Coin<BHRAM>) { n = 0; keep; }
 action take_all(to: Key) { n += 1; pay(take(pot, value(pot)), to); keep; }
 action no() { for i in 0..1000 { n = rem(n * 31 + i, 1_003); } stop \"no\"; } }";
    let p = w.publish(&eve, half);
    let id = w.start(&[&eve], 2 * M, create(&p, vec![], &[], vec![coin(M)]));
    let steps = vec![
        call(&p, id, "take_all", &[], vec![k(&eve)]),
        call(&p, id, "no", &[], vec![]),
    ];
    let mut bad = plan(5, steps);
    bad.fee = Some(50_000);
    let before = (w.c.balance(&eve), w.bucket(), contract(w.store(), &id));
    let tx = w.run_tx(&[&eve], bad.clone());
    w.go(tx.clone());
    // Only the fee is gone, and the same transaction cannot come again.
    let after = (w.c.balance(&eve), w.bucket(), contract(w.store(), &id));
    assert_eq!(after, (before.0 - 50_000, before.1, before.2));
    assert!(w.c.ledger.check_tx(&tx).is_err());

    // What is seen at once is refused as before, for nothing.
    bad.ahead = 0;
    w.refused(&[&eve], bad.clone(), "Expired");
    w.refused_tx(&w.publish_tx(&ana, &p.bytes), "already published");

    // Many copies on one note: one pays, the rest cost no work, and an
    // honest call goes in.
    let mut txs = vec![];
    for i in 0..12 {
        bad.ahead = 60_000 + i;
        txs.push(w.run_tx(&[&eve], bad.clone()));
    }
    let honest = w.publish_tx(&ana, &compile(&example("escrow")).unwrap().bytes);
    txs.push(honest.clone());
    let had = w.c.balance(&eve);
    let (block, _) = w.c.build(MIN_BLOCK_MS, &txs);
    let block = block.expect("a block");
    assert_eq!(block.txs.len(), 2);
    assert!(block.txs.iter().any(|t| t.hash() == honest.hash()));
    w.c.block(MIN_BLOCK_MS, &block.txs);
    assert_eq!(w.c.balance(&eve), had - 50_000);
}

// L11
#[test]
fn a_contract_that_can_owe_more_than_64_payments_is_refused() {
    let source = "language 1;
contract Share { state { members: List<Key, 100> } holds { pot: Coin<BHRAM> }
 create(pot: Coin<BHRAM>) { members = []; keep; }
 action join(k: Key) { push(members, k); keep; }
 action divide() { let each = div_down(value(pot), len(members));
  for m in members { pay(take(pot, each), m); } burn(pot); close; } }";
    assert!(compile(source).is_err(), "with 65 members the pot is stuck");
}
