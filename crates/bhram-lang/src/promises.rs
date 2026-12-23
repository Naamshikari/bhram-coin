//! Promises read back from bytecode.
//!
//! A package carries its promises as text. Nothing stops somebody from
//! writing a text there that no code keeps, so a wallet must not show it
//! unread. Here every text is compiled again, with nothing but the names
//! in the package, and looked for in the code: at every end of the action
//! it is about, just before the end; the values at the start it speaks of
//! must be taken before anything changes and never written again. Then
//! the words and the code say the same.
//!
//! The network needs none of this: it runs the code, whatever is written
//! beside it.

use crate::ast::{Claim, Expr as Ast, ExprKind as A};
use crate::check::{self, Skeleton};
use crate::gen::Parts;
use crate::hir::{Func, Program, StmtKind};
use crate::parse;
use bhram_vm::{effect, Block, Field, Func as Code, Instr, Op, Package, Reg, Type};
use std::collections::BTreeMap;

type Res<T> = Result<T, String>;

/// The promises of a verified package, if its code keeps every one.
pub fn promises(p: &Package) -> Res<Vec<String>> {
    if p.claims.is_empty() {
        return Ok(Vec::new());
    }
    let w = check::world(p).map_err(|e| e.message)?;
    let mut lasting = Vec::new();
    let mut of: BTreeMap<&str, Vec<Claim>> = BTreeMap::new();
    let mut out = Vec::new();
    for s in &p.claims {
        let (who, text) = s.split_once(": ").ok_or("a promise about nothing")?;
        let expr = parse::expression(text).map_err(|e| format!("{s}: {}", e.message))?;
        out.push(s.clone() + &own_rules(p, &expr));
        let c = Claim {
            expr,
            text: text.into(),
        };
        match who {
            "always" => lasting.push(c),
            _ if who == "create" || p.action(who).is_some() => of.entry(who).or_default().push(c),
            _ => return Err(format!("{s}: there is no such action")),
        }
    }
    let shape = shape(p);
    for (i, f) in std::iter::once(&p.create).chain(&p.actions).enumerate() {
        let ensures = of.get(f.name.as_str()).map_or(&[] as &[Claim], |v| v);
        if ensures.is_empty() && lasting.is_empty() {
            continue;
        }
        let s = check::skeleton(&w, &f.params, i == 0, ensures, &lasting).map_err(|e| e.message)?;
        kept(p, &shape, f, &s).map_err(|why| format!("`{}` {why}", f.name))?;
    }
    Ok(out)
}

/// For `create` and each action what must be true for a call, as far as
/// it can be read back. There may be more conditions than these.
pub fn conditions(p: &Package) -> Vec<(String, Vec<String>)> {
    let Ok(w) = check::world(p) else {
        return Vec::new();
    };
    let shape = shape(p);
    let mut out = Vec::new();
    for (i, f) in std::iter::once(&p.create).chain(&p.actions).enumerate() {
        let mut found = Vec::new();
        let fill = match check::skeleton(&w, &f.params, i == 0, &[], &[]) {
            Ok(s) => s.fill.len(),
            Err(_) => continue,
        };
        if parameters_change(p, f) {
            continue;
        }
        let calm = calm(p, f, fill);
        for (at, x) in f.body.iter().enumerate().take(calm).skip(fill) {
            let Instr::Op {
                op: Op::Check,
                imm,
                ..
            } = x
            else {
                continue;
            };
            let Some(text) = p.messages.get(usize::from(*imm)) else {
                continue;
            };
            let Ok(ast) = parse::expression(text) else {
                continue;
            };
            let Ok((vars, e)) = check::condition(&w, &f.params, i == 0, &ast) else {
                continue;
            };
            let mut words = Vec::new();
            let mut parts = Parts::new(&shape, &mut words, vars, &[], &[]);
            let Ok(want) = parts.stmt(StmtKind::Check(e, text.clone())) else {
                continue;
            };
            let end = at + 1;
            let have = end
                .checked_sub(want.len())
                .filter(|start| *start >= fill)
                .and_then(|start| f.body.get(start..end));
            let mut m = Match::new(p, f, &parts);
            if have.is_some_and(|have| m.block(&want, have)) {
                found.push(text.clone() + &own_rules(p, &ast));
            }
        }
        if !found.is_empty() {
            out.push((f.name.clone(), found));
        }
    }
    out
}

/// Functions of the package in a promise: their names are only names.
fn own_rules(p: &Package, e: &Ast) -> String {
    fn walk<'a>(e: &'a Ast, names: &mut Vec<&'a str>) {
        match &e.kind {
            A::Call(n, _, args) => {
                names.push(n);
                args.iter().for_each(|a| walk(a, names));
            }
            A::Field(a, _) | A::Not(a) => walk(a, names),
            A::Index(a, b) | A::Binary(_, a, b) => {
                walk(a, names);
                walk(b, names);
            }
            A::Make(_, v) => v.iter().for_each(|a| walk(&a.1, names)),
            A::List(v) => v.iter().for_each(|a| walk(a, names)),
            _ => {}
        }
    }
    let mut names = Vec::new();
    walk(e, &mut names);
    names.retain(|n| p.funcs.iter().any(|f| f.name == *n));
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        return String::new();
    }
    format!(
        " [what {} means is this contract's own rule; read its code]",
        names.join(" and ")
    )
}

