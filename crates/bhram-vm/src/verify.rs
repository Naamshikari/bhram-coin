//! The verifier. Everything the network relies on is decided here, from
//! the package alone:
//!
//! * every register is read with the right type and never before it was
//!   written;
//! * a coin, mint right or debt is used exactly once on every path;
//! * loops have a stated maximum, calls only go to earlier functions;
//! * the stated effects, cost and memory are the real worst case.
//!
//! One pass over the code, and the work per instruction is bounded.

use crate::code::{Block, Instr, Op, Reg};
use crate::cost;
use crate::types::*;
use crate::*;
use bhram_core::Reader;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    /// Function or part of the package.
    pub place: String,
    /// Which instruction of it, counted in encoding order.
    pub instr: usize,
    pub reason: &'static str,
}
impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}, instruction {}: {}",
            self.place, self.instr, self.reason
        )
    }
}
impl std::error::Error for VerifyError {}

type Check<T> = Result<T, &'static str>;
const TYPES: &str = "wrong types for this instruction";

/// Worst case of one function: what the code really needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bounds {
    pub cost: u64,
    pub cells: u64,
    pub effects: u8,
    pub depth: usize,
    /// Most payments and changes of map entries of one call. A call that
    /// needs more than the limits allow stops, so this is for the
    /// compiler to warn about; the network does not refuse the code.
    pub payments: u64,
    pub writes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Helper,
    Create,
    Action,
}

/// Write the real cost and effects into every function, for a compiler
/// that does not want to count them itself. What cannot be measured is
/// left alone, and [`verify()`] says why.
pub fn measure(p: &mut Package) {
    let mut out = p.clone();
    let sizes = p.sizes();
    let mut done = Vec::new();
    let bounds = |f: &Func, role, done: &[Bounds]| {
        let mut c = Fun::new(p, &sizes, f, role, done);
        // The stated numbers are compared last, so `out` is complete
        // even when they are wrong.
        let _ = c.whole();
        c.out
    };
    for (f, o) in p.funcs.iter().zip(&mut out.funcs) {
        let b = bounds(f, Role::Helper, &done);
        (o.cost, o.effects) = (b.cost, b.effects);
        done.push(b);
    }
    let b = bounds(&p.create, Role::Create, &done);
    (out.create.cost, out.create.effects) = (b.cost, b.effects);
    for (f, o) in p.actions.iter().zip(&mut out.actions) {
        let b = bounds(f, Role::Action, &done);
        (o.cost, o.effects) = (b.cost, b.effects);
    }
    *p = out;
}

/// Registers of a function in order. Shared with the interpreter so
/// both number them the same way.
pub fn registers<'p>(p: &'p Package, f: &'p Func, helper: bool) -> Vec<&'p Type> {
    let fixed: [&[Field]; 3] = if helper {
        [&[], &[], &[]]
    } else {
        [&p.terms, &p.state, &p.holds]
    };
    fixed
        .iter()
        .flat_map(|x| x.iter())
        .chain(&f.params)
        .map(|f| &f.ty)
        .chain(&f.locals)
        .collect()
}

struct Fun<'p> {
    p: &'p Package,
    sizes: &'p Sizes,
    f: &'p Func,
    role: Role,
    regs: Vec<&'p Type>,
    cells: Vec<u64>,
    /// Holds a value now.
    live: Vec<bool>,
    done: &'p [Bounds],
    out: Bounds,
    instr: usize,
    /// Payments and map changes so far on the worst way.
    many: (u64, u64),
}

/// Check a whole package. Returns the bounds of `create` and of each
/// action, in that order.
pub fn verify(p: &Package) -> Result<Vec<Bounds>, VerifyError> {
    let sizes = p.sizes();
    declarations(p, &sizes).map_err(|reason| VerifyError {
        place: "package".into(),
        instr: 0,
        reason,
    })?;
    let mut done = Vec::new();
    for f in &p.funcs {
        let b = function(p, &sizes, f, Role::Helper, &done)?;
        done.push(b);
    }
    let mut out = vec![function(p, &sizes, &p.create, Role::Create, &done)?];
    for a in &p.actions {
        out.push(function(p, &sizes, a, Role::Action, &done)?);
    }
    Ok(out)
}

