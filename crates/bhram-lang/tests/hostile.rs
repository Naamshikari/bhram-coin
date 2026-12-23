//! Bytecode nobody's compiler wrote.
//!
//! Three claims: decoding and verifying never panic; what the verifier
//! accepts runs without reaching an impossible place and conserves every
//! asset; and what it refuses still cannot make coins when it is run.
mod gen;
use bhram_lang::compile;
use bhram_vm::verify::measure;
use bhram_vm::*;
use gen::{program, value, Life, Rng, Table, KEYS};

fn rounds(default: u64) -> u64 {
    std::env::var("ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(default)
}
fn compiled(r: &mut Rng) -> Package {
    loop {
        if let Ok(c) = compile(&program(r)) {
            return c.package;
        }
    }
}

fn some_op(r: &mut Rng, regs: u16) -> Instr {
    let op = *r.pick(Op::ALL);
    let n = op.arity().unwrap_or(r.below(4) as usize);
    Instr::Op {
        op,
        imm: if op.has_imm() { r.below(4) as u16 } else { 0 },
        regs: (0..n).map(|_| r.below(u64::from(regs)) as u16).collect(),
    }
}
fn mutate(b: &mut Block, r: &mut Rng, regs: u16) {
    if b.is_empty() {
        b.push(some_op(r, regs));
        return;
    }
    let i = r.below(b.len() as u64) as usize;
    match (&mut b[i], r.below(8)) {
        (Instr::If { yes, no, .. }, 0..=4) => {
            let side = if r.chance(50) { yes } else { no };
            mutate(side, r, regs);
        }
        (Instr::Loop { body, .. }, 0..=4) => mutate(body, r, regs),
        (Instr::Op { regs: v, .. }, 0..=2) if !v.is_empty() => {
            let k = r.below(v.len() as u64) as usize;
            v[k] = r.below(u64::from(regs)) as u16;
        }
        (Instr::Op { regs: v, .. }, 3) if v.len() > 1 => v.swap(0, 1),
        (Instr::Op { op, .. }, 4) => {
            let same: Vec<Op> = Op::ALL
                .iter()
                .copied()
                .filter(|o| o.arity() == op.arity() && o.has_imm() == op.has_imm())
                .collect();
            *op = *r.pick(&same);
        }
        (Instr::Op { imm, op, .. }, 5) if op.has_imm() => *imm = r.below(5) as u16,
        (Instr::Const { raw, .. }, 0..=5) => {
            if let Some(x) = raw.first_mut() {
                *x = x.wrapping_add(1);
            }
        }
        (_, 6) => {
            b.remove(i);
        }
        (_, 7) => {
            let copy = b[i].clone();
            b.insert(i, copy);
        }
        _ => b.insert(i, some_op(r, regs)),
    }
}
/// Change the code or a type somewhere.
fn vandalise(p: &mut Package, r: &mut Rng) {
    let fixed = (p.terms.len() + p.state.len() + p.holds.len()) as u16;
    let n = p.funcs.len() + 1 + p.actions.len();
    let i = r.below(n as u64) as usize;
    let assets = p.assets.len() as u64;
    let (f, base) = if i < p.funcs.len() {
        (&mut p.funcs[i], 0)
    } else if i == p.funcs.len() {
        (&mut p.create, fixed)
    } else {
        let k = i - p.funcs.len() - 1;
        (&mut p.actions[k], fixed)
    };
    let regs = base + (f.params.len() + f.locals.len()) as u16;
    if r.chance(12) && !f.locals.is_empty() {
        let k = r.below(f.locals.len() as u64) as usize;
        let a = r.below(assets) as u8;
        let t = [
            Type::Coin(a),
            Type::Amount(a),
            Type::Int,
            Type::Right(a),
            Type::Owed(a),
            Type::Wide,
        ];
        f.locals[k] = r.pick(&t).clone();
    } else {
        mutate(&mut f.body, r, regs + 1);
    }
}

#[test]
fn vandalised_code_is_refused_or_harmless() {
    let (mut accepted, mut refused, mut ran) = (0u64, 0u64, 0u64);
    let mut reasons = std::collections::BTreeMap::new();
    for seed in 0..rounds(150) {
        let mut r = Rng(seed ^ 0xBAD);
        let good = compiled(&mut r);
        for _ in 0..60 {
            let mut p = good.clone();
            for _ in 0..1 + r.below(3) {
                vandalise(&mut p, &mut r);
            }
            // State the true cost, so that a wrong one does not hide
            // whether the other rules hold.
            measure(&mut p);
            let bytes = p.to_bytes();
            if let Ok(back) = Package::from_bytes(&bytes) {
                assert_eq!(back.to_bytes(), bytes);
            }
            match verify(&p) {
                Ok(bounds) => {
                    accepted += 1;
                    let mut l = Life::new(&p);
                    for _ in 0..12 {
                        l.step(&p, None, &bounds, &mut r);
                    }
                }
                Err(e) => {
                    refused += 1;
                    *reasons.entry(e.reason).or_insert(0u32) += 1;
                    // Run it all the same: no panic, and the balance at
                    // the end holds or there is no result.
                    for a in p.actions.iter_mut() {
                        a.cost = 20_000;
                    }
                    let inst = Instance {
                        terms: p.terms.iter().map(|f| value(&p, &f.ty, &mut r)).collect(),
                        state: p.state.iter().map(|f| value(&p, &f.ty, &mut r)).collect(),
                        holds: vec![100, 100, 100, 0],
                    };
                    let i = r.below(p.actions.len() as u64) as u8;
                    let f = &p.actions[usize::from(i)];
                    let args: Vec<Value> =
                        f.params.iter().map(|q| value(&p, &q.ty, &mut r)).collect();
                    let supply = vec![5_000; p.assets.len()];
                    let env = Env {
                        now_ms: 5,
                        id: [9; 32],
                        signers: &KEYS,
                        supply: &supply,
                        storage: &Table::default(),
                    };
                    if let Ok(o) = run(&p, Entry::Action(i, &inst), args.clone(), &env) {
                        ran += 1;
                        let mut l = Life::new(&p);
                        l.inst = Some(inst);
                        l.supply = supply.clone();
                        l.count(&p, &o, &args);
                    }
                }
            }
        }
    }
    println!("{accepted} accepted, {refused} refused, {ran} of those ran and balanced");
    for (r, n) in &reasons {
        println!("{n:>7} {r}");
    }
    assert!(accepted > 300 && refused > 3_000 && ran > 100 && reasons.len() > 20);
}

#[test]
fn flipped_bytes_never_panic_and_have_one_encoding() {
    let mut decoded = 0;
    for seed in 0..rounds(60) {
        let mut r = Rng(seed ^ 0xF11);
        let good = compiled(&mut r).to_bytes();
        for _ in 0..400 {
            let mut b = good.clone();
            for _ in 0..1 + r.below(3) {
                let i = r.below(b.len() as u64) as usize;
                match r.below(4) {
                    0 => b[i] ^= 1 << r.below(8),
                    1 => b[i] = r.next() as u8,
                    2 => {
                        b.remove(i);
                    }
                    _ => b.insert(i, r.next() as u8),
                }
            }
            if let Ok(p) = Package::from_bytes(&b) {
                decoded += 1;
                assert_eq!(p.to_bytes(), b, "two encodings");
                let _ = verify(&p);
            }
        }
        for n in 0..good.len().min(300) {
            assert!(Package::from_bytes(&good[..n]).is_err(), "cut at {n}");
        }
        let mut longer = good.clone();
        longer.push(0);
        assert!(Package::from_bytes(&longer).is_err());
    }
    assert!(decoded > 1_000, "{decoded}");
    // Pure noise, and lengths that lie.
    let mut r = Rng(5);
    for _ in 0..20_000 {
        let n = r.below(200) as usize;
        let mut b: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
        if b.len() > 2 {
            b[0] = 1;
            b[1] = 0;
        }
        let _ = Package::from_bytes(&b);
    }
}

// ---- one rule at a time ----

fn i(op: Op, regs: &[u16]) -> Instr {
    Instr::Op {
        op,
        imm: 0,
        regs: regs.to_vec(),
    }
}
fn im(op: Op, imm: u16, regs: &[u16]) -> Instr {
    Instr::Op {
        op,
        imm,
        regs: regs.to_vec(),
    }
}
fn int(d: u16, n: u64) -> Instr {
    Instr::Const {
        d,
        raw: Value::Int(n).to_bytes(),
    }
}
fn field(name: &str, ty: Type) -> Field {
    Field {
        name: name.into(),
        ty,
    }
}
fn func(name: &str, params: Vec<Type>, results: Vec<Type>, locals: Vec<Type>, body: Block) -> Func {
    Func {
        name: name.into(),
        effects: 0,
        params: params
            .into_iter()
            .enumerate()
            .map(|(i, t)| field(&format!("p{i}"), t))
            .collect(),
        results,
        locals,
        body,
        cost: 0,
    }
}
/// Registers of an action: 0 term Key, 1 state Int, 2 coin, 3 right,
/// 4 coin of the own asset, 5.. parameters: coin, key, amount.
fn base(locals: Vec<Type>, body: Block) -> Package {
    let c = Type::Coin(0);
    let mut p = Package {
        name: "Base".into(),
        enums: vec![EnumDef {
            name: "E".into(),
            variants: vec!["A".into(), "B".into()],
        }],
        structs: vec![StructDef {
            name: "S".into(),
            fields: vec![field("x", Type::Int)],
        }],
        assets: vec![
            Asset::Native,
            Asset::Own {
                symbol: "G".into(),
                decimals: 0,
                cap: 1_000,
            },
            Asset::Param { name: "X".into() },
        ],
        terms: vec![field("t", Type::Key)],
        state: vec![field("s", Type::Int)],
        maps: vec![MapDef {
            name: "m".into(),
            key: Type::Int,
            value: Type::Int,
        }],
        holds: vec![
            field("pot", c.clone()),
            field("right", Type::Right(1)),
            field("own", Type::Coin(1)),
        ],
        upgrade: None,
        messages: vec!["no".into()],
        claims: vec![],
        funcs: vec![func(
            "id",
            vec![c.clone()],
            vec![c.clone()],
            vec![],
            vec![i(Op::Return, &[0])],
        )],
        create: func(
            "create",
            vec![Type::Key, c.clone()],
            vec![],
            vec![],
            vec![
                i(Op::Copy, &[0, 5]),
                int(1, 0),
                i(Op::Move, &[2, 6]),
                i(Op::Zero, &[4]),
                i(Op::Keep, &[]),
            ],
        ),
        actions: vec![func(
            "a",
            vec![c, Type::Key, Type::Amount(0)],
            vec![],
            locals,
            body,
        )],
    };
    measure(&mut p);
    p
}
const K: Instr = Instr::Op {
    op: Op::Keep,
    imm: 0,
    regs: vec![],
};

#[test]
fn every_rule_of_the_verifier_refuses_its_own_case() {
    let ok = base(vec![], vec![i(Op::Put, &[2, 5]), K]);
    verify(&ok).unwrap();
    let c = || Type::Coin(0);
    let code: Vec<(&str, Vec<Type>, Block)> = vec![
        // Flow, December 2025: a resource copied under another type.
        (
            "cannot be copied",
            vec![c()],
            vec![
                i(Op::Copy, &[8, 5]),
                i(Op::Put, &[2, 5]),
                i(Op::Put, &[2, 8]),
                K,
            ],
        ),
        (
            "wrong types",
            vec![Type::Coin(1)],
            vec![i(Op::Move, &[8, 5]), i(Op::Put, &[4, 8]), K],
        ),
        (
            "already used",
            vec![],
            vec![i(Op::Put, &[2, 5]), i(Op::Put, &[2, 5]), K],
        ),
        (
            "already used",
            vec![],
            vec![i(Op::Pay, &[5, 6]), i(Op::Put, &[2, 5]), K],
        ),
        ("would be lost", vec![], vec![K]),
        (
            "would be lost",
            vec![c()],
            vec![i(Op::Put, &[2, 5]), i(Op::Zero, &[8]), K],
        ),
        ("already used", vec![], vec![i(Op::Put, &[5, 5]), K]),
        ("overwrite", vec![], vec![i(Op::Move, &[2, 5]), K]),
        ("overwrite", vec![], vec![i(Op::Zero, &[5]), K]),
        ("overwrite", vec![], vec![i(Op::Take, &[5, 2, 7]), K]),
        (
            "cannot be copied",
            vec![Type::Bool],
            vec![i(Op::Eq, &[8, 2, 5]), K],
        ),
        (
            "literal cannot be a coin",
            vec![],
            vec![
                Instr::Const {
                    d: 5,
                    raw: vec![0; 8],
                },
                K,
            ],
        ),
        (
            "only one side",
            vec![Type::Bool],
            vec![
                i(Op::Signed, &[8, 0]),
                Instr::If {
                    cond: 8,
                    yes: vec![i(Op::Put, &[2, 5])],
                    no: vec![],
                },
                K,
            ],
        ),
        (
            "as it found them",
            vec![Type::Int, Type::Int],
            vec![
                int(8, 2),
                Instr::Loop {
                    i: 9,
                    count: 8,
                    max: 2,
                    body: vec![i(Op::Pay, &[5, 6])],
                },
                K,
            ],
        ),
        (
            "before it was written",
            vec![Type::Int],
            vec![i(Op::Copy, &[1, 8]), i(Op::Put, &[2, 5]), K],
        ),
        (
            "before it was written",
            vec![Type::Bool, Type::Int],
            vec![
                i(Op::Signed, &[8, 0]),
                Instr::If {
                    cond: 8,
                    yes: vec![int(9, 1)],
                    no: vec![],
                },
                i(Op::Copy, &[1, 9]),
                i(Op::Put, &[2, 5]),
                K,
            ],
        ),
        (
            "before it was written",
            vec![Type::Int, Type::Int, Type::Int],
            vec![
                int(8, 0),
                Instr::Loop {
                    i: 9,
                    count: 8,
                    max: 2,
                    body: vec![int(10, 1)],
                },
                i(Op::Copy, &[1, 10]),
                i(Op::Put, &[2, 5]),
                K,
            ],
        ),
        (
            "before it was written",
            vec![Type::Int, Type::Int],
            vec![
                int(8, 0),
                Instr::Loop {
                    i: 9,
                    count: 8,
                    max: 2,
                    body: vec![],
                },
                i(Op::Copy, &[1, 9]),
                i(Op::Put, &[2, 5]),
                K,
            ],
        ),
        (
            "terms cannot be changed",
            vec![],
            vec![i(Op::Copy, &[0, 6]), i(Op::Put, &[2, 5]), K],
        ),
        ("unknown register", vec![], vec![i(Op::Put, &[2, 99]), K]),
        ("run past its end", vec![], vec![i(Op::Put, &[2, 5])]),
        (
            "run past its end",
            vec![Type::Bool],
            vec![
                i(Op::Put, &[2, 5]),
                i(Op::Signed, &[8, 0]),
                Instr::If {
                    cond: 8,
                    yes: vec![K],
                    no: vec![],
                },
            ],
        ),
        ("never run", vec![], vec![i(Op::Put, &[2, 5]), K, K]),
        ("never run", vec![], vec![im(Op::Stop, 0, &[]), K]),
        (
            "ends with keep or close",
            vec![],
            vec![i(Op::Put, &[2, 5]), i(Op::Return, &[])],
        ),
        (
            "held coin is empty",
            vec![],
            vec![i(Op::Pay, &[2, 6]), i(Op::Pay, &[5, 6]), K],
        ),
        (
            "would be lost",
            vec![],
            vec![
                i(Op::Pay, &[2, 6]),
                i(Op::Pay, &[5, 6]),
                i(Op::Burn, &[4]),
                i(Op::Close, &[]),
            ],
        ),
        (
            "wrong types",
            vec![Type::Int],
            vec![i(Op::Add, &[8, 1, 7]), K],
        ),
        (
            "wrong types",
            vec![Type::Amount(1)],
            vec![i(Op::ValueOf, &[8, 2]), K],
        ),
        (
            "wrong types",
            vec![Type::Amount(2)],
            vec![i(Op::Supply, &[8]), K],
        ),
        (
            "wrong types",
            vec![Type::Amount(0)],
            vec![i(Op::Supply, &[8]), K],
        ),
        // Minting another asset with the right one holds.
        ("wrong types", vec![c()], vec![i(Op::Mint, &[8, 3, 7]), K]),
        (
            "wrong types",
            vec![Type::Owed(1), Type::Int],
            vec![int(9, 1), i(Op::Owe, &[8, 6, 7, 9]), K],
        ),
        (
            "would be lost",
            vec![Type::Owed(0), Type::Int],
            vec![int(9, 1), i(Op::Owe, &[8, 6, 7, 9]), i(Op::Put, &[2, 5]), K],
        ),
        (
            "loop maximum",
            vec![Type::Int, Type::Int],
            vec![
                int(8, 0),
                Instr::Loop {
                    i: 9,
                    count: 8,
                    max: 1025,
                    body: vec![],
                },
                i(Op::Put, &[2, 5]),
                K,
            ],
        ),
        (
            "counters must be Int",
            vec![Type::Int],
            vec![
                Instr::Loop {
                    i: 8,
                    count: 7,
                    max: 2,
                    body: vec![],
                },
                K,
            ],
        ),
        (
            "must be a Bool",
            vec![],
            vec![
                Instr::If {
                    cond: 1,
                    yes: vec![],
                    no: vec![],
                },
                K,
            ],
        ),
        (
            "not above it",
            vec![c()],
            vec![im(Op::Call, 1, &[5, 8]), i(Op::Put, &[2, 8]), K],
        ),
        (
            "already used",
            vec![c()],
            vec![
                im(Op::Call, 0, &[5, 8]),
                i(Op::Put, &[2, 5]),
                i(Op::Put, &[2, 8]),
                K,
            ],
        ),
        (
            "wrong number of registers",
            vec![],
            vec![im(Op::Call, 0, &[5]), K],
        ),
        (
            "wrong number of registers",
            vec![],
            vec![i(Op::Put, &[2]), K],
        ),
        ("must be zero", vec![], vec![im(Op::Put, 7, &[2, 5]), K]),
        ("unknown map", vec![], vec![im(Op::MapDel, 1, &[1]), K]),
        (
            "unknown message",
            vec![Type::Bool],
            vec![i(Op::Signed, &[8, 0]), im(Op::Check, 1, &[8]), K],
        ),
        (
            "unknown field",
            vec![Type::Struct(0)],
            vec![i(Op::Pack, &[8, 1]), im(Op::GetField, 1, &[1, 8]), K],
        ),
        (
            "does not fit",
            vec![Type::Enum(0)],
            vec![Instr::Const { d: 8, raw: vec![2] }, K],
        ),
        (
            "does not fit",
            vec![Type::Int],
            vec![
                Instr::Const {
                    d: 8,
                    raw: vec![0; 9],
                },
                K,
            ],
        ),
        (
            "too large",
            vec![Type::List(
                Box::new(Type::List(Box::new(Type::Int), 100)),
                100,
            )],
            vec![K],
        ),
        ("too large", vec![Type::Struct(3)], vec![K]),
        (
            "cannot be here",
            vec![Type::List(Box::new(Type::Coin(0)), 3)],
            vec![K],
        ),
        ("unknown asset", vec![Type::Amount(9)], vec![K]),
        ("only an own asset", vec![Type::Right(0)], vec![K]),
        (
            "too much memory",
            vec![Type::List(Box::new(Type::Int), 1000); 40],
            vec![i(Op::Put, &[2, 5]), K],
        ),
        (
            "costs too much",
            vec![Type::Int; 3],
            vec![
                i(Op::Put, &[2, 5]),
                int(8, 0),
                Instr::Loop {
                    i: 9,
                    count: 8,
                    max: 1024,
                    body: vec![Instr::Loop {
                        i: 10,
                        count: 8,
                        max: 1024,
                        body: vec![],
                    }],
                },
                K,
            ],
        ),
    ];
    for (n, (want, locals, body)) in code.into_iter().enumerate() {
        let p = base(locals, body);
        match verify(&p) {
            Err(e) => assert!(e.reason.contains(want), "case {n}: {e}, expected `{want}`"),
            Ok(_) => panic!("case {n} was accepted, expected `{want}`"),
        }
    }

    // The package around the code.
    type Edit = fn(&mut Package);
    let edits: Vec<(&str, Edit)> = vec![
        ("stated cost", |p| p.actions[0].cost -= 1),
        ("stated cost", |p| p.create.cost += 1),
        ("stated effects", |p| p.actions[0].effects ^= effect::PAY),
        ("exactly one held mint right", |p| {
            p.holds[1].ty = Type::Coin(1)
        }),
        ("exactly one held mint right", |p| {
            p.holds.push(field("more", Type::Right(1)))
        }),
        ("listed twice", |p| p.assets.push(Asset::Native)),
        ("same name", |p| p.state.push(field("t", Type::Int))),
        ("same name", |p| {
            let a = p.actions[0].clone();
            p.actions.push(a)
        }),
        ("cap out of range", |p| {
            p.assets[1] = Asset::Own {
                symbol: "G".into(),
                decimals: 0,
                cap: u64::MAX,
            }
        }),
        ("only coins and mint rights", |p| {
            p.holds.push(field("debt", Type::Owed(0)))
        }),
        ("cannot be here", |p| {
            p.state.push(field("c", Type::Coin(0)))
        }),
        ("cannot be here", |p| {
            p.structs[0].fields.push(field("c", Type::Coin(0)))
        }),
        ("cannot be here", |p| p.maps[0].value = Type::Coin(0)),
        ("1 to 1024", |p| p.state.push(field("b", Type::Bytes(1_025)))),
        ("1 to 1024", |p| p.state.push(field("b", Type::Bytes(0)))),
        ("needs a field", |p| p.structs[0].fields.clear()),
        ("called BHRAM", |p| {
            p.assets[2] = Asset::Param {
                name: "bHRAM".into(),
            }
        }),
        ("called create", |p| p.actions[0].name = "create".into()),
        ("simple value", |p| p.maps[0].key = Type::Bytes(3)),
        ("map values", |p| p.maps[0].value = Type::Bytes(1_024)),
        ("terms or state", |p| {
            for name in ["b", "c"] {
                p.state
                    .push(field(name, Type::List(Box::new(Type::Int), 1_023)));
            }
        }),
        ("nested too deeply", |p| {
            p.structs[0].fields.push(field("s", Type::Struct(0)))
        }),
        ("needs a variant", |p| p.enums[0].variants.clear()),
        ("upgrade key", |p| {
            p.upgrade = Some(Upgrade {
                by: 5,
                delay_ms: MIN_UPGRADE_DELAY_MS,
            })
        }),
        ("upgrade delay", |p| {
            p.upgrade = Some(Upgrade {
                by: 0,
                delay_ms: MIN_UPGRADE_DELAY_MS - 1,
            })
        }),
        ("data and coins only", |p| {
            p.actions[0].params.push(field("r", Type::Right(1)))
        }),
        ("no results", |p| p.actions[0].results.push(Type::Int)),
        ("empty at the end", |p| {
            p.create.body.remove(1);
        }),
        ("held coin is empty", |p| {
            p.create.body.remove(3);
        }),
        ("only an action can end", |p| p.funcs[0].body = vec![K]),
        ("only an action can close", |p| {
            p.create.body = vec![i(Op::Close, &[])]
        }),
        ("not above it", |p| {
            p.funcs[0].body = vec![im(Op::Call, 0, &[0, 0])]
        }),
        ("wrong number of results", |p| {
            p.funcs[0].body = vec![i(Op::Return, &[])]
        }),
    ];
    for (n, (want, edit)) in edits.into_iter().enumerate() {
        let mut p = ok.clone();
        edit(&mut p);
        match verify(&p) {
            Err(e) => assert!(e.reason.contains(want), "edit {n}: {e}, expected `{want}`"),
            Ok(_) => panic!("edit {n} was accepted, expected `{want}`"),
        }
    }
    // Calls nested too deeply: each function calls the one before.
    let mut p = ok;
    for k in 0..MAX_CALL_DEPTH as u16 + 1 {
        let body = vec![im(Op::Call, k, &[0, 1]), i(Op::Return, &[1])];
        let mut f = func(
            "f",
            vec![Type::Coin(0)],
            vec![Type::Coin(0)],
            vec![Type::Coin(0)],
            body,
        );
        f.name = format!("f{k}");
        p.funcs.push(f);
    }
    measure(&mut p);
    assert!(verify(&p).unwrap_err().reason.contains("nested too deeply"));
}
