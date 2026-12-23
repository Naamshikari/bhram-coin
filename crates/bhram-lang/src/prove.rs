//! Promises checked before anything runs.
//!
//! For every way through an action this writes a question for an SMT
//! solver: *is there a state, a set of arguments, signatures and a time
//! for which the code reaches its end and this promise is false?*
//! `unsat` means there is none.
//!
//! What a proof means, exactly:
//!
//! * It is about the checked source, through the translation in this
//!   file, and is as good as this file and the solver.
//! * Start: terms and state are arbitrary, except that every invariant
//!   holds; for `create`, nothing exists. So a proof of the invariants
//!   for `create` and every action is an induction over the contract's
//!   whole life.
//! * Loops and lists are followed for at most `rounds` rounds and
//!   elements; [`Question::bounded`] says when that cuts something off.
//! * Calls that would be refused (overflow, a failed `check`, too few
//!   coins) are left out: a refused call changes nothing. It is not
//!   shown that a call succeeds.
//! * Hashes are arbitrary but equal for equal input.
//!
//! The network does not rely on any of this. It checks every promise on
//! every call.

use crate::error::Pos;
use crate::hir::{Base, Expr, ExprKind, Func, Program, Step, Stmt, StmtKind};
use bhram_vm::{Asset, Op, Type, Value};
use std::fmt::Write;

/// One promise on one path.
#[derive(Debug, Clone)]
pub struct Question {
    pub action: String,
    pub promise: String,
    /// Complete SMT-LIB 2 text. Answer `unsat`: proven.
    pub smt: String,
    /// Some loop or list could be longer than was looked at.
    pub bounded: bool,
    /// Where ways met again: place, side, and a question whose answer
    /// `sat` says that a call can take that side and reach this end. If no
    /// end can be reached by a side, what is proven says nothing about it.
    pub turns: Vec<((u32, u32), bool, String)>,
    /// Something was not understood; the promise is then not proven,
    /// whatever the solver would say.
    pub gap: Option<String>,
}

/// More ways through one action than this are not followed.
const MAX_PATHS: usize = 600;
const TOO_MANY: &str = "too many ways";

/// A symbolic value: SMT terms. Numbers, keys and hashes are integers.
#[derive(Debug, Clone, PartialEq)]
enum Sym {
    Num(String),
    Bool(String),
    Many(Vec<Sym>),
    /// Length, and as many elements as are followed.
    List(String, Vec<Sym>),
    /// An unknown thing and its length.
    Bytes(String, String),
    /// Key, amount, tag.
    Owed(String, String, String),
    Right,
}

#[derive(Clone)]
struct Path {
    vars: Vec<Option<Sym>>,
    facts: Vec<String>,
    /// Asset, receiver, tag, amount.
    paid: Vec<(u8, String, Option<String>, String)>,
    supply: Vec<Option<String>>,
    /// The latest last.
    writes: Vec<Change>,
    /// First looks at stored entries.
    reads: Vec<Read>,
    closed: bool,
    /// Where ways met again, each side, and when it was taken.
    turns: Vec<(Pos, bool, String)>,
}

#[derive(Clone)]
struct Change {
    map: u16,
    key: String,
    /// Whether it happened at all: ways that met again may differ.
    on: String,
    /// `None`: the entry is gone.
    value: Option<Sym>,
}
#[derive(Clone)]
struct Read {
    map: u16,
    key: String,
    there: String,
    value: Sym,
    /// What is true of the value because of its type.
    facts: Vec<String>,
}

struct Prover<'p> {
    p: &'p Program,
    rounds: u32,
    decls: String,
    n: usize,
    bounded: bool,
    out: Vec<Question>,
    action: String,
    paths: usize,
    /// Let the two ways of an `if`, and the rounds of a loop, meet again
    /// instead of following each to the end. Fewer questions, each harder,
    /// so only where the ways would be too many.
    meet: bool,
}
/// Why this way is not followed: refused, or not understood.
enum End {
    Refused,
    Gap(String),
}
type Res<T> = Result<T, End>;

enum Flow {
    Next,
    Return(Vec<Sym>),
    Done,
}

/// `meet`: see [`Prover::meet`]; `false` still falls back to it.
pub(crate) fn questions(p: &Program, rounds: u32, meet: bool) -> Vec<Question> {
    let mut out = Vec::new();
    for (i, f) in std::iter::once(&p.create).chain(&p.actions).enumerate() {
        let ask = |meet: bool| {
            let mut s = Prover {
                p,
                rounds,
                decls: String::new(),
                n: 0,
                bounded: false,
                out: Vec::new(),
                action: f.name.clone(),
                paths: 0,
                meet,
            };
            let start = s.start(f, i == 0);
            let done = start.and_then(|path| s.body(f, path));
            (s, done)
        };
        let (mut s, mut done) = ask(meet);
        if !meet && matches!(&done, Err(End::Gap(why)) if why.starts_with(TOO_MANY)) {
            (s, done) = ask(true);
        }
        if let Err(End::Gap(why)) = done {
            // One gap spoils every promise of this action.
            s.out = f
                .ensures
                .iter()
                .chain(&f.invariants)
                .map(|(_, m)| Question {
                    action: f.name.clone(),
                    promise: m.clone(),
                    smt: String::new(),
                    bounded: false,
                    turns: Vec::new(),
                    gap: Some(why.clone()),
                })
                .collect();
        }
        let bounded = s.bounded;
        out.extend(s.out.into_iter().map(|q| Question { bounded, ..q }));
    }
    out
}

fn max_of(t: &Type) -> &'static str {
    match t {
        Type::Wide => "340282366920938463463374607431768211455",
        _ => "18446744073709551615",
    }
}
fn gap<T>(why: impl Into<String>) -> Res<T> {
    Err(End::Gap(why.into()))
}
fn eq(a: &Sym, b: &Sym) -> String {
    match (a, b) {
        (Sym::Num(x), Sym::Num(y)) | (Sym::Bool(x), Sym::Bool(y)) => format!("(= {x} {y})"),
        (Sym::Bytes(x, n), Sym::Bytes(y, m)) => format!("(and (= {x} {y}) (= {n} {m}))"),
        (Sym::Many(x), Sym::Many(y)) => {
            let all: Vec<String> = x.iter().zip(y).map(|(a, b)| eq(a, b)).collect();
            format!("(and true {})", all.join(" "))
        }
        (Sym::List(n, x), Sym::List(m, y)) => {
            let all: Vec<String> = x
                .iter()
                .zip(y)
                .enumerate()
                .map(|(i, (a, b))| format!("(=> (< {i} {n}) {})", eq(a, b)))
                .collect();
            format!("(and (= {n} {m}) {})", all.join(" "))
        }
        _ => "false".into(),
    }
}
/// `if c then a else b`, part by part.
fn either(c: &str, a: &Sym, b: &Sym) -> Sym {
    let f = |x: &String, y: &String| {
        if x == y {
            x.clone()
        } else {
            format!("(ite {c} {x} {y})")
        }
    };
    match (a, b) {
        (Sym::Num(x), Sym::Num(y)) => Sym::Num(f(x, y)),
        (Sym::Bool(x), Sym::Bool(y)) => Sym::Bool(f(x, y)),
        (Sym::Bytes(x, n), Sym::Bytes(y, m)) => Sym::Bytes(f(x, y), f(n, m)),
        (Sym::Many(x), Sym::Many(y)) => {
            Sym::Many(x.iter().zip(y).map(|(a, b)| either(c, a, b)).collect())
        }
        (Sym::List(n, x), Sym::List(m, y)) => Sym::List(
            f(n, m),
            x.iter().zip(y).map(|(a, b)| either(c, a, b)).collect(),
        ),
        _ => a.clone(),
    }
}

