//! Is the cost honest? Every instruction runs at its largest, thousands
//! of times, and its time is divided by its price. Run in release:
//! `cargo test --release -p bhram-lang --test cost -- --nocapture`.
use bhram_core::Encode;
use bhram_vm::verify::{measure, verify};
use bhram_vm::*;
use std::time::Instant;

fn i(op: Op, imm: u16, regs: &[u16]) -> Instr {
    Instr::Op {
        op,
        imm,
        regs: regs.to_vec(),
    }
}
fn lit(d: u16, v: Value) -> Instr {
    Instr::Const {
        d,
        raw: v.to_bytes(),
    }
}
fn field(name: &str, ty: Type) -> Field {
    Field {
        name: name.into(),
        ty,
    }
}
struct One;
impl Storage for One {
    fn get(&self, _: u8, _: &[u8]) -> Option<Vec<u8>> {
        let mut o = vec![];
        1_016u32.encode(&mut o);
        o.resize(1_020, 7);
        Some(o)
    }
}

/// Registers 0.. : Int a, Int b, Int c, Wide x, Wide y, Bool, Key, Hash,
/// big list, big list 2, bytes, Int out, Amount, struct, map bytes, coins.
fn package(ops: Vec<Instr>, repeat: usize) -> Package {
    let big = Type::List(Box::new(Type::Int), 1_000);
    let types = vec![
        Type::Int,
        Type::Int,
        Type::Int,
        Type::Wide,
        Type::Wide,
        Type::Bool,
        Type::Key,
        Type::Hash,
        big.clone(),
        big.clone(),
        Type::Bytes(1_024),
        Type::Int,
        Type::Amount(0),
        Type::Struct(0),
        Type::Bytes(1_016),
        Type::Int,
        Type::Int,
    ];
    let k = |n: u16| 2 + n;
    let mut body = vec![
        lit(k(0), Value::Int(u64::MAX / 3)),
        lit(k(1), Value::Int(3)),
        lit(k(2), Value::Int(u64::MAX - 5)),
        lit(k(3), Value::Wide(u128::MAX / 7)),
        lit(k(4), Value::Wide(u128::from(u64::MAX) * 3 + 1)),
        lit(k(5), Value::Bool(true)),
        lit(k(6), Value::Key([9; 32])),
        lit(k(7), Value::Hash([9; 32])),
        lit(k(8), Value::List(vec![])),
        lit(k(10), Value::Bytes(vec![1; 1_020])),
        lit(k(15), Value::Int(1_000)),
        lit(k(1), Value::Int(1)),
        Instr::Loop {
            i: k(16),
            count: k(15),
            max: 1_000,
            body: vec![i(Op::Push, 0, &[k(8), k(0)])],
        },
        lit(k(1), Value::Int(3)),
        i(Op::Copy, 0, &[k(9), k(8)]),
        i(Op::Pack, 0, &[k(13), k(0), k(9)]),
        i(Op::MapGet, 0, &[k(14), k(0)]),
        i(Op::ValueOf, 0, &[k(12), 0]),
    ];
    let mut inner = vec![];
    for _ in 0..repeat {
        inner.extend(ops.iter().cloned());
    }
    body.push(lit(k(15), Value::Int(16)));
    body.push(Instr::Loop {
        i: k(16),
        count: k(15),
        max: 16,
        body: inner,
    });
    body.push(i(Op::Keep, 0, &[]));
    let f = |name: &str, params, locals, body| Func {
        name: name.into(),
        effects: 0,
        params,
        results: vec![],
        locals,
        body,
        cost: 0,
    };
    let coin = Type::Coin(0);
    let many = f(
        "many",
        vec![field("a", Type::Int)],
        vec![Type::Int; 900],
        vec![i(Op::Return, 0, &[])],
    );
    let mut p = Package {
        name: "Cost".into(),
        enums: vec![],
        structs: vec![StructDef {
            name: "S".into(),
            fields: vec![field("n", Type::Int), field("l", big)],
        }],
        assets: vec![Asset::Native],
        terms: vec![],
        state: vec![],
        maps: vec![MapDef {
            name: "m".into(),
            key: Type::Int,
            value: Type::Bytes(1_016),
        }],
        holds: vec![field("pot", coin.clone())],
        upgrade: None,
        messages: vec!["x".into()],
        claims: vec![],
        funcs: vec![many],
        create: f(
            "create",
            vec![field("c", coin.clone())],
            vec![],
            vec![i(Op::Move, 0, &[0, 1]), i(Op::Keep, 0, &[])],
        ),
        // Register 1 is the parameter: another coin, put away first.
        actions: vec![f("go", vec![field("n", Type::Int)], types, body)],
    };
    measure(&mut p);
    p
}

