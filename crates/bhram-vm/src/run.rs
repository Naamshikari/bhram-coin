//! The interpreter: one action from start to end.
//!
//! Give it a verified package. With an unverified one it still cannot
//! panic, run for long or make coins: every register access, type and
//! amount is checked again here, and [`Trap::Internal`] is returned where
//! the verifier would have refused the code.

use crate::code::{Block, Instr, Op, Reg};
use crate::cost;
use crate::types::*;
use crate::verify::registers;
use crate::*;
use bhram_core::hash::sha3_256;
use bhram_core::Reader;
use std::collections::BTreeMap;
use std::fmt;

/// Why a call was refused. Nothing it did is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trap {
    /// A check of the program failed; its message.
    Failed(String),
    /// A result does not fit its type, or would be below zero.
    Overflow,
    DivideByZero,
    /// A shift would cut off set bits, or is wider than the number.
    Shift,
    /// No such element, or the list is full.
    Index,
    /// A loop would run more often than it may.
    LoopTooLong,
    NotEnough,
    /// A coin that must be empty is not.
    NotEmpty,
    OverCap,
    /// A coin does not match the debt it should settle.
    WrongSettlement,
    /// The same tag twice in one call.
    TagUsed,
    NoSuchEntry,
    TooManyPayments,
    TooManyWrites,
    OutOfCost,
    OutOfMemory,
    /// Not possible for a verified package.
    Internal(&'static str),
}
impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Failed(m) => return write!(f, "refused: {m}"),
            Self::Overflow => "a number does not fit",
            Self::DivideByZero => "division by zero",
            Self::Shift => "a shift would lose bits",
            Self::Index => "no such place in the list",
            Self::LoopTooLong => "a loop would run too often",
            Self::NotEnough => "the coin is smaller than the amount taken",
            Self::NotEmpty => "the coin is not empty",
            Self::OverCap => "above the asset's cap",
            Self::WrongSettlement => "the coin is not exactly the amount owed",
            Self::TagUsed => "this payment tag was already used in this call",
            Self::NoSuchEntry => "no such map entry",
            Self::TooManyPayments => "too many payments in one call",
            Self::TooManyWrites => "too many map changes in one call",
            Self::OutOfCost => "cost limit reached",
            Self::OutOfMemory => "memory limit reached",
            Self::Internal(m) => return write!(f, "internal: {m}"),
        })
    }
}
impl std::error::Error for Trap {}

