//! The program as written.

use crate::error::Pos;

#[derive(Debug, Clone, Default)]
pub struct File {
    /// `use std.math;`
    pub uses: Vec<(String, Pos)>,
    pub funcs: Vec<Func>,
    pub contract: Option<Contract>,
    pub tests: Vec<Test>,
}
#[derive(Debug, Clone, Default)]
pub struct Contract {
    pub name: String,
    pub pos: Pos,
    /// Assets chosen at creation.
    pub params: Vec<(String, Pos)>,
    pub assets: Vec<AssetDecl>,
    pub consts: Vec<Const>,
    pub enums: Vec<(String, Pos, Vec<String>)>,
    pub structs: Vec<(String, Pos, Vec<Param>)>,
    pub terms: Vec<Param>,
    pub state: Vec<Param>,
    pub maps: Vec<(Param, Ty)>,
    pub holds: Vec<Param>,
    pub invariants: Vec<Claim>,
    /// Term, delay.
    pub upgrade: Option<(String, Expr, Pos)>,
    pub funcs: Vec<Func>,
    pub create: Option<Action>,
    pub actions: Vec<Action>,
    /// The word BHRAM appears somewhere.
    pub native: bool,
}
#[derive(Debug, Clone)]
pub struct AssetDecl {
    pub name: String,
    pub pos: Pos,
    pub decimals: Option<Expr>,
    pub cap: Option<Expr>,
}
#[derive(Debug, Clone)]
pub struct Const {
    pub name: String,
    pub pos: Pos,
    pub ty: Ty,
    pub value: Expr,
    /// The value as written.
    pub text: String,
}
/// Name and type; also for fields.
#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub pos: Pos,
    pub ty: Ty,
}
#[derive(Debug, Clone)]
pub struct Ty {
    pub pos: Pos,
    pub name: String,
    pub args: Vec<TyArg>,
}
#[derive(Debug, Clone)]
pub enum TyArg {
    Ty(Ty),
    Number(u64),
}
/// A condition with the words it was written in.
#[derive(Debug, Clone)]
pub struct Claim {
    pub expr: Expr,
    pub text: String,
}
#[derive(Debug, Clone)]
pub struct Func {
    pub name: String,
    pub pos: Pos,
    pub params: Vec<Param>,
    pub results: Vec<Ty>,
    pub uses: Vec<(String, Pos)>,
    pub body: Vec<Stmt>,
}
#[derive(Debug, Clone)]
pub struct Action {
    pub name: String,
    pub pos: Pos,
    pub params: Vec<Param>,
    pub needs: Vec<Claim>,
    pub ensures: Vec<Claim>,
    pub body: Vec<Stmt>,
}
#[derive(Debug, Clone)]
pub struct Stmt {
    pub pos: Pos,
    pub kind: StmtKind,
}
#[derive(Debug, Clone)]
pub enum StmtKind {
    /// Names, mutable, type, value.
    Let(Vec<(String, Pos)>, bool, Option<Ty>, Expr),
    /// `None`, `+` or `-`.
    Assign(Expr, Option<char>, Expr),
    Expr(Expr),
    Check(Claim, Option<String>),
    Stop(String),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// `for x in list`
    Each(String, Expr, Vec<Stmt>),
    /// `for i in a..b max n`
    Range(String, Expr, Expr, Option<Expr>, Vec<Stmt>),
    Return(Vec<Expr>),
    Keep,
    Close,
}
#[derive(Debug, Clone)]
pub struct Expr {
    pub pos: Pos,
    pub kind: ExprKind,
}
#[derive(Debug, Clone)]
pub enum ExprKind {
    Number(String),
    /// `1.50 BHRAM`
    Money(String, String),
    /// `7 days`, in milliseconds
    Duration(u64),
    Bool(bool),
    Text(String),
    Hex(Vec<u8>),
    Key([u8; 32]),
    Hash([u8; 32]),
    Name(String),
    List(Vec<Expr>),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    /// Name, asset in `<...>`, arguments.
    Call(String, Option<String>, Vec<Expr>),
    /// `Position(owner: k, size: 5)`
    Make(String, Vec<(String, Expr)>),
    Not(Box<Expr>),
    Binary(Bin, Box<Expr>, Box<Expr>),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bin {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
}

/// `test "name" { ... }`
#[derive(Debug, Clone)]
pub struct Test {
    pub name: String,
    pub steps: Vec<Step>,
}
#[derive(Debug, Clone)]
pub struct Step {
    pub pos: Pos,
    pub kind: StepKind,
}
#[derive(Debug, Clone)]
pub enum StepKind {
    Let(String, Expr),
    Wait(Expr),
    /// `fails`, expected words of the refusal, `create` or an action,
    /// arguments, signers.
    Run {
        fails: Option<Option<String>>,
        action: Option<String>,
        args: Vec<Expr>,
        by: Vec<Expr>,
    },
    Expect(Claim),
    ExpectClosed,
}
