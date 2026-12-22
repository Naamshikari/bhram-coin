//! The interpreter. The checker has already proved coin safety; the run
//! enforces it a second time (a coin variable empties when read, and the
//! totals are compared at the end).

use super::*;
use alloc::rc::Rc;
use bhram_core::hash::{sha3_256, to_hex};

/// Read-only facts about the spend. A program cannot change them, and
/// they are all required, so nothing is ever read as a silent zero.
#[derive(Debug, Clone)]
pub struct HostInputs {
    pub block_time_ms: u64,
    pub block_height: u64,
    pub note_id: [u8; 32],
    /// Value of the note, which becomes the coin given to `main`.
    pub note_micro: u64,
    /// Addresses whose signatures were verified.
    pub signers: Vec<String>,
    /// SHA3-256 of the secret presented, if one was.
    pub secret_hash: Option<[u8; 32]>,
}

/// Where the coins went. `transfers` plus `burned` is always exactly the
/// note's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub transfers: Vec<(String, u64)>,
    pub burned: u64,
}

#[derive(Debug, Clone)]
enum Value {
    Int(i64),
    Bool(bool),
    /// Shared, so copying a long string costs nothing.
    Str(Rc<str>),
    Coin(u64),
    Unit,
}
/// Innermost last. The value is `None` once its coin has moved out.
type Vars<'p> = Vec<(&'p str, Option<Value>)>;

struct Machine<'p> {
    fns: &'p [Function],
    host: &'p HostInputs,
    out: Outcome,
    steps: u64,
    depth: usize,
}

fn fail<T>(pos: Pos, msg: &str) -> Result<T> {
    Err(LangError::new(Stage::Run, pos, msg))
}
const LEDGER: &str = "coins do not add up; refusing";
const TOO_LARGE: &str = "number is too large";

/// Run a checked program on one note.
pub fn run(program: &Program, host: &HostInputs) -> Result<Outcome> {
    let mut m = Machine {
        fns: &program.fns,
        host,
        out: Outcome {
            transfers: Vec::new(),
            burned: 0,
        },
        steps: 0,
        depth: 0,
    };
    m.call_user("main", Vec::from([Value::Coin(host.note_micro)]), (1, 1))?;
    let sent = m
        .out
        .transfers
        .iter()
        .try_fold(m.out.burned, |acc, (_, v)| acc.checked_add(*v));
    if sent != Some(host.note_micro) {
        return fail((1, 1), LEDGER);
    }
    Ok(m.out)
}