/// Map entries of the contract, encoded.
pub trait Storage {
    fn get(&self, map: u8, key: &[u8]) -> Option<Vec<u8>>;
}
pub struct NoStorage;
impl Storage for NoStorage {
    fn get(&self, _: u8, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// Everything a program can know.
pub struct Env<'a> {
    pub now_ms: u64,
    /// This contract's id.
    pub id: [u8; 32],
    /// Keys that signed the transaction and lent it to this call.
    pub signers: &'a [[u8; 32]],
    /// Supply of each asset of the package; only own ones are read.
    pub supply: &'a [u64],
    pub storage: &'a dyn Storage,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Instance {
    pub terms: Vec<Value>,
    pub state: Vec<Value>,
    /// One amount per held field; 0 for a mint right.
    pub holds: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry<'a> {
    Create,
    Action(u8, &'a Instance),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    pub asset: u8,
    pub amount: u64,
    pub to: [u8; 32],
    /// Type and encoding of the tag of a settled debt.
    pub tag: Option<Vec<u8>>,
    /// The contract it should go into. If that one does not take it, it is
    /// an ordinary payment to `to`.
    pub into: Option<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The contract afterwards, or `None` if it closed.
    pub instance: Option<Instance>,
    pub payments: Vec<Payment>,
    /// Per asset of the package.
    pub minted: Vec<u64>,
    pub burned: Vec<u64>,
    /// Changed map entries; `None` removes.
    pub writes: BTreeMap<(u8, Vec<u8>), Option<Vec<u8>>>,
    pub cost: u64,
    /// Most memory in use at once, in cells.
    pub cells: u64,
}

enum Flow {
    Next,
    Return(Vec<Value>),
    Keep,
    Close,
}

type Res<T> = Result<T, Trap>;
fn bug<T>(m: &'static str) -> Res<T> {
    Err(Trap::Internal(m))
}

struct Frame<'p> {
    types: Vec<&'p Type>,
    slots: Vec<Option<Value>>,
}
impl Frame<'_> {
    fn get(&self, r: Reg) -> Res<&Value> {
        match self.slots.get(usize::from(r)) {
            Some(Some(v)) => Ok(v),
            _ => bug("empty register"),
        }
    }
    fn get_mut(&mut self, r: Reg) -> Res<&mut Value> {
        match self.slots.get_mut(usize::from(r)) {
            Some(Some(v)) => Ok(v),
            _ => bug("empty register"),
        }
    }
    fn data(&self, r: Reg) -> Res<Value> {
        match self.get(r)? {
            Value::Coin { .. } | Value::Right(_) | Value::Owed { .. } => bug("copy of a coin"),
            v => Ok(v.clone()),
        }
    }
    fn take(&mut self, r: Reg) -> Res<Value> {
        match self.slots.get_mut(usize::from(r)).map(Option::take) {
            Some(Some(v)) => Ok(v),
            _ => bug("empty register"),
        }
    }
    /// Data stays, a linear value moves.
    fn give(&mut self, r: Reg) -> Res<Value> {
        if self.ty(r)?.linear() {
            self.take(r)
        } else {
            self.data(r)
        }
    }
    fn set(&mut self, r: Reg, v: Value) -> Res<()> {
        let linear = self.ty(r)?.linear();
        match self.slots.get_mut(usize::from(r)) {
            Some(s) if linear && s.is_some() => bug("overwritten coin"),
            Some(s) => {
                *s = Some(v);
                Ok(())
            }
            None => bug("unknown register"),
        }
    }
    fn ty(&self, r: Reg) -> Res<&Type> {
        match self.types.get(usize::from(r)) {
            Some(t) => Ok(t),
            None => bug("unknown register"),
        }
    }
    fn int(&self, r: Reg) -> Res<u64> {
        match self.get(r)? {
            Value::Int(n) => Ok(*n),
            _ => bug("not an Int"),
        }
    }
    fn amount(&self, r: Reg) -> Res<u64> {
        match self.get(r)? {
            Value::Amount(n) => Ok(*n),
            _ => bug("not an Amount"),
        }
    }
    fn bool(&self, r: Reg) -> Res<bool> {
        match self.get(r)? {
            Value::Bool(b) => Ok(*b),
            _ => bug("not a Bool"),
        }
    }
    fn key(&self, r: Reg) -> Res<[u8; 32]> {
        match self.get(r)? {
            Value::Key(k) => Ok(*k),
            _ => bug("not a Key"),
        }
    }
    fn scalar(&self, r: Reg) -> Res<&Value> {
        match self.get(r)? {
            Value::Coin { .. } | Value::Right(_) | Value::Owed { .. } => bug("not data"),
            Value::Struct(_) | Value::List(_) | Value::Bytes(_) => bug("not a simple value"),
            v => Ok(v),
        }
    }
    /// The type decides which asset a new coin or amount is of.
    fn asset(&self, r: Reg) -> Res<u8> {
        match self.ty(r)? {
            Type::Coin(a) | Type::Amount(a) | Type::Owed(a) => Ok(*a),
            _ => bug("no asset"),
        }
    }
    fn coin(&mut self, r: Reg) -> Res<(u8, &mut u64)> {
        match self.get_mut(r)? {
            Value::Coin { asset, amount } => Ok((*asset, amount)),
            _ => bug("not a coin"),
        }
    }
    fn take_coin(&mut self, r: Reg) -> Res<(u8, u64)> {
        match self.take(r)? {
            Value::Coin { asset, amount } => Ok((asset, amount)),
            _ => bug("not a coin"),
        }
    }
}

struct Machine<'p, 'e> {
    p: &'p Package,
    env: &'e Env<'e>,
    sizes: Sizes,
    out: Outcome,
    limit: u64,
    memory: u64,
    /// Room each function needs, added up when it is first called.
    rooms: Vec<Option<u64>>,
}

