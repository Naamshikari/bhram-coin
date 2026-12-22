//! The type checker. This is where "a coin is never copied and never
//! lost" is enforced:
//!
//! * reading a coin variable uses it up; a second read is refused;
//! * a coin still unused when its scope ends, at `return`, or in only
//!   one branch of an `if` is refused;
//! * coin variables cannot be reassigned or compared;
//! * the right side of `&&` and `||` may not run, so it may not use up a
//!   coin.

use super::*;
use alloc::{collections::BTreeMap, format};

struct Var {
    name: String,
    ty: Type,
    pos: Pos,
    /// For coins: already used up.
    used: bool,
}
type Signatures<'p> = BTreeMap<&'p str, (Vec<Type>, Type)>;

struct Checker<'p> {
    sigs: Signatures<'p>,
    ret: Type,
    vars: Vec<Var>,
    /// Where the innermost scope begins in `vars`.
    scope: usize,
}

fn fail<T>(pos: Pos, msg: impl Into<String>) -> Result<T> {
    Err(LangError::new(Stage::Check, pos, msg))
}

pub(super) fn check(program: &Program) -> Result<()> {
    let mut sigs = Signatures::new();
    for f in &program.fns {
        if sigs.contains_key(f.name.as_str()) || Builtin::find(&f.name).is_some() {
            return fail(f.pos, format!("`{}` already exists", f.name));
        }
        let mut c = Checker {
            sigs,
            ret: f.ret,
            vars: Vec::new(),
            scope: 0,
        };
        for (name, ty) in &f.params {
            c.define(name, *ty, f.pos)?;
        }
        if !c.block(&f.body)? {
            if f.ret != Type::Unit {
                return fail(
                    f.pos,
                    format!("`{}` can end without returning a value", f.name),
                );
            }
            c.no_live_coin(0, f.pos)?;
        }
        sigs = c.sigs;
        // Added only now: a function cannot call itself or anything
        // below it, so call chains always end.
        sigs.insert(&f.name, (f.params.iter().map(|p| p.1).collect(), f.ret));
    }
    match program.fns.last() {
        Some(f) if f.name == "main" => match (f.params.as_slice(), f.ret) {
            ([(_, Type::Coin)], Type::Unit) => Ok(()),
            _ => fail(f.pos, "main must be `fn main(note: coin)`"),
        },
        other => fail(
            other.map_or((1, 1), |f| f.pos),
            "the last function must be `fn main(note: coin)`",
        ),
    }
}