#[test]
fn no_instruction_is_cheaper_than_its_work() {
    let k = |n: u16| 2 + n;
    let (a, b, c, x, y, cond, key, hash, l, l2, by, out, amt, st, mb) = (
        k(0),
        k(1),
        k(2),
        k(3),
        k(4),
        k(5),
        k(6),
        k(7),
        k(8),
        k(9),
        k(10),
        k(11),
        k(12),
        k(13),
        k(14),
    );
    let nested = |ops: Vec<Instr>| ops;
    let cases: Vec<(&str, Vec<Instr>, usize)> = vec![
        ("add", vec![i(Op::Add, 0, &[out, b, b])], 200),
        ("mul", vec![i(Op::Mul, 0, &[out, b, a])], 200),
        (
            "div wide",
            vec![
                i(Op::DivUp, 0, &[k(3), x, y]),
                lit(k(3), Value::Wide(u128::MAX / 7)),
            ],
            100,
        ),
        (
            "rem wide",
            vec![
                i(Op::Rem, 0, &[k(3), x, y]),
                lit(k(3), Value::Wide(u128::MAX / 7)),
            ],
            100,
        ),
        ("mul_div", vec![i(Op::MulDivUp, 0, &[out, a, c, c])], 200),
        ("sqrt wide", vec![i(Op::Sqrt, 0, &[out, x])], 100),
        ("shift", vec![i(Op::Shr, 0, &[out, a, b])], 200),
        ("equal lists", vec![i(Op::Eq, 0, &[cond, l, l2])], 10),
        ("copy list", vec![i(Op::Copy, 0, &[l2, l])], 10),
        ("sha3", vec![i(Op::Sha3, 0, &[hash, by])], 40),
        ("get", vec![i(Op::Get, 0, &[out, l, b])], 200),
        ("set", vec![i(Op::Set, 0, &[l, b, a])], 200),
        (
            "remove first, push",
            vec![
                lit(b, Value::Int(0)),
                i(Op::RemoveAt, 0, &[l, b]),
                i(Op::Push, 0, &[l, a]),
            ],
            10,
        ),
        ("pack", vec![i(Op::Pack, 0, &[st, a, l])], 5),
        ("get field", vec![i(Op::GetField, 1, &[l2, st])], 5),
        ("signed", vec![i(Op::Signed, 0, &[cond, key])], 200),
        ("map get", vec![i(Op::MapGet, 0, &[mb, a])], 20),
        ("map put", vec![i(Op::MapPut, 0, &[b, mb])], 10),
        ("call, 900 registers", vec![i(Op::Call, 0, &[a])], 20),
        ("literal", vec![lit(by, Value::Bytes(vec![0; 1_000]))], 20),
        (
            "literal list",
            vec![lit(l2, Value::List(vec![Value::Int(7); 120]))],
            20,
        ),
        ("value", vec![i(Op::ValueOf, 0, &[amt, 0])], 200),
        ("check", vec![i(Op::Check, 0, &[cond])], 200),
        (
            "branch",
            nested(vec![Instr::If {
                cond,
                yes: vec![i(Op::Not, 0, &[cond, cond])],
                no: vec![i(Op::Not, 0, &[cond, cond])],
            }]),
            200,
        ),
        ("paid", vec![i(Op::Paid, 0, &[amt, key])], 100),
    ];
    let signers = vec![[3; 32]; 16];
    let time = |p: &Package| {
        let env = Env {
            now_ms: 1,
            id: [0; 32],
            signers: &signers,
            supply: &[0],
            storage: &One,
        };
        let inst = Instance {
            terms: vec![],
            state: vec![],
            holds: vec![5],
        };
        let mut best = u128::MAX;
        let mut cost = 0;
        for _ in 0..15 {
            let t = Instant::now();
            let o = run(p, Entry::Action(0, &inst), vec![Value::Int(1)], &env);
            best = best.min(t.elapsed().as_nanos());
            cost = o.unwrap_or_else(|e| panic!("{e}")).cost;
        }
        (best as f64, cost as f64)
    };
    let empty = package(vec![], 1);
    let (t0, c0) = time(&empty);
    let mut worst = 0f64;
    for (name, ops, n) in cases {
        let p = package(ops, n);
        verify(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (t, c) = time(&p);
        assert!(c <= p.actions[0].cost as f64);
        let per = (t - t0).max(0.0) / (c - c0);
        worst = worst.max(per);
        println!("{name:>22}: {per:6.1} ns per unit");
    }
    println!(
        "worst: {worst:.1} ns; a full action: {:.0} ms",
        worst * MAX_ACTION_COST as f64 / 1e6
    );
    // Debug builds and busy machines are slow; the number that counts is
    // the release one in docs/BHRAM-SCRIPT.md.
    if !cfg!(debug_assertions) {
        assert!(worst < 60.0, "{worst}");
    }
}