fn shape(p: &Package) -> Program {
    let empty = |name: &str| Func {
        name: name.into(),
        params: Vec::new(),
        results: Vec::new(),
        vars: Vec::new(),
        body: Vec::new(),
        ensures: Vec::new(),
        invariants: Vec::new(),
    };
    Program {
        name: p.name.clone(),
        enums: p.enums.clone(),
        structs: p.structs.clone(),
        assets: p.assets.clone(),
        terms: p.terms.clone(),
        state: p.state.clone(),
        maps: p.maps.clone(),
        holds: p.holds.clone(),
        upgrade: None,
        claims: Vec::new(),
        funcs: Vec::new(),
        create: empty("create"),
        actions: Vec::new(),
    }
}

fn kept(p: &Package, shape: &Program, f: &Code, s: &Skeleton) -> Res<()> {
    if parameters_change(p, f) {
        return Err("changes its parameters".into());
    }
    let mut words = Vec::new();
    let mut parts = Parts::new(shape, &mut words, s.vars.clone(), &s.ensures, &s.invariants);
    let mut make = |k: StmtKind| parts.stmt(k).map_err(|e| e.message);
    let mut fill = Block::new();
    for x in &s.fill {
        fill.extend(make(x.kind.clone())?);
    }
    let mut olds = Vec::new();
    for (v, e) in &s.olds {
        olds.push((*v, make(StmtKind::Set(*v, e.clone()))?));
    }
    let (keep, close) = (make(StmtKind::Keep)?, make(StmtKind::Close)?);

    let mut m = Match::new(p, f, &parts);
    if !m.block(&fill, f.body.get(..fill.len()).unwrap_or(&[])) {
        return Err("does not begin by filling its fields".into());
    }
    // First the ends: they say in which registers the old values are.
    let first = s.vars.len();
    let mut ends = Vec::new();
    all_ends(&f.body, &mut ends);
    for have in ends {
        let want = match have.last() {
            Some(Instr::Op { op: Op::Keep, .. }) => &keep,
            _ => &close,
        };
        let tail = have.len().checked_sub(want.len()).and_then(|n| have.get(n..));
        if !tail.is_some_and(|have| m.block(want, have)) {
            return Err("can end without checking what is promised".into());
        }
        m.forget(first);
    }
    let calm = calm(p, f, fill.len());
    for (v, want) in &olds {
        let v = u16::try_from(*v).map_err(|_| "is too long")?;
        let Some(real) = m.map.get(&v).copied() else {
            continue;
        };
        let found = (fill.len()..calm).any(|at| {
            let have = f.body.get(at..at + want.len());
            let ok = at + want.len() <= calm && have.is_some_and(|have| m.block(want, have));
            m.forget(first);
            ok
        });
        if !found || writes(p, &f.body, real) != writes(p, want, v) {
            return Err("does not keep the values of its start".into());
        }
    }
    Ok(())
}

/// Every block that ends the call.
fn all_ends<'a>(b: &'a [Instr], out: &mut Vec<&'a [Instr]>) {
    for x in b {
        match x {
            Instr::If { yes, no, .. } => {
                all_ends(yes, out);
                all_ends(no, out);
            }
            Instr::Loop { body, .. } => all_ends(body, out),
            _ => {}
        }
    }
    if let Some(Instr::Op {
        op: Op::Keep | Op::Close,
        ..
    }) = b.last()
    {
        out.push(b);
    }
}

