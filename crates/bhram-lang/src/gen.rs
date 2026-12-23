//! Checked program to bytecode. One simple translation per construct
//! and no optimiser: what is not there cannot be wrong. The result is
//! checked again by [`bhram_vm::verify()`], which knows nothing of this
//! file.

use crate::error::{Error, Pos, Result};
use crate::hir::{self, Base, Expr, ExprKind, Program, Step, Stmt, StmtKind};
use bhram_vm::{Block, Field, Func, Instr, Op, Package, Reg, Type, Value};

struct Gen<'a> {
    p: &'a Program,
    messages: &'a mut Vec<String>,
    regs: Vec<Type>,
    /// Temporary registers; `true` while in use.
    temps: Vec<(Reg, bool)>,
    ensures: &'a [(Expr, String)],
    invariants: &'a [(Expr, String)],
    closing: bool,
    pos: Pos,
}

pub(crate) fn generate(p: &Program) -> Result<Package> {
    let mut messages = Vec::new();
    let keep = used(p);
    let index: Vec<usize> = keep
        .iter()
        .scan(0, |n, k| {
            let i = *n;
            *n += usize::from(*k);
            Some(i)
        })
        .collect();
    let mut funcs = Vec::new();
    for (f, k) in p.funcs.iter().zip(&keep) {
        if *k {
            funcs.push(function(p, f, 0, &index, &mut messages)?);
        }
    }
    let fixed = p.terms.len() + p.state.len() + p.holds.len();
    let create = function(p, &p.create, fixed, &index, &mut messages)?;
    let actions = p
        .actions
        .iter()
        .map(|a| function(p, a, fixed, &index, &mut messages))
        .collect::<Result<_>>()?;
    let fields = |v: &[Field]| v.to_vec();
    let mut out = Package {
        name: p.name.clone(),
        enums: p.enums.clone(),
        structs: p.structs.clone(),
        assets: p.assets.clone(),
        terms: fields(&p.terms),
        state: fields(&p.state),
        maps: p.maps.clone(),
        holds: fields(&p.holds),
        upgrade: p.upgrade.clone(),
        messages,
        claims: p.claims.clone(),
        funcs,
        create,
        actions,
    };
    bhram_vm::verify::measure(&mut out);
    Ok(out)
}

/// Functions that `create` or an action can reach. The others are left
/// out of the package.
fn used(p: &Program) -> Vec<bool> {
    let mut keep = vec![false; p.funcs.len()];
    let mark = |keep: &mut Vec<bool>, f: &hir::Func| {
        let mut on = |i: usize| {
            if let Some(k) = keep.get_mut(i) {
                *k = true;
            }
        };
        calls(&f.body, &mut on);
        f.ensures
            .iter()
            .chain(&f.invariants)
            .for_each(|e| calls_in(&e.0, &mut on));
    };
    std::iter::once(&p.create)
        .chain(&p.actions)
        .for_each(|f| mark(&mut keep, f));
    // A function only calls earlier ones.
    for (i, f) in p.funcs.iter().enumerate().rev() {
        if keep.get(i) == Some(&true) {
            mark(&mut keep, f);
        }
    }
    keep
}
fn calls(b: &[Stmt], on: &mut dyn FnMut(usize)) {
    for s in b {
        match &s.kind {
            StmtKind::Set(_, e) | StmtKind::Check(e, _) => calls_in(e, on),
            StmtKind::Change { base, path, value } => {
                if let Base::Map(_, k) = base {
                    calls_in(k, on);
                }
                for p in path {
                    if let Step::Index(e) = p {
                        calls_in(e, on);
                    }
                }
                calls_in(value, on);
            }
            StmtKind::Call(i, v, _) => {
                on(*i);
                v.iter().for_each(|e| calls_in(e, on));
            }
            StmtKind::Do(_, _, v) | StmtKind::Return(v) => v.iter().for_each(|e| calls_in(e, on)),
            StmtKind::If(c, a, b) => {
                calls_in(c, on);
                calls(a, on);
                calls(b, on);
            }
            StmtKind::Each { list, body, .. } => {
                calls_in(list, on);
                calls(body, on);
            }
            StmtKind::Range { from, to, body, .. } => {
                calls_in(from, on);
                calls_in(to, on);
                calls(body, on);
            }
            StmtKind::Stop(_) | StmtKind::Keep | StmtKind::Close => {}
        }
    }
}
fn calls_in(e: &Expr, on: &mut dyn FnMut(usize)) {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) | ExprKind::Held(_) => {}
        ExprKind::Op(_, _, v) | ExprKind::List(v) => v.iter().for_each(|e| calls_in(e, on)),
        ExprKind::Greater(a, b, _) | ExprKind::And(a, b) | ExprKind::Or(a, b) => {
            calls_in(a, on);
            calls_in(b, on);
        }
        ExprKind::Call(i, v) => {
            on(*i);
            v.iter().for_each(|e| calls_in(e, on));
        }
    }
}

