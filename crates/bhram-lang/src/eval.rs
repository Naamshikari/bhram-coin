//! A second meaning of the language, straight from the checked source.
//!
//! It shares no code with the generator or the interpreter: numbers are
//! computed in 256-bit-free wide arithmetic with explicit limits, and
//! coins are plain entries of a table. Tests run both and compare. It is
//! not used by the network.

use crate::hir::{Base, Expr, ExprKind, Func, Program, Step, Stmt, StmtKind};
use bhram_core::hash::sha3_256;
use bhram_core::Reader;
use bhram_vm::{
    Asset, Entry, Env, Field, Instance, Op, Outcome, Package, Payment, Trap, Type, Value,
};
use std::collections::BTreeMap;

type Res<T> = Result<T, Trap>;

enum Flow {
    Next,
    Return(Vec<Value>),
    End(bool),
}

pub(crate) struct Eval<'a> {
    pub p: &'a Program,
    /// Only for reading stored values.
    pub shapes: &'a Package,
    pub env: &'a Env<'a>,
    pub out: Outcome,
}

/// Same contract as [`bhram_vm::run()`], except that `cost` and `cells`
/// stay 0.
pub(crate) fn run(
    p: &Program,
    shapes: &Package,
    entry: Entry<'_>,
    args: Vec<Value>,
    env: &Env<'_>,
) -> Res<Outcome> {
    let f = match entry {
        Entry::Create => &p.create,
        Entry::Action(i, _) => p
            .actions
            .get(usize::from(i))
            .ok_or(Trap::Internal("action"))?,
    };
    let mut vars: Vec<Option<Value>> = Vec::new();
    match entry {
        Entry::Create => vars.resize(p.terms.len() + p.state.len(), None),
        Entry::Action(_, i) => vars.extend(i.terms.iter().chain(&i.state).cloned().map(Some)),
    }
    for (k, h) in p.holds.iter().enumerate() {
        vars.push(match (&h.ty, entry) {
            (Type::Right(a), _) => Some(Value::Right(*a)),
            (Type::Coin(a), Entry::Action(_, i)) => Some(Value::Coin {
                asset: *a,
                amount: i.holds.get(k).copied().unwrap_or(0),
            }),
            _ => None,
        });
    }
    vars.extend(args.into_iter().map(Some));
    vars.resize(f.vars.len(), None);
    let mut e = Eval::new(p, shapes, env);
    let Flow::End(alive) = e.block(f, &f.body, &mut vars)? else {
        return Err(Trap::Internal("no end"));
    };
    if alive {
        let (t, s) = (p.terms.len(), p.state.len());
        let all: Vec<Value> = vars.iter().take(t + s).flatten().cloned().collect();
        let (terms, state) = all.split_at(t);
        e.out.instance = Some(Instance {
            terms: terms.to_vec(),
            state: state.to_vec(),
            holds: vars
                .iter()
                .skip(t + s)
                .take(p.holds.len())
                .map(|v| match v {
                    Some(Value::Coin { amount, .. }) => *amount,
                    _ => 0,
                })
                .collect(),
        });
    }
    Ok(e.out)
}

/// The number inside a value and the largest its type can hold.
fn number(v: &Value) -> Res<(u128, u128)> {
    match v {
        Value::Int(n) | Value::Amount(n) | Value::Time(n) => {
            Ok((u128::from(*n), u128::from(u64::MAX)))
        }
        Value::Wide(n) => Ok((*n, u128::MAX)),
        _ => Err(Trap::Internal("number")),
    }
}
fn make(t: &Type, n: u128) -> Res<Value> {
    let small = u64::try_from(n).map_err(|_| Trap::Overflow);
    Ok(match t {
        Type::Wide => Value::Wide(n),
        Type::Int => Value::Int(small?),
        Type::Time => Value::Time(small?),
        Type::Amount(_) => Value::Amount(small?),
        _ => return Err(Trap::Internal("number type")),
    })
}

impl<'a> Eval<'a> {
    pub fn new(p: &'a Program, shapes: &'a Package, env: &'a Env<'a>) -> Self {
        Self {
            p,
            shapes,
            env,
            out: Outcome {
                instance: None,
                payments: Vec::new(),
                minted: vec![0; p.assets.len()],
                burned: vec![0; p.assets.len()],
                writes: BTreeMap::new(),
                cost: 0,
                cells: 0,
            },
        }
    }