/// The register an instruction may write or change in place, and those a
/// call fills.
fn written<'a>(p: &Package, x: &'a Instr) -> &'a [Reg] {
    match x {
        Instr::Op { op, imm, regs } => match op {
            Op::Check
            | Op::Stop
            | Op::Keep
            | Op::Close
            | Op::Return
            | Op::MapPut
            | Op::MapDel
            | Op::Pay
            | Op::PayInto
            | Op::Settle
            | Op::Burn
            | Op::Discard
            | Op::Retire => &[],
            Op::Call => {
                let n = p.funcs.get(usize::from(*imm)).map_or(0, |g| g.params.len());
                regs.get(n..).unwrap_or(&[])
            }
            _ => regs.get(..1).unwrap_or(&[]),
        },
        Instr::Const { d, .. } => std::slice::from_ref(d),
        Instr::Loop { i, .. } => std::slice::from_ref(i),
        Instr::If { .. } => &[],
    }
}
/// How often a register is written, counting each place once.
fn writes(p: &Package, b: &[Instr], r: Reg) -> usize {
    b.iter()
        .map(|x| {
            let here = usize::from(written(p, x).contains(&r));
            here + match x {
                Instr::If { yes, no, .. } => writes(p, yes, r) + writes(p, no, r),
                Instr::Loop { body, .. } => writes(p, body, r),
                _ => 0,
            }
        })
        .sum()
}
fn fields(p: &Package) -> usize {
    p.terms.len() + p.state.len() + p.holds.len()
}
/// A promise about `to` means the one the caller gave.
fn parameters_change(p: &Package, f: &Code) -> bool {
    let start = fields(p);
    f.params.iter().enumerate().any(|(i, q): (usize, &Field)| {
        !q.ty.linear()
            && u16::try_from(start + i).map_or(true, |r| writes(p, &f.body, r) != 0)
    })
}
/// Up to here the action only looks: nothing it holds, owes or was given
/// is different from the start.
fn calm(p: &Package, f: &Code, from: usize) -> usize {
    let n = f.body.iter().skip(from).take_while(|x| looks(p, x)).count();
    from + n
}
fn looks(p: &Package, x: &Instr) -> bool {
    let own = |r: &Reg| usize::from(*r) >= fields(p);
    let inside = match x {
        Instr::If { yes, no, .. } => yes.iter().chain(no).all(|x| looks(p, x)),
        Instr::Loop { body, .. } => body.iter().all(|x| looks(p, x)),
        Instr::Const { .. } => true,
        Instr::Op { op, imm, .. } => match op {
            Op::Call => p.funcs.get(usize::from(*imm)).is_some_and(|g| {
                g.effects & (effect::MAPS | effect::PAY) == 0
                    && !g.params.iter().any(|q| q.ty.linear())
                    && !g.results.iter().any(Type::linear)
            }),
            Op::Move
            | Op::Take
            | Op::Put
            | Op::Zero
            | Op::Discard
            | Op::Mint
            | Op::Burn
            | Op::Retire
            | Op::Pay
            | Op::PayInto
            | Op::Owe
            | Op::Settle
            | Op::MapPut
            | Op::MapDel
            | Op::Keep
            | Op::Close
            | Op::Return => false,
            _ => true,
        },
    };
    inside && written(p, x).iter().all(own)
}

/// Compares code that should be there with code that is. Fields and
/// parameters are the same registers in both; others may have other
/// numbers, each its own.
struct Match<'a> {
    p: &'a Package,
    fixed: usize,
    want: Vec<Type>,
    have: Vec<&'a Type>,
    words: Vec<String>,
    map: BTreeMap<Reg, Reg>,
}
impl<'a> Match<'a> {
    fn new(p: &'a Package, f: &'a Code, parts: &Parts<'_>) -> Self {
        Self {
            p,
            fixed: fields(p) + f.params.len(),
            want: parts.regs().to_vec(),
            have: bhram_vm::verify::registers(p, f, false),
            words: (0..)
                .map_while(|i| parts.message(i).cloned())
                .collect(),
            map: BTreeMap::new(),
        }
    }
    /// Registers from `first` on were only for the last block.
    fn forget(&mut self, first: usize) {
        self.map.retain(|k, _| usize::from(*k) < first);
    }
    fn reg(&mut self, want: Reg, have: Reg) -> bool {
        if usize::from(want) < self.fixed || usize::from(have) < self.fixed {
            return want == have;
        }
        if let Some(r) = self.map.get(&want) {
            return *r == have;
        }
        // The type decides about assets and tags.
        let same = self.want.get(usize::from(want)) == self.have.get(usize::from(have)).copied();
        if !same || self.map.values().any(|r| *r == have) {
            return false;
        }
        self.map.insert(want, have);
        true
    }
    fn block(&mut self, want: &[Instr], have: &[Instr]) -> bool {
        want.len() == have.len() && want.iter().zip(have).all(|(w, h)| self.instr(w, h))
    }
    fn instr(&mut self, want: &Instr, have: &Instr) -> bool {
        match (want, have) {
            (
                Instr::Op { op, imm, regs },
                Instr::Op {
                    op: op2,
                    imm: imm2,
                    regs: regs2,
                },
            ) => {
                let number = if *op == Op::Check {
                    self.words.get(usize::from(*imm)) == self.p.messages.get(usize::from(*imm2))
                } else {
                    imm == imm2
                };
                op == op2
                    && number
                    && regs.len() == regs2.len()
                    && regs.iter().zip(regs2).all(|(a, b)| self.reg(*a, *b))
            }
            (Instr::Const { d, raw }, Instr::Const { d: d2, raw: raw2 }) => {
                raw == raw2 && self.reg(*d, *d2)
            }
            (
                Instr::If { cond, yes, no },
                Instr::If {
                    cond: cond2,
                    yes: yes2,
                    no: no2,
                },
            ) => self.reg(*cond, *cond2) && self.block(yes, yes2) && self.block(no, no2),
            _ => false,
        }
    }
}