fn distinct<'a>(names: impl Iterator<Item = &'a String>) -> Check<()> {
    let mut seen = BTreeSet::new();
    for n in names {
        if !seen.insert(n) {
            return Err("two things have the same name");
        }
    }
    Ok(())
}

fn check_type(p: &Package, sizes: &Sizes, t: &Type, linear: bool) -> Check<()> {
    if t.linear() && !linear {
        return Err("a coin, right or debt cannot be here");
    }
    match t {
        Type::Amount(a) | Type::Coin(a) | Type::Owed(a)
            if p.assets.get(usize::from(*a)).is_none() =>
        {
            return Err("unknown asset");
        }
        Type::Right(a) if !is_own(p, *a) => return Err("only an own asset has a mint right"),
        Type::Enum(i) if usize::from(*i) >= p.enums.len() => return Err("unknown enum"),
        Type::List(t, _) => check_type(p, sizes, t, false)?,
        Type::Bytes(n) if !(1..=MAX_BYTES).contains(n) => return Err("bytes are 1 to 1024 long"),
        _ => {}
    }
    let m = sizes.measure(t);
    if m.depth > MAX_TYPE_DEPTH || m.cells > MAX_VALUE_CELLS {
        return Err("type is unknown, nested too deeply or too large");
    }
    Ok(())
}
fn is_own(p: &Package, a: u8) -> bool {
    matches!(p.assets.get(usize::from(a)), Some(Asset::Own { .. }))
}

fn declarations(p: &Package, sizes: &Sizes) -> Check<()> {
    distinct(
        p.enums
            .iter()
            .map(|e| &e.name)
            .chain(p.structs.iter().map(|s| &s.name)),
    )?;
    for e in &p.enums {
        if e.variants.is_empty() {
            return Err("an enum needs a variant");
        }
        distinct(e.variants.iter())?;
    }
    for s in &p.structs {
        // Its values would take no bytes and so cost nothing to load.
        if s.fields.is_empty() {
            return Err("a struct needs a field");
        }
        distinct(s.fields.iter().map(|f| &f.name))?;
        for f in &s.fields {
            check_type(p, sizes, &f.ty, false)?;
        }
    }
    for a in &p.assets {
        if let Asset::Own { decimals, cap, .. } = a {
            if *decimals > MAX_ASSET_DECIMALS || *cap == 0 || *cap > MAX_ASSET_CAP {
                return Err("asset decimals or cap out of range");
            }
        }
    }
    if p.assets.iter().filter(|a| **a == Asset::Native).count() > 1 {
        return Err("BHRAM is listed twice");
    }
    distinct(p.assets.iter().filter_map(|a| match a {
        Asset::Native => None,
        Asset::Own { symbol: n, .. } | Asset::Param { name: n } => Some(n),
    }))?;
    let native = |a: &Asset| match a {
        Asset::Native => false,
        Asset::Own { symbol: n, .. } | Asset::Param { name: n } => n.eq_ignore_ascii_case("BHRAM"),
    };
    if p.assets.iter().any(native) {
        return Err("only BHRAM itself is called BHRAM");
    }
    distinct(
        p.terms
            .iter()
            .chain(&p.state)
            .chain(&p.holds)
            .map(|f| &f.name)
            .chain(p.maps.iter().map(|m| &m.name)),
    )?;
    for fields in [&p.terms, &p.state] {
        let mut bytes = 0u64;
        for f in fields {
            check_type(p, sizes, &f.ty, false)?;
            bytes = bytes.saturating_add(sizes.measure(&f.ty).bytes);
        }
        if bytes > MAX_STATE_BYTES {
            return Err("terms or state can grow too large");
        }
    }
    for m in &p.maps {
        if !is_scalar(&m.key) {
            return Err("a map key must be a simple value");
        }
        check_type(p, sizes, &m.key, false)?;
        check_type(p, sizes, &m.value, false)?;
        if sizes.measure(&m.value).bytes > MAX_MAP_VALUE_BYTES {
            return Err("map values can grow too large");
        }
    }
    for f in &p.holds {
        if !matches!(f.ty, Type::Coin(_) | Type::Right(_)) {
            return Err("only coins and mint rights can be held");
        }
        check_type(p, sizes, &f.ty, true)?;
    }
    // The one mint right of each own asset is born in its place.
    for (i, a) in p.assets.iter().enumerate() {
        let here = |f: &&Field| matches!(f.ty, Type::Right(a) if usize::from(a) == i);
        if matches!(a, Asset::Own { .. }) && p.holds.iter().filter(here).count() != 1 {
            return Err("an own asset needs exactly one held mint right");
        }
    }
    if let Some(u) = &p.upgrade {
        if p.terms.get(usize::from(u.by)).map(|f| &f.ty) != Some(&Type::Key) {
            return Err("the upgrade key must be a term of type Key");
        }
        if !(MIN_UPGRADE_DELAY_MS..=MAX_UPGRADE_DELAY_MS).contains(&u.delay_ms) {
            return Err("upgrade delay out of range");
        }
    }
    distinct(p.funcs.iter().map(|f| &f.name))?;
    if p.actions.iter().any(|f| f.name == "create") {
        return Err("no action is called create");
    }
    distinct(p.actions.iter().map(|f| &f.name))
}