impl Prover<'_> {
    fn name(&mut self, sort: &str) -> String {
        self.n += 1;
        let v = format!("v{}", self.n);
        let _ = writeln!(self.decls, "(declare-const {v} {sort})");
        v
    }
    /// Any value of a type.
    fn any(&mut self, t: &Type, facts: &mut Vec<String>) -> Res<Sym> {
        Ok(match t {
            Type::Bool => Sym::Bool(self.name("Bool")),
            Type::Int | Type::Wide | Type::Time | Type::Amount(_) | Type::Coin(_) => {
                let v = self.name("Int");
                facts.push(format!("(<= 0 {v} {})", max_of(t)));
                Sym::Num(v)
            }
            Type::Key | Type::Hash => {
                let v = self.name("Int");
                facts.push(format!("(<= 0 {v})"));
                Sym::Num(v)
            }
            Type::Enum(i) => {
                let v = self.name("Int");
                let n = self
                    .p
                    .enums
                    .get(usize::from(*i))
                    .map_or(0, |e| e.variants.len());
                facts.push(format!("(and (<= 0 {v}) (< {v} {n}))"));
                Sym::Num(v)
            }
            Type::Bytes(max) => {
                let (v, n) = (self.name("Int"), self.name("Int"));
                facts.push(format!("(<= 0 {n} {max})"));
                Sym::Bytes(v, n)
            }
            Type::Struct(i) => {
                let Some(s) = self.p.structs.get(usize::from(*i)) else {
                    return gap("struct");
                };
                let mut v = Vec::new();
                for f in &s.fields {
                    v.push(self.any(&f.ty, facts)?);
                }
                Sym::Many(v)
            }
            Type::List(t, max) => {
                let n = self.name("Int");
                let k = u32::from(*max).min(self.rounds);
                if k < u32::from(*max) {
                    self.bounded = true;
                }
                facts.push(format!("(<= 0 {n} {k})"));
                let mut v = Vec::new();
                for _ in 0..k {
                    v.push(self.any(t, facts)?);
                }
                Sym::List(n, v)
            }
            Type::Right(_) => Sym::Right,
            Type::Owed(_) => return gap("debt as input"),
        })
    }

    fn start(&mut self, f: &Func, create: bool) -> Res<Path> {
        let p = self.p;
        let mut path = Path {
            vars: vec![None; f.vars.len()],
            facts: Vec::new(),
            paid: Vec::new(),
            supply: Vec::new(),
            writes: Vec::new(),
            reads: Vec::new(),
            closed: false,
            turns: Vec::new(),
        };
        let fixed = p.terms.len() + p.state.len() + p.holds.len();
        for (i, t) in f.vars.iter().enumerate().take(fixed + f.params.len()) {
            let given = i >= fixed || !create || matches!(t, Type::Right(_));
            if given {
                let v = self.any(t, &mut path.facts)?;
                if let Some(s) = path.vars.get_mut(i) {
                    *s = Some(v);
                }
            }
        }
        for (a, asset) in p.assets.iter().enumerate() {
            path.supply.push(match asset {
                Asset::Own { cap, .. } => Some(if create {
                    "0".into()
                } else {
                    let s = self.name("Int");
                    path.facts.push(format!("(<= 0 {s} {cap})"));
                    // Everything that is held or brought exists.
                    let mut sum = String::from("0");
                    for (v, t) in path.vars.iter().zip(&f.vars) {
                        if let (Some(Sym::Num(v)), Type::Coin(x)) = (v, t) {
                            if usize::from(*x) == a {
                                sum = format!("(+ {sum} {v})");
                            }
                        }
                    }
                    path.facts.push(format!("(<= {sum} {s})"));
                    s
                }),
                _ => None,
            });
            if *asset == Asset::Native {
                for (v, t) in path.vars.iter().zip(&f.vars) {
                    if let (Some(Sym::Num(v)), Type::Coin(x)) = (v, t) {
                        if usize::from(*x) == a {
                            let cap = bhram_core::params::SUPPLY_CAP_MICRO;
                            path.facts.push(format!("(<= {v} {cap})"));
                        }
                    }
                }
            }
        }
        if !create {
            // The state was left behind by a call that kept its
            // invariants.
            for (e, _) in &f.invariants {
                match self.expr(e, &mut path)? {
                    Sym::Bool(b) => path.facts.push(b),
                    _ => return gap("invariant"),
                }
            }
        }
        Ok(path)
    }

    fn body(&mut self, f: &Func, path: Path) -> Res<()> {
        for (_, flow) in self.block(f, &f.body, path)? {
            if !matches!(flow, Flow::Done) {
                return gap("a way without an end");
            }
        }
        Ok(())
    }

    /// Every way through a block.
    fn block(&mut self, f: &Func, b: &[Stmt], start: Path) -> Res<Vec<(Path, Flow)>> {
        let mut open = vec![start];
        let mut done = Vec::new();
        for s in b {
            let mut next = Vec::new();
            for path in open {
                let ways = match self.stmt(f, s, path) {
                    Ok(w) => w,
                    Err(End::Refused) => continue,
                    Err(e) => return Err(e),
                };
                for (p, flow) in ways {
                    match flow {
                        Flow::Next => next.push(p),
                        flow => done.push((p, flow)),
                    }
                }
            }
            if next.len() + done.len() > MAX_PATHS {
                return gap(format!("{TOO_MANY} through this action"));
            }
            open = next;
        }
        done.extend(open.into_iter().map(|p| (p, Flow::Next)));
        Ok(done)
    }

    fn set(path: &mut Path, i: usize, v: Sym) -> Res<()> {
        match path.vars.get_mut(i) {
            Some(s) => {
                *s = Some(v);
                Ok(())
            }
            None => gap("variable"),
        }
    }

    fn stmt(&mut self, f: &Func, s: &Stmt, mut path: Path) -> Res<Vec<(Path, Flow)>> {
        match &s.kind {
            StmtKind::Set(v, e) => {
                // A call can have several ways through.
                if let ExprKind::Call(i, args) = &e.kind {
                    let mut out = Vec::new();
                    for (mut p, mut r) in self.call(*i, args, path)? {
                        let Some(x) = r.pop() else {
                            return gap("result");
                        };
                        Self::set(&mut p, *v, x)?;
                        out.push((p, Flow::Next));
                    }
                    return Ok(out);
                }
                let x = self.expr(e, &mut path)?;
                Self::set(&mut path, *v, x)?;
            }
            StmtKind::Call(i, args, dst) => {
                let mut out = Vec::new();
                for (mut p, r) in self.call(*i, args, path)? {
                    for (d, x) in dst.iter().zip(r) {
                        Self::set(&mut p, *d, x)?;
                    }
                    out.push((p, Flow::Next));
                }
                return Ok(out);
            }
            StmtKind::Change {
                base,
                path: steps,
                value,
            } => {
                let key = match base {
                    Base::Map(m, k) => Some((*m, self.number(k, &mut path)?)),
                    Base::Var(_) => None,
                };
                let mut at = Vec::new();
                for s in steps {
                    at.push(match s {
                        Step::Field(i) => Ok(usize::from(*i)),
                        Step::Index(e) => Err(self.number(e, &mut path)?),
                    });
                }
                let value = self.expr(value, &mut path)?;
                match (base, key) {
                    (Base::Var(v), _) => {
                        let old = path.vars.get(*v).cloned().flatten();
                        let Some(old) = old else {
                            return gap("variable");
                        };
                        let new = change(&old, &at, value, &mut path.facts)?;
                        Self::set(&mut path, *v, new)?;
                    }
                    (Base::Map(..), Some((m, k))) => {
                        let new = if at.is_empty() {
                            value
                        } else {
                            let old = self.load(m, &k, &mut path)?;
                            change(&old, &at, value, &mut path.facts)?
                        };
                        path.writes.push(Change {
                            map: m,
                            key: k,
                            on: "true".into(),
                            value: Some(new),
                        });
                    }
                    _ => return gap("base"),
                }
            }
            StmtKind::Do(op, imm, args) => self.act(*op, *imm, args, &mut path)?,
            StmtKind::Check(e, _) => {
                let c = self.truth(e, &mut path)?;
                path.facts.push(c);
            }
            StmtKind::Stop(_) => return Ok(Vec::new()),
            StmtKind::If(c, a, b) => {
                let c = self.truth(c, &mut path)?;
                let mut no = path.clone();
                path.facts.push(c.clone());
                no.facts.push(format!("(not {c})"));
                // Before the condition, which is the first new fact.
                let base = path.facts.len().saturating_sub(1);
                let mut out = self.block(f, a, path)?;
                let mut other = self.block(f, b, no)?;
                if self.meet {
                    if let ([(x, Flow::Next)], [(y, Flow::Next)]) = (&out[..], &other[..]) {
                        if let Some(one) = self.join(&c, x, y, base, s.pos) {
                            return Ok(vec![(one, Flow::Next)]);
                        }
                    }
                }
                out.append(&mut other);
                self.paths += 1;
                if self.paths > 20 * MAX_PATHS {
                    return gap(format!("{TOO_MANY} through this action"));
                }
                return Ok(out);
            }
            StmtKind::Each {
                item,
                list,
                max,
                body,
            } => {
                let Sym::List(n, v) = self.expr(list, &mut path)? else {
                    return gap("list");
                };
                if v.len() < *max as usize {
                    self.bounded = true;
                }
                return self.rounds(f, path, n, body, v.len(), s.pos, |_, p, k| {
                    let Some(x) = v.get(k) else {
                        return gap("element");
                    };
                    Self::set(p, *item, x.clone())
                });
            }
            StmtKind::Range {
                i,
                from,
                to,
                max,
                body,
            } => {
                let a = self.number(from, &mut path)?;
                let b = self.number(to, &mut path)?;
                let n = format!("(ite (< {a} {b}) (- {b} {a}) 0)");
                let k = (*max).min(self.rounds);
                if k < *max {
                    // Longer ones are not looked at.
                    self.bounded = true;
                }
                path.facts.push(format!("(<= {n} {k})"));
                return self.rounds(f, path, n, body, k as usize, s.pos, |_, p, r| {
                    Self::set(p, *i, Sym::Num(format!("(+ {a} {r})")))
                });
            }
            StmtKind::Return(v) => {
                let r = v
                    .iter()
                    .map(|e| self.expr(e, &mut path))
                    .collect::<Res<_>>()?;
                return Ok(vec![(path, Flow::Return(r))]);
            }
            StmtKind::Keep | StmtKind::Close => {
                path.closed = matches!(s.kind, StmtKind::Close);
                let mut here = String::from("(set-logic ALL)\n");
                here.push_str(&self.decls);
                for x in &path.facts {
                    let _ = writeln!(here, "(assert {})", bare(x));
                }
                let turns: Vec<_> = path
                    .turns
                    .iter()
                    .map(|(p, side, when)| {
                        let q = format!("{here}(assert {when})\n(check-sat)\n");
                        ((p.line, p.col), *side, q)
                    })
                    .collect();
                let n = if path.closed { 0 } else { f.invariants.len() };
                for (e, m) in f.ensures.iter().chain(f.invariants.iter().take(n)) {
                    let mut p = path.clone();
                    let c = match self.truth(e, &mut p) {
                        Ok(c) => c,
                        // The promise itself cannot be computed: the
                        // call is refused, which is not a proof.
                        Err(End::Refused) => "false".into(),
                        Err(e) => return Err(e),
                    };
                    // Whatever computing the promise needs (no overflow
                    // in it) is part of what has to hold.
                    let extra = p.facts.split_off(path.facts.len());
                    let mut smt = String::from("(set-logic ALL)\n");
                    smt.push_str(&self.decls);
                    for x in &path.facts {
                        let _ = writeln!(smt, "(assert {x})");
                    }
                    let (defs, needs): (Vec<String>, Vec<String>) =
                        extra.into_iter().partition(|x| x.starts_with("(! "));
                    for d in defs {
                        let _ = writeln!(smt, "(assert {})", bare(&d));
                    }
                    let _ = writeln!(smt, "(assert (not (and {c} {})))", needs.join(" "));
                    smt.push_str("(check-sat)\n");
                    self.out.push(Question {
                        action: self.action.clone(),
                        promise: m.clone(),
                        smt,
                        turns: turns.clone(),
                        bounded: false,
                        gap: None,
                    });
                }
                return Ok(vec![(path, Flow::Done)]);
            }
        }
        Ok(vec![(path, Flow::Next)])
    }

    /// Up to `most` rounds; `n` is how many there are.
    fn rounds(
        &mut self,
        f: &Func,
        start: Path,
        n: String,
        body: &[Stmt],
        most: usize,
        pos: Pos,
        mut set: impl FnMut(&mut Self, &mut Path, usize) -> Res<()>,
    ) -> Res<Vec<(Path, Flow)>> {
        let mut out = Vec::new();
        let mut open = vec![start];
        for k in 0..most {
            let mut next = Vec::new();
            for mut p in open {
                let mut stop = p.clone();
                let base = p.facts.len();
                stop.facts.push(format!("(<= {n} {k})"));
                let on = format!("(< {k} {n})");
                p.facts.push(on.clone());
                set(self, &mut p, k)?;
                let ways = self.block(f, body, p)?;
                if let (true, [(x, Flow::Next)]) = (self.meet, &ways[..]) {
                    if let Some(one) = self.join(&on, x, &stop, base, pos) {
                        next.push(one);
                        continue;
                    }
                }
                out.push((stop, Flow::Next));
                for (p, flow) in ways {
                    match flow {
                        Flow::Next => next.push(p),
                        flow => out.push((p, flow)),
                    }
                }
            }
            if next.len() + out.len() > MAX_PATHS {
                return gap(format!("{TOO_MANY} through a loop"));
            }
            open = next;
        }
        for mut p in open {
            p.facts.push(format!("(<= {n} {most})"));
            out.push((p, Flow::Next));
        }
        Ok(out)
    }

    /// Two ways that began as one path of `base` facts and parted at `c`,
    /// as one way again. What one side needs is asked only if that side
    /// was taken. `None`: they did things that cannot be said together.
    fn join(&mut self, c: &str, x: &Path, y: &Path, base: usize, pos: Pos) -> Option<Path> {
        let same = |a: usize, b: usize| a.min(b);
        let paid = (0..same(x.paid.len(), y.paid.len()))
            .take_while(|i| x.paid.get(*i) == y.paid.get(*i))
            .count();
        // A tag may be used once; said for one side only it would forbid
        // too much.
        let tagged = |p: &Path| p.paid.iter().skip(paid).any(|x| x.2.is_some());
        if tagged(x) || tagged(y) || x.closed || y.closed {
            return None;
        }
        let no = format!("(not {c})");
        let mut out = x.clone();
        out.facts.truncate(base);
        for (p, on) in [(x, c), (y, no.as_str())] {
            // The first new fact is the condition itself.
            for f in p.facts.iter().skip(base + 1) {
                out.facts.push(if f.starts_with("(! ") {
                    format!("(! (=> {on} {}))", bare(f))
                } else {
                    format!("(=> {on} {f})")
                });
            }
        }
        // Which side was taken, and inside of it which.
        let old = x.turns.iter().zip(&y.turns).take_while(|(a, b)| a == b);
        let old = old.count();
        out.turns.truncate(old);
        for (p, on, yes) in [(x, c, true), (y, no.as_str(), false)] {
            out.turns.push((pos, yes, on.into()));
            for (at, side, when) in p.turns.iter().skip(old) {
                out.turns.push((*at, *side, format!("(and {on} {when})")));
            }
        }
        out.paid.truncate(paid);
        for (p, on) in [(x, c), (y, no.as_str())] {
            for (a, to, t, n) in p.paid.iter().skip(paid) {
                let n = format!("(ite {on} {n} 0)");
                out.paid.push((*a, to.clone(), t.clone(), n));
            }
        }
        // Both began with the same writes, and only add to them.
        let old = (0..same(x.writes.len(), y.writes.len()))
            .take_while(|i| match (x.writes.get(*i), y.writes.get(*i)) {
                (Some(a), Some(b)) => a.key == b.key && a.on == b.on && a.value == b.value,
                _ => false,
            })
            .count();
        out.writes.truncate(old);
        for (p, on) in [(x, c), (y, no.as_str())] {
            for w in p.writes.iter().skip(old) {
                let on = format!("(and {on} {})", w.on);
                out.writes.push(Change { on, ..w.clone() });
            }
        }
        // What was stored at the start does not depend on the way.
        for r in &y.reads {
            if !out.reads.iter().any(|k| k.there == r.there) {
                out.reads.push(r.clone());
            }
        }
        for (i, r) in out.reads.iter().enumerate() {
            out.facts
                .extend(r.facts.iter().map(|f| format!("(! {f})")));
            for k in out.reads.iter().take(i).filter(|k| k.map == r.map) {
                out.facts.push(format!("(! {})", one_entry(r, k)));
            }
        }
        for i in 0..out.vars.len() {
            let v = match (x.vars.get(i), y.vars.get(i)) {
                (Some(Some(a)), Some(Some(b))) => Some(self.named(c, a, b, &mut out.facts)),
                _ => None,
            };
            *out.vars.get_mut(i)? = v;
        }
        for i in 0..out.supply.len() {
            let (Some(Some(a)), Some(Some(b))) = (x.supply.get(i), y.supply.get(i)) else {
                continue;
            };
            if a != b {
                let v = self.name("Int");
                out.facts.push(format!("(! (= {v} (ite {c} {a} {b})))"));
                *out.supply.get_mut(i)? = Some(v);
            }
        }
        Some(out)
    }
    /// `if c then a else b`; what differs gets a name, so that terms do
    /// not double at every turn.
    fn named(&mut self, c: &str, a: &Sym, b: &Sym, facts: &mut Vec<String>) -> Sym {
        match (a, b) {
            (Sym::Num(x), Sym::Num(y)) => Sym::Num(self.pick(c, x, y, "Int", facts)),
            (Sym::Bool(x), Sym::Bool(y)) => Sym::Bool(self.pick(c, x, y, "Bool", facts)),
            (Sym::Bytes(x, n), Sym::Bytes(y, m)) => {
                Sym::Bytes(self.pick(c, x, y, "Int", facts), self.pick(c, n, m, "Int", facts))
            }
            (Sym::Many(x), Sym::Many(y)) => Sym::Many(
                x.iter()
                    .zip(y)
                    .map(|(a, b)| self.named(c, a, b, facts))
                    .collect(),
            ),
            (Sym::List(n, x), Sym::List(m, y)) => {
                let n = self.pick(c, n, m, "Int", facts);
                let v = x.iter().zip(y);
                Sym::List(n, v.map(|(a, b)| self.named(c, a, b, facts)).collect())
            }
            _ => either(c, a, b),
        }
    }

    fn pick(&mut self, c: &str, x: &str, y: &str, sort: &str, facts: &mut Vec<String>) -> String {
        if x == y {
            return x.into();
        }
        let v = self.name(sort);
        facts.push(format!("(! (= {v} (ite {c} {x} {y})))"));
        v
    }

    fn call(&mut self, i: usize, args: &[Expr], mut path: Path) -> Res<Vec<(Path, Vec<Sym>)>> {
        let p = self.p;
        let Some(g) = p.funcs.get(i) else {
            return gap("function");
        };
        let mut vars = Vec::new();
        for a in args {
            vars.push(Some(self.expr(a, &mut path)?));
        }
        vars.resize(g.vars.len(), None);
        let outer = std::mem::replace(&mut path.vars, vars);
        let mut out = Vec::new();
        for (mut p, flow) in self.block(g, &g.body, path)? {
            let Flow::Return(r) = flow else {
                return gap("function without a result");
            };
            p.vars = outer.clone();
            out.push((p, r));
        }
        Ok(out)
    }

    fn truth(&mut self, e: &Expr, path: &mut Path) -> Res<String> {
        match self.expr(e, path)? {
            Sym::Bool(b) => Ok(b),
            _ => gap("condition"),
        }
    }
    fn number(&mut self, e: &Expr, path: &mut Path) -> Res<String> {
        scalar(&self.expr(e, path)?)
    }

    /// Values that need a definition are named, and what defines them is
    /// marked with `(!`, so that a promise can tell definitions from
    /// conditions.
    fn define(&mut self, path: &mut Path, f: impl FnOnce(&str) -> String) -> String {
        let v = self.name("Int");
        let fact = f(&v);
        path.facts.push(format!("(! {fact})"));
        v
    }

    fn expr(&mut self, e: &Expr, path: &mut Path) -> Res<Sym> {
        Ok(match &e.kind {
            ExprKind::Lit(v) => literal(v),
            ExprKind::Var(v) => match path.vars.get(*v).cloned().flatten() {
                Some(x) => x,
                None => return gap("variable without a value"),
            },
            ExprKind::Held(v) => {
                if path.closed {
                    Sym::Num("0".into())
                } else {
                    match path.vars.get(*v).cloned().flatten() {
                        Some(x) => x,
                        None => return gap("held coin"),
                    }
                }
            }
            ExprKind::Greater(a, b, equal) => {
                let (a, b) = (self.number(a, path)?, self.number(b, path)?);
                let o = if *equal { ">=" } else { ">" };
                Sym::Bool(format!("({o} {a} {b})"))
            }
            ExprKind::And(a, b) | ExprKind::Or(a, b) => {
                let and = matches!(e.kind, ExprKind::And(..));
                let a = self.truth(a, path)?;
                let before = path.facts.len();
                let b = self.truth(b, path)?;
                // What the right side needs only matters if it runs.
                let runs = if and { a.clone() } else { format!("(not {a})") };
                for f in path.facts.iter_mut().skip(before) {
                    if f.starts_with("(! ") {
                        *f = format!("(! (=> {runs} {}))", bare(f));
                    } else {
                        *f = format!("(=> {runs} {f})");
                    }
                }
                Sym::Bool(format!("({} {a} {b})", if and { "and" } else { "or" }))
            }
            ExprKind::Call(i, args) => {
                // Inside an expression: join the ways again.
                let before = path.facts.len();
                let ways = self.call(*i, args, path.clone())?;
                let mut result: Option<Sym> = None;
                let mut some = Vec::new();
                for (p, mut r) in ways {
                    if p.paid.len() != path.paid.len() || p.writes.len() != path.writes.len() {
                        return gap("a function with effects inside an expression");
                    }
                    let own = p.facts.get(before..).unwrap_or(&[]);
                    let (defs, conds): (Vec<_>, Vec<_>) =
                        own.iter().partition(|f| f.starts_with("(! "));
                    let c = conds
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let c = format!("(and true {c})");
                    for d in defs {
                        // Total definitions: they hold on every way.
                        path.facts.push(format!("(! (=> {c} {}))", bare(d)));
                    }
                    let Some(v) = r.pop() else {
                        return gap("result");
                    };
                    some.push(c.clone());
                    result = Some(match result {
                        None => v,
                        Some(old) => either(&c, &v, &old),
                    });
                    if p.reads.len() > path.reads.len() {
                        return gap("map inside an expression call");
                    }
                }
                path.facts.push(format!("(or false {})", some.join(" ")));
                match result {
                    Some(r) => r,
                    None => return Err(End::Refused),
                }
            }
            ExprKind::List(items) => {
                let mut v = Vec::new();
                for i in items {
                    v.push(self.expr(i, path)?);
                }
                let n = v.len();
                if n > self.rounds as usize {
                    return gap("a list longer than is followed");
                }
                // Empty places need some value.
                if let Type::List(t, max) = &e.ty {
                    let k = u32::from(*max).min(self.rounds) as usize;
                    while v.len() < k {
                        let mut facts = Vec::new();
                        v.push(self.any(t, &mut facts)?);
                        path.facts.extend(facts.iter().map(|f| format!("(! {f})")));
                    }
                }
                Sym::List(n.to_string(), v)
            }
            ExprKind::Op(op, imm, args) => self.op(*op, *imm, args, &e.ty, path)?,
        })
    }

    fn op(&mut self, op: Op, imm: u16, args: &[Expr], ty: &Type, path: &mut Path) -> Res<Sym> {
        // `take` changes its coin.
        if let (Op::Take, [c, n]) = (op, args) {
            let ExprKind::Var(v) = c.kind else {
                return gap("take");
            };
            let n = self.number(n, path)?;
            let Some(Sym::Num(old)) = path.vars.get(v).cloned().flatten() else {
                return gap("take");
            };
            path.facts.push(format!("(<= {n} {old})"));
            Self::set(path, v, Sym::Num(format!("(- {old} {n})")))?;
            return Ok(Sym::Num(n));
        }
        let mut v = Vec::new();
        for a in args {
            v.push(self.expr(a, path)?);
        }
        let n = |i: usize| match v.get(i) {
            Some(x) => scalar(x),
            None => gap("argument"),
        };
        let top = max_of(ty);
        let fits = |path: &mut Path, x: String| {
            path.facts.push(format!("(<= 0 {x} {top})"));
            Ok(Sym::Num(x))
        };
        Ok(match op {
            Op::Add => fits(path, format!("(+ {} {})", n(0)?, n(1)?))?,
            Op::Sub => fits(path, format!("(- {} {})", n(0)?, n(1)?))?,
            Op::Mul => fits(path, format!("(* {} {})", n(0)?, n(1)?))?,
            Op::DivDown | Op::DivUp | Op::Rem | Op::MulDivDown | Op::MulDivUp => {
                let three = matches!(op, Op::MulDivDown | Op::MulDivUp);
                let (a, b) = if three {
                    (format!("(* {} {})", n(0)?, n(1)?), n(2)?)
                } else {
                    (n(0)?, n(1)?)
                };
                path.facts.push(format!("(> {b} 0)"));
                let up = matches!(op, Op::DivUp | Op::MulDivUp);
                let q = self.define(path, |q| {
                    if up {
                        // The smallest q with q * b >= a.
                        format!("(=> (> {b} 0) (and (<= 0 {q}) (>= (* {q} {b}) {a}) (< (- (* {q} {b}) {a}) {b})))")
                    } else {
                        format!("(=> (> {b} 0) (and (<= 0 {q}) (<= (* {q} {b}) {a}) (< (- {a} (* {q} {b})) {b})))")
                    }
                });
                if three {
                    // A part of x that is no more than all of it: true for
                    // every number, but hard to find among products.
                    // tests/parts.rs asks z3 for it alone.
                    for (x, part) in [(n(0)?, n(1)?), (n(1)?, n(0)?)] {
                        path.facts.push(format!("(! {})", part_of(&q, &x, &part, &b, up)));
                    }
                }
                if op == Op::Rem {
                    Sym::Num(format!("(- {a} (* {q} {b}))"))
                } else {
                    fits(path, q)?
                }
            }
            Op::Shl | Op::Shr => {
                let (a, k) = (n(0)?, n(1)?);
                let width = if *ty == Type::Wide { 128u32 } else { 64 };
                let by = |i: u32| {
                    let f = 1u128 << i;
                    if op == Op::Shl { format!("(* {a} {f})") } else { format!("(div {a} {f})") }
                };
                let all = match k.parse::<u32>() {
                    Ok(k) if k >= width => return Err(End::Refused),
                    Ok(k) => by(k),
                    // By an unknown number: a table of all there are, so
                    // that the solver only ever sees fixed factors. A larger
                    // shift stops the call.
                    Err(_) => {
                        path.facts.push(format!("(and (<= 0 {k}) (< {k} {width}))"));
                        (0..width).rev().fold(String::from("0"), |rest, i| {
                            format!("(ite (= {k} {i}) {} {rest})", by(i))
                        })
                    }
                };
                if op == Op::Shl { fits(path, all)? } else { Sym::Num(all) }
            }
            Op::Widen | Op::Units | Op::ToAmount => Sym::Num(n(0)?),
            Op::Narrow => fits(path, n(0)?)?,
            Op::Sqrt => {
                let a = n(0)?;
                Sym::Num(self.define(path, |r| {
                    format!("(and (<= 0 {r} {top}) (<= (* {r} {r}) {a}) (< {a} (* (+ {r} 1) (+ {r} 1))))")
                }))
            }
            Op::Eq => match v.as_slice() {
                [a, b] => Sym::Bool(eq(a, b)),
                _ => return gap("equal"),
            },
            Op::Lt => Sym::Bool(format!("(< {} {})", n(0)?, n(1)?)),
            Op::Le => Sym::Bool(format!("(<= {} {})", n(0)?, n(1)?)),
            Op::Not => match v.first() {
                Some(Sym::Bool(b)) => Sym::Bool(format!("(not {b})")),
                _ => return gap("not"),
            },
            Op::Sha3 => match v.first() {
                Some(Sym::Bytes(b, n)) => Sym::Num(self.function("sha3", &[b, n])),
                _ => return gap("sha3"),
            },
            Op::Len => match v.first() {
                Some(Sym::List(n, _) | Sym::Bytes(_, n)) => Sym::Num(n.clone()),
                _ => return gap("length"),
            },
            Op::ByteAt => match (v.first(), n(1)?) {
                (Some(Sym::Bytes(b, len)), i) => {
                    path.facts.push(format!("(< {i} {len})"));
                    let x = self.function("byte", &[b, &i]);
                    path.facts.push(format!("(! (<= 0 {x} 255))"));
                    Sym::Num(x)
                }
                _ => return gap("byte"),
            },
            Op::Get => match (v.first(), n(1)?) {
                (Some(Sym::List(len, items)), i) => {
                    path.facts.push(format!("(< {i} {len})"));
                    let Some(mut r) = items.first().cloned() else {
                        return Err(End::Refused);
                    };
                    for (k, x) in items.iter().enumerate().skip(1) {
                        r = either(&format!("(= {i} {k})"), x, &r);
                    }
                    r
                }
                _ => return gap("element"),
            },
            Op::Pack => Sym::Many(v),
            Op::GetField => match v.first() {
                Some(Sym::Many(x)) => match x.get(usize::from(imm)) {
                    Some(x) => x.clone(),
                    None => return gap("field"),
                },
                _ => return gap("field"),
            },
            Op::Now => {
                let t = self.function("now", &[]);
                path.facts.push(format!("(! (<= 0 {t} 10000000000000))"));
                Sym::Num(t)
            }
            Op::SelfId => Sym::Num(self.function("self_id", &[])),
            Op::Signed => {
                let k = n(0)?;
                let s = self.function("signed", &[&k]);
                Sym::Bool(format!("(= {s} 1)"))
            }
            Op::Supply => match ty {
                Type::Amount(a) => match path.supply.get(usize::from(*a)) {
                    Some(Some(s)) => Sym::Num(s.clone()),
                    _ => return gap("supply"),
                },
                _ => return gap("supply"),
            },
            Op::Paid | Op::PaidFor | Op::PaidInto => {
                let Type::Amount(a) = ty else {
                    return gap("paid");
                };
                let k = n(usize::from(op == Op::PaidInto))?;
                let tag = match op {
                    Op::PaidInto => Some(door(&n(0)?)),
                    Op::PaidFor => Some(tagged(args.get(1), &n(1)?)?),
                    _ => None,
                };
                let mut sum = String::from("0");
                for (asset, to, t, amount) in &path.paid {
                    let same = match (t, &tag) {
                        (None, None) => format!("(= {to} {k})"),
                        (Some(x), Some(y)) => format!("(and (= {to} {k}) (= {x} {y}))"),
                        _ => continue,
                    };
                    if asset == a {
                        sum = format!("(+ {sum} (ite {same} {amount} 0))");
                    }
                }
                fits(path, sum)?
            }
            Op::ValueOf => match v.first() {
                Some(Sym::Num(n)) => Sym::Num(n.clone()),
                _ => return gap("value"),
            },
            Op::Zero => Sym::Num("0".into()),
            Op::Mint => {
                let (x, Type::Coin(a)) = (n(1)?, ty) else {
                    return gap("mint");
                };
                let Some(Asset::Own { cap, .. }) = self.p.assets.get(usize::from(*a)) else {
                    return gap("mint");
                };
                let Some(Some(s)) = path.supply.get_mut(usize::from(*a)) else {
                    return gap("mint");
                };
                *s = format!("(+ {s} {x})");
                let fact = format!("(<= {s} {cap})");
                path.facts.push(fact);
                Sym::Num(x)
            }
            Op::Owe => Sym::Owed(n(0)?, n(1)?, tagged(args.get(2), &n(2)?)?),
            Op::MapHas => {
                let k = n(0)?;
                Sym::Bool(self.look(imm, &k, path)?.0)
            }
            Op::MapGet => {
                let k = n(0)?;
                self.load(imm, &k, path)?
            }
            _ => return gap(format!("{op:?}")),
        })
    }

    fn act(&mut self, op: Op, imm: u16, args: &[Expr], path: &mut Path) -> Res<()> {
        if let (
            Op::Put | Op::Push | Op::RemoveAt,
            [Expr {
                kind: ExprKind::Var(at),
                ..
            }, x],
        ) = (op, args)
        {
            let x = self.expr(x, path)?;
            let Some(old) = path.vars.get(*at).cloned().flatten() else {
                return gap("variable");
            };
            let new = match (op, old, x) {
                (Op::Put, Sym::Num(a), Sym::Num(b)) => {
                    let s = format!("(+ {a} {b})");
                    path.facts.push(format!("(<= {s} {})", max_of(&Type::Int)));
                    Sym::Num(s)
                }
                (Op::Push, Sym::List(n, mut v), x) => {
                    // Full, or longer than is followed.
                    self.bounded = true;
                    path.facts.push(format!("(< {n} {})", v.len()));
                    for (k, old) in v.iter_mut().enumerate() {
                        *old = either(&format!("(= {n} {k})"), &x, old);
                    }
                    Sym::List(format!("(+ {n} 1)"), v)
                }
                (Op::RemoveAt, Sym::List(n, v), Sym::Num(i)) => {
                    path.facts.push(format!("(< {i} {n})"));
                    let moved = v
                        .iter()
                        .enumerate()
                        .map(|(k, x)| match v.get(k + 1) {
                            Some(next) => either(&format!("(< {k} {i})"), x, next),
                            None => x.clone(),
                        })
                        .collect();
                    Sym::List(format!("(- {n} 1)"), moved)
                }
                _ => return gap("change"),
            };
            return Self::set(path, *at, new);
        }
        let mut v = Vec::new();
        for a in args {
            v.push(self.expr(a, path)?);
        }
        let asset = match args.first().map(|a| &a.ty) {
            Some(Type::Coin(a) | Type::Owed(a)) => *a,
            _ => 0,
        };
        match (op, v.as_slice()) {
            (Op::Pay, [Sym::Num(n), Sym::Num(k)]) => {
                path.paid.push((asset, k.clone(), None, n.clone()));
            }
            // Not a payment to that key: the contract may be anybody's.
            (Op::PayInto, [Sym::Num(n), Sym::Num(k), Sym::Num(h)]) => {
                path.paid.push((asset, k.clone(), Some(door(h)), n.clone()));
            }
            (Op::Settle, [Sym::Owed(k, n, tag), Sym::Num(c)]) => {
                path.facts.push(format!("(= {n} {c})"));
                for (_, _, t, _) in path.paid.clone() {
                    if let Some(t) = t {
                        path.facts.push(format!("(not (= {t} {tag}))"));
                    }
                }
                path.paid
                    .push((asset, k.clone(), Some(tag.clone()), n.clone()));
            }
            (Op::Burn, [Sym::Num(n)]) => {
                if let Some(Some(s)) = path.supply.get_mut(usize::from(asset)) {
                    *s = format!("(- {s} {n})");
                }
            }
            (Op::Discard, [Sym::Num(n)]) => path.facts.push(format!("(= {n} 0)")),
            (Op::Retire, _) => {}
            (Op::MapDel, [k]) => {
                let k = scalar(k)?;
                let (there, _) = self.look(imm, &k, path)?;
                path.facts.push(there);
                path.writes.push(Change {
                    map: imm,
                    key: k,
                    on: "true".into(),
                    value: None,
                });
            }
            _ => return gap(format!("{op:?}")),
        }
        Ok(())
    }

    /// An unknown function, the same for the same arguments.
    fn function(&mut self, name: &str, args: &[&String]) -> String {
        let decl = format!(
            "(declare-fun {name} ({}) Int)\n",
            vec!["Int"; args.len()].join(" ")
        );
        if !self.decls.contains(&decl) {
            self.decls.push_str(&decl);
        }
        if args.is_empty() {
            return name.into();
        }
        let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        format!("({name} {})", a.join(" "))
    }

    /// Is there an entry, and what is in it?
    fn look(&mut self, map: u16, k: &str, path: &mut Path) -> Res<(String, Sym)> {
        let known = path
            .reads
            .iter()
            .find(|r| r.map == map && r.key == k)
            .cloned();
        let read = match known {
            Some(x) => x,
            None => {
                let Some(def) = self.p.maps.get(usize::from(map)) else {
                    return gap("map");
                };
                let mut facts = Vec::new();
                let value = self.any(&def.value, &mut facts)?;
                // A new contract has no entries.
                let there = if self.action == "create" {
                    "false".into()
                } else {
                    self.name("Bool")
                };
                let new = Read {
                    map,
                    key: k.into(),
                    there,
                    value,
                    facts: facts.clone(),
                };
                facts.extend(
                    path.reads
                        .iter()
                        .filter(|r| r.map == map)
                        .map(|r| one_entry(&new, r)),
                );
                path.facts.extend(facts.iter().map(|f| format!("(! {f})")));
                path.reads.push(new.clone());
                new
            }
        };
        let (mut there, mut value) = (read.there, read.value);
        for w in path.writes.iter().filter(|w| w.map == map) {
            let same = match w.on.as_str() {
                "true" => format!("(= {k} {})", w.key),
                on => format!("(and {on} (= {k} {}))", w.key),
            };
            there = format!("(ite {same} {} {there})", w.value.is_some());
            if let Some(w) = &w.value {
                value = either(&same, w, &value);
            }
        }
        Ok((there, value))
    }
    fn load(&mut self, map: u16, k: &str, path: &mut Path) -> Res<Sym> {
        let (there, v) = self.look(map, k, path)?;
        path.facts.push(there);
        Ok(v)
    }
}