    fn block(&mut self, f: &Func, b: &[Stmt], vars: &mut Vec<Option<Value>>) -> Res<Flow> {
        for s in b {
            match self.stmt(f, s, vars)? {
                Flow::Next => {}
                end => return Ok(end),
            }
        }
        Ok(Flow::Next)
    }

    fn put(vars: &mut [Option<Value>], i: usize, v: Value) -> Res<()> {
        *vars.get_mut(i).ok_or(Trap::Internal("variable"))? = Some(v);
        Ok(())
    }

    fn stmt(&mut self, f: &Func, s: &Stmt, vars: &mut Vec<Option<Value>>) -> Res<Flow> {
        match &s.kind {
            StmtKind::Set(v, e) => {
                let x = self.expr(e, vars)?;
                Self::put(vars, *v, x)?;
            }
            StmtKind::Change { base, path, value } => {
                let key = match base {
                    Base::Map(m, k) => Some((*m, self.expr(k, vars)?)),
                    Base::Var(_) => None,
                };
                let mut at = Vec::new();
                for p in path {
                    at.push(match p {
                        Step::Field(i) => usize::from(*i),
                        Step::Index(e) => index(&self.expr(e, vars)?)?,
                    });
                }
                let value = self.expr(value, vars)?;
                match (base, key) {
                    (Base::Var(v), _) => {
                        let slot = vars.get_mut(*v).and_then(Option::as_mut);
                        *inside(slot.ok_or(Trap::Internal("variable"))?, &at)? = value;
                    }
                    (_, Some((m, k))) => {
                        let mut all = value.clone();
                        if !at.is_empty() {
                            all = self.load(m, &k)?.ok_or(Trap::NoSuchEntry)?;
                            *inside(&mut all, &at)? = value;
                        }
                        self.store(m, &k, Some(&all))?;
                    }
                    _ => return Err(Trap::Internal("base")),
                }
            }
            StmtKind::Call(i, args, dst) => {
                let r = self.call(*i, args, vars)?;
                for (d, v) in dst.iter().zip(r) {
                    Self::put(vars, *d, v)?;
                }
            }
            StmtKind::Do(op, imm, args) => self.act(*op, *imm, args, vars)?,
            StmtKind::Check(e, m) => self.check(e, m, vars)?,
            StmtKind::Stop(m) => return Err(Trap::Failed(m.clone())),
            StmtKind::If(c, a, b) => {
                let side = if self.truth(c, vars)? { a } else { b };
                return self.block(f, side, vars);
            }
            StmtKind::Each {
                item, list, body, ..
            } => {
                let Value::List(v) = self.expr(list, vars)? else {
                    return Err(Trap::Internal("list"));
                };
                for x in v {
                    Self::put(vars, *item, x)?;
                    match self.block(f, body, vars)? {
                        Flow::Next => {}
                        end => return Ok(end),
                    }
                }
            }
            StmtKind::Range {
                i,
                from,
                to,
                max,
                body,
            } => {
                let a = number(&self.expr(from, vars)?)?.0;
                let b = number(&self.expr(to, vars)?)?.0;
                if b.saturating_sub(a) > u128::from(*max) {
                    return Err(Trap::LoopTooLong);
                }
                for n in a..b {
                    Self::put(vars, *i, make(&Type::Int, n)?)?;
                    match self.block(f, body, vars)? {
                        Flow::Next => {}
                        end => return Ok(end),
                    }
                }
            }
            StmtKind::Return(v) => {
                let r = v.iter().map(|e| self.expr(e, vars)).collect::<Res<_>>()?;
                return Ok(Flow::Return(r));
            }
            StmtKind::Keep | StmtKind::Close => {
                let alive = matches!(s.kind, StmtKind::Keep);
                if !alive {
                    // A closed contract holds nothing.
                    let first = self.p.terms.len() + self.p.state.len();
                    for (h, v) in self.p.holds.iter().zip(vars.iter_mut().skip(first)) {
                        if let Type::Coin(asset) = h.ty {
                            *v = Some(Value::Coin { asset, amount: 0 });
                        }
                    }
                }
                for (e, m) in &f.ensures {
                    self.check(e, m, vars)?;
                }
                if alive {
                    for (e, m) in &f.invariants {
                        self.check(e, m, vars)?;
                    }
                }
                return Ok(Flow::End(alive));
            }
        }
        Ok(Flow::Next)
    }
    fn check(&mut self, e: &Expr, m: &str, vars: &mut Vec<Option<Value>>) -> Res<()> {
        if self.truth(e, vars)? {
            Ok(())
        } else {
            Err(Trap::Failed(m.into()))
        }
    }
    fn truth(&mut self, e: &Expr, vars: &mut Vec<Option<Value>>) -> Res<bool> {
        match self.expr(e, vars)? {
            Value::Bool(b) => Ok(b),
            _ => Err(Trap::Internal("truth")),
        }
    }