fn function(
    p: &Program,
    f: &hir::Func,
    fixed: usize,
    index: &[usize],
    messages: &mut Vec<String>,
) -> Result<Func> {
    let mut g = Gen {
        p,
        messages,
        regs: f.vars.clone(),
        temps: Vec::new(),
        ensures: &f.ensures,
        invariants: &f.invariants,
        closing: false,
        pos: Pos::default(),
    };
    let mut body = Block::new();
    g.stmts(&f.body, &mut body)?;
    renumber(&mut body, index);
    if g.regs.len() > bhram_vm::MAX_REGS {
        return Err(Error::new(g.pos, format!("`{}` is too long", f.name))
            .help("move parts into functions"));
    }
    let locals = g.regs.split_off((fixed + f.params.len()).min(g.regs.len()));
    Ok(Func {
        name: f.name.clone(),
        effects: 0,
        params: f.params.clone(),
        results: f.results.clone(),
        locals,
        body,
        cost: 0,
    })
}
fn renumber(b: &mut Block, index: &[usize]) {
    for i in b {
        match i {
            Instr::Op {
                op: Op::Call, imm, ..
            } => {
                let new = index
                    .get(usize::from(*imm))
                    .and_then(|n| u16::try_from(*n).ok());
                *imm = new.unwrap_or(u16::MAX);
            }
            Instr::If { yes, no, .. } => {
                renumber(yes, index);
                renumber(no, index);
            }
            Instr::Loop { body, .. } => renumber(body, index),
            _ => {}
        }
    }
}