/// Run one action. `args` must have the types of its parameters, as
/// [`Package::decode_values`] returns them.
pub fn run(p: &Package, entry: Entry<'_>, args: Vec<Value>, env: &Env<'_>) -> Res<Outcome> {
    let (f, before) = match entry {
        Entry::Create => (&p.create, None),
        Entry::Action(i, inst) => match p.actions.get(usize::from(i)) {
            Some(f) => (f, Some(inst)),
            None => return bug("unknown action"),
        },
    };
    let mut slots: Vec<Option<Value>> = Vec::new();
    // Coins that come in, to compare with those that go out.
    let mut came = vec![0u128; p.assets.len()];
    let count = |came: &mut Vec<u128>, a: u8, n: u64| match came.get_mut(usize::from(a)) {
        Some(c) => {
            *c += u128::from(n);
            Ok(())
        }
        None => bug("unknown asset"),
    };
    match before {
        Some(i) => {
            if (i.terms.len(), i.state.len(), i.holds.len())
                != (p.terms.len(), p.state.len(), p.holds.len())
            {
                return bug("instance does not fit the package");
            }
            slots.extend(i.terms.iter().chain(&i.state).cloned().map(Some));
            for (f, n) in p.holds.iter().zip(&i.holds) {
                slots.push(Some(match f.ty {
                    Type::Coin(asset) => {
                        count(&mut came, asset, *n)?;
                        Value::Coin { asset, amount: *n }
                    }
                    Type::Right(a) => Value::Right(a),
                    _ => return bug("held value"),
                }));
            }
        }
        None => {
            slots.resize(p.terms.len() + p.state.len(), None);
            slots.extend(p.holds.iter().map(|f| match f.ty {
                Type::Right(a) => Some(Value::Right(a)),
                _ => None,
            }));
        }
    }
    if args.len() != f.params.len() {
        return bug("wrong number of arguments");
    }
    for a in args {
        if let Value::Coin { asset, amount } = &a {
            count(&mut came, *asset, *amount)?;
        }
        slots.push(Some(a));
    }
    let types = registers(p, f, false);
    slots.resize(types.len(), None);
    let mut m = Machine {
        p,
        env,
        sizes: p.sizes(),
        out: Outcome {
            instance: None,
            payments: Vec::new(),
            minted: vec![0; p.assets.len()],
            burned: vec![0; p.assets.len()],
            writes: BTreeMap::new(),
            cost: 0,
            cells: 0,
        },
        limit: f.cost.min(MAX_ACTION_COST),
        memory: 0,
        rooms: vec![None; p.funcs.len()],
    };
    m.charge(cost::START)?;
    let room = m.room(&types);
    m.enter(room)?;
    let mut frame = Frame { types, slots };
    match m.block(&mut frame, &f.body, 0)? {
        Flow::Keep => {
            let data = p.terms.len() + p.state.len();
            let mut now = Vec::new();
            for s in frame.slots.iter_mut().take(data) {
                now.push(s.take().ok_or(Trap::Internal("empty field at the end"))?);
            }
            let state = now.split_off(p.terms.len());
            let mut holds = Vec::new();
            for (f, s) in p.holds.iter().zip(frame.slots.iter_mut().skip(data)) {
                holds.push(match (&f.ty, s.take()) {
                    (Type::Coin(a), Some(Value::Coin { asset, amount })) if *a == asset => amount,
                    (Type::Right(a), Some(Value::Right(b))) if *a == b => 0,
                    _ => return bug("held coin missing at the end"),
                });
            }
            m.out.instance = Some(Instance {
                terms: now,
                state,
                holds,
            });
        }
        Flow::Close if before.is_some() => {}
        _ => return bug("an action must end with keep or close"),
    }
    if frame
        .slots
        .iter()
        .flatten()
        .any(|v| matches!(v, Value::Coin { .. } | Value::Right(_) | Value::Owed { .. }))
    {
        return bug("a coin would be lost");
    }
    balance(p, &m.out, came)?;
    Ok(m.out)
}

/// Recount: for every asset, what came in or was minted is what is
/// held, paid or burned. Uses only the result, not how it was reached.
fn balance(p: &Package, out: &Outcome, mut came: Vec<u128>) -> Res<()> {
    let mut went = vec![0u128; p.assets.len()];
    let mut add = |a: u8, n: u64| match went.get_mut(usize::from(a)) {
        Some(w) => {
            *w += u128::from(n);
            Ok(())
        }
        None => bug("unknown asset"),
    };
    for x in &out.payments {
        add(x.asset, x.amount)?;
    }
    if let Some(i) = &out.instance {
        for (f, n) in p.holds.iter().zip(&i.holds) {
            if let Type::Coin(a) = f.ty {
                add(a, *n)?;
            }
        }
    }
    for (w, b) in went.iter_mut().zip(&out.burned) {
        *w += u128::from(*b);
    }
    for ((c, m), a) in came.iter_mut().zip(&out.minted).zip(&p.assets) {
        if *m != 0 && !matches!(a, Asset::Own { .. }) {
            return bug("minted a foreign asset");
        }
        *c += u128::from(*m);
    }
    if came != went {
        return bug("coins do not add up");
    }
    Ok(())
}