    fn call(&mut self, i: usize, args: &[Expr], vars: &mut Vec<Option<Value>>) -> Res<Vec<Value>> {
        let p = self.p;
        let g = p.funcs.get(i).ok_or(Trap::Internal("function"))?;
        let mut inner = Vec::new();
        for a in args {
            inner.push(Some(self.expr(a, vars)?));
        }
        inner.resize(g.vars.len(), None);
        match self.block(g, &g.body, &mut inner)? {
            Flow::Return(v) => Ok(v),
            _ => Err(Trap::Internal("no return")),
        }
    }

    pub fn expr(&mut self, e: &Expr, vars: &mut Vec<Option<Value>>) -> Res<Value> {
        let empty = || Trap::Internal("empty variable");
        Ok(match &e.kind {
            ExprKind::Lit(v) => v.clone(),
            ExprKind::Var(v) => {
                let slot = vars.get_mut(*v).ok_or_else(empty)?;
                if e.ty.linear() {
                    slot.take()
                } else {
                    slot.clone()
                }
                .ok_or_else(empty)?
            }
            ExprKind::Held(v) => Value::Amount(coin(vars.get(*v).and_then(Option::as_ref))?.1),
            ExprKind::Greater(a, b, equal) => {
                let a = number(&self.expr(a, vars)?)?.0;
                let b = number(&self.expr(b, vars)?)?.0;
                Value::Bool(a > b || *equal && a == b)
            }
            ExprKind::And(a, b) => Value::Bool(self.truth(a, vars)? && self.truth(b, vars)?),
            ExprKind::Or(a, b) => Value::Bool(self.truth(a, vars)? || self.truth(b, vars)?),
            ExprKind::Call(i, args) => {
                let mut r = self.call(*i, args, vars)?;
                r.pop().ok_or(Trap::Internal("result"))?
            }
            ExprKind::List(v) => {
                Value::List(v.iter().map(|e| self.expr(e, vars)).collect::<Res<_>>()?)
            }
            ExprKind::Op(op, imm, args) => self.op(*op, *imm, args, &e.ty, vars)?,
        })
    }