/// Can be a map key or a tag.
pub(crate) fn is_scalar(t: &Type) -> bool {
    matches!(
        t,
        Type::Bool | Type::Int | Type::Wide | Type::Time | Type::Key | Type::Hash | Type::Enum(_)
    )
}

fn function(
    p: &Package,
    sizes: &Sizes,
    f: &Func,
    role: Role,
    done: &[Bounds],
) -> Result<Bounds, VerifyError> {
    let mut c = Fun::new(p, sizes, f, role, done);
    c.whole().map_err(|reason| VerifyError {
        place: f.name.clone(),
        instr: c.instr,
        reason,
    })
}

impl<'p> Fun<'p> {
    fn new(p: &'p Package, sizes: &'p Sizes, f: &'p Func, role: Role, done: &'p [Bounds]) -> Self {
        let regs = registers(p, f, role == Role::Helper);
        Self {
            p,
            sizes,
            f,
            role,
            cells: Vec::new(),
            live: vec![false; regs.len()],
            regs,
            done,
            out: Bounds::default(),
            instr: 0,
            many: (0, 0),
        }
    }
    fn whole(&mut self) -> Check<Bounds> {
        let f = self.f;
        if self.regs.len() > MAX_REGS {
            return Err("too many registers");
        }
        for t in &self.regs {
            check_type(self.p, self.sizes, t, true)?;
            self.cells.push(self.sizes.cells(t));
        }
        distinct(f.params.iter().map(|f| &f.name))?;
        if self.role != Role::Helper {
            let odd = |f: &Field| matches!(f.ty, Type::Right(_) | Type::Owed(_));
            if f.params.iter().any(odd) {
                return Err("an action takes data and coins only");
            }
            if !f.results.is_empty() {
                return Err("an action has no results");
            }
        }
        for t in &f.results {
            check_type(self.p, self.sizes, t, true)?;
        }
        // What is there when the function starts.
        let (holds, end) = self.places();
        for i in 0..end + f.params.len() {
            let here = i >= end
                || self.role == Role::Action
                || (holds.contains(&i) && matches!(self.regs.get(i), Some(Type::Right(_))));
            self.set_live(i, here)?;
        }
        let frame = self.cells.iter().fold(0u64, |a, b| a.saturating_add(*b));
        let (cost, ended) = self.block(&f.body)?;
        (self.out.payments, self.out.writes) = self.many;
        if !ended {
            return Err("the code can run past its end");
        }
        self.out.cells = self.out.cells.saturating_add(frame);
        self.out.cost = match self.role {
            Role::Helper => cost,
            _ => cost.saturating_add(cost::START),
        };
        if self.out.cost > MAX_ACTION_COST {
            return Err("worst case costs too much");
        }
        if self.out.cells > MAX_MEMORY_CELLS {
            return Err("worst case needs too much memory");
        }
        if f.cost != self.out.cost {
            return Err("stated cost is not the real worst case");
        }
        if f.effects != self.out.effects {
            return Err("stated effects are not the real ones");
        }
        Ok(self.out)
    }

