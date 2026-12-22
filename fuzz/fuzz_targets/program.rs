#![no_main]
//! Any bytes as a published package: decoding, verifying and running
//! never crash, a package has one encoding, what the verifier accepts
//! never reaches an impossible place, and no call makes or loses money.
//!
//! Random bytes alone are never a package. The first byte therefore
//! chooses one of the example contracts and the rest are changes to its
//! code and bytes; above that range the rest is the package itself.
use bhram_vm::code::{Block, Instr, Op};
use bhram_vm::{run, verify, Asset, Entry, Env, Instance, Package, Storage, Trap, Type, Value};
use libfuzzer_sys::fuzz_target;
use std::collections::BTreeMap;
use std::sync::OnceLock;

fn examples() -> &'static [Package] {
    static ALL: OnceLock<Vec<Package>> = OnceLock::new();
    ALL.get_or_init(|| {
        let all = bhram_lang::TEMPLATES.iter();
        all.map(|t| bhram_lang::compile(t.1).unwrap().package)
            .collect()
    })
}

/// Bytes of the input, then zeros.
struct Dice<'a>(&'a [u8]);
impl Dice<'_> {
    fn byte(&mut self) -> u8 {
        let Some((b, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        *b
    }
    fn two(&mut self) -> u16 {
        u16::from_le_bytes([self.byte(), self.byte()])
    }
    /// Mostly small numbers, sometimes the borders.
    fn number(&mut self) -> u64 {
        match self.byte() {
            b @ 0..=127 => b.into(),
            b @ 128..=191 => 1 << (b - 128),
            b @ 192..=223 => u64::from(b) * 1_000_003,
            b => u64::MAX - u64::from(b - 224),
        }
    }
    fn key(&mut self) -> [u8; 32] {
        [1 + self.byte() % 4; 32]
    }
}

fn blocks(p: &mut Package) -> impl Iterator<Item = &mut Block> {
    let all = p
        .funcs
        .iter_mut()
        .chain([&mut p.create])
        .chain(p.actions.iter_mut());
    all.map(|f| &mut f.body)
}
/// Do something at the n-th instruction, counted through all blocks.
fn at(b: &mut Block, n: &mut usize, change: &mut dyn FnMut(&mut Block, usize)) -> bool {
    for i in 0..b.len() {
        if *n == 0 {
            change(b, i);
            return true;
        }
        *n -= 1;
        let done = match &mut b[i] {
            Instr::If { yes, no, .. } => at(yes, n, change) || at(no, n, change),
            Instr::Loop { body, .. } => at(body, n, change),
            _ => false,
        };
        if done {
            return true;
        }
    }
    false
}
fn change(p: &mut Package, d: &mut Dice<'_>) {
    let (what, mut n) = (d.byte(), usize::from(d.two() % 1024));
    let (x, y) = (d.byte(), d.byte());
    let mut edit = |b: &mut Block, i: usize| match what % 8 {
        0 => drop(b.remove(i)),
        1 => b.insert(i, b[i].clone()),
        2 => {
            let j = usize::from(x) % b.len();
            b.swap(i, j);
        }
        3 => {
            let j = usize::from(x) % b.len();
            b[i] = b[j].clone();
        }
        4 => {
            if let Instr::Op { op, .. } = &mut b[i] {
                *op = Op::ALL[usize::from(x) % Op::ALL.len()];
            }
        }
        5 => {
            if let Instr::Op { imm, .. } = &mut b[i] {
                *imm = x.into();
            }
        }
        _ => match &mut b[i] {
            Instr::Op { regs, .. } if !regs.is_empty() => {
                let k = usize::from(x) % regs.len();
                regs[k] = y.into();
            }
            Instr::Const { d, .. } => *d = y.into(),
            Instr::If { cond, yes, no } => {
                *cond = y.into();
                if x > 127 {
                    std::mem::swap(yes, no);
                }
            }
            Instr::Loop { max, .. } => *max = y.into(),
            _ => {}
        },
    };
    for b in blocks(p) {
        if at(b, &mut n, &mut edit) {
            return;
        }
    }
}

fn some(p: &Package, t: &Type, d: &mut Dice<'_>) -> Value {
    match t {
        Type::Bool => Value::Bool(d.byte() & 1 == 1),
        Type::Int => Value::Int(d.number()),
        Type::Wide => Value::Wide(u128::from(d.number()) << (d.byte() % 65)),
        Type::Time => Value::Time(NOW - 5_000 + d.number() % 100_000_000),
        Type::Key => Value::Key(d.key()),
        Type::Hash => Value::Hash([d.byte(); 32]),
        Type::Bytes(n) => Value::Bytes(vec![d.byte(); usize::from(d.two() % (n + 1))]),
        Type::Amount(_) => Value::Amount(d.number()),
        Type::Enum(i) => {
            let n = p.enums[usize::from(*i)].variants.len() as u8;
            Value::Enum(d.byte() % n)
        }
        // Only structs written earlier, which the verifier has checked.
        Type::Struct(i) => {
            let s = &p.structs[usize::from(*i)];
            Value::Struct(s.fields.iter().map(|f| some(p, &f.ty, d)).collect())
        }
        Type::List(t, n) => {
            let n = u16::from(d.byte() % 8).min(*n);
            Value::List((0..n).map(|_| some(p, t, d)).collect())
        }
        Type::Coin(a) => Value::Coin {
            asset: *a,
            amount: d.number(),
        },
        Type::Right(_) | Type::Owed(_) => unreachable!("refused as a parameter"),
    }
}

const NOW: u64 = 1_800_000_000_000;
#[derive(Default)]
struct Table(BTreeMap<(u8, Vec<u8>), Vec<u8>>);
impl Storage for Table {
    fn get(&self, map: u8, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get(&(map, key.to_vec())).cloned()
    }
}
fn held(p: &Package, i: Option<&Instance>, sum: &mut [i128], sign: i128) {
    for (f, n) in p.holds.iter().zip(i.iter().flat_map(|i| &i.holds)) {
        if let Type::Coin(a) = f.ty {
            sum[usize::from(a)] += sign * i128::from(*n);
        }
    }
}

/// A contract's life of a few calls, counted by somebody else than the
/// interpreter.
fn live(p: &Package, d: &mut Dice<'_>) {
    let mut supply = vec![0u64; p.assets.len()];
    let (mut table, mut now, mut inst) = (Table::default(), NOW, None::<Instance>);
    for _ in 0..12 {
        let signers = [d.key(), d.key()];
        let (entry, params) = match &inst {
            None => (Entry::Create, &p.create.params),
            Some(_) if p.actions.is_empty() => return,
            Some(i) => {
                let n = d.byte() % p.actions.len() as u8;
                (Entry::Action(n, i), &p.actions[usize::from(n)].params)
            }
        };
        let mut args: Vec<_> = params.iter().map(|f| some(p, &f.ty, d)).collect();
        let mut sum = vec![0i128; p.assets.len()];
        held(p, inst.as_ref(), &mut sum, 1);
        for a in &mut args {
            if let Value::Coin { asset, amount } = a {
                let i = usize::from(*asset);
                if matches!(p.assets[i], Asset::Own { .. }) {
                    // Nobody has more of it than exists outside.
                    let outside = i128::from(supply[i]) - sum[i];
                    *amount = (*amount).min(u64::try_from(outside).unwrap());
                }
                sum[i] += i128::from(*amount);
            }
        }
        let env = Env {
            now_ms: now,
            id: [1; 32],
            signers: &signers,
            supply: &supply,
            storage: &table,
        };
        let out = match run(p, entry, args, &env) {
            Ok(o) => o,
            Err(e) => {
                let never = matches!(e, Trap::Internal(_) | Trap::OutOfCost | Trap::OutOfMemory);
                assert!(!never, "{e:?}");
                now += d.number() % 100_000_000;
                continue;
            }
        };
        held(p, out.instance.as_ref(), &mut sum, -1);
        for x in &out.payments {
            assert_ne!(x.to, [0; 32]);
            sum[usize::from(x.asset)] -= i128::from(x.amount);
        }
        for (i, a) in p.assets.iter().enumerate() {
            sum[i] += i128::from(out.minted[i]) - i128::from(out.burned[i]);
            if let Asset::Own { cap, .. } = a {
                supply[i] = supply[i] + out.minted[i] - out.burned[i];
                assert!(supply[i] <= *cap);
            } else {
                assert_eq!(out.minted[i], 0);
            }
        }
        assert!(
            sum.iter().all(|n| *n == 0),
            "money appeared or vanished: {sum:?}"
        );
        for (k, v) in out.writes {
            match v {
                Some(v) => drop(table.0.insert(k, v)),
                None => drop(table.0.remove(&k)),
            }
        }
        // What is stored must read back, or the contract is stuck.
        if let Some(i) = &out.instance {
            for (fields, values) in [(&p.terms, &i.terms), (&p.state, &i.state)] {
                let mut raw = Vec::new();
                values
                    .iter()
                    .for_each(|v| bhram_core::Encode::encode(v, &mut raw));
                assert_eq!(p.decode_values(fields, &raw).as_ref(), Ok(values));
            }
        }
        inst = out.instance;
        if inst.is_none() {
            return;
        }
        now += d.number() % 100_000_000;
    }
}

fuzz_target!(|input: &[u8]| {
    let Some((first, rest)) = input.split_first() else {
        return;
    };
    let mut d = Dice(rest);
    let bytes = match examples().get(usize::from(*first)) {
        None => rest.to_vec(),
        Some(p) => {
            let mut p = p.clone();
            for _ in 0..d.byte() % 8 {
                change(&mut p, &mut d);
            }
            let mut b = p.to_bytes();
            for _ in 0..d.byte() % 4 {
                let i = usize::from(d.two()) % b.len();
                b[i] = d.byte();
            }
            b
        }
    };
    let Ok(mut p) = Package::from_bytes(&bytes) else {
        return;
    };
    assert_eq!(p.to_bytes(), bytes);
    // Nearly every random package states a wrong cost; give it the right
    // one so that the other rules are reached.
    bhram_vm::verify::measure(&mut p);
    if verify(&p).is_ok() {
        live(&p, &mut d);
    }
});