    fn op(
        &mut self,
        op: Op,
        imm: u16,
        args: &[Expr],
        ty: &Type,
        vars: &mut Vec<Option<Value>>,
    ) -> Res<Value> {
        // Instructions that only look at a coin variable, or take a
        // part of it.
        if let (
            Op::ValueOf | Op::Take | Op::Mint,
            Some(Expr {
                kind: ExprKind::Var(c),
                ..
            }),
        ) = (op, args.first())
        {
            let n = match args.get(1) {
                Some(e) => number(&self.expr(e, vars)?)?.0 as u64,
                None => 0,
            };
            let slot = vars.get_mut(*c).and_then(Option::as_mut);
            return match (op, slot) {
                (Op::ValueOf, Some(Value::Coin { amount, .. })) => Ok(Value::Amount(*amount)),
                (Op::Take, Some(Value::Coin { asset, amount })) => {
                    if n > *amount {
                        return Err(Trap::NotEnough);
                    }
                    *amount -= n;
                    Ok(Value::Coin {
                        asset: *asset,
                        amount: n,
                    })
                }
                (Op::Mint, Some(Value::Right(a))) => {
                    let a = *a;
                    let Some(Asset::Own { cap, .. }) = self.p.assets.get(usize::from(a)) else {
                        return Err(Trap::Internal("asset"));
                    };
                    if u128::from(self.supply(a)?) + u128::from(n) > u128::from(*cap) {
                        return Err(Trap::OverCap);
                    }
                    let m = self
                        .out
                        .minted
                        .get_mut(usize::from(a))
                        .ok_or(Trap::Internal("asset"))?;
                    *m = m.checked_add(n).ok_or(Trap::Overflow)?;
                    Ok(Value::Coin {
                        asset: a,
                        amount: n,
                    })
                }
                _ => Err(Trap::Internal("coin")),
            };
        }
        let v = args
            .iter()
            .map(|e| self.expr(e, vars))
            .collect::<Res<Vec<_>>>()?;
        let n = |i: usize| number(v.get(i).ok_or(Trap::Internal("argument"))?);
        let first = v.first();
        Ok(match op {
            Op::Add => {
                let ((a, top), (b, _)) = (n(0)?, n(1)?);
                if a > top - b {
                    return Err(Trap::Overflow);
                }
                make(ty, a + b)?
            }
            Op::Sub => {
                let (a, b) = (n(0)?.0, n(1)?.0);
                if b > a {
                    return Err(Trap::Overflow);
                }
                make(ty, a - b)?
            }
            Op::Mul => {
                let ((a, top), (b, _)) = (n(0)?, n(1)?);
                if a != 0 && b > top / a {
                    return Err(Trap::Overflow);
                }
                make(ty, a * b)?
            }
            Op::DivDown | Op::DivUp | Op::Rem => {
                let (a, b) = (n(0)?.0, n(1)?.0);
                if b == 0 {
                    return Err(Trap::DivideByZero);
                }
                let (q, r) = (a / b, a % b);
                make(
                    ty,
                    match op {
                        Op::DivDown => q,
                        Op::Rem => r,
                        _ => q + u128::from(r != 0),
                    },
                )?
            }
            Op::MulDivDown | Op::MulDivUp => {
                let (a, b, c) = (n(0)?.0, n(1)?.0, n(2)?.0);
                if c == 0 {
                    return Err(Trap::DivideByZero);
                }
                let (q, r) = (a * b / c, a * b % c);
                make(ty, q + u128::from(op == Op::MulDivUp && r != 0))?
            }
            Op::Shl | Op::Shr => {
                let ((a, top), (k, _)) = (n(0)?, n(1)?);
                if k >= u128::from(top.count_ones()) {
                    return Err(Trap::Shift);
                }
                // As the multiplication or division it stands for.
                let f = 1u128 << k;
                if op == Op::Shr {
                    make(ty, a / f)?
                } else if a > top / f {
                    return Err(Trap::Shift);
                } else {
                    make(ty, a * f)?
                }
            }
            Op::Widen | Op::Narrow | Op::Units | Op::ToAmount => make(ty, n(0)?.0)?,
            Op::Sqrt => {
                // Bisection: the largest r with r * r <= a.
                let a = n(0)?.0;
                let (mut lo, mut hi) = (0u128, 1u128 << 64);
                while hi - lo > 1 {
                    let m = (lo + hi) / 2;
                    if m <= a / m {
                        lo = m;
                    } else {
                        hi = m;
                    }
                }
                make(ty, lo)?
            }
            Op::Eq => Value::Bool(v.first() == v.get(1)),
            Op::Lt => Value::Bool(n(0)?.0 < n(1)?.0),
            Op::Le => Value::Bool(n(0)?.0 <= n(1)?.0),
            Op::Not => Value::Bool(first == Some(&Value::Bool(false))),
            Op::Sha3 => match first {
                Some(Value::Bytes(b)) => Value::Hash(sha3_256(b)),
                _ => return Err(Trap::Internal("bytes")),
            },
            Op::Len => match first {
                Some(Value::Bytes(b)) => Value::Int(b.len() as u64),
                Some(Value::List(b)) => Value::Int(b.len() as u64),
                _ => return Err(Trap::Internal("length")),
            },
            Op::ByteAt => match (first, v.get(1)) {
                (Some(Value::Bytes(b)), Some(i)) => {
                    Value::Int(u64::from(*b.get(index(i)?).ok_or(Trap::Index)?))
                }
                _ => return Err(Trap::Internal("bytes")),
            },
            Op::Get => match (first, v.get(1)) {
                (Some(Value::List(b)), Some(i)) => b.get(index(i)?).ok_or(Trap::Index)?.clone(),
                _ => return Err(Trap::Internal("list")),
            },
            Op::Pack => Value::Struct(v),
            Op::GetField => match first {
                Some(Value::Struct(s)) => s
                    .get(usize::from(imm))
                    .ok_or(Trap::Internal("field"))?
                    .clone(),
                _ => return Err(Trap::Internal("struct")),
            },
            Op::Now => Value::Time(self.env.now_ms),
            Op::SelfId => Value::Hash(self.env.id),
            Op::Signed => Value::Bool(
                self.env
                    .signers
                    .iter()
                    .any(|k| Some(&Value::Key(*k)) == first),
            ),
            Op::Supply => match ty {
                Type::Amount(a) => Value::Amount(self.supply(*a)?),
                _ => return Err(Trap::Internal("asset")),
            },
            Op::Paid | Op::PaidFor => {
                let (Type::Amount(a), Some(Value::Key(k))) = (ty, first) else {
                    return Err(Trap::Internal("paid"));
                };
                let want = args.get(1).zip(v.get(1)).map(|(e, v)| tag(&e.ty, v));
                let mut sum = 0u128;
                for x in &self.out.payments {
                    if x.asset == *a && x.to == *k && x.tag == want && x.into.is_none() {
                        sum += u128::from(x.amount);
                    }
                }
                make(ty, sum)?
            }
            Op::PaidInto => {
                let (Type::Amount(a), [Value::Hash(h), Value::Key(k)]) = (ty, v.as_slice()) else {
                    return Err(Trap::Internal("paid"));
                };
                let mut sum = 0u128;
                for x in &self.out.payments {
                    if x.asset == *a && x.to == *k && x.into == Some(*h) {
                        sum += u128::from(x.amount);
                    }
                }
                make(ty, sum)?
            }
            Op::Zero => match ty {
                Type::Coin(a) => Value::Coin {
                    asset: *a,
                    amount: 0,
                },
                _ => return Err(Trap::Internal("asset")),
            },
            Op::Owe => match (ty, v.as_slice()) {
                (Type::Owed(a), [Value::Key(to), Value::Amount(n), t]) => Value::Owed {
                    asset: *a,
                    to: *to,
                    amount: *n,
                    tag: tag(&args.get(2).ok_or(Trap::Internal("tag"))?.ty, t),
                },
                _ => return Err(Trap::Internal("owe")),
            },
            Op::MapHas => Value::Bool(
                self.load(imm, first.ok_or(Trap::Internal("key"))?)?
                    .is_some(),
            ),
            Op::MapGet => self
                .load(imm, first.ok_or(Trap::Internal("key"))?)?
                .ok_or(Trap::NoSuchEntry)?,
            _ => return Err(Trap::Internal("operation")),
        })
    }