impl<'p> Machine<'p, '_> {
    fn charge(&mut self, n: u64) -> Res<()> {
        self.out.cost = self.out.cost.saturating_add(n);
        if self.out.cost > self.limit {
            return Err(Trap::OutOfCost);
        }
        Ok(())
    }
    /// Every register at its largest. Exact and the same on every machine.
    fn room(&self, types: &[&Type]) -> u64 {
        types
            .iter()
            .fold(0u64, |s, t| s.saturating_add(self.sizes.cells(t)))
    }
    fn enter(&mut self, room: u64) -> Res<()> {
        self.memory = self.memory.saturating_add(room);
        if self.memory > MAX_MEMORY_CELLS {
            return Err(Trap::OutOfMemory);
        }
        self.out.cells = self.out.cells.max(self.memory);
        Ok(())
    }

    fn block(&mut self, f: &mut Frame<'p>, b: &'p Block, calls: usize) -> Res<Flow> {
        for i in b {
            let flow = match i {
                Instr::Op { op, imm, regs } => self.op(f, *op, *imm, regs, calls)?,
                Instr::Const { d, raw } => {
                    self.charge(cost::literal(raw.len()))?;
                    let mut r = Reader::new(raw);
                    let t = f.ty(*d)?;
                    if t.linear() {
                        return bug("a coin from a literal");
                    }
                    let v = match self.p.decode_value(t, &mut r) {
                        Ok(v) if r.remaining() == 0 => v,
                        _ => return bug("literal"),
                    };
                    f.set(*d, v)?;
                    Flow::Next
                }
                Instr::If { cond, yes, no } => {
                    self.charge(cost::IF)?;
                    let side = if f.bool(*cond)? { yes } else { no };
                    self.block(f, side, calls)?
                }
                Instr::Loop {
                    i,
                    count,
                    max,
                    body,
                } => {
                    self.charge(cost::IF)?;
                    let n = f.int(*count)?;
                    if n > u64::from(*max) {
                        return Err(Trap::LoopTooLong);
                    }
                    let mut flow = Flow::Next;
                    for k in 0..n {
                        self.charge(cost::ROUND)?;
                        f.set(*i, Value::Int(k))?;
                        flow = self.block(f, body, calls)?;
                        if !matches!(flow, Flow::Next) {
                            break;
                        }
                    }
                    flow
                }
            };
            if !matches!(flow, Flow::Next) {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    fn op(&mut self, f: &mut Frame<'p>, op: Op, imm: u16, regs: &[Reg], calls: usize) -> Res<Flow> {
        let mut flow = Flow::Next;
        match (op, regs) {
            (Op::Call, _) => return self.call(f, imm, regs, calls),
            (Op::Add | Op::Sub | Op::Mul | Op::DivDown | Op::DivUp | Op::Rem, [d, a, b]) => {
                let v = arithmetic(op, f.get(*a)?, f.get(*b)?)?;
                f.set(*d, v)?;
            }
            (Op::MulDivDown | Op::MulDivUp, [d, a, b, c]) => {
                let n = |r: Reg| match f.get(r)? {
                    Value::Int(n) | Value::Amount(n) => Ok(u128::from(*n)),
                    _ => bug("mul_div"),
                };
                let (x, y, z) = (n(*a)?, n(*b)?, n(*c)?);
                // Two 64-bit factors always fit into 128 bits.
                let product = x * y;
                let q = if op == Op::MulDivDown {
                    product.checked_div(z)
                } else {
                    product.checked_div(z).map(|_| product.div_ceil(z))
                };
                let q = q.ok_or(Trap::DivideByZero)?;
                let q = u64::try_from(q).map_err(|_| Trap::Overflow)?;
                let v = match f.get(*a)? {
                    Value::Int(_) => Value::Int(q),
                    _ => Value::Amount(q),
                };
                f.set(*d, v)?;
            }
            (Op::Shl | Op::Shr, [d, a, n]) => {
                let n = u32::try_from(f.int(*n)?).map_err(|_| Trap::Shift)?;
                let v = match (f.get(*a)?, op) {
                    (Value::Int(x), Op::Shl) => x
                        .checked_shl(n)
                        .filter(|y| y.checked_shr(n) == Some(*x))
                        .map(Value::Int),
                    (Value::Wide(x), Op::Shl) => x
                        .checked_shl(n)
                        .filter(|y| y.checked_shr(n) == Some(*x))
                        .map(Value::Wide),
                    (Value::Int(x), _) => x.checked_shr(n).map(Value::Int),
                    (Value::Wide(x), _) => x.checked_shr(n).map(Value::Wide),
                    _ => return bug("shift"),
                };
                f.set(*d, v.ok_or(Trap::Shift)?)?;
            }
            (
                Op::Widen | Op::Narrow | Op::Units | Op::ToAmount | Op::Sqrt | Op::Not | Op::Sha3,
                [d, a],
            ) => {
                let v = match (op, f.get(*a)?) {
                    (Op::Widen, Value::Int(n)) => Value::Wide(u128::from(*n)),
                    (Op::Narrow, Value::Wide(n)) => {
                        Value::Int(u64::try_from(*n).map_err(|_| Trap::Overflow)?)
                    }
                    (Op::Units, Value::Amount(n)) => Value::Int(*n),
                    (Op::ToAmount, Value::Int(n)) => Value::Amount(*n),
                    (Op::Sqrt, Value::Int(n)) => Value::Int(n.isqrt()),
                    (Op::Sqrt, Value::Wide(n)) => {
                        Value::Int(u64::try_from(n.isqrt()).map_err(|_| Trap::Overflow)?)
                    }
                    (Op::Not, Value::Bool(b)) => Value::Bool(!b),
                    (Op::Sha3, Value::Bytes(b)) => Value::Hash(sha3_256(b)),
                    _ => return bug("conversion"),
                };
                f.set(*d, v)?;
            }
            (Op::Eq, [d, a, b]) => {
                let (a, b) = (f.get(*a)?, f.get(*b)?);
                if matches!(a, Value::Coin { .. } | Value::Right(_) | Value::Owed { .. }) {
                    return bug("compared coins");
                }
                let v = Value::Bool(a == b);
                f.set(*d, v)?;
            }
            (Op::Lt | Op::Le, [d, a, b]) => {
                let o = match (f.get(*a)?, f.get(*b)?) {
                    (Value::Int(x), Value::Int(y))
                    | (Value::Time(x), Value::Time(y))
                    | (Value::Amount(x), Value::Amount(y)) => x.cmp(y),
                    (Value::Wide(x), Value::Wide(y)) => x.cmp(y),
                    _ => return bug("order"),
                };
                let v = if op == Op::Lt { o.is_lt() } else { o.is_le() };
                f.set(*d, Value::Bool(v))?;
            }
            (Op::Copy, [d, a]) => {
                let v = f.data(*a)?;
                f.set(*d, v)?;
            }
            (Op::Move, [d, a]) => {
                let v = f.take(*a)?;
                f.set(*d, v)?;
            }
            (Op::Len, [d, a]) => {
                let n = match f.get(*a)? {
                    Value::Bytes(b) => b.len(),
                    Value::List(l) => l.len(),
                    _ => return bug("length"),
                };
                f.set(*d, Value::Int(n as u64))?;
            }
            (Op::ByteAt, [d, a, i]) => {
                let i = f.int(*i)?;
                let b = match f.get(*a)? {
                    Value::Bytes(b) => usize::try_from(i).ok().and_then(|i| b.get(i)).copied(),
                    _ => return bug("bytes"),
                };
                f.set(*d, Value::Int(u64::from(b.ok_or(Trap::Index)?)))?;
            }
            (Op::Get, [d, l, i]) => {
                let i = f.int(*i)?;
                let v = match f.get(*l)? {
                    Value::List(v) => usize::try_from(i).ok().and_then(|i| v.get(i)).cloned(),
                    _ => return bug("list"),
                };
                f.set(*d, v.ok_or(Trap::Index)?)?;
            }
            (Op::Set, [l, i, v]) => {
                let (i, v) = (f.int(*i)?, f.data(*v)?);
                match f.get_mut(*l)? {
                    Value::List(x) => {
                        let at = usize::try_from(i).ok().and_then(|i| x.get_mut(i));
                        *at.ok_or(Trap::Index)? = v;
                    }
                    _ => return bug("list"),
                }
            }
            (Op::Push, [l, v]) => {
                let v = f.data(*v)?;
                let Type::List(_, max) = f.ty(*l)? else {
                    return bug("list");
                };
                let max = usize::from(*max);
                match f.get_mut(*l)? {
                    Value::List(x) if x.len() < max => x.push(v),
                    Value::List(_) => return Err(Trap::Index),
                    _ => return bug("list"),
                }
            }
            (Op::RemoveAt, [l, i]) => {
                let i = f.int(*i)?;
                match f.get_mut(*l)? {
                    Value::List(x) => {
                        let i = usize::try_from(i).ok().filter(|i| *i < x.len());
                        x.remove(i.ok_or(Trap::Index)?);
                    }
                    _ => return bug("list"),
                }
            }
            (Op::Pack, [d, values @ ..]) => {
                let v = values.iter().map(|r| f.data(*r)).collect::<Res<_>>()?;
                f.set(*d, Value::Struct(v))?;
            }
            (Op::GetField, [d, s]) => {
                let v = match f.get(*s)? {
                    Value::Struct(v) => v.get(usize::from(imm)).cloned(),
                    _ => None,
                };
                f.set(*d, v.ok_or(Trap::Internal("field"))?)?;
            }
            (Op::SetField, [s, v]) => {
                let v = f.data(*v)?;
                let at = match f.get_mut(*s)? {
                    Value::Struct(x) => x.get_mut(usize::from(imm)),
                    _ => None,
                };
                *at.ok_or(Trap::Internal("field"))? = v;
            }
            (Op::Now, [d]) => f.set(*d, Value::Time(self.env.now_ms))?,
            (Op::SelfId, [d]) => f.set(*d, Value::Hash(self.env.id))?,
            (Op::Supply, [d]) => {
                let n = self.supply(f.asset(*d)?)?;
                f.set(*d, Value::Amount(n))?;
            }
            (Op::Signed, [d, k]) => {
                let k = f.key(*k)?;
                f.set(*d, Value::Bool(self.env.signers.contains(&k)))?;
            }
            (Op::Paid, [d, k]) => self.paid(f, *d, *k, None, None)?,
            (Op::PaidFor, [d, k, t]) => {
                let tag = tag(f.ty(*t)?, f.scalar(*t)?);
                self.paid(f, *d, *k, Some(tag), None)?;
            }
            (Op::PaidInto, [d, h, k]) => {
                let Value::Hash(into) = f.scalar(*h)? else {
                    return bug("not a contract's number");
                };
                let into = *into;
                self.paid(f, *d, *k, None, Some(into))?;
            }
            (Op::ValueOf, [d, c]) => {
                let n = *f.coin(*c)?.1;
                f.set(*d, Value::Amount(n))?;
            }
            (Op::Take, [d, c, n]) => {
                let n = f.amount(*n)?;
                let (asset, left) = f.coin(*c)?;
                *left = left.checked_sub(n).ok_or(Trap::NotEnough)?;
                f.set(*d, Value::Coin { asset, amount: n })?;
            }
            (Op::Put, [c, other]) => {
                let (a, n) = f.take_coin(*other)?;
                let (b, sum) = f.coin(*c)?;
                if a != b {
                    return bug("two assets in one coin");
                }
                *sum = sum.checked_add(n).ok_or(Trap::Overflow)?;
            }
            (Op::Zero, [d]) => {
                let asset = f.asset(*d)?;
                f.set(*d, Value::Coin { asset, amount: 0 })?;
            }
            (Op::Discard, [c]) => {
                if f.take_coin(*c)?.1 != 0 {
                    return Err(Trap::NotEmpty);
                }
            }
            (Op::Mint, [d, r, n]) => {
                let n = f.amount(*n)?;
                let Value::Right(asset) = *f.get(*r)? else {
                    return bug("not a mint right");
                };
                let Some(Asset::Own { cap, .. }) = self.p.assets.get(usize::from(asset)) else {
                    return bug("minted a foreign asset");
                };
                let now = self.supply(asset)?.checked_add(n);
                if now.is_none_or(|s| s > *cap) {
                    return Err(Trap::OverCap);
                }
                bump(&mut self.out.minted, asset, n)?;
                f.set(*d, Value::Coin { asset, amount: n })?;
            }
            (Op::Burn, [c]) => {
                let (asset, n) = f.take_coin(*c)?;
                bump(&mut self.out.burned, asset, n)?;
            }
            (Op::Retire, [r]) => {
                if !matches!(f.take(*r)?, Value::Right(_)) {
                    return bug("not a mint right");
                }
            }
            (Op::Pay, [c, k]) => {
                let to = f.key(*k)?;
                let (asset, amount) = f.take_coin(*c)?;
                self.pay(asset, amount, to, None, None)?;
            }
            (Op::PayInto, [c, k, h]) => {
                let to = f.key(*k)?;
                let Value::Hash(into) = f.scalar(*h)? else {
                    return bug("not a contract's number");
                };
                let into = *into;
                let (asset, amount) = f.take_coin(*c)?;
                self.pay(asset, amount, to, None, Some(into))?;
            }
            (Op::Owe, [d, k, n, t]) => {
                let v = Value::Owed {
                    asset: f.asset(*d)?,
                    to: f.key(*k)?,
                    amount: f.amount(*n)?,
                    tag: tag(f.ty(*t)?, f.scalar(*t)?),
                };
                f.set(*d, v)?;
            }
            (Op::Settle, [o, c]) => {
                let Value::Owed {
                    asset,
                    to,
                    amount,
                    tag,
                } = f.take(*o)?
                else {
                    return bug("not a debt");
                };
                let (a, n) = f.take_coin(*c)?;
                if a != asset {
                    return bug("a debt paid in another asset");
                }
                if n != amount {
                    return Err(Trap::WrongSettlement);
                }
                let same = |x: &Payment| x.tag.as_ref() == Some(&tag);
                if self.out.payments.iter().any(same) {
                    return Err(Trap::TagUsed);
                }
                self.pay(asset, n, to, Some(tag), None)?;
            }
            (Op::MapHas, [d, k]) => {
                let v = self.entry(imm, f.scalar(*k)?)?.is_some();
                f.set(*d, Value::Bool(v))?;
            }
            (Op::MapGet, [d, k]) => {
                let raw = self.entry(imm, f.scalar(*k)?)?.ok_or(Trap::NoSuchEntry)?;
                let mut r = Reader::new(&raw);
                let v = self.p.decode_value(f.ty(*d)?, &mut r);
                match v {
                    Ok(v) if r.remaining() == 0 => f.set(*d, v)?,
                    _ => return bug("stored entry"),
                }
            }
            (Op::MapPut, [k, v]) => {
                let key = f.scalar(*k)?.to_bytes();
                let v = f.data(*v)?.to_bytes();
                self.store(imm, key, Some(v))?;
            }
            (Op::MapDel, [k]) => {
                let k = f.scalar(*k)?;
                if self.entry(imm, k)?.is_none() {
                    return Err(Trap::NoSuchEntry);
                }
                let key = k.to_bytes();
                self.store(imm, key, None)?;
            }
            (Op::Check, [c]) => {
                if !f.bool(*c)? {
                    return Err(self.failed(imm));
                }
            }
            (Op::Stop, []) => return Err(self.failed(imm)),
            (Op::Return, _) => {
                let v = regs.iter().map(|r| f.give(*r)).collect::<Res<Vec<_>>>()?;
                let size: u64 = v.iter().map(Value::cells).sum();
                self.charge(cost::of(op, 1, 0, |_| size))?;
                return Ok(Flow::Return(v));
            }
            (Op::Keep, []) => flow = Flow::Keep,
            (Op::Close, []) => flow = Flow::Close,
            _ => return bug("malformed instruction"),
        }
        self.charge(cost::of(op, regs.len(), 0, |i| {
            regs.get(i)
                .and_then(|r| f.get(*r).ok())
                .map_or(0, Value::cells)
        }))?;
        Ok(flow)
    }

    fn call(&mut self, f: &mut Frame<'p>, imm: u16, regs: &[Reg], calls: usize) -> Res<Flow> {
        let Some(g) = self.p.funcs.get(usize::from(imm)) else {
            return bug("unknown function");
        };
        if calls >= MAX_CALL_DEPTH {
            return bug("calls nested too deeply");
        }
        let Some((args, dst)) = regs.split_at_checked(g.params.len()) else {
            return bug("arguments");
        };
        let mut slots = Vec::new();
        let mut size = 0u64;
        for r in args {
            let v = f.give(*r)?;
            size = size.saturating_add(v.cells());
            slots.push(Some(v));
        }
        let types = registers(self.p, g, true);
        self.charge(cost::of(Op::Call, 1, types.len(), |_| size))?;
        slots.resize(types.len(), None);
        let known = self.rooms.get(usize::from(imm)).copied().flatten();
        let reserved = known.unwrap_or_else(|| self.room(&types));
        if let Some(r) = self.rooms.get_mut(usize::from(imm)) {
            *r = Some(reserved);
        }
        self.enter(reserved)?;
        let mut inner = Frame { types, slots };
        let Flow::Return(values) = self.block(&mut inner, &g.body, calls + 1)? else {
            return bug("function without a result");
        };
        self.memory = self.memory.saturating_sub(reserved);
        let linear =
            |v: &Value| matches!(v, Value::Coin { .. } | Value::Right(_) | Value::Owed { .. });
        if inner.slots.iter().flatten().any(linear) {
            return bug("a coin would be lost");
        }
        if values.len() != dst.len() {
            return bug("results");
        }
        for (r, v) in dst.iter().zip(values) {
            f.set(*r, v)?;
        }
        Ok(Flow::Next)
    }

    fn failed(&self, i: u16) -> Trap {
        match self.p.messages.get(usize::from(i)) {
            Some(m) => Trap::Failed(m.clone()),
            None => Trap::Internal("message"),
        }
    }
    /// Supply before the call and what the call changed so far.
    fn supply(&self, asset: u8) -> Res<u64> {
        let i = usize::from(asset);
        let (Some(s), Some(m), Some(b)) = (
            self.env.supply.get(i),
            self.out.minted.get(i),
            self.out.burned.get(i),
        ) else {
            return bug("unknown asset");
        };
        s.checked_add(*m)
            .and_then(|s| s.checked_sub(*b))
            .ok_or(Trap::Internal("supply"))
    }
    fn paid(
        &self,
        f: &mut Frame<'_>,
        d: Reg,
        k: Reg,
        tag: Option<Vec<u8>>,
        into: Option<[u8; 32]>,
    ) -> Res<()> {
        let (asset, to) = (f.asset(d)?, f.key(k)?);
        let sum = self
            .out
            .payments
            .iter()
            .filter(|p| p.asset == asset && p.to == to && p.tag == tag && p.into == into)
            .try_fold(0u64, |s, p| s.checked_add(p.amount));
        f.set(d, Value::Amount(sum.ok_or(Trap::Overflow)?))
    }
    /// An empty coin makes no payment.
    fn pay(
        &mut self,
        asset: u8,
        amount: u64,
        to: [u8; 32],
        tag: Option<Vec<u8>>,
        into: Option<[u8; 32]>,
    ) -> Res<()> {
        if amount == 0 && tag.is_none() {
            return Ok(());
        }
        if self.out.payments.len() >= MAX_PAYMENTS {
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
    fn map(&self, i: u16) -> Res<u8> {
        match u8::try_from(i) {
            Ok(m) if usize::from(m) < self.p.maps.len() => Ok(m),
            _ => bug("unknown map"),
        }
    }
    fn entry(&self, map: u16, k: &Value) -> Res<Option<Vec<u8>>> {
        let at = (self.map(map)?, k.to_bytes());
        Ok(match self.out.writes.get(&at) {
            Some(w) => w.clone(),
            None => self.env.storage.get(at.0, &at.1),
        })
    }
    fn store(&mut self, map: u16, key: Vec<u8>, v: Option<Vec<u8>>) -> Res<()> {
        let at = (self.map(map)?, key);
        self.out.writes.insert(at, v);
        if self.out.writes.len() > MAX_WRITES {
            return Err(Trap::TooManyWrites);
        }
        Ok(())
    }
}

fn bump(v: &mut [u64], asset: u8, n: u64) -> Res<()> {
    match v.get_mut(usize::from(asset)) {
        Some(x) => {
            *x = x.checked_add(n).ok_or(Trap::Overflow)?;
            Ok(())
        }
        None => bug("unknown asset"),
    }
}

/// Type and value, both encoded: `1`, a time of 1 and the second variant
/// of any enum are all different tags.
fn tag(t: &Type, v: &Value) -> Vec<u8> {
    let mut o = Vec::new();
    t.encode(&mut o);
    v.encode(&mut o);
    o
}

fn arithmetic(op: Op, a: &Value, b: &Value) -> Res<Value> {
    fn whole(op: Op, x: u64, y: u64) -> Res<u64> {
        match op {
            Op::Add => x.checked_add(y),
            Op::Sub => x.checked_sub(y),
            Op::Mul => x.checked_mul(y),
            _ if y == 0 => return Err(Trap::DivideByZero),
            Op::DivDown => x.checked_div(y),
            Op::DivUp => Some(x.div_ceil(y)),
            _ => x.checked_rem(y),
        }
        .ok_or(Trap::Overflow)
    }
    Ok(match (a, b, op) {
        (Value::Int(x), Value::Int(y), _) => Value::Int(whole(op, *x, *y)?),
        (Value::Wide(x), Value::Wide(y), _) => Value::Wide(
            match op {
                Op::Add => x.checked_add(*y),
                Op::Sub => x.checked_sub(*y),
                Op::Mul => x.checked_mul(*y),
                _ if *y == 0 => return Err(Trap::DivideByZero),
                Op::DivDown => x.checked_div(*y),
                Op::DivUp => Some(x.div_ceil(*y)),
                _ => x.checked_rem(*y),
            }
            .ok_or(Trap::Overflow)?,
        ),
        (Value::Amount(x), Value::Amount(y), Op::Add | Op::Sub) => {
            Value::Amount(whole(op, *x, *y)?)
        }
        (Value::Amount(x), Value::Int(y), Op::Mul | Op::DivDown | Op::DivUp | Op::Rem) => {
            Value::Amount(whole(op, *x, *y)?)
        }
        (Value::Time(x), Value::Int(y), Op::Add | Op::Sub) => Value::Time(whole(op, *x, *y)?),
        (Value::Time(x), Value::Time(y), Op::Sub) => Value::Int(whole(op, *x, *y)?),
        _ => return bug("arithmetic"),
    })
}
