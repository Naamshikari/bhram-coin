//! The language.
//!
//! ```text
//! fn half(c: coin) -> coin {
//!     let (a, b) = split(c, amount(c) / 2);
//!     transfer(b, "savings");
//!     return a;
//! }
//! fn main(note: coin) {
//!     assert(block_time() >= 1800000000000);
//!     transfer(half(note), "shop");
//! }
//! ```
//!
//! `main` receives the note being spent as its only coin. No expression
//! creates a coin, and every coin must be used exactly once on every
//! path, so what comes in is what goes out. `int`, `bool` and `string`
//! values can be copied and their variables reassigned.
//!
//! Builtins: `merge(coin, coin)`, `amount(coin variable)` (looks without
//! using it up), `hash(string)` (SHA3-256 as lowercase hex), and the
//! read-only facts `block_time()` (unix milliseconds), `block_height()`,
//! `note_id()`, `signed(address)`, `secret_hash()` (`""` without a
//! secret).
//!
//! Every program ends: there are no loops, and a function can only call
//! functions written above it. A step budget bounds the time.
//!
//! Integers are 64-bit signed. Overflow, `x / 0`, `x % 0`, and the
//! smallest integer divided by -1 are errors that stop the run. Division
//! truncates toward zero and `%` takes the sign of the left side.

mod check;
mod lex;
mod parse;
mod run;

use alloc::{boxed::Box, string::String, vec::Vec};
use core::fmt;

pub use run::{run, HostInputs, Outcome};

/// Limits. Over any of them a program is refused with an error.
pub const MAX_SOURCE_BYTES: usize = 16 * 1024;
pub const MAX_FUNCTIONS: usize = 64;
pub const MAX_EXPR_DEPTH: usize = 24;
pub const MAX_BLOCK_DEPTH: usize = 12;
/// Blocks and expressions together, across nested calls.
pub const MAX_RUN_DEPTH: usize = 96;
pub const MAX_STEPS: u64 = 100_000;
pub const MAX_TRANSFERS: usize = 64;
/// String bytes copied, hashed or compared per step.
pub const BYTES_PER_STEP: usize = 64;

/// A refusal: which stage, where (1-based), and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LangError {
    pub stage: Stage,
    pub line: u32,
    pub col: u32,
    pub message: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Parse,
    Check,
    Run,
}
impl LangError {
    fn new(stage: Stage, pos: Pos, message: impl Into<String>) -> Self {
        Self {
            stage,
            line: pos.0,
            col: pos.1,
            message: message.into(),
        }
    }
}
impl fmt::Display for LangError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}:{}: {}", self.line, self.col, self.message)
    }
}
impl core::error::Error for LangError {}

type Result<T> = core::result::Result<T, LangError>;
type Pos = (u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Type {
    Int,
    Bool,
    Str,
    Coin,
    /// A function without a result.
    Unit,
}
impl Type {
    fn name(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Bool => "bool",
            Self::Str => "string",
            Self::Coin => "coin",
            Self::Unit => "nothing",
        }
    }
}

/// A program that passed every check.
#[derive(Debug)]
pub struct Program {
    fns: Vec<Function>,
}
#[derive(Debug)]
struct Function {
    name: String,
    params: Vec<(String, Type)>,
    ret: Type,
    body: Vec<Stmt>,
    pos: Pos,
}
#[derive(Debug)]
struct Stmt {
    pos: Pos,
    kind: StmtKind,
}
#[derive(Debug)]
enum StmtKind {
    Let(String, Expr),
    /// `let (a, b) = split(coin, amount);`
    Split(String, String, Expr, Expr),
    Assign(String, Expr),
    Transfer(Expr, Expr),
    Burn(Expr),
    Assert(Expr),
    /// A call used as a statement; must return nothing.
    Call(Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    Return(Option<Expr>),
}
#[derive(Debug)]
struct Expr {
    pos: Pos,
    kind: ExprKind,
}
#[derive(Debug)]
enum ExprKind {
    Int(i64),
    Bool(bool),
    Str(String),
    Var(String),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Binary(Box<Expr>, Op, Box<Expr>),
    Call(String, Vec<Expr>),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Builtin {
    Merge,
    Amount,
    Hash,
    BlockTime,
    BlockHeight,
    NoteId,
    Signed,
    SecretHash,
}
impl Builtin {
    fn find(name: &str) -> Option<Self> {
        Some(match name {
            "merge" => Self::Merge,
            "amount" => Self::Amount,
            "hash" => Self::Hash,
            "block_time" => Self::BlockTime,
            "block_height" => Self::BlockHeight,
            "note_id" => Self::NoteId,
            "signed" => Self::Signed,
            "secret_hash" => Self::SecretHash,
            _ => return None,
        })
    }
    /// Parameter types and result. `amount` is checked separately: it
    /// looks at a coin variable without using it up.
    fn signature(self) -> (&'static [Type], Type) {
        match self {
            Self::Merge => (&[Type::Coin, Type::Coin], Type::Coin),
            Self::Amount => (&[Type::Coin], Type::Int),
            Self::Hash => (&[Type::Str], Type::Str),
            Self::BlockTime | Self::BlockHeight => (&[], Type::Int),
            Self::NoteId | Self::SecretHash => (&[], Type::Str),
            Self::Signed => (&[Type::Str], Type::Bool),
        }
    }
}

/// Parse and check. A returned program cannot copy or lose a coin.
pub fn check_program(source: &str) -> Result<Program> {
    let program = parse::parse(source)?;
    check::check(&program)?;
    Ok(program)
}