/// Two looks at the same entry see the same.
fn one_entry(a: &Read, b: &Read) -> String {
    format!(
        "(=> (= {} {}) (and (= {} {}) {}))",
        a.key,
        b.key,
        a.there,
        b.there,
        eq(&a.value, &b.value)
    )
}

/// For q = x * part / all: with `part <= all` it is at most x, and, when
/// rounded down, less than x if part is less.
#[doc(hidden)]
pub fn part_of(q: &str, x: &str, part: &str, all: &str, up: bool) -> String {
    let most = format!("(=> (and (> {all} 0) (<= {part} {all})) (<= {q} {x}))");
    if up {
        return most;
    }
    format!("(and {most} (=> (and (< {part} {all}) (> {x} 0)) (< {q} {x})))")
}

/// A definition without its mark.
fn bare(f: &str) -> &str {
    f.strip_prefix("(! ")
        .and_then(|f| f.strip_suffix(')'))
        .unwrap_or(f)
}
/// Bools are numbers where a key or tag is needed.
fn scalar(s: &Sym) -> Res<String> {
    match s {
        Sym::Num(n) => Ok(n.clone()),
        Sym::Bool(b) => Ok(format!("(ite {b} 1 0)")),
        _ => gap("simple value"),
    }
}
/// Two to the power of 256.
const RANGE: &str =
    "115792089237316195423570985008687907853269984665640564039457584007913129639936";
