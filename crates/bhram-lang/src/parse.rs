//! Tokens to [`crate::ast`]. The grammar is in docs/BHRAM-SCRIPT.md.

use crate::ast::*;
use crate::error::{closest, Error, Pos, Result};
use crate::lex::{lex, Kind, Token};
use bhram_core::hash::from_hex;
use bhram_core::Address;

/// Nesting of blocks and expressions together.
const MAX_DEPTH: u32 = 48;
const MAX_VALUES: u32 = 160;
pub const NATIVE: &str = "BHRAM";

pub const KEYWORDS: [&str; 39] = [
    "language",
    "use",
    "contract",
    "asset",
    "const",
    "enum",
    "struct",
    "terms",
    "state",
    "map",
    "holds",
    "invariant",
    "upgrade",
    "by",
    "after",
    "fn",
    "uses",
    "create",
    "action",
    "needs",
    "ensures",
    "let",
    "var",
    "if",
    "else",
    "for",
    "in",
    "check",
    "stop",
    "return",
    "keep",
    "close",
    "and",
    "or",
    "not",
    "true",
    "false",
    "test",
    "old",
];

struct Parser<'s> {
    tokens: Vec<Token<'s>>,
    at: usize,
    depth: u32,
    /// Inside an expression, and how many values it has so far. Bounds
    /// how deep the tree can get, which nesting alone does not: `1 + 1 +
    /// 1 ...` leans to one side.
    inside: u32,
    values: u32,
}

/// One expression and nothing after it.
pub fn expression(source: &str) -> Result<Expr> {
    let mut p = Parser::new(source)?;
    let e = p.expr()?;
    if p.now().kind != Kind::End {
        return Err(p.expected("nothing more"));
    }
    Ok(e)
}

/// Parse a whole file. `library`: only functions, no `language` line.
pub fn parse(source: &str, library: bool) -> Result<File> {
    let mut p = Parser::new(source)?;
    if !library {
        p.header()?;
    }
    let mut f = File::default();
    while p.now().kind != Kind::End {
        let t = p.now();
        match t.text {
            "use" if !library => {
                p.next();
                let name = p.name("a library")?;
                p.sign(".")?;
                let part = p.name("a library")?;
                p.sign(";")?;
                if name.0 != "std" {
                    return Err(Error::new(name.1, "only `std` libraries exist"));
                }
                f.uses.push((part.0, t.pos));
            }
            "fn" => f.funcs.push(p.func()?),
            "contract" if !library => {
                let c = p.contract()?;
                if f.contract.is_some() {
                    return Err(Error::new(c.pos, "a file has one contract"));
                }
                f.contract = Some(c);
            }
            "test" if !library => f.tests.push(p.test()?),
            _ => {
                return Err(p.expected("`contract`, `fn`, `use` or `test`"));
            }
        }
    }
    Ok(f)
}

