//! Tokens to a tree. Nesting is bounded here, which bounds every later
//! recursive walk over the tree.

use super::lex::{lex, Tok};
use super::*;
use alloc::{format, vec};

const KEYWORDS: [&str; 16] = [
    "fn", "let", "if", "else", "return", "assert", "transfer", "burn", "split", "true", "false",
    "int", "bool", "string", "coin", "main",
];

struct Parser {
    toks: Vec<(Tok, Pos)>,
    at: usize,
    expr_depth: usize,
    block_depth: usize,
}

pub(super) fn parse(source: &str) -> Result<Program> {
    let mut p = Parser {
        toks: lex(source)?,
        at: 0,
        expr_depth: 0,
        block_depth: 0,
    };
    let mut fns = Vec::new();
    while *p.peek() != Tok::End {
        if fns.len() == MAX_FUNCTIONS {
            return p.fail("too many functions");
        }
        fns.push(p.function()?);
    }
    Ok(Program { fns })
}

impl Parser {
    fn peek(&self) -> &Tok {
        self.toks.get(self.at).map_or(&Tok::End, |(t, _)| t)
    }
    fn pos(&self) -> Pos {
        self.toks
            .get(self.at)
            .or(self.toks.last())
            .map_or((1, 1), |(_, p)| *p)
    }
    fn fail<T>(&self, msg: impl Into<String>) -> Result<T> {
        Err(LangError::new(Stage::Parse, self.pos(), msg))
    }
    fn is(&self, sym: &str) -> bool {
        matches!(self.peek(), Tok::Sym(s) if *s == sym)
    }
    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Name(n) if n == word)
    }
    fn eat(&mut self, sym: &str) -> bool {
        let hit = self.is(sym);
        self.at += usize::from(hit);
        hit
    }
    fn eat_word(&mut self, word: &str) -> bool {
        let hit = self.is_word(word);
        self.at += usize::from(hit);
        hit
    }
    fn want(&mut self, sym: &str) -> Result<()> {
        if self.eat(sym) {
            Ok(())
        } else {
            self.fail(format!("expected `{sym}`"))
        }
    }
    /// A name for a variable or function.
    fn name(&mut self) -> Result<String> {
        match self.peek() {
            Tok::Name(n) if !KEYWORDS.contains(&n.as_str()) => {
                let n = n.clone();
                self.at += 1;
                Ok(n)
            }
            _ => self.fail("expected a name"),
        }
    }
    fn ty(&mut self) -> Result<Type> {
        for ty in [Type::Int, Type::Bool, Type::Str, Type::Coin] {
            if self.eat_word(ty.name()) {
                return Ok(ty);
            }
        }
        self.fail("expected a type: int, bool, string or coin")
    }

    fn function(&mut self) -> Result<Function> {
        if !self.eat_word("fn") {
            return self.fail("expected `fn`");
        }
        let pos = self.pos();
        let name = if self.eat_word("main") {
            "main".into()
        } else {
            self.name()?
        };
        self.want("(")?;
        let mut params = Vec::new();
        while !self.is(")") {
            let p = self.name()?;
            self.want(":")?;
            params.push((p, self.ty()?));
            if !self.eat(",") {
                break;
            }
        }
        self.want(")")?;
        let ret = if self.eat("->") {
            self.ty()?
        } else {
            Type::Unit
        };
        Ok(Function {
            name,
            params,
            ret,
            body: self.block()?,
            pos,
        })
    }

    fn block(&mut self) -> Result<Vec<Stmt>> {
        self.deeper_block(|p| {
            p.want("{")?;
            let mut stmts = Vec::new();
            while !p.eat("}") {
                stmts.push(p.stmt()?);
            }
            Ok(stmts)
        })
    }
    fn deeper_block<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.block_depth == MAX_BLOCK_DEPTH {
            return self.fail("blocks are nested too deeply");
        }
        self.block_depth += 1;
        let r = f(self);
        self.block_depth -= 1;
        r
    }

    fn stmt(&mut self) -> Result<Stmt> {
        let pos = self.pos();
        if self.eat_word("if") {
            let kind = self.if_rest()?;
            return Ok(Stmt { pos, kind });
        }
        let kind = if self.eat_word("let") {
            if self.eat("(") {
                let a = self.name()?;
                self.want(",")?;
                let b = self.name()?;
                self.want(")")?;
                self.want("=")?;
                if !self.eat_word("split") {
                    return self.fail("a pair of names is only filled by split(coin, amount)");
                }
                let [coin, part] = self.args()?;
                StmtKind::Split(a, b, coin, part)
            } else {
                let name = self.name()?;
                self.want("=")?;
                StmtKind::Let(name, self.expr()?)
            }
        } else if self.eat_word("transfer") {
            let [coin, to] = self.args()?;
            StmtKind::Transfer(coin, to)
        } else if self.eat_word("burn") {
            let [coin] = self.args()?;
            StmtKind::Burn(coin)
        } else if self.eat_word("assert") {
            let [cond] = self.args()?;
            StmtKind::Assert(cond)
        } else if self.eat_word("return") {
            StmtKind::Return(if self.is(";") {
                None
            } else {
                Some(self.expr()?)
            })
        } else if *self.peek() == Tok::End {
            return self.fail("expected `}`");
        } else {
            let name = self.name()?;
            if self.eat("=") {
                StmtKind::Assign(name, self.expr()?)
            } else {
                StmtKind::Call(Expr {
                    pos,
                    kind: ExprKind::Call(name, self.arg_list()?),
                })
            }
        };
        self.want(";")?;
        Ok(Stmt { pos, kind })
    }
    fn if_rest(&mut self) -> Result<StmtKind> {
        let cond = self.expr()?;
        let then = self.block()?;
        let els = if !self.eat_word("else") {
            Vec::new()
        } else if self.is_word("if") {
            // `else if` is a nested block and counts as one.
            vec![self.deeper_block(Self::stmt)?]
        } else {
            self.block()?
        };
        Ok(StmtKind::If(cond, then, els))
    }

    fn arg_list(&mut self) -> Result<Vec<Expr>> {
        self.want("(")?;
        let mut args = Vec::new();
        while !self.is(")") {
            args.push(self.expr()?);
            if !self.eat(",") {
                break;
            }
        }
        self.want(")")?;
        Ok(args)
    }
    fn args<const N: usize>(&mut self) -> Result<[Expr; N]> {
        let pos = self.pos();
        self.arg_list()?
            .try_into()
            .map_err(|_| LangError::new(Stage::Parse, pos, format!("expected {N} value(s) here")))
    }

    /// One level deeper; everything that recurses goes through here.
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.expr_depth == MAX_EXPR_DEPTH {
            return self.fail("expression is nested too deeply");
        }
        self.expr_depth += 1;
        let r = f(self);
        self.expr_depth -= 1;
        r
    }
    fn expr(&mut self) -> Result<Expr> {
        self.deeper(|p| p.binary(0))
    }
    fn binary(&mut self, level: usize) -> Result<Expr> {
        const LEVELS: [&[(&str, Op)]; 5] = [
            &[("||", Op::Or)],
            &[("&&", Op::And)],
            &[
                ("==", Op::Eq),
                ("!=", Op::Ne),
                ("<=", Op::Le),
                (">=", Op::Ge),
                ("<", Op::Lt),
                (">", Op::Gt),
            ],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Mod)],
        ];
        let Some(ops) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        let mut chain = 0;
        while let Some((sym, op)) = ops.iter().find(|(s, _)| self.is(s)) {
            // `a + b + c + ...` leans left: its length is tree depth.
            chain += 1;
            if chain > MAX_EXPR_DEPTH {
                return self.fail("expression is too long; use a variable");
            }
            if level == 2 && chain > 1 {
                return self.fail("comparisons do not chain; use `&&`");
            }
            let pos = self.pos();
            self.want(sym)?;
            let right = self.binary(level + 1)?;
            left = Expr {
                pos,
                kind: ExprKind::Binary(Box::new(left), *op, Box::new(right)),
            };
        }
        Ok(left)
    }
    fn unary(&mut self) -> Result<Expr> {
        let pos = self.pos();
        let kind = if self.eat("-") {
            ExprKind::Neg(Box::new(self.deeper(Self::unary)?))
        } else if self.eat("!") {
            ExprKind::Not(Box::new(self.deeper(Self::unary)?))
        } else if self.eat("(") {
            let e = self.expr()?;
            self.want(")")?;
            return Ok(e);
        } else if self.eat_word("true") {
            ExprKind::Bool(true)
        } else if self.eat_word("false") {
            ExprKind::Bool(false)
        } else {
            match self.peek().clone() {
                Tok::Int(v) => {
                    self.at += 1;
                    ExprKind::Int(v)
                }
                Tok::Str(s) => {
                    self.at += 1;
                    ExprKind::Str(s)
                }
                Tok::Name(_) => {
                    let name = self.name()?;
                    if self.is("(") {
                        ExprKind::Call(name, self.arg_list()?)
                    } else {
                        ExprKind::Var(name)
                    }
                }
                _ => return self.fail("expected a value"),
            }
        };
        Ok(Expr { pos, kind })
    }
}
