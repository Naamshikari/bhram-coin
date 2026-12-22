//! The program after names, types and coins were checked. The code
//! generator and the source evaluator both start from here.

use crate::error::Pos;
use bhram_vm::{Asset, EnumDef, Field, MapDef, Op, StructDef, Type, Upgrade, Value};

pub type Var = usize;

#[derive(Debug, Clone)]
pub struct Program {
    pub name: String,
    pub enums: Vec<EnumDef>,
    pub structs: Vec<StructDef>,
    pub assets: Vec<Asset>,
    pub terms: Vec<Field>,
    pub state: Vec<Field>,
    pub maps: Vec<MapDef>,
    pub holds: Vec<Field>,
    pub upgrade: Option<Upgrade>,
    pub claims: Vec<String>,
    pub funcs: Vec<Func>,
    pub create: Func,
    pub actions: Vec<Func>,
}

/// A function or an action. The first variables of an action are the
/// terms, the state, the held values and the parameters.
#[derive(Debug, Clone)]
pub struct Func {
    pub name: String,
    pub params: Vec<Field>,
    pub results: Vec<Type>,
    pub vars: Vec<Type>,
    pub body: Vec<Stmt>,
    /// Checked just before `keep` and `close`.
    pub ensures: Vec<(Expr, String)>,
    /// Checked just before `keep`.
    pub invariants: Vec<(Expr, String)>,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub pos: Pos,
    pub kind: StmtKind,
}
#[derive(Debug, Clone)]
pub enum StmtKind {
    Set(Var, Expr),
    /// A change inside a variable or map entry.
    Change {
        base: Base,
        path: Vec<Step>,
        value: Expr,
    },
    /// Several results of one call.
    Call(usize, Vec<Expr>, Vec<Var>),
    /// An instruction without a result.
    Do(Op, u16, Vec<Expr>),
    Check(Expr, String),
    Stop(String),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    Each {
        item: Var,
        list: Expr,
        max: u32,
        body: Vec<Stmt>,
    },
    Range {
        i: Var,
        from: Expr,
        to: Expr,
        max: u32,
        body: Vec<Stmt>,
    },
    Return(Vec<Expr>),
    Keep,
    Close,
}
#[derive(Debug, Clone)]
pub enum Base {
    Var(Var),
    Map(u16, Expr),
}
#[derive(Debug, Clone)]
pub enum Step {
    Field(u16),
    Index(Expr),
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub pos: Pos,
    pub ty: Type,
    pub kind: ExprKind,
}
#[derive(Debug, Clone)]
pub enum ExprKind {
    Lit(Value),
    Var(Var),
    /// Any instruction with one result. Coin variables are arguments by
    /// name where the instruction only looks at them.
    Op(Op, u16, Vec<Expr>),
    /// `a > b`, or `a >= b`: `a` is evaluated first.
    Greater(Box<Expr>, Box<Expr>, bool),
    /// The second side only runs if the first does not decide.
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Call(usize, Vec<Expr>),
    List(Vec<Expr>),
    /// Value of a held coin inside a promise; 0 once the contract is
    /// closed.
    Held(Var),
}