fn op(op: Op, regs: Vec<Reg>) -> Instr {
    Instr::Op { op, imm: 0, regs }
}
fn small(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

impl Gen<'_> {
    fn temp(&mut self, t: &Type) -> Reg {
        for (r, busy) in &mut self.temps {
            if !*busy && self.regs.get(usize::from(*r)) == Some(t) {
                *busy = true;
                return *r;
            }
        }
        let r = small(self.regs.len());
        self.regs.push(t.clone());
        self.temps.push((r, true));
        r
    }
    fn message(&mut self, m: &str) -> Result<u16> {
        let i = match self.messages.iter().position(|x| x == m) {
            Some(i) => i,
            None => {
                self.messages.push(m.into());
                self.messages.len() - 1
            }
        };
        if i >= bhram_vm::MAX_TEXTS {
            return Err(Error::new(self.pos, "too many different messages"));
        }
        Ok(small(i))
    }

    fn stmts(&mut self, b: &[Stmt], out: &mut Block) -> Result<()> {
        for s in b {
            self.pos = s.pos;
            let busy: Vec<Reg> = self.temps.iter().filter(|t| t.1).map(|t| t.0).collect();
            self.stmt(s, out)?;
            for t in &mut self.temps {
                t.1 = busy.contains(&t.0);
            }
        }
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt, out: &mut Block) -> Result<()> {
        match &s.kind {
            StmtKind::Set(v, e) => {
                self.expr(e, Some(small(*v)), out)?;
            }
            StmtKind::Change { base, path, value } => self.change(base, path, value, out)?,
            StmtKind::Call(i, args, dst) => {
                let mut regs = self.all(args, out)?;
                regs.extend(dst.iter().map(|d| small(*d)));
                out.push(Instr::Op {
                    op: Op::Call,
                    imm: small(*i),
                    regs,
                });
            }
            StmtKind::Do(o, imm, args) => {
                let regs = self.all(args, out)?;
                out.push(Instr::Op {
                    op: *o,
                    imm: *imm,
                    regs,
                });
            }
            StmtKind::Check(e, m) => self.check(e, m, out)?,
            StmtKind::Stop(m) => {
                let imm = self.message(m)?;
                out.push(Instr::Op {
                    op: Op::Stop,
                    imm,
                    regs: Vec::new(),
                });
            }
            StmtKind::If(c, yes, no) => {
                let cond = self.expr(c, None, out)?;
                let (mut a, mut b) = (Block::new(), Block::new());
                self.stmts(yes, &mut a)?;
                self.stmts(no, &mut b)?;
                out.push(Instr::If {
                    cond,
                    yes: a,
                    no: b,
                });
            }
            StmtKind::Each {
                item,
                list,
                max,
                body,
            } => {
                // A copy, so that the body may change the list.
                let l = self.temp(&list.ty);
                let v = self.expr(list, None, out)?;
                out.push(op(Op::Copy, vec![l, v]));
                let (count, i) = (self.temp(&Type::Int), self.temp(&Type::Int));
                out.push(op(Op::Len, vec![count, l]));
                let mut b = vec![op(Op::Get, vec![small(*item), l, i])];
                self.stmts(body, &mut b)?;
                out.push(Instr::Loop {
                    i,
                    count,
                    max: *max,
                    body: b,
                });
            }
            StmtKind::Range {
                i,
                from,
                to,
                max,
                body,
            } => {
                let start = self.temp(&Type::Int);
                self.expr(from, Some(start), out)?;
                let end = self.expr(to, None, out)?;
                let (count, k) = (self.temp(&Type::Int), self.temp(&Type::Int));
                let some = self.temp(&Type::Bool);
                out.push(op(Op::Lt, vec![some, start, end]));
                out.push(Instr::If {
                    cond: some,
                    yes: vec![op(Op::Sub, vec![count, end, start])],
                    no: vec![Instr::Const {
                        d: count,
                        raw: Value::Int(0).to_bytes(),
                    }],
                });
                let mut b = vec![op(Op::Add, vec![small(*i), start, k])];
                self.stmts(body, &mut b)?;
                out.push(Instr::Loop {
                    i: k,
                    count,
                    max: *max,
                    body: b,
                });
            }
            StmtKind::Return(v) => {
                let regs = self.all(v, out)?;
                out.push(op(Op::Return, regs));
            }
            StmtKind::Keep | StmtKind::Close => {
                self.closing = matches!(s.kind, StmtKind::Close);
                let (e, i) = (self.ensures, self.invariants);
                for (e, m) in e {
                    self.check(e, m, out)?;
                }
                for (e, m) in i.iter().filter(|_| !self.closing).collect::<Vec<_>>() {
                    self.check(e, m, out)?;
                }
                out.push(op(
                    if self.closing { Op::Close } else { Op::Keep },
                    Vec::new(),
                ));
                self.closing = false;
            }
        }
        Ok(())
    }
    fn check(&mut self, e: &Expr, m: &str, out: &mut Block) -> Result<()> {
        let c = self.expr(e, None, out)?;
        let imm = self.message(m)?;
        out.push(Instr::Op {
            op: Op::Check,
            imm,
            regs: vec![c],
        });
        Ok(())
    }

    /// Read down the path, then write back up.
    fn change(&mut self, base: &Base, path: &[Step], value: &Expr, out: &mut Block) -> Result<()> {
        let (top, ty, map) = match base {
            Base::Var(v) => {
                let ty = self.regs.get(*v).cloned().unwrap_or(Type::Bool);
                (small(*v), ty, None)
            }
            Base::Map(m, k) => {
                let k = self.expr(k, None, out)?;
                let ty = self
                    .p
                    .maps
                    .get(usize::from(*m))
                    .map_or(Type::Bool, |m| m.value.clone());
                (0, ty, Some((*m, k)))
            }
        };
        // Places first, in order, then the value.
        let mut steps = Vec::new();
        for s in path {
            steps.push(match s {
                Step::Field(i) => (Some(*i), 0),
                Step::Index(e) => (None, self.expr(e, None, out)?),
            });
        }
        let value = self.expr(value, None, out)?;
        let Some(((m, k), read)) = map.map(|x| (x, !path.is_empty())) else {
            return self.write_path(top, &ty, &steps, value, out);
        };
        let new = if read {
            let r = self.temp(&ty);
            out.push(Instr::Op {
                op: Op::MapGet,
                imm: m,
                regs: vec![r, k],
            });
            self.write_path(r, &ty, &steps, value, out)?;
            r
        } else {
            value
        };
        out.push(Instr::Op {
            op: Op::MapPut,
            imm: m,
            regs: vec![k, new],
        });
        Ok(())
    }
    fn write_path(
        &mut self,
        at: Reg,
        ty: &Type,
        steps: &[(Option<u16>, Reg)],
        value: Reg,
        out: &mut Block,
    ) -> Result<()> {
        let Some(((field, index), rest)) = steps.split_first() else {
            return Err(Error::new(self.pos, "internal: empty path"));
        };
        let inner = match (ty, field) {
            (Type::Struct(i), Some(f)) => self
                .p
                .structs
                .get(usize::from(*i))
                .and_then(|s| s.fields.get(usize::from(*f)))
                .map(|f| f.ty.clone()),
            (Type::List(t, _), None) => Some((**t).clone()),
            _ => None,
        };
        let Some(inner) = inner else {
            return Err(Error::new(self.pos, "internal: wrong path"));
        };
        let mut new = value;
        if !rest.is_empty() {
            new = self.temp(&inner);
            out.push(match field {
                Some(f) => Instr::Op {
                    op: Op::GetField,
                    imm: *f,
                    regs: vec![new, at],
                },
                None => op(Op::Get, vec![new, at, *index]),
            });
            self.write_path(new, &inner, rest, value, out)?;
        }
        out.push(match field {
            Some(f) => Instr::Op {
                op: Op::SetField,
                imm: *f,
                regs: vec![at, new],
            },
            None => op(Op::Set, vec![at, *index, new]),
        });
        Ok(())
    }

    fn all(&mut self, v: &[Expr], out: &mut Block) -> Result<Vec<Reg>> {
        v.iter().map(|e| self.expr(e, None, out)).collect()
    }

    /// Compute `e`; the result is in the returned register, which is
    /// `to` if that is given.
    fn expr(&mut self, e: &Expr, to: Option<Reg>, out: &mut Block) -> Result<Reg> {
        match &e.kind {
            ExprKind::Var(v) => {
                let v = small(*v);
                let Some(d) = to else {
                    return Ok(v);
                };
                out.push(op(
                    if e.ty.linear() { Op::Move } else { Op::Copy },
                    vec![d, v],
                ));
                Ok(d)
            }
            ExprKind::Lit(v) => {
                let d = to.unwrap_or_else(|| self.temp(&e.ty));
                out.push(Instr::Const {
                    d,
                    raw: v.to_bytes(),
                });
                Ok(d)
            }
            ExprKind::Held(v) => {
                let d = to.unwrap_or_else(|| self.temp(&e.ty));
                out.push(if self.closing {
                    Instr::Const {
                        d,
                        raw: Value::Amount(0).to_bytes(),
                    }
                } else {
                    op(Op::ValueOf, vec![d, small(*v)])
                });
                Ok(d)
            }
            ExprKind::Op(o, imm, args) => {
                let args = self.all(args, out)?;
                let d = to.unwrap_or_else(|| self.temp(&e.ty));
                let mut regs = vec![d];
                regs.extend(args);
                out.push(Instr::Op {
                    op: *o,
                    imm: *imm,
                    regs,
                });
                Ok(d)
            }
            ExprKind::Greater(a, b, equal) => {
                let a = self.expr(a, None, out)?;
                let b = self.expr(b, None, out)?;
                let d = to.unwrap_or_else(|| self.temp(&e.ty));
                out.push(op(if *equal { Op::Le } else { Op::Lt }, vec![d, b, a]));
                Ok(d)
            }
            ExprKind::And(a, b) | ExprKind::Or(a, b) => {
                // Always a fresh register: `b` may read the old value of
                // the variable this is assigned to.
                let t = self.temp(&Type::Bool);
                self.expr(a, Some(t), out)?;
                let mut more = Block::new();
                self.expr(b, Some(t), &mut more)?;
                let (yes, no) = match e.kind {
                    ExprKind::And(..) => (more, Block::new()),
                    _ => (Block::new(), more),
                };
                out.push(Instr::If { cond: t, yes, no });
                if let Some(d) = to {
                    out.push(op(Op::Copy, vec![d, t]));
                    return Ok(d);
                }
                Ok(t)
            }
            ExprKind::Call(i, args) => {
                let mut regs = self.all(args, out)?;
                let d = to.unwrap_or_else(|| self.temp(&e.ty));
                regs.push(d);
                out.push(Instr::Op {
                    op: Op::Call,
                    imm: small(*i),
                    regs,
                });
                Ok(d)
            }
            ExprKind::List(items) => {
                let items = self.all(items, out)?;
                let d = to.unwrap_or_else(|| self.temp(&e.ty));
                out.push(Instr::Const {
                    d,
                    raw: Value::List(Vec::new()).to_bytes(),
                });
                for i in items {
                    if i == d {
                        return Err(Error::new(e.pos, "internal: list in its own place"));
                    }
                    out.push(op(Op::Push, vec![d, i]));
                }
                Ok(d)
            }
        }
    }
}

/// The code of single parts, for comparing with a package.
pub(crate) struct Parts<'a> {
    gen: Gen<'a>,
}
impl<'a> Parts<'a> {
    pub fn new(
        p: &'a Program,
        messages: &'a mut Vec<String>,
        vars: Vec<Type>,
        ensures: &'a [(Expr, String)],
        invariants: &'a [(Expr, String)],
    ) -> Self {
        Self {
            gen: Gen {
                p,
                messages,
                regs: vars,
                temps: Vec::new(),
                ensures,
                invariants,
                closing: false,
                pos: Pos::default(),
            },
        }
    }
    pub fn stmt(&mut self, kind: StmtKind) -> Result<Block> {
        let mut out = Block::new();
        let pos = Pos::default();
        self.gen.stmts(&[Stmt { pos, kind }], &mut out)?;
        Ok(out)
    }
    /// Types of all registers used so far.
    pub fn regs(&self) -> &[Type] {
        &self.gen.regs
    }
    pub fn message(&self, i: u16) -> Option<&String> {
        self.gen.messages.get(usize::from(i))
    }
}