    fn act(&mut self, op: Op, imm: u16, args: &[Expr], vars: &mut Vec<Option<Value>>) -> Res<()> {
        let bad = Trap::Internal("statement");
        // The first argument is a variable to change.
        if let (
            Op::Put | Op::Push | Op::RemoveAt,
            [Expr {
                kind: ExprKind::Var(at),
                ..
            }, x],
        ) = (op, args)
        {
            let x = self.expr(x, vars)?;
            let max = match self.args_type(args) {
                Some(Type::List(_, n)) => usize::from(*n),
                _ => 0,
            };
            let slot = vars
                .get_mut(*at)
                .and_then(Option::as_mut)
                .ok_or(bad.clone())?;
            return match (op, slot, x) {
                (Op::Put, Value::Coin { amount, .. }, Value::Coin { amount: n, .. }) => {
                    *amount = amount.checked_add(n).ok_or(Trap::Overflow)?;
                    Ok(())
                }
                (Op::Push, Value::List(l), x) => {
                    if l.len() == max {
                        return Err(Trap::Index);
                    }
                    l.push(x);
                    Ok(())
                }
                (Op::RemoveAt, Value::List(l), i) => {
                    let i = index(&i)?;
                    if i >= l.len() {
                        return Err(Trap::Index);
                    }
                    l.remove(i);
                    Ok(())
                }
                _ => Err(bad),
            };
        }
        let v = args
            .iter()
            .map(|e| self.expr(e, vars))
            .collect::<Res<Vec<_>>>()?;
        match (op, v.as_slice()) {
            (Op::Pay, [Value::Coin { asset, amount }, Value::Key(to)]) => {
                if *amount > 0 {
                    self.pay(*asset, *amount, *to, None, None)?;
                }
            }
            (Op::PayInto, [Value::Coin { asset, amount }, Value::Key(to), Value::Hash(into)]) => {
                if *amount > 0 {
                    self.pay(*asset, *amount, *to, None, Some(*into))?;
                }
            }
            (
                Op::Settle,
                [Value::Owed {
                    asset,
                    to,
                    amount,
                    tag,
                }, Value::Coin { amount: n, .. }],
            ) => {
                if n != amount {
                    return Err(Trap::WrongSettlement);
                }
                if self
                    .out
                    .payments
                    .iter()
                    .any(|p| p.tag.as_ref() == Some(tag))
                {
                    return Err(Trap::TagUsed);
                }
                self.pay(*asset, *n, *to, Some(tag.clone()), None)?;
            }
            (Op::Burn, [Value::Coin { asset, amount }]) => {
                let b = self.out.burned.get_mut(usize::from(*asset)).ok_or(bad)?;
                *b = b.checked_add(*amount).ok_or(Trap::Overflow)?;
            }
            (Op::Discard, [Value::Coin { amount, .. }]) => {
                if *amount != 0 {
                    return Err(Trap::NotEmpty);
                }
            }
            (Op::Retire, [Value::Right(_)]) => {}
            (Op::MapDel, [k]) => {
                if self.load(imm, k)?.is_none() {
                    return Err(Trap::NoSuchEntry);
                }
                self.store(imm, k, None)?;
            }
            _ => return Err(bad),
        }
        Ok(())
    }
    fn args_type<'e>(&self, args: &'e [Expr]) -> Option<&'e Type> {
        args.first().map(|e| &e.ty)
    }

    fn supply(&self, a: u8) -> Res<u64> {
        let i = usize::from(a);
        let g = |v: &[u64]| v.get(i).copied().unwrap_or(0);
        let now = u128::from(g(self.env.supply)) + u128::from(g(&self.out.minted));
        let now = now
            .checked_sub(u128::from(g(&self.out.burned)))
            .ok_or(Trap::Internal("supply"))?;
        u64::try_from(now).map_err(|_| Trap::Internal("supply"))
    }
    fn pay(
        &mut self,
        asset: u8,
        amount: u64,
        to: [u8; 32],
        tag: Option<Vec<u8>>,
        into: Option<[u8; 32]>,
    ) -> Res<()> {
        if self.out.payments.len() == bhram_vm::MAX_PAYMENTS {
            return Err(Trap::TooManyPayments);
        }
        self.out.payments.push(Payment {
            asset,
            amount,
            to,
            tag,
            into,
        });
        Ok(())
    }
    fn load(&self, m: u16, k: &Value) -> Res<Option<Value>> {
        let bad = || Trap::Internal("stored entry");
        let at = (u8::try_from(m).map_err(|_| bad())?, k.to_bytes());
        let raw = match self.out.writes.get(&at) {
            Some(w) => w.clone(),
            None => self.env.storage.get(at.0, &at.1),
        };
        let Some(raw) = raw else {
            return Ok(None);
        };
        let t = &self.p.maps.get(usize::from(m)).ok_or_else(bad)?.value;
        let mut r = Reader::new(&raw);
        self.shapes
            .decode_value(t, &mut r)
            .map(Some)
            .map_err(|_| bad())
    }
    fn store(&mut self, m: u16, k: &Value, v: Option<&Value>) -> Res<()> {
        let m = u8::try_from(m).map_err(|_| Trap::Internal("map"))?;
        self.out
            .writes
            .insert((m, k.to_bytes()), v.map(Value::to_bytes));
        if self.out.writes.len() > bhram_vm::MAX_WRITES {
            return Err(Trap::TooManyWrites);
        }
        Ok(())
    }
}

fn index(v: &Value) -> Res<usize> {
    usize::try_from(number(v)?.0).map_err(|_| Trap::Index)
}
fn inside<'v>(v: &'v mut Value, path: &[usize]) -> Res<&'v mut Value> {
    let Some((i, rest)) = path.split_first() else {
        return Ok(v);
    };
    match v {
        Value::Struct(x) | Value::List(x) => inside(x.get_mut(*i).ok_or(Trap::Index)?, rest),
        _ => Err(Trap::Internal("path")),
    }
}
fn coin(v: Option<&Value>) -> Res<(u8, u64)> {
    match v {
        Some(Value::Coin { asset, amount }) => Ok((*asset, *amount)),
        _ => Err(Trap::Internal("coin")),
    }
}
fn tag(t: &Type, v: &Value) -> Vec<u8> {
    let mut kind = Vec::new();
    t.encode(&mut kind);
    [kind, v.to_bytes()].concat()
}

/// Give a program's fields names, for people.
pub(crate) fn named(p: &Package, fields: &[Field], v: &[Value]) -> Vec<(String, String)> {
    fields
        .iter()
        .zip(v)
        .map(|(f, v)| (f.name.clone(), crate::show_value(p, &f.ty, v)))
        .collect()
}