impl<'p> Machine<'p> {
    fn step(&mut self, pos: Pos, string_bytes: usize) -> Result<()> {
        let cost = 1 + (string_bytes / BYTES_PER_STEP) as u64;
        self.steps = self.steps.saturating_add(cost);
        if self.steps > MAX_STEPS {
            return fail(pos, "program takes too many steps");
        }
        Ok(())
    }
    /// Bounds the machine stack: every recursion passes through here.
    fn nested<T>(&mut self, pos: Pos, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth == MAX_RUN_DEPTH {
            return fail(pos, "calls and expressions are nested too deeply");
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn call_user(&mut self, name: &str, args: Vec<Value>, pos: Pos) -> Result<Value> {
        let fns = self.fns;
        let Some(f) = fns.iter().find(|f| f.name == name) else {
            return fail(pos, "unknown function");
        };
        let mut vars: Vars<'p> = f
            .params
            .iter()
            .map(|(n, _)| n.as_str())
            .zip(args.into_iter().map(Some))
            .collect();
        Ok(self.block(&mut vars, &f.body, pos)?.unwrap_or(Value::Unit))
    }

    /// `Some` if the block returned.
    fn block(
        &mut self,
        vars: &mut Vars<'p>,
        stmts: &'p [Stmt],
        pos: Pos,
    ) -> Result<Option<Value>> {
        self.nested(pos, |m| {
            let start = vars.len();
            for s in stmts {
                if let Some(v) = m.stmt(vars, s)? {
                    return Ok(Some(v));
                }
            }
            vars.truncate(start);
            Ok(None)
        })
    }

    fn stmt(&mut self, vars: &mut Vars<'p>, s: &'p Stmt) -> Result<Option<Value>> {
        self.step(s.pos, 0)?;
        match &s.kind {
            StmtKind::Let(name, e) => {
                let v = self.expr(vars, e)?;
                vars.push((name, Some(v)));
            }
            StmtKind::Split(a, b, coin, part) => {
                let part = u64::try_from(self.int(vars, part)?).unwrap_or(0);
                let whole = self.coin(vars, coin)?;
                match whole.checked_sub(part) {
                    Some(rest) if part > 0 && rest > 0 => {
                        vars.push((a, Some(Value::Coin(part))));
                        vars.push((b, Some(Value::Coin(rest))));
                    }
                    _ => {
                        return fail(
                            s.pos,
                            "split amount must be more than 0 and less than the coin",
                        )
                    }
                }
            }
            StmtKind::Assign(name, e) => {
                let v = self.expr(vars, e)?;
                match vars.iter_mut().rev().find(|(n, _)| n == name) {
                    Some((_, slot)) if !matches!(slot, None | Some(Value::Coin(_))) => {
                        *slot = Some(v)
                    }
                    _ => return fail(s.pos, "cannot assign to this"),
                }
            }
            StmtKind::Transfer(coin, to) => {
                let amount = self.coin(vars, coin)?;
                let to = match self.expr(vars, to)? {
                    Value::Str(to) => to,
                    _ => return fail(s.pos, "expected string"),
                };
                if self.out.transfers.len() == MAX_TRANSFERS {
                    return fail(s.pos, "too many transfers");
                }
                self.step(s.pos, to.len())?;
                self.out.transfers.push((String::from(&*to), amount));
            }
            StmtKind::Burn(coin) => {
                let amount = self.coin(vars, coin)?;
                match self.out.burned.checked_add(amount) {
                    Some(b) => self.out.burned = b,
                    None => return fail(s.pos, LEDGER),
                }
            }
            StmtKind::Assert(cond) => {
                if !self.truth(vars, cond)? {
                    return fail(s.pos, "condition is not met");
                }
            }
            StmtKind::Call(e) => {
                self.expr(vars, e)?;
            }
            StmtKind::If(cond, then, els) => {
                let branch = if self.truth(vars, cond)? { then } else { els };
                return self.block(vars, branch, s.pos);
            }
            StmtKind::Return(None) => return Ok(Some(Value::Unit)),
            StmtKind::Return(Some(e)) => return self.expr(vars, e).map(Some),
        }
        Ok(None)
    }

    fn coin(&mut self, vars: &mut Vars<'p>, e: &'p Expr) -> Result<u64> {
        match self.expr(vars, e)? {
            Value::Coin(v) => Ok(v),
            _ => fail(e.pos, "expected coin"),
        }
    }
    fn int(&mut self, vars: &mut Vars<'p>, e: &'p Expr) -> Result<i64> {
        match self.expr(vars, e)? {
            Value::Int(v) => Ok(v),
            _ => fail(e.pos, "expected int"),
        }
    }
    fn truth(&mut self, vars: &mut Vars<'p>, e: &'p Expr) -> Result<bool> {
        match self.expr(vars, e)? {
            Value::Bool(v) => Ok(v),
            _ => fail(e.pos, "expected bool"),
        }
    }

    fn expr(&mut self, vars: &mut Vars<'p>, e: &'p Expr) -> Result<Value> {
        self.step(e.pos, 0)?;
        self.nested(e.pos, |m| match &e.kind {
            ExprKind::Int(v) => Ok(Value::Int(*v)),
            ExprKind::Bool(v) => Ok(Value::Bool(*v)),
            ExprKind::Str(s) => {
                m.step(e.pos, s.len())?;
                Ok(Value::Str(Rc::from(s.as_str())))
            }
            ExprKind::Var(name) => read_var(vars, name, e.pos),
            ExprKind::Neg(a) => match m.int(vars, a)?.checked_neg() {
                Some(v) => Ok(Value::Int(v)),
                None => fail(e.pos, TOO_LARGE),
            },
            ExprKind::Not(a) => m.truth(vars, a).map(|v| Value::Bool(!v)),
            ExprKind::Binary(a, op, b) => m.binary(vars, a, *op, b, e.pos),
            ExprKind::Call(name, args) => m.call(vars, name, args, e.pos),
        })
    }

    fn binary(
        &mut self,
        vars: &mut Vars<'p>,
        a: &'p Expr,
        op: Op,
        b: &'p Expr,
        pos: Pos,
    ) -> Result<Value> {
        if matches!(op, Op::And | Op::Or) {
            let left = self.truth(vars, a)?;
            // `true ||` and `false &&` are settled by the left side.
            if left == (op == Op::Or) {
                return Ok(Value::Bool(left));
            }
            return self.truth(vars, b).map(Value::Bool);
        }
        let left = self.expr(vars, a)?;
        let right = self.expr(vars, b)?;
        if let (Value::Str(x), Value::Str(y)) = (&left, &right) {
            self.step(pos, x.len().min(y.len()))?;
        }
        compute(left, op, right, pos)
    }

    fn call(
        &mut self,
        vars: &mut Vars<'p>,
        name: &'p str,
        args: &'p [Expr],
        pos: Pos,
    ) -> Result<Value> {
        let builtin = Builtin::find(name);
        if builtin == Some(Builtin::Amount) {
            return look_at_coin(vars, args, pos);
        }
        let mut values = Vec::with_capacity(args.len());
        for a in args {
            values.push(self.expr(vars, a)?);
        }
        match builtin {
            None => self.call_user(name, values, pos),
            Some(b) => self.builtin(b, &values, pos),
        }
    }

    fn builtin(&mut self, builtin: Builtin, values: &[Value], pos: Pos) -> Result<Value> {
        let host = self.host;
        let text = |bytes: &[u8]| Value::Str(Rc::from(to_hex(bytes)));
        match (builtin, values) {
            (Builtin::Merge, [Value::Coin(a), Value::Coin(b)]) => match a.checked_add(*b) {
                Some(sum) => Ok(Value::Coin(sum)),
                None => fail(pos, LEDGER),
            },
            (Builtin::Hash, [Value::Str(s)]) => {
                self.step(pos, s.len())?;
                Ok(text(&sha3_256(s.as_bytes())))
            }
            (Builtin::BlockTime, []) => host_int(host.block_time_ms, pos),
            (Builtin::BlockHeight, []) => host_int(host.block_height, pos),
            (Builtin::NoteId, []) => Ok(text(&host.note_id)),
            (Builtin::Signed, [Value::Str(s)]) => {
                Ok(Value::Bool(host.signers.iter().any(|x| x.as_str() == &**s)))
            }
            // No secret reads as "", which is not the hash of anything.
            (Builtin::SecretHash, []) => Ok(match host.secret_hash {
                Some(h) => text(&h),
                None => text(&[]),
            }),
            _ => fail(pos, "wrong values for this function"),
        }
    }
}

/// Reading a coin moves it out; anything else is copied.
fn read_var(vars: &mut Vars<'_>, name: &str, pos: Pos) -> Result<Value> {
    let Some((_, slot)) = vars.iter_mut().rev().find(|(n, _)| *n == name) else {
        return fail(pos, "unknown name");
    };
    let value = match slot {
        Some(Value::Coin(_)) => slot.take(),
        other => other.clone(),
    };
    match value {
        Some(v) => Ok(v),
        None => fail(pos, "coin was already used"),
    }
}

/// `amount(c)`: the coin stays where it is.
fn look_at_coin(vars: &Vars<'_>, args: &[Expr], pos: Pos) -> Result<Value> {
    if let [Expr {
        kind: ExprKind::Var(name),
        ..
    }] = args
    {
        if let Some((_, Some(Value::Coin(c)))) = vars.iter().rev().find(|(n, _)| n == name) {
            return host_int(*c, pos);
        }
    }
    fail(pos, "amount takes a coin you still hold")
}

fn host_int(v: u64, pos: Pos) -> Result<Value> {
    match i64::try_from(v) {
        Ok(v) => Ok(Value::Int(v)),
        Err(_) => fail(pos, TOO_LARGE),
    }
}

fn compute(left: Value, op: Op, right: Value, pos: Pos) -> Result<Value> {
    let (a, b) = match (left, right) {
        (Value::Int(a), Value::Int(b)) => (a, b),
        (Value::Bool(a), Value::Bool(b)) => return equality(a == b, op, pos),
        (Value::Str(a), Value::Str(b)) => return equality(a == b, op, pos),
        _ => return fail(pos, "these values do not combine"),
    };
    let number = match op {
        Op::Lt => return Ok(Value::Bool(a < b)),
        Op::Le => return Ok(Value::Bool(a <= b)),
        Op::Gt => return Ok(Value::Bool(a > b)),
        Op::Ge => return Ok(Value::Bool(a >= b)),
        Op::Add => a.checked_add(b),
        Op::Sub => a.checked_sub(b),
        Op::Mul => a.checked_mul(b),
        Op::Div | Op::Mod if b == 0 => return fail(pos, "division by zero"),
        Op::Div => a.checked_div(b),
        Op::Mod => a.checked_rem(b),
        Op::Eq | Op::Ne | Op::And | Op::Or => return equality(a == b, op, pos),
    };
    match number {
        Some(v) => Ok(Value::Int(v)),
        None => fail(pos, TOO_LARGE),
    }
}
fn equality(same: bool, op: Op, pos: Pos) -> Result<Value> {
    match op {
        Op::Eq => Ok(Value::Bool(same)),
        Op::Ne => Ok(Value::Bool(!same)),
        _ => fail(pos, "these values do not combine"),
    }
}