    /// Registers of the held things, and the end of the fixed ones.
    fn places(&self) -> (Range<usize>, usize) {
        if self.role == Role::Helper {
            return (0..0, 0);
        }
        let start = self.p.terms.len() + self.p.state.len();
        let end = start + self.p.holds.len();
        (start..end, end)
    }
    fn set_live(&mut self, i: usize, on: bool) -> Check<()> {
        *self.live.get_mut(i).ok_or("unknown register")? = on;
        Ok(())
    }
    fn is_live(&self, i: usize) -> bool {
        self.live.get(i).copied().unwrap_or(false)
    }
    fn ty(&self, r: Reg) -> Check<&'p Type> {
        self.regs
            .get(usize::from(r))
            .copied()
            .ok_or("unknown register")
    }
    /// Look at a value without using it up.
    fn see(&self, r: Reg) -> Check<&'p Type> {
        let t = self.ty(r)?;
        if !self.is_live(usize::from(r)) {
            return Err(if t.linear() {
                "this coin, right or debt was already used"
            } else {
                "register read before it was written"
            });
        }
        Ok(t)
    }
    /// A data value.
    fn data(&self, r: Reg) -> Check<&'p Type> {
        let t = self.see(r)?;
        if t.linear() {
            return Err("a coin, right or debt cannot be copied");
        }
        Ok(t)
    }
    /// Hand a value over: a linear one is gone afterwards.
    fn give(&mut self, r: Reg) -> Check<&'p Type> {
        let t = self.see(r)?;
        if t.linear() {
            self.set_live(usize::from(r), false)?;
        }
        Ok(t)
    }
    fn give_linear(&mut self, r: Reg) -> Check<&'p Type> {
        if !self.ty(r)?.linear() {
            return Err("expected a coin, right or debt");
        }
        self.give(r)
    }
    /// Terms do not change after creation.
    fn writable(&self, r: Reg) -> Check<()> {
        if self.role == Role::Action && usize::from(r) < self.p.terms.len() {
            return Err("terms cannot be changed");
        }
        Ok(())
    }
    fn write(&mut self, r: Reg) -> Check<()> {
        self.writable(r)?;
        if self.ty(r)?.linear() && self.is_live(usize::from(r)) {
            return Err("this would overwrite a coin, right or debt");
        }
        self.set_live(usize::from(r), true)
    }

    /// Returns the worst cost and whether the end cannot be reached.
    fn block(&mut self, b: &'p Block) -> Check<(u64, bool)> {
        let (mut cost, mut ended) = (0u64, false);
        for i in b {
            self.instr += 1;
            if ended {
                return Err("code that can never run");
            }
            let (c, e) = match i {
                Instr::Op { op, imm, regs } => self.op(*op, *imm, regs)?,
                Instr::Const { d, raw } => {
                    let t = self.ty(*d)?;
                    if t.linear() {
                        return Err("a literal cannot be a coin, right or debt");
                    }
                    let mut r = Reader::new(raw);
                    if self.p.decode_value(t, &mut r).is_err() || r.remaining() != 0 {
                        return Err("literal does not fit its type");
                    }
                    self.write(*d)?;
                    (cost::literal(raw.len()), false)
                }
                Instr::If { cond, yes, no } => {
                    if self.data(*cond)? != &Type::Bool {
                        return Err("condition must be a Bool");
                    }
                    let before = self.live.clone();
                    let start = self.many;
                    let (c1, e1) = self.block(yes)?;
                    let first = std::mem::replace(&mut self.many, start);
                    let after_yes = std::mem::replace(&mut self.live, before);
                    let (c2, e2) = self.block(no)?;
                    self.many = (self.many.0.max(first.0), self.many.1.max(first.1));
                    match (e1, e2) {
                        (_, true) => self.live = after_yes,
                        (true, false) => {}
                        (false, false) => self.join(&after_yes)?,
                    }
                    (c1.max(c2).saturating_add(cost::IF), e1 && e2)
                }
                Instr::Loop {
                    i,
                    count,
                    max,
                    body,
                } => {
                    if *max > MAX_LOOP {
                        return Err("loop maximum too large");
                    }
                    if self.data(*count)? != &Type::Int || self.ty(*i)? != &Type::Int {
                        return Err("loop counters must be Int");
                    }
                    let before = self.live.clone();
                    self.write(*i)?;
                    let start = std::mem::take(&mut self.many);
                    let (c, ended) = self.block(body)?;
                    let all = |a: u64, b: u64| a.saturating_add(b.saturating_mul(u64::from(*max)));
                    self.many = (all(start.0, self.many.0), all(start.1, self.many.1));
                    // Linear values must be as they were, because the
                    // body may run again, or never.
                    let moved = |((t, a), b): ((&&Type, &bool), &bool)| t.linear() && a != b;
                    if !ended && self.regs.iter().zip(&before).zip(&self.live).any(moved) {
                        return Err("a loop body must leave coins as it found them");
                    }
                    self.live = before;
                    let all = c
                        .saturating_add(cost::ROUND)
                        .saturating_mul(u64::from(*max));
                    (all.saturating_add(cost::IF), false)
                }
            };
            cost = cost.saturating_add(c);
            ended = e;
        }
        Ok((cost, ended))
    }

    /// Both ways of an `if` meet.
    fn join(&mut self, other: &[bool]) -> Check<()> {
        for ((t, a), b) in self.regs.iter().zip(self.live.iter_mut()).zip(other) {
            if t.linear() && *a != *b {
                return Err("a coin, right or debt is used on only one side of an if");
            }
            *a = *a && *b;
        }
        Ok(())
    }

    fn op(&mut self, op: Op, imm: u16, regs: &[Reg]) -> Check<(u64, bool)> {
        use Type as T;
        let need = |ok: bool| if ok { Ok(()) } else { Err(TYPES) };
        if op.arity().is_some_and(|n| n != regs.len()) {
            return Err("wrong number of registers");
        }
        if !op.has_imm() && imm != 0 {
            return Err("unused number must be zero");
        }
        let (mut frame, mut callee, mut ended) = (0, 0, false);
        // The register written, if there is one: after all reads.
        let mut d = None;
        self.out.effects |= match op {
            Op::Now => effect::TIME,
            Op::Signed => effect::SIGNERS,
            Op::Supply => effect::SUPPLY,
            Op::MapHas | Op::MapGet | Op::MapPut | Op::MapDel => effect::MAPS,
            Op::Paid | Op::PaidFor | Op::PaidInto | Op::Pay | Op::PayInto | Op::Settle | Op::Burn => effect::PAY,
            _ => 0,
        };
        match op {
            Op::Pay | Op::PayInto | Op::Settle => self.many.0 = self.many.0.saturating_add(1),
            Op::MapPut | Op::MapDel => self.many.1 = self.many.1.saturating_add(1),
            _ => {}
        }
        match (op, regs) {
            (Op::Add | Op::Sub, [r, a, b]) => {
                need(match (op, self.ty(*r)?, self.data(*a)?, self.data(*b)?) {
                    (_, T::Int, T::Int, T::Int) | (_, T::Wide, T::Wide, T::Wide) => true,
                    (_, T::Amount(x), T::Amount(y), T::Amount(z)) => x == y && y == z,
                    (_, T::Time, T::Time, T::Int) => true,
                    (Op::Sub, T::Int, T::Time, T::Time) => true,
                    _ => false,
                })?;
                d = Some(*r);
            }
            (Op::Mul | Op::DivDown | Op::DivUp | Op::Rem, [r, a, b]) => {
                need(match (self.ty(*r)?, self.data(*a)?, self.data(*b)?) {
                    (T::Int, T::Int, T::Int) | (T::Wide, T::Wide, T::Wide) => true,
                    (T::Amount(x), T::Amount(y), T::Int) => x == y,
                    _ => false,
                })?;
                d = Some(*r);
            }
            (Op::MulDivDown | Op::MulDivUp, [r, a, b, c]) => {
                let (td, ta) = (self.ty(*r)?, self.data(*a)?);
                let (tb, tc) = (self.data(*b)?, self.data(*c)?);
                let ok = |t: &T| matches!(t, T::Int | T::Amount(_));
                need(td == ta && tb == tc && ok(ta) && ok(tb))?;
                d = Some(*r);
            }
            (Op::Shl | Op::Shr, [r, a, n]) => {
                let t = self.ty(*r)?;
                need(
                    matches!(t, T::Int | T::Wide)
                        && t == self.data(*a)?
                        && self.data(*n)? == &T::Int,
                )?;
                d = Some(*r);
            }
            (
                Op::Widen
                | Op::Narrow
                | Op::Units
                | Op::ToAmount
                | Op::Sqrt
                | Op::Not
                | Op::Sha3
                | Op::Len,
                [r, a],
            ) => {
                need(matches!(
                    (op, self.ty(*r)?, self.data(*a)?),
                    (Op::Widen, T::Wide, T::Int)
                        | (Op::Narrow, T::Int, T::Wide)
                        | (Op::Units, T::Int, T::Amount(_))
                        | (Op::ToAmount, T::Amount(_), T::Int)
                        | (Op::Sqrt, T::Int, T::Int | T::Wide)
                        | (Op::Not, T::Bool, T::Bool)
                        | (Op::Sha3, T::Hash, T::Bytes(_))
                        | (Op::Len, T::Int, T::Bytes(_) | T::List(..))
                ))?;
                d = Some(*r);
            }
            (Op::Eq, [r, a, b]) => {
                need(self.ty(*r)? == &T::Bool && self.data(*a)? == self.data(*b)?)?;
                d = Some(*r);
            }
            (Op::Lt | Op::Le, [r, a, b]) => {
                let t = self.data(*a)?;
                need(
                    self.ty(*r)? == &T::Bool
                        && t == self.data(*b)?
                        && matches!(t, T::Int | T::Wide | T::Time | T::Amount(_)),
                )?;
                d = Some(*r);
            }
            (Op::Copy, [r, a]) => {
                need(self.ty(*r)? == self.data(*a)?)?;
                d = Some(*r);
            }
            (Op::Move, [r, a]) => {
                need(self.ty(*r)? == self.give_linear(*a)?)?;
                d = Some(*r);
            }
            (Op::ByteAt, [r, a, i]) => {
                need(matches!(
                    (self.ty(*r)?, self.data(*a)?, self.data(*i)?),
                    (T::Int, T::Bytes(_), T::Int)
                ))?;
                d = Some(*r);
            }
            (Op::Get, [r, l, i]) => {
                let e = self.ty(*r)?;
                need(self.element(*l)? == e && self.data(*i)? == &T::Int)?;
                d = Some(*r);
            }
            (Op::Set, [l, i, v]) => {
                need(self.element(*l)? == self.data(*v)? && self.data(*i)? == &T::Int)?;
                self.writable(*l)?;
            }
            (Op::Push, [l, v]) => {
                need(self.element(*l)? == self.data(*v)?)?;
                self.writable(*l)?;
            }
            (Op::RemoveAt, [l, i]) => {
                self.element(*l)?;
                need(self.data(*i)? == &T::Int)?;
                self.writable(*l)?;
            }
            (Op::Pack, [r, values @ ..]) => {
                let fields = self.fields(self.ty(*r)?)?;
                need(fields.len() == values.len())?;
                for (f, v) in fields.iter().zip(values) {
                    need(&f.ty == self.data(*v)?)?;
                }
                d = Some(*r);
            }
            (Op::GetField, [r, s]) => {
                let f = self.fields(self.data(*s)?)?.get(usize::from(imm));
                need(self.ty(*r)? == &f.ok_or("unknown field")?.ty)?;
                d = Some(*r);
            }
            (Op::SetField, [s, v]) => {
                let f = self.fields(self.data(*s)?)?.get(usize::from(imm));
                need(self.data(*v)? == &f.ok_or("unknown field")?.ty)?;
                self.writable(*s)?;
            }
            (Op::Now, [r]) => {
                need(self.ty(*r)? == &T::Time)?;
                d = Some(*r);
            }
            (Op::SelfId, [r]) => {
                need(self.ty(*r)? == &T::Hash)?;
                d = Some(*r);
            }
            (Op::Supply, [r]) => {
                need(matches!(self.ty(*r)?, T::Amount(a) if is_own(self.p, *a)))?;
                d = Some(*r);
            }
            (Op::Signed, [r, k]) => {
                need(self.ty(*r)? == &T::Bool && self.data(*k)? == &T::Key)?;
                d = Some(*r);
            }
            (Op::Paid, [r, k]) => {
                need(matches!(self.ty(*r)?, T::Amount(_)) && self.data(*k)? == &T::Key)?;
                d = Some(*r);
            }
            (Op::PaidInto, [r, h, k]) => {
                need(
                    matches!(self.ty(*r)?, T::Amount(_))
                        && self.data(*h)? == &T::Hash
                        && self.data(*k)? == &T::Key,
                )?;
                d = Some(*r);
            }
            (Op::PaidFor, [r, k, tag]) => {
                need(
                    matches!(self.ty(*r)?, T::Amount(_))
                        && self.data(*k)? == &T::Key
                        && is_scalar(self.data(*tag)?),
                )?;
                d = Some(*r);
            }
            (Op::ValueOf, [r, c]) => {
                need(
                    matches!((self.ty(*r)?, self.see(*c)?), (T::Amount(a), T::Coin(b)) if a == b),
                )?;
                d = Some(*r);
            }
            (Op::Take, [r, c, n]) => {
                need(matches!(
                    (self.ty(*r)?, self.see(*c)?, self.data(*n)?),
                    (T::Coin(x), T::Coin(y), T::Amount(z)) if x == y && y == z
                ))?;
                d = Some(*r);
            }
            (Op::Put, [c, other]) => {
                let t = self.give_linear(*other)?;
                // Seen after `other` is gone: a coin cannot be put into
                // itself.
                need(matches!(t, T::Coin(_)) && self.see(*c)? == t)?;
            }
            (Op::Zero, [r]) => {
                need(matches!(self.ty(*r)?, T::Coin(_)))?;
                d = Some(*r);
            }
            (Op::Discard | Op::Burn, [c]) => {
                need(matches!(self.give_linear(*c)?, T::Coin(_)))?;
            }
            (Op::Mint, [r, right, n]) => {
                need(matches!(
                    (self.ty(*r)?, self.see(*right)?, self.data(*n)?),
                    (T::Coin(x), T::Right(y), T::Amount(z)) if x == y && y == z
                ))?;
                d = Some(*r);
            }
            (Op::Retire, [r]) => need(matches!(self.give_linear(*r)?, T::Right(_)))?,
            (Op::Pay, [c, k]) => {
                need(matches!(self.give_linear(*c)?, T::Coin(_)) && self.data(*k)? == &T::Key)?;
            }
            (Op::PayInto, [c, k, h]) => {
                need(
                    matches!(self.give_linear(*c)?, T::Coin(_))
                        && self.data(*k)? == &T::Key
                        && self.data(*h)? == &T::Hash,
                )?;
            }
            (Op::Owe, [r, k, n, tag]) => {
                need(
                    matches!(
                        (self.ty(*r)?, self.data(*k)?, self.data(*n)?),
                        (T::Owed(x), T::Key, T::Amount(y)) if x == y
                    ) && is_scalar(self.data(*tag)?),
                )?;
                d = Some(*r);
            }
            (Op::Settle, [o, c]) => {
                need(matches!(
                    (self.give_linear(*o)?, self.give_linear(*c)?),
                    (T::Owed(x), T::Coin(y)) if x == y
                ))?;
            }
            (Op::MapHas, [r, k]) => {
                let m = self.map(imm)?;
                need(self.data(*k)? == &m.key && self.ty(*r)? == &T::Bool)?;
                d = Some(*r);
            }
            (Op::MapGet, [r, k]) => {
                let m = self.map(imm)?;
                need(self.data(*k)? == &m.key && self.ty(*r)? == &m.value)?;
                d = Some(*r);
            }
            (Op::MapPut, [k, v]) => {
                let m = self.map(imm)?;
                need(self.data(*k)? == &m.key && self.data(*v)? == &m.value)?;
            }
            (Op::MapDel, [k]) => {
                let m = self.map(imm)?;
                need(self.data(*k)? == &m.key)?;
            }
            (Op::Check, [c]) => {
                need(self.data(*c)? == &T::Bool)?;
                self.message(imm)?;
            }
            (Op::Stop, []) => {
                self.message(imm)?;
                ended = true;
            }
            (Op::Call, _) => {
                let i = usize::from(imm);
                // Only functions already checked, so no recursion.
                let b = *self
                    .done
                    .get(i)
                    .ok_or("calls a function that is not above it")?;
                let g = self.p.funcs.get(i).ok_or("unknown function")?;
                if regs.len() != g.params.len() + g.results.len() {
                    return Err("wrong number of registers");
                }
                let (args, dst) = regs
                    .split_at_checked(g.params.len())
                    .ok_or("wrong number of registers")?;
                for (f, r) in g.params.iter().zip(args) {
                    need(&f.ty == self.give(*r)?)?;
                }
                for (t, r) in g.results.iter().zip(dst) {
                    need(t == self.ty(*r)?)?;
                    self.write(*r)?;
                }
                self.many.0 = self.many.0.saturating_add(b.payments);
                self.many.1 = self.many.1.saturating_add(b.writes);
                self.out.effects |= b.effects;
                self.out.cells = self.out.cells.max(b.cells);
                self.out.depth = self.out.depth.max(b.depth.saturating_add(1));
                if self.out.depth > MAX_CALL_DEPTH {
                    return Err("calls nested too deeply");
                }
                frame = g.params.len() + g.locals.len();
                callee = b.cost;
            }
            (Op::Return, _) => {
                if self.role != Role::Helper {
                    return Err("an action ends with keep or close");
                }
                if regs.len() != self.f.results.len() {
                    return Err("wrong number of results");
                }
                let f = self.f;
                for (t, r) in f.results.iter().zip(regs) {
                    need(t == self.give(*r)?)?;
                }
                self.nothing_left(0..self.regs.len())?;
                ended = true;
            }
            (Op::Keep, _) => {
                if self.role == Role::Helper {
                    return Err("only an action can end the call");
                }
                let end = self.places().1;
                if (0..end).any(|i| !self.is_live(i)) {
                    return Err("a term, state field or held coin is empty at the end");
                }
                self.nothing_left(end..self.regs.len())?;
                ended = true;
            }
            (Op::Close, _) => {
                if self.role != Role::Action {
                    return Err("only an action can close the contract");
                }
                self.nothing_left(0..self.regs.len())?;
                ended = true;
            }
            _ => return Err("wrong number of registers"),
        }
        if let Some(d) = d {
            self.write(d)?;
        }
        let own = cost::of(op, regs.len(), frame, |i| {
            regs.get(i)
                .and_then(|r| self.cells.get(usize::from(*r)))
                .copied()
                .unwrap_or(0)
        });
        Ok((own.saturating_add(callee), ended))
    }

    fn element(&self, l: Reg) -> Check<&'p Type> {
        match self.data(l)? {
            Type::List(t, _) => Ok(t),
            _ => Err(TYPES),
        }
    }
    fn fields(&self, t: &Type) -> Check<&'p [Field]> {
        let Type::Struct(i) = t else {
            return Err(TYPES);
        };
        let s = self.p.structs.get(usize::from(*i));
        s.map(|s| s.fields.as_slice()).ok_or("unknown struct")
    }
    fn map(&self, i: u16) -> Check<&'p MapDef> {
        self.p.maps.get(usize::from(i)).ok_or("unknown map")
    }
    fn message(&self, i: u16) -> Check<()> {
        match self.p.messages.get(usize::from(i)) {
            Some(_) => Ok(()),
            None => Err("unknown message"),
        }
    }
    /// No linear value would be lost.
    fn nothing_left(&self, r: Range<usize>) -> Check<()> {
        for i in r {
            if self.is_live(i) && self.regs.get(i).is_some_and(|t| t.linear()) {
                return Err("a coin, right or debt would be lost");
            }
        }
        Ok(())
    }
}