impl Checker<'_> {
    fn define(&mut self, name: &str, ty: Type, pos: Pos) -> Result<()> {
        if self.vars.iter().skip(self.scope).any(|v| v.name == name) {
            return fail(pos, format!("`{name}` already exists here"));
        }
        self.vars.push(Var {
            name: name.into(),
            ty,
            pos,
            used: false,
        });
        Ok(())
    }
    fn find(&mut self, name: &str, pos: Pos) -> Result<&mut Var> {
        match self.vars.iter_mut().rev().find(|v| v.name == name) {
            Some(v) => Ok(v),
            None => fail(pos, format!("unknown name `{name}`")),
        }
    }
    /// No coin from position `from` on is still unused.
    fn no_live_coin(&self, from: usize, pos: Pos) -> Result<()> {
        let live = |v: &&Var| v.ty == Type::Coin && !v.used;
        match self.vars.iter().skip(from).find(live) {
            None => Ok(()),
            Some(v) => fail(
                pos,
                format!(
                    "coin `{}` from line {} would be lost here; use it exactly once",
                    v.name, v.pos.0
                ),
            ),
        }
    }
    fn used_flags(&self) -> Vec<bool> {
        self.vars.iter().map(|v| v.used).collect()
    }
    fn restore(&mut self, flags: &[bool]) {
        for (v, used) in self.vars.iter_mut().zip(flags) {
            v.used = *used;
        }
    }

    /// Returns whether the block always returns.
    fn scoped(&mut self, stmts: &[Stmt], pos: Pos) -> Result<bool> {
        let (outer, start) = (self.scope, self.vars.len());
        self.scope = start;
        let returned = self.block(stmts)?;
        if !returned {
            self.no_live_coin(start, pos)?;
        }
        self.vars.truncate(start);
        self.scope = outer;
        Ok(returned)
    }
    fn block(&mut self, stmts: &[Stmt]) -> Result<bool> {
        let mut returned = false;
        for s in stmts {
            if returned {
                return fail(s.pos, "this line can never run");
            }
            returned = self.stmt(s)?;
        }
        Ok(returned)
    }

    fn stmt(&mut self, s: &Stmt) -> Result<bool> {
        match &s.kind {
            StmtKind::Let(name, e) => {
                let ty = self.expr(e)?;
                if ty == Type::Unit {
                    return fail(e.pos, "this call returns nothing");
                }
                self.define(name, ty, s.pos)?;
            }
            StmtKind::Split(a, b, coin, part) => {
                // The amount comes first at run time too, so that
                // `split(c, amount(c) / 2)` can still look at `c`.
                self.want(part, Type::Int)?;
                self.want(coin, Type::Coin)?;
                self.define(a, Type::Coin, s.pos)?;
                self.define(b, Type::Coin, s.pos)?;
            }
            StmtKind::Assign(name, e) => {
                let ty = self.find(name, s.pos)?.ty;
                if ty == Type::Coin {
                    return fail(
                        s.pos,
                        "a coin variable cannot be reassigned; coins only move",
                    );
                }
                self.want(e, ty)?;
            }
            StmtKind::Transfer(coin, to) => {
                self.want(coin, Type::Coin)?;
                self.want(to, Type::Str)?;
            }
            StmtKind::Burn(coin) => self.want(coin, Type::Coin)?,
            StmtKind::Assert(cond) => self.want(cond, Type::Bool)?,
            StmtKind::Call(e) => {
                let ty = self.expr(e)?;
                if ty != Type::Unit {
                    return fail(s.pos, format!("the {} it returns is not used", ty.name()));
                }
            }
            StmtKind::If(cond, then, els) => return self.branches(cond, then, els, s.pos),
            StmtKind::Return(value) => {
                match value {
                    None if self.ret == Type::Unit => {}
                    None => return fail(s.pos, format!("must return {}", self.ret.name())),
                    Some(e) if self.ret == Type::Unit => {
                        return fail(e.pos, "this function returns nothing")
                    }
                    Some(e) => self.want(e, self.ret)?,
                }
                self.no_live_coin(0, s.pos)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn branches(&mut self, cond: &Expr, then: &[Stmt], els: &[Stmt], pos: Pos) -> Result<bool> {
        self.want(cond, Type::Bool)?;
        let before = self.used_flags();
        let then_returns = self.scoped(then, pos)?;
        let after_then = self.used_flags();
        self.restore(&before);
        let else_returns = self.scoped(els, pos)?;
        match (then_returns, else_returns) {
            (true, true) => return Ok(true),
            // Only the else path goes on, and its flags are current.
            (true, false) => {}
            (false, true) => self.restore(&after_then),
            (false, false) if self.used_flags() != after_then => {
                return fail(
                    pos,
                    "a coin is used in one branch of this `if` but not in the other",
                );
            }
            (false, false) => {}
        }
        Ok(false)
    }

    fn want(&mut self, e: &Expr, ty: Type) -> Result<()> {
        let got = self.expr(e)?;
        if got == ty {
            Ok(())
        } else {
            fail(
                e.pos,
                format!("expected {}, found {}", ty.name(), got.name()),
            )
        }
    }

    fn expr(&mut self, e: &Expr) -> Result<Type> {
        match &e.kind {
            ExprKind::Int(_) => Ok(Type::Int),
            ExprKind::Bool(_) => Ok(Type::Bool),
            ExprKind::Str(_) => Ok(Type::Str),
            ExprKind::Var(name) => {
                let v = self.find(name, e.pos)?;
                if v.ty == Type::Coin {
                    if v.used {
                        return fail(e.pos, format!("coin `{name}` was already used"));
                    }
                    v.used = true;
                }
                Ok(v.ty)
            }
            ExprKind::Neg(a) => self.want(a, Type::Int).map(|()| Type::Int),
            ExprKind::Not(a) => self.want(a, Type::Bool).map(|()| Type::Bool),
            ExprKind::Binary(a, op, b) => self.binary(a, *op, b),
            ExprKind::Call(name, args) => self.call(name, args, e.pos),
        }
    }

    fn binary(&mut self, a: &Expr, op: Op, b: &Expr) -> Result<Type> {
        match op {
            Op::And | Op::Or => {
                self.want(a, Type::Bool)?;
                let before = self.used_flags();
                self.want(b, Type::Bool)?;
                if self.used_flags() != before {
                    return fail(
                        b.pos,
                        "the right side of `&&` or `||` may not run, so it cannot use a coin",
                    );
                }
                Ok(Type::Bool)
            }
            Op::Eq | Op::Ne => {
                let ty = self.expr(a)?;
                if matches!(ty, Type::Coin | Type::Unit) {
                    return fail(a.pos, "only int, bool and string values can be compared");
                }
                self.want(b, ty)?;
                Ok(Type::Bool)
            }
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                self.want(a, Type::Int)?;
                self.want(b, Type::Int)?;
                Ok(Type::Bool)
            }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod => {
                self.want(a, Type::Int)?;
                self.want(b, Type::Int)?;
                if matches!(op, Op::Div | Op::Mod) && matches!(b.kind, ExprKind::Int(0)) {
                    return fail(b.pos, "division by zero");
                }
                Ok(Type::Int)
            }
        }
    }

    fn call(&mut self, name: &str, args: &[Expr], pos: Pos) -> Result<Type> {
        let (params, ret) = match Builtin::find(name) {
            Some(Builtin::Amount) => return self.amount(args, pos),
            Some(b) => {
                let (p, r) = b.signature();
                (p.to_vec(), r)
            }
            None => match self.sigs.get(name) {
                Some(sig) => sig.clone(),
                None => {
                    return fail(
                        pos,
                        format!("no function `{name}` above this one; there is no recursion"),
                    )
                }
            },
        };
        if params.len() != args.len() {
            return fail(pos, format!("`{name}` takes {} value(s)", params.len()));
        }
        for (arg, ty) in args.iter().zip(params) {
            self.want(arg, ty)?;
        }
        Ok(ret)
    }

    fn amount(&mut self, args: &[Expr], pos: Pos) -> Result<Type> {
        let [Expr {
            kind: ExprKind::Var(name),
            ..
        }] = args
        else {
            return fail(pos, "amount takes one coin variable");
        };
        let v = self.find(name, pos)?;
        if v.ty != Type::Coin || v.used {
            return fail(pos, format!("`{name}` is not a coin you still hold"));
        }
        Ok(Type::Int)
    }
}