impl<'s> Parser<'s> {
    fn new(source: &'s str) -> Result<Self> {
        let tokens = lex(source)?
            .into_iter()
            .filter(|t| t.kind != Kind::Comment)
            .collect();
        Ok(Self {
            tokens,
            at: 0,
            depth: 0,
            inside: 0,
            values: 0,
        })
    }
    fn now(&self) -> Token<'s> {
        self.peek(0)
    }
    fn peek(&self, n: usize) -> Token<'s> {
        let last = self.tokens.last().copied();
        let end = Token {
            kind: Kind::End,
            text: "",
            pos: last.map_or(Pos::default(), |t| t.pos),
        };
        self.tokens.get(self.at + n).copied().unwrap_or(end)
    }
    fn next(&mut self) -> Token<'s> {
        let t = self.now();
        self.at += 1;
        t
    }
    fn expected(&self, what: &str) -> Error {
        let t = self.now();
        let found = match t.kind {
            Kind::End => "the end of the file".into(),
            _ => format!("`{}`", t.text),
        };
        let e = Error::new(t.pos, format!("expected {what}, found {found}"));
        let known = KEYWORDS.iter().copied();
        match (t.kind, closest(t.text, known)) {
            (Kind::Name, Some(k)) if k != t.text => e.help(format!("did you mean `{k}`?")),
            _ => e,
        }
    }
    fn is(&self, text: &str) -> bool {
        let t = self.now();
        t.text == text && matches!(t.kind, Kind::Sign | Kind::Name)
    }
    fn eat(&mut self, text: &str) -> bool {
        let yes = self.is(text);
        if yes {
            self.at += 1;
        }
        yes
    }
    fn sign(&mut self, text: &str) -> Result<Pos> {
        let pos = self.now().pos;
        if self.eat(text) {
            return Ok(pos);
        }
        let e = self.expected(&format!("`{text}`"));
        Err(if text == ";" {
            // The mistake is at the end of the line before.
            e.help("every statement ends with `;`")
        } else {
            e
        })
    }
    fn name(&mut self, what: &str) -> Result<(String, Pos)> {
        let t = self.now();
        if t.kind != Kind::Name {
            return Err(self.expected(what));
        }
        if KEYWORDS.contains(&t.text) {
            return Err(
                Error::new(t.pos, format!("`{}` is a word of the language", t.text))
                    .help("choose another name"),
            );
        }
        if t.text.len() > bhram_vm::MAX_NAME_BYTES {
            return Err(Error::new(t.pos, "this name is too long"));
        }
        self.at += 1;
        Ok((t.text.into(), t.pos))
    }
    fn text(&mut self, what: &str) -> Result<String> {
        let t = self.now();
        if t.kind != Kind::Text {
            return Err(self.expected(what));
        }
        self.at += 1;
        let s = t.text.trim_matches('"');
        if s.len() > bhram_vm::MAX_TEXT_BYTES {
            return Err(Error::new(t.pos, "this text is too long"));
        }
        Ok(s.into())
    }
    fn number(&mut self) -> Result<u64> {
        let t = self.now();
        let n = t.text.replace('_', "").parse().ok();
        match (t.kind, n) {
            (Kind::Number, Some(n)) => {
                self.at += 1;
                Ok(n)
            }
            _ => Err(self.expected("a whole number")),
        }
    }
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(Error::new(self.now().pos, "nested too deeply"));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }
    /// `item, item, ...` up to and with `end`; a last comma is fine.
    fn items<T>(&mut self, end: &str, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let mut v = Vec::new();
        loop {
            if self.eat(end) {
                return Ok(v);
            }
            v.push(f(self)?);
            if !self.eat(",") {
                self.sign(end)?;
                return Ok(v);
            }
        }
    }

    fn header(&mut self) -> Result<()> {
        let pos = self.now().pos;
        if !self.eat("language") {
            return Err(
                Error::new(pos, "the first line must name the language version")
                    .help("start the file with `language 1;`"),
            );
        }
        let n = self.number()?;
        if n != crate::LANGUAGE_VERSION {
            return Err(Error::new(
                pos,
                format!(
                    "this compiler knows language {} only",
                    crate::LANGUAGE_VERSION
                ),
            ));
        }
        self.sign(";")?;
        Ok(())
    }

    fn param(&mut self) -> Result<Param> {
        let (name, pos) = self.name("a name")?;
        self.sign(":")?;
        let ty = self.ty()?;
        Ok(Param { name, pos, ty })
    }
    fn ty(&mut self) -> Result<Ty> {
        self.deeper(|p| {
            let (name, pos) = p.name("a type")?;
            let mut args = Vec::new();
            if p.eat("<") {
                args = p.items(">", |p| {
                    Ok(if p.now().kind == Kind::Number {
                        TyArg::Number(p.number()?)
                    } else {
                        TyArg::Ty(p.ty()?)
                    })
                })?;
            }
            Ok(Ty { pos, name, args })
        })
    }

    fn contract(&mut self) -> Result<Contract> {
        let from = self.at;
        self.next();
        let (name, pos) = self.name("the contract's name")?;
        let mut c = Contract {
            name,
            pos,
            ..Contract::default()
        };
        if self.eat("<") {
            c.params = self.items(">", |p| p.name("an asset name"))?;
        }
        self.sign("{")?;
        while !self.eat("}") {
            let t = self.now();
            match t.text {
                "asset" => {
                    self.next();
                    let (name, pos) = self.name("the asset's name")?;
                    let mut a = AssetDecl {
                        name,
                        pos,
                        decimals: None,
                        cap: None,
                    };
                    self.sign("{")?;
                    for _ in 0..2 {
                        let t = self.next();
                        let e = self.expr()?;
                        match t.text {
                            "decimals" => a.decimals = Some(e),
                            "cap" => a.cap = Some(e),
                            _ => return Err(Error::new(t.pos, "an asset has `decimals` and `cap`")
                                .help("asset Gold { decimals 2, cap 1_000_000.00 }")),
                        }
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.sign("}")?;
                    c.assets.push(a);
                }
                "const" => {
                    self.next();
                    let p = self.param()?;
                    self.sign("=")?;
                    let value = self.expr()?;
                    self.sign(";")?;
                    c.consts.push(Const {
                        name: p.name,
                        pos: p.pos,
                        ty: p.ty,
                        value,
                    });
                }
                "enum" => {
                    self.next();
                    let (name, pos) = self.name("a name")?;
                    self.sign("{")?;
                    let v = self.items("}", |p| p.name("a variant").map(|n| n.0))?;
                    c.enums.push((name, pos, v));
                }
                "struct" => {
                    self.next();
                    let (name, pos) = self.name("a name")?;
                    self.sign("{")?;
                    let v = self.items("}", Self::param)?;
                    c.structs.push((name, pos, v));
                }
                "terms" | "state" | "holds" => {
                    self.next();
                    self.sign("{")?;
                    let v = self.items("}", Self::param)?;
                    let into = match t.text {
                        "terms" => &mut c.terms,
                        "state" => &mut c.state,
                        _ => &mut c.holds,
                    };
                    if !into.is_empty() {
                        return Err(Error::new(t.pos, format!("a second `{}` block", t.text)));
                    }
                    *into = v;
                }
                "map" => {
                    self.next();
                    let key = self.param()?;
                    self.sign("=>")?;
                    let value = self.ty()?;
                    self.sign(";")?;
                    c.maps.push((key, value));
                }
                "invariant" => {
                    self.next();
                    let claim = self.claim()?;
                    self.sign(";")?;
                    c.invariants.push(claim);
                }
                "upgrade" => {
                    self.next();
                    self.sign("by")?;
                    let term = self.name("a term of type Key")?;
                    self.sign("after")?;
                    let e = self.expr()?;
                    self.sign(";")?;
                    c.upgrade = Some((term.0, e, term.1));
                }
                "fn" => c.funcs.push(self.func()?),
                "create" => {
                    let a = self.action("create".into())?;
                    if c.create.is_some() {
                        return Err(Error::new(a.pos, "a second `create`"));
                    }
                    c.create = Some(a);
                }
                "action" => {
                    self.next();
                    let (name, _) = {
                        let n = self.now();
                        // The word stays for `action()` to eat.
                        self.name("the action's name").inspect(|_| self.at -= 1).map(|x| (x.0, n.pos))?
                    };
                    c.actions.push(self.action(name)?);
                }
                _ => return Err(self.expected("a part of the contract").or_help(
                    "asset, const, enum, struct, terms, state, map, holds, invariant, upgrade, fn, create, action or `}`",
                )),
            }
        }
        let mut words = self.tokens.iter().take(self.at).skip(from);
        c.native = words.any(|t| t.kind == Kind::Name && t.text == NATIVE);
        Ok(c)
    }

    /// From the name (or the word `create`) on.
    fn action(&mut self, name: String) -> Result<Action> {
        let pos = self.next().pos;
        self.sign("(")?;
        let params = self.items(")", Self::param)?;
        let (mut needs, mut ensures) = (Vec::new(), Vec::new());
        loop {
            if self.eat("needs") {
                needs.push(self.claim()?);
            } else if self.eat("ensures") {
                ensures.push(self.claim()?);
            } else {
                break;
            }
        }
        Ok(Action {
            name,
            pos,
            params,
            needs,
            ensures,
            body: self.block()?,
        })
    }
    /// An expression and its words.
    fn claim(&mut self) -> Result<Claim> {
        let from = self.at;
        let expr = self.expr()?;
        let tokens = self.tokens.get(from..self.at).unwrap_or(&[]);
        let mut text = crate::format::join(tokens);
        if text.len() > bhram_vm::MAX_TEXT_BYTES {
            text = text.chars().take(bhram_vm::MAX_TEXT_BYTES - 3).collect();
            text.push_str("...");
        }
        Ok(Claim { expr, text })
    }

    fn func(&mut self) -> Result<Func> {
        self.next();
        let (name, pos) = self.name("the function's name")?;
        self.sign("(")?;
        let params = self.items(")", Self::param)?;
        let mut results = Vec::new();
        if self.eat("->") {
            if self.eat("(") {
                results = self.items(")", Self::ty)?;
            } else {
                results.push(self.ty()?);
            }
        }
        let mut uses = Vec::new();
        if self.eat("uses") {
            loop {
                uses.push(self.name("an effect")?);
                if !self.eat(",") {
                    break;
                }
            }
        }
        Ok(Func {
            name,
            pos,
            params,
            results,
            uses,
            body: self.block()?,
        })
    }

    fn block(&mut self) -> Result<Vec<Stmt>> {
        self.deeper(|p| {
            p.sign("{")?;
            let mut v = Vec::new();
            while !p.eat("}") {
                if p.now().kind == Kind::End {
                    return Err(p.expected("`}`"));
                }
                v.push(p.stmt()?);
            }
            Ok(v)
        })
    }

    fn stmt(&mut self) -> Result<Stmt> {
        let t = self.now();
        let kind = match t.text {
            "let" | "var" => {
                self.next();
                let names = if self.eat("(") {
                    self.items(")", |p| p.name("a name"))?
                } else {
                    vec![self.name("a name")?]
                };
                let ty = if self.eat(":") {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.sign("=")?;
                StmtKind::Let(names, t.text == "var", ty, self.expr()?)
            }
            "if" => return self.if_stmt(),
            "for" => {
                self.next();
                let (name, _) = self.name("a name")?;
                self.sign("in")?;
                let from = self.expr()?;
                let kind = if self.eat("..") {
                    let to = self.expr()?;
                    let max = if self.eat("max") {
                        Some(self.expr()?)
                    } else {
                        None
                    };
                    StmtKind::Range(name, from, to, max, self.block()?)
                } else {
                    StmtKind::Each(name, from, self.block()?)
                };
                return Ok(Stmt { pos: t.pos, kind });
            }
            "check" => {
                self.next();
                let c = self.claim()?;
                let words = if self.eat(",") {
                    Some(self.text("a message")?)
                } else {
                    None
                };
                StmtKind::Check(c, words)
            }
            "stop" => {
                self.next();
                StmtKind::Stop(self.text("a message")?)
            }
            "return" => {
                self.next();
                let mut v = Vec::new();
                if self.is("(") && self.is_tuple() {
                    self.next();
                    v = self.items(")", Self::expr)?;
                } else if !self.is(";") {
                    v.push(self.expr()?);
                }
                StmtKind::Return(v)
            }
            "keep" => {
                self.next();
                StmtKind::Keep
            }
            "close" => {
                self.next();
                StmtKind::Close
            }
            "continue" | "break" | "while" | "loop" => {
                let e = Error::new(t.pos, format!("there is no `{}`", t.text));
                return Err(match t.text {
                    "continue" => e.help("`keep;` ends an action and keeps the contract; a loop always runs its whole range"),
                    _ => e.help("use `for i in 0..n max 16 { ... }`; every loop has a known maximum"),
                });
            }
            _ => {
                let e = self.expr()?;
                if self.eat("=") {
                    StmtKind::Assign(e, None, self.expr()?)
                } else if self.eat("+=") {
                    StmtKind::Assign(e, Some('+'), self.expr()?)
                } else if self.eat("-=") {
                    StmtKind::Assign(e, Some('-'), self.expr()?)
                } else {
                    StmtKind::Expr(e)
                }
            }
        };
        self.sign(";")?;
        Ok(Stmt { pos: t.pos, kind })
    }
    fn if_stmt(&mut self) -> Result<Stmt> {
        self.deeper(|p| {
            let pos = p.next().pos;
            let cond = p.expr()?;
            let yes = p.block()?;
            let no = if !p.eat("else") {
                Vec::new()
            } else if p.is("if") {
                vec![p.if_stmt()?]
            } else {
                p.block()?
            };
            Ok(Stmt {
                pos,
                kind: StmtKind::If(cond, yes, no),
            })
        })
    }
    /// At `(`: is there a comma at its own level?
    fn is_tuple(&self) -> bool {
        let mut level = 0u32;
        for t in self.tokens.iter().skip(self.at) {
            match (t.kind, t.text) {
                (Kind::Sign, "(" | "[" | "{") => level += 1,
                (Kind::Sign, ")" | "]" | "}") => {
                    level = level.saturating_sub(1);
                    if level == 0 {
                        return false;
                    }
                }
                (Kind::Sign, ",") if level == 1 => return true,
                (Kind::Sign, ";") | (Kind::End, _) => return false,
                _ => {}
            }
        }
        false
    }

    pub fn expr(&mut self) -> Result<Expr> {
        if self.inside == 0 {
            self.values = 0;
        }
        self.inside += 1;
        let r = self.deeper(|p| p.level(0));
        self.inside -= 1;
        r
    }
    /// 0 or, 1 and, 2 not, 3 comparison, 4 sum, 5 product
    fn level(&mut self, n: u8) -> Result<Expr> {
        if n == 2 {
            let pos = self.now().pos;
            if self.eat("not") {
                let e = self.deeper(|p| p.level(2))?;
                return Ok(Expr {
                    pos,
                    kind: ExprKind::Not(Box::new(e)),
                });
            }
            return self.level(3);
        }
        if n == 6 {
            return self.postfix();
        }
        let mut left = self.level(n + 1)?;
        let mut compared = false;
        loop {
            let t = self.now();
            let op = match (n, t.text) {
                _ if !matches!(t.kind, Kind::Sign | Kind::Name) => break,
                (0, "or") => Bin::Or,
                (1, "and") => Bin::And,
                (3, "==") => Bin::Eq,
                (3, "!=") => Bin::Ne,
                (3, "<") => Bin::Lt,
                (3, "<=") => Bin::Le,
                (3, ">") => Bin::Gt,
                (3, ">=") => Bin::Ge,
                (4, "+") => Bin::Add,
                (4, "-") => Bin::Sub,
                (5, "*") => Bin::Mul,
                (_, "/") => {
                    return Err(
                        Error::new(t.pos, "there is no `/`: say which way to round").help(
                            "div_down(a, b), div_up(a, b), or mul_div_down(a, b, c) for a * b / c",
                        ),
                    )
                }
                (_, "%") => return Err(Error::new(t.pos, "there is no `%`").help("rem(a, b)")),
                (_, "&" | "|" | "!") => {
                    return Err(Error::new(t.pos, format!("there is no `{}`", t.text))
                        .help("use the words `and`, `or`, `not`"))
                }
                _ => break,
            };
            if n == 3 && compared {
                return Err(Error::new(t.pos, "comparisons cannot be chained")
                    .help("join two comparisons with `and`"));
            }
            compared = true;
            self.next();
            let right = self.deeper(|p| p.level(n + 1))?;
            left = Expr {
                pos: t.pos,
                kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
            };
        }
        Ok(left)
    }
    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.atom()?;
        let mut steps = 0;
        loop {
            let pos = self.now().pos;
            if self.eat(".") {
                let (f, _) = self.name("a field name")?;
                e = Expr {
                    pos,
                    kind: ExprKind::Field(Box::new(e), f),
                };
            } else if self.eat("[") {
                let i = self.expr()?;
                self.sign("]")?;
                e = Expr {
                    pos,
                    kind: ExprKind::Index(Box::new(e), Box::new(i)),
                };
            } else {
                return Ok(e);
            }
            steps += 1;
            if steps > 16 {
                return Err(Error::new(pos, "nested too deeply"));
            }
        }
    }
    fn atom(&mut self) -> Result<Expr> {
        let t = self.now();
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(Error::new(t.pos, "this expression is too long")
                .help("give parts of it a name with `let`"));
        }
        let bad = |m: &str| Err(Error::new(t.pos, m));
        let kind = match t.kind {
            Kind::Number => {
                self.next();
                let digits = t.text.replace('_', "");
                if digits.bytes().any(|b| !b.is_ascii_digit() && b != b'.') {
                    return bad("a number has digits, `_` and at most one point");
                }
                let unit = self.now();
                let ms = match unit.text {
                    "ms" => 1,
                    "second" | "seconds" => 1_000,
                    "minute" | "minutes" => 60_000,
                    "hour" | "hours" => 3_600_000,
                    "day" | "days" => bhram_vm::DAY_MS,
                    _ => 0,
                };
                if unit.kind == Kind::Name && ms != 0 {
                    self.next();
                    let n = digits.parse::<u64>().ok().and_then(|n| n.checked_mul(ms));
                    let Some(n) = n else {
                        return bad(
                            "a duration is a whole number that fits 64 bits of milliseconds",
                        );
                    };
                    ExprKind::Duration(n)
                } else if unit.kind == Kind::Name
                    && unit.text.starts_with(|c: char| c.is_ascii_uppercase())
                {
                    self.next();
                    ExprKind::Money(digits, unit.text.into())
                } else {
                    ExprKind::Number(digits)
                }
            }
            Kind::Text => ExprKind::Text(self.text("text")?),
            Kind::Hex => {
                self.next();
                let hex = t.text.trim_start_matches('x').trim_matches('"');
                match from_hex(hex, bhram_vm::code::MAX_CONST_BYTES - 4) {
                    Ok(b) => ExprKind::Hex(b),
                    Err(_) => return bad("expected pairs of lowercase hex digits"),
                }
            }
            Kind::Address => {
                self.next();
                match t.text.trim_start_matches('@').parse::<Address>() {
                    Ok(a) if !a.0.is_zero() => ExprKind::Key(a.0 .0),
                    _ => return bad("this is not a valid BHRAM address"),
                }
            }
            Kind::Hash => {
                self.next();
                let raw = from_hex(t.text.trim_start_matches('#'), 32).ok();
                match raw.and_then(|b| b.try_into().ok()) {
                    Some(h) => ExprKind::Hash(h),
                    None => return bad("a hash is `#` and 64 lowercase hex digits"),
                }
            }
            Kind::Sign if t.text == "(" => {
                self.next();
                let e = self.expr()?;
                self.sign(")")?;
                return Ok(e);
            }
            Kind::Sign if t.text == "[" => {
                self.next();
                ExprKind::List(self.items("]", Self::expr)?)
            }
            Kind::Sign if t.text == "-" => {
                return Err(Error::new(t.pos, "there are no negative numbers")
                    .help("compare first, then subtract the smaller from the larger"))
            }
            Kind::Name if matches!(t.text, "true" | "false") => {
                self.next();
                ExprKind::Bool(t.text == "true")
            }
            Kind::Name => {
                let name = match t.text {
                    // Words that are functions inside expressions.
                    "old" | "after" => {
                        self.next();
                        t.text.to_string()
                    }
                    _ => self.name("a value")?.0,
                };
                let asset = if self.is("<")
                    && self.peek(1).kind == Kind::Name
                    && self.peek(2).text == ">"
                    && self.peek(3).text == "("
                {
                    self.next();
                    let a = self.next().text.to_string();
                    self.next();
                    Some(a)
                } else {
                    None
                };
                if !self.is("(") {
                    ExprKind::Name(name)
                } else if self.peek(1).kind == Kind::Name && self.peek(2).text == ":" {
                    self.next();
                    let fields = self.items(")", |p| {
                        let (n, _) = p.name("a field name")?;
                        p.sign(":")?;
                        Ok((n, p.expr()?))
                    })?;
                    ExprKind::Make(name, fields)
                } else {
                    self.next();
                    ExprKind::Call(name, asset, self.items(")", Self::expr)?)
                }
            }
            _ => return Err(self.expected("a value")),
        };
        Ok(Expr { pos: t.pos, kind })
    }

    fn test(&mut self) -> Result<Test> {
        self.next();
        let name = self.text("the test's name")?;
        self.sign("{")?;
        let mut steps = Vec::new();
        while !self.eat("}") {
            let t = self.now();
            let kind = match t.text {
                "let" => {
                    self.next();
                    let (n, _) = self.name("a name")?;
                    self.sign("=")?;
                    StepKind::Let(n, self.expr()?)
                }
                "wait" => {
                    self.next();
                    StepKind::Wait(self.expr()?)
                }
                "expect" => {
                    self.next();
                    if self.is("close") {
                        self.next();
                        StepKind::ExpectClosed
                    } else {
                        StepKind::Expect(self.claim()?)
                    }
                }
                "fails" | "call" | "create" => {
                    let fails = self.eat("fails");
                    let action = if self.eat("create") {
                        None
                    } else {
                        self.sign("call")?;
                        Some(self.name("an action")?.0)
                    };
                    self.sign("(")?;
                    let args = self.items(")", Self::expr)?;
                    let mut by = Vec::new();
                    if self.eat("by") {
                        loop {
                            by.push(self.expr()?);
                            if !self.eat(",") {
                                break;
                            }
                        }
                    }
                    let words = if fails && self.eat(":") {
                        Some(self.text("words of the refusal")?)
                    } else {
                        None
                    };
                    StepKind::Run {
                        fails: fails.then_some(words),
                        action,
                        args,
                        by,
                    }
                }
                _ => {
                    return Err(self
                        .expected("a test step")
                        .or_help("let, wait, create, call, fails or expect"))
                }
            };
            self.sign(";")?;
            steps.push(Step { pos: t.pos, kind });
        }
        Ok(Test { name, steps })
    }
}