/// The contract a coin goes into, as a mark in the list of payments that no
/// tag of a debt can equal: enums, the last kind there, end at 261.
fn door(h: &str) -> String {
    format!("(+ (* 300 {RANGE}) {h})")
}
/// A tag with its type: tags of different types are never equal. Every
/// simple value is below 2^256, so each type gets a range of its own.
fn tagged(e: Option<&Expr>, value: &str) -> Res<String> {
    let kind = match e.map(|e| &e.ty) {
        Some(Type::Bool) => 0,
        Some(Type::Int) => 1,
        Some(Type::Wide) => 2,
        Some(Type::Time) => 3,
        Some(Type::Key) => 4,
        Some(Type::Hash) => 5,
        Some(Type::Enum(i)) => 6 + u32::from(*i),
        _ => return gap("tag"),
    };
    Ok(format!("(+ (* {kind} {RANGE}) {value})"))
}
fn literal(v: &Value) -> Sym {
    let hex = |b: &[u8]| {
        // As a number, exactly.
        let mut digits: Vec<u8> = vec![0];
        for byte in b {
            let mut carry = u32::from(*byte);
            for d in digits.iter_mut() {
                let x = u32::from(*d) * 256 + carry;
                *d = (x % 10) as u8;
                carry = x / 10;
            }
            while carry > 0 {
                digits.push((carry % 10) as u8);
                carry /= 10;
            }
        }
        digits
            .iter()
            .rev()
            .map(|d| char::from(b'0' + d))
            .collect::<String>()
    };
    match v {
        Value::Bool(b) => Sym::Bool(b.to_string()),
        Value::Int(n) | Value::Time(n) | Value::Amount(n) => Sym::Num(n.to_string()),
        Value::Wide(n) => Sym::Num(n.to_string()),
        Value::Enum(n) => Sym::Num(n.to_string()),
        Value::Key(k) | Value::Hash(k) => Sym::Num(hex(k)),
        Value::Bytes(b) => Sym::Bytes(hex(b), b.len().to_string()),
        Value::Struct(v) => Sym::Many(v.iter().map(literal).collect()),
        Value::List(v) => Sym::List(v.len().to_string(), v.iter().map(literal).collect()),
        Value::Coin { amount, .. } => Sym::Num(amount.to_string()),
        Value::Right(_) | Value::Owed { .. } => Sym::Right,
    }
}
/// The value with the part at `at` replaced. A place in a list may be a
/// term.
fn change(old: &Sym, at: &[Result<usize, String>], new: Sym, facts: &mut Vec<String>) -> Res<Sym> {
    let Some((first, rest)) = at.split_first() else {
        return Ok(new);
    };
    match (old, first) {
        (Sym::Many(v), Ok(i)) => {
            let mut v = v.clone();
            let Some(x) = v.get_mut(*i) else {
                return gap("field");
            };
            *x = change(x, rest, new, facts)?;
            Ok(Sym::Many(v))
        }
        (Sym::List(n, v), Err(i)) => {
            facts.push(format!("(< {i} {n})"));
            let mut out = Vec::new();
            for (k, x) in v.iter().enumerate() {
                let y = change(x, rest, new.clone(), facts)?;
                out.push(either(&format!("(= {i} {k})"), &y, x));
            }
            Ok(Sym::List(n.clone(), out))
        }
        _ => gap("part"),
    }
}

/// What a solver said about all ways of one promise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// No counterexample exists, within the bounds in the module's text.
    Proven { bounded: bool },
    /// There is a state and a call that break it.
    Broken,
    /// The solver gave up or something was not translated.
    Unknown(String),
}
/// Ask about every promise. `ask` runs a solver on one SMT-LIB text and
/// returns its first line.
pub fn judge(
    questions: &[Question],
    mut ask: impl FnMut(&str) -> std::io::Result<String>,
) -> std::io::Result<Vec<(String, String, Verdict)>> {
    let mut out: Vec<(String, String, Verdict)> = Vec::new();
    for q in questions {
        let answer = match &q.gap {
            Some(g) => Verdict::Unknown(format!("not translated: {g}")),
            None => match ask(&q.smt)?.trim() {
                "unsat" => Verdict::Proven { bounded: q.bounded },
                "sat" => Verdict::Broken,
                other => Verdict::Unknown(format!("the solver says {other}")),
            },
        };
        let known = out.iter_mut().find(|x| x.0 == q.action && x.1 == q.promise);
        match known {
            None => out.push((q.action.clone(), q.promise.clone(), answer)),
            Some(x) => {
                let rank = |v: &Verdict| match v {
                    Verdict::Proven { bounded } => u8::from(*bounded),
                    Verdict::Unknown(_) => 2,
                    Verdict::Broken => 3,
                };
                if rank(&answer) > rank(&x.2) {
                    x.2 = answer;
                }
            }
        }
    }
    Ok(out)
}
