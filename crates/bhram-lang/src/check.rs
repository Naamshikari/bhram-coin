//! Names, types, coins and effects.
//!
//! The rules about coins are the ones the bytecode verifier enforces
//! again: a coin is used exactly once on every path. Here they exist to
//! give a useful message at the right place.

use crate::ast::{self, Bin, Claim, ExprKind as A, TyArg};
use crate::error::{closest, Error, Pos, Result};
use crate::lex::{lex, Kind};
use crate::hir::{Base, Expr, ExprKind, Func, Program, Step, Stmt, StmtKind, Var};
use crate::parse::{KEYWORDS, NATIVE};
use bhram_vm::*;
use std::collections::BTreeMap;

const NATIVE_DECIMALS: u8 = 6;

pub(crate) struct World {
    pub assets: Vec<Asset>,
    pub enums: Vec<EnumDef>,
    pub structs: Vec<StructDef>,
    pub terms: Vec<Field>,
    pub state: Vec<Field>,
    pub maps: Vec<MapDef>,
    pub holds: Vec<Field>,
    consts: Vec<ast::Const>,
    funcs: BTreeMap<String, Known>,
}
#[derive(Clone)]
struct Known {
    index: usize,
    params: Vec<Field>,
    results: Vec<Type>,
    effects: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Term,
    State,
    Held,
    Param,
    Local,
}
#[derive(Clone)]
struct Name {
    name: String,
    var: Var,
    pos: Pos,
    place: Place,
    mutable: bool,
}

/// What an expression may do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Code,
    /// `needs`, and inside `old`: looks, but changes nothing.
    Look,
    /// `ensures` and `invariant`, after the body ran.
    Promise,
}

struct Checker<'w> {
    w: &'w World,
    names: Vec<Name>,
    vars: Vec<Type>,
    live: Vec<bool>,
    effects: u8,
    mode: Mode,
    /// Values at the start, for `old`; `None` where it has no meaning.
    olds: Option<Vec<(Var, Expr)>>,
    at_start: Vec<bool>,
    results: Vec<Type>,
    /// An action, or `create`.
    action: bool,
    creating: bool,
    /// In a test: names of keys exist, coins are written as amounts.
    test: bool,
}

pub(crate) fn asset_name(a: &Asset) -> &str {
    match a {
        Asset::Native => NATIVE,
        Asset::Own { symbol: n, .. } | Asset::Param { name: n } => n,
    }
}

impl World {
    pub fn show(&self, t: &Type) -> String {
        let asset = |i: &u8| self.assets.get(usize::from(*i)).map_or("?", asset_name);
        match t {
            Type::Bool => "Bool".into(),
            Type::Int => "Int".into(),
            Type::Wide => "Wide".into(),
            Type::Time => "Time".into(),
            Type::Key => "Key".into(),
            Type::Hash => "Hash".into(),
            Type::Bytes(n) => format!("Bytes<{n}>"),
            Type::Amount(a) => format!("Amount<{}>", asset(a)),
            Type::Coin(a) => format!("Coin<{}>", asset(a)),
            Type::Right(a) => format!("MintRight<{}>", asset(a)),
            Type::Owed(a) => format!("Owed<{}>", asset(a)),
            Type::Enum(i) => self
                .enums
                .get(usize::from(*i))
                .map_or("?".into(), |e| e.name.clone()),
            Type::Struct(i) => self
                .structs
                .get(usize::from(*i))
                .map_or("?".into(), |s| s.name.clone()),
            Type::List(t, n) => format!("List<{}, {n}>", self.show(t)),
        }
    }
    fn asset(&self, name: &str, pos: Pos) -> Result<u8> {
        let at = self.assets.iter().position(|a| asset_name(a) == name);
        at.and_then(|i| u8::try_from(i).ok()).ok_or_else(|| {
            let e = Error::new(pos, format!("unknown asset `{name}`"));
            match closest(name, self.assets.iter().map(asset_name)) {
                Some(k) => e.help(format!("did you mean `{k}`?")),
                None => e.help("declare it with `asset`, or as `contract Name<Asset>`"),
            }
        })
    }
    fn ty(&self, t: &ast::Ty) -> Result<Type> {
        const PLAIN: [(&str, Type); 6] = [
            ("Bool", Type::Bool),
            ("Int", Type::Int),
            ("Wide", Type::Wide),
            ("Time", Type::Time),
            ("Key", Type::Key),
            ("Hash", Type::Hash),
        ];
        if t.args.is_empty() {
            if let Some((_, p)) = PLAIN.iter().find(|p| p.0 == t.name) {
                return Ok(p.clone());
            }
            let find = |mut names: &mut dyn Iterator<Item = &String>| {
                Iterator::position(&mut names, |n| *n == t.name).and_then(|i| u8::try_from(i).ok())
            };
            if let Some(i) = find(&mut self.enums.iter().map(|e| &e.name)) {
                return Ok(Type::Enum(i));
            }
            if let Some(i) = find(&mut self.structs.iter().map(|e| &e.name)) {
                return Ok(Type::Struct(i));
            }
        }
        let size = |n: u64, most: u16| {
            u16::try_from(n)
                .ok()
                .filter(|n| (1..=most).contains(n))
                .ok_or_else(|| Error::new(t.pos, format!("the size must be between 1 and {most}")))
        };
        Ok(match (t.name.as_str(), t.args.as_slice()) {
            ("Bytes", [TyArg::Number(n)]) => Type::Bytes(size(*n, 1024)?),
            ("List", [TyArg::Ty(e), TyArg::Number(n)]) => {
                let e = self.ty(e)?;
                if e.linear() {
                    return Err(Error::new(t.pos, "a list cannot contain coins")
                        .help("keep one coin and a list of amounts"));
                }
                Type::List(Box::new(e), size(*n, 1023)?)
            }
            (kind @ ("Amount" | "Coin" | "MintRight" | "Owed"), [TyArg::Ty(a)])
                if a.args.is_empty() =>
            {
                let i = self.asset(&a.name, a.pos)?;
                match kind {
                    "Amount" => Type::Amount(i),
                    "Coin" => Type::Coin(i),
                    "Owed" => Type::Owed(i),
                    _ => match self.assets.get(usize::from(i)) {
                        Some(Asset::Own { .. }) => Type::Right(i),
                        _ => {
                            return Err(Error::new(
                                t.pos,
                                "only an asset this contract declares has a mint right here",
                            ))
                        }
                    },
                }
            }
            ("Amount" | "Coin" | "MintRight" | "Owed", _) => {
                return Err(Error::new(t.pos, format!("`{}` needs an asset", t.name))
                    .help(format!("{}<{NATIVE}>", t.name)))
            }
            ("Bytes", _) => {
                return Err(Error::new(t.pos, "`Bytes` needs a maximum").help("Bytes<64>"))
            }
            ("List", _) => {
                return Err(
                    Error::new(t.pos, "`List` needs a type and a maximum").help("List<Key, 16>")
                )
            }
            _ => {
                let known = PLAIN
                    .iter()
                    .map(|p| p.0)
                    .chain(["Bytes", "List", "Amount", "Coin", "MintRight", "Owed"])
                    .chain(self.enums.iter().map(|e| e.name.as_str()))
                    .chain(self.structs.iter().map(|e| e.name.as_str()));
                let e = Error::new(t.pos, format!("unknown type `{}`", t.name));
                return Err(match closest(&t.name, known) {
                    Some(k) => e.help(format!("did you mean `{k}`?")),
                    None => e,
                });
            }
        })
    }
    fn fields(&self, v: &[ast::Param], linear: bool) -> Result<Vec<Field>> {
        let mut out: Vec<Field> = Vec::new();
        for p in v {
            let ty = self.ty(&p.ty)?;
            if ty.linear() && !linear {
                return Err(Error::new(
                    p.pos,
                    format!("`{}` is a coin or right and cannot be data", p.name),
                )
                .help("coins a contract keeps belong in `holds`"));
            }
            if out.iter().any(|f| f.name == p.name) {
                return Err(Error::new(p.pos, format!("`{}` is here twice", p.name)));
            }
            out.push(Field {
                name: p.name.clone(),
                ty,
            });
        }
        Ok(out)
    }
}

/// Digits, perhaps with a point, to the smallest unit.
pub(crate) fn scaled(digits: &str, decimals: u8, pos: Pos) -> Result<u64> {
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let places = usize::from(decimals);
    if part.len() > places {
        return Err(Error::new(
            pos,
            format!("this asset has {decimals} decimals only"),
        ));
    }
    format!("{whole}{part:0<places$}")
        .parse()
        .map_err(|_| Error::new(pos, "this number is too large"))
}
fn count(e: &ast::Expr) -> Result<u64> {
    match &e.kind {
        A::Number(d) => scaled(d, 0, e.pos),
        A::Duration(n) => Ok(*n),
        _ => Err(Error::new(e.pos, "expected a plain number")),
    }
}

/// Words of a condition nobody is promised; the end may be cut.
fn short(text: &str) -> String {
    if text.len() <= MAX_TEXT_BYTES {
        return text.into();
    }
    let cut: String = text.chars().take(MAX_TEXT_BYTES - 3).collect();
    cut + "..."
}
/// A promise as it is shown: whole, and with the value in the place of
/// each constant, whose name would say nothing.
fn spelled(w: &World, c: &Claim) -> Result<String> {
    let mut t = lex(&c.text)?;
    t.pop();
    let mut after_point = false;
    for x in &mut t {
        let own = x.kind == Kind::Name && !after_point;
        after_point = x.text == ".";
        if let Some(c) = w.consts.iter().find(|c| own && c.name == x.text) {
            x.text = &c.text;
        }
    }
    Ok(crate::format::join(&t))
}
/// The line of a promise in the package. `of`: an action, or `always`.
fn claim(w: &World, of: &str, c: &Claim) -> Result<String> {
    let s = format!("{of}: {}", spelled(w, c)?);
    if s.len() > MAX_TEXT_BYTES {
        return Err(Error::new(c.expr.pos, "this promise is too long to be shown whole")
            .help("make two promises of it"));
    }
    Ok(s)
}

/// No name twice, and none that has a meaning already.
fn unique<'a>(names: impl Iterator<Item = (&'a str, Pos)>) -> Result<()> {
    let mut seen: BTreeMap<&str, Pos> = BTreeMap::new();
    for (n, pos) in names {
        if BUILTINS.contains(&n) || KEYWORDS.contains(&n) || n.eq_ignore_ascii_case(NATIVE) {
            return Err(
                Error::new(pos, format!("`{n}` already has a meaning")).help("choose another name")
            );
        }
        if let Some(first) = seen.insert(n, pos) {
            return Err(Error::new(
                pos,
                format!("`{n}` already exists, see line {}", first.line),
            ));
        }
    }
    Ok(())
}

/// Check a parsed file. `library` functions come first.
pub(crate) fn check(file: &ast::File, library: &[ast::Func]) -> Result<(World, Program)> {
    let Some(c) = &file.contract else {
        return Err(
            Error::new(Pos { line: 1, col: 1 }, "the file has no contract")
                .help("contract Name { ... }"),
        );
    };
    let mut w = World {
        assets: Vec::new(),
        enums: Vec::new(),
        structs: Vec::new(),
        terms: Vec::new(),
        state: Vec::new(),
        maps: Vec::new(),
        holds: Vec::new(),
        consts: c.consts.clone(),
        funcs: BTreeMap::new(),
    };
    // Every top-level name once.
    let all = c
        .params
        .iter()
        .map(|(n, p)| (n.as_str(), *p))
        .chain(c.assets.iter().map(|a| (a.name.as_str(), a.pos)))
        .chain(c.consts.iter().map(|a| (a.name.as_str(), a.pos)))
        .chain(c.enums.iter().map(|a| (a.0.as_str(), a.1)))
        .chain(c.structs.iter().map(|a| (a.0.as_str(), a.1)))
        .chain(
            [&c.terms, &c.state, &c.holds]
                .into_iter()
                .flatten()
                .map(|a| (a.name.as_str(), a.pos)),
        )
        .chain(c.maps.iter().map(|m| (m.0.name.as_str(), m.0.pos)))
        .chain(
            library
                .iter()
                .chain(&file.funcs)
                .chain(&c.funcs)
                .map(|f| (f.name.as_str(), f.pos)),
        );
    unique(all)?;

    if c.native {
        w.assets.push(Asset::Native);
    }
    for (n, _) in &c.params {
        w.assets.push(Asset::Param { name: n.clone() });
    }
    for a in &c.assets {
        let (Some(d), Some(cap)) = (&a.decimals, &a.cap) else {
            return Err(Error::new(a.pos, "an asset needs `decimals` and `cap`")
                .help("asset Gold { decimals 2, cap 1_000_000.00 }"));
        };
        let decimals = u8::try_from(count(d)?)
            .ok()
            .filter(|n| *n <= MAX_ASSET_DECIMALS)
            .ok_or_else(|| Error::new(d.pos, format!("at most {MAX_ASSET_DECIMALS} decimals")))?;
        let A::Number(digits) = &cap.kind else {
            return Err(Error::new(cap.pos, "expected a plain number"));
        };
        let cap_units = scaled(digits, decimals, cap.pos)?;
        if cap_units == 0 || cap_units > MAX_ASSET_CAP {
            return Err(Error::new(cap.pos, "the cap is zero or too large"));
        }
        w.assets.push(Asset::Own {
            symbol: a.name.clone(),
            decimals,
            cap: cap_units,
        });
    }
    if w.assets.len() > MAX_ASSETS {
        return Err(Error::new(c.pos, format!("more than {MAX_ASSETS} assets")));
    }
    for (name, pos, variants) in &c.enums {
        if variants.is_empty() || variants.len() > MAX_FIELDS {
            return Err(Error::new(
                *pos,
                format!("an enum has 1 to {MAX_FIELDS} variants"),
            ));
        }
        w.enums.push(EnumDef {
            name: name.clone(),
            variants: variants.clone(),
        });
    }
    for (name, pos, fields) in &c.structs {
        if fields.is_empty() || fields.len() > MAX_FIELDS {
            return Err(Error::new(
                *pos,
                format!("a struct has 1 to {MAX_FIELDS} fields"),
            ));
        }
        // Resolved one by one: a struct can only use those above it.
        let fields = w.fields(fields, false)?;
        w.structs.push(StructDef {
            name: name.clone(),
            fields,
        });
    }
    w.terms = w.fields(&c.terms, false)?;
    w.state = w.fields(&c.state, false)?;
    w.holds = w.fields(&c.holds, true)?;
    for (p, f) in c.holds.iter().zip(&w.holds) {
        if !matches!(f.ty, Type::Coin(_) | Type::Right(_)) {
            return Err(Error::new(p.pos, "`holds` is for coins and mint rights")
                .help("put data into `state`"));
        }
    }
    for (i, a) in w.assets.iter().enumerate() {
        if let Asset::Own { symbol, .. } = a {
            let n = w
                .holds
                .iter()
                .filter(|f| matches!(f.ty, Type::Right(x) if usize::from(x) == i))
                .count();
            if n != 1 {
                let pos = c
                    .assets
                    .iter()
                    .find(|x| x.name == *symbol)
                    .map_or(c.pos, |x| x.pos);
                return Err(Error::new(
                    pos,
                    format!("the one mint right of `{symbol}` must be held exactly once"),
                )
                .help(format!("holds {{ right: MintRight<{symbol}> }}")));
            }
        }
    }
    for (key, value) in &c.maps {
        let (k, v) = (w.ty(&key.ty)?, w.ty(value)?);
        let simple = matches!(
            k,
            Type::Bool
                | Type::Int
                | Type::Wide
                | Type::Time
                | Type::Key
                | Type::Hash
                | Type::Enum(_)
        );
        if !simple {
            return Err(Error::new(
                key.ty.pos,
                "a map key is Int, Wide, Time, Key, Hash, Bool or an enum",
            ));
        }
        if v.linear() {
            return Err(Error::new(value.pos, "a map cannot contain coins")
                .help("hold one coin and keep each owner's amount in the map"));
        }
        w.maps.push(MapDef {
            name: key.name.clone(),
            key: k,
            value: v,
        });
    }
    let mut p = Program {
        name: c.name.clone(),
        enums: Vec::new(),
        structs: Vec::new(),
        assets: Vec::new(),
        terms: Vec::new(),
        state: Vec::new(),
        maps: Vec::new(),
        holds: Vec::new(),
        upgrade: None,
        claims: Vec::new(),
        funcs: Vec::new(),
        create: Func {
            name: "create".into(),
            params: Vec::new(),
            results: Vec::new(),
            vars: Vec::new(),
            body: Vec::new(),
            ensures: Vec::new(),
            invariants: Vec::new(),
        },
        actions: Vec::new(),
    };
    if let Some((term, delay, pos)) = &c.upgrade {
        let by = w
            .terms
            .iter()
            .position(|f| f.name == *term && f.ty == Type::Key);
        let Some(by) = by.and_then(|i| u8::try_from(i).ok()) else {
            return Err(Error::new(
                *pos,
                format!("`{term}` is not a term of type Key"),
            ));
        };
        let delay_ms = count(delay)?;
        if !(MIN_UPGRADE_DELAY_MS..=MAX_UPGRADE_DELAY_MS).contains(&delay_ms) {
            return Err(
                Error::new(delay.pos, "the delay must be between 7 and 365 days")
                    .help("people need time to leave under the old rules"),
            );
        }
        p.upgrade = Some(Upgrade { by, delay_ms });
    }

    for f in library.iter().chain(&file.funcs).chain(&c.funcs) {
        let (f, known) = function(&w, f, p.funcs.len())?;
        w.funcs.insert(f.name.clone(), known);
        p.funcs.push(f);
    }
    let Some(create) = &c.create else {
        return Err(Error::new(c.pos, "the contract has no `create`")
            .help("create(...) { keep; } says how a new one starts"));
    };
    for i in &c.invariants {
        p.claims.push(claim(&w, "always", i)?);
    }
    p.create = action(&w, create, &c.invariants, true)?;
    for e in &create.ensures {
        p.claims.push(claim(&w, "create", e)?);
    }
    for a in &c.actions {
        if a.name == "always" {
            return Err(Error::new(a.pos, "`always` is the word for invariants")
                .help("choose another name"));
        }
        if p.actions.iter().any(|b| b.name == a.name) {
            return Err(Error::new(a.pos, format!("a second action `{}`", a.name)));
        }
        p.actions.push(action(&w, a, &c.invariants, false)?);
        for e in &a.ensures {
            p.claims.push(claim(&w, &a.name, e)?);
        }
    }
    if p.actions.is_empty() {
        return Err(Error::new(
            c.pos,
            "the contract has no action, so nothing could ever leave it",
        ));
    }
    p.enums = w.enums.clone();
    p.structs = w.structs.clone();
    p.assets = w.assets.clone();
    p.terms = w.terms.clone();
    p.state = w.state.clone();
    p.maps = w.maps.clone();
    p.holds = w.holds.clone();
    Ok((w, p))
}

fn checker(w: &World) -> Checker<'_> {
    Checker {
        w,
        names: Vec::new(),
        vars: Vec::new(),
        live: Vec::new(),
        effects: 0,
        mode: Mode::Code,
        olds: None,
        at_start: Vec::new(),
        results: Vec::new(),
        action: false,
        creating: false,
        test: false,
    }
}

fn function(w: &World, f: &ast::Func, index: usize) -> Result<(Func, Known)> {
    let mut c = checker(w);
    let params = w.fields(&f.params, true)?;
    for t in &f.results {
        c.results.push(w.ty(t)?);
    }
    if f.params.len() > MAX_PARAMS || f.results.len() > MAX_RESULTS {
        return Err(Error::new(f.pos, "too many parameters or results"));
    }
    for (p, q) in params.iter().zip(&f.params) {
        c.define(&p.name, p.ty.clone(), q.pos, Place::Param, false)?;
    }
    let (mut body, ended) = c.block(&f.body)?;
    if !ended {
        if !c.results.is_empty() {
            return Err(Error::new(
                f.pos,
                format!("`{}` can end without returning a value", f.name),
            )
            .help("add `return ...;` on every path"));
        }
        c.nothing_left(f.pos, "at the end of the function")?;
        body.push(Stmt {
            pos: f.pos,
            kind: StmtKind::Return(Vec::new()),
        });
    }
    let mut stated = 0;
    for (n, pos) in &f.uses {
        match effect::ALL.iter().find(|e| e.1 == n) {
            Some(e) => stated |= e.0,
            None => {
                return Err(Error::new(*pos, format!("unknown effect `{n}`"))
                    .help("time, signers, supply, maps or pay"))
            }
        }
    }
    if stated != c.effects {
        let real: Vec<&str> = effect::ALL
            .iter()
            .filter(|e| c.effects & e.0 != 0)
            .map(|e| e.1)
            .collect();
        let e = Error::new(
            f.pos,
            format!("`{}` does not state what it touches correctly", f.name),
        );
        return Err(if real.is_empty() {
            e.help("remove `uses`: it touches nothing but its parameters")
        } else {
            e.help(format!("write `uses {}` before the `{{`", real.join(", ")))
        });
    }
    let known = Known {
        index,
        params: params.clone(),
        results: c.results.clone(),
        effects: c.effects,
    };
    Ok((
        Func {
            name: f.name.clone(),
            params,
            results: c.results,
            vars: c.vars,
            body,
            ensures: Vec::new(),
            invariants: Vec::new(),
        },
        known,
    ))
}

fn action(w: &World, a: &ast::Action, invariants: &[Claim], creating: bool) -> Result<Func> {
    let mut c = checker(w);
    c.action = true;
    c.creating = creating;
    c.fixed(!creating)?;
    let params = w.fields(&a.params, true)?;
    if params.len() > MAX_PARAMS {
        return Err(Error::new(
            a.pos,
            format!("more than {MAX_PARAMS} parameters"),
        ));
    }
    let at: Vec<Pos> = a.params.iter().map(|p| p.pos).collect();
    let mut body = c.parameters(&params, &at)?;
    c.mode = Mode::Look;
    for n in &a.needs {
        let e = c.typed(&n.expr, &Type::Bool)?;
        body.push(Stmt {
            pos: n.expr.pos,
            kind: StmtKind::Check(e, short(&spelled(w, n)?)),
        });
    }
    // Promises before the body, so that `old` values are known.
    let (ensures, invariants, olds) = c.promises(&a.ensures, invariants)?;
    for (var, e) in olds {
        body.push(Stmt {
            pos: e.pos,
            kind: StmtKind::Set(var, e),
        });
        c.set_live(var, true);
    }
    c.mode = Mode::Code;
    let (rest, ended) = c.block(&a.body)?;
    body.extend(rest);
    if !ended {
        return Err(Error::new(
            a.pos,
            format!(
                "`{}` can end without saying what becomes of the contract",
                a.name
            ),
        )
        .help(if creating {
            "end with `keep;`"
        } else {
            "end every path with `keep;` or `close;`"
        }));
    }
    Ok(Func {
        name: a.name.clone(),
        params,
        results: Vec::new(),
        vars: c.vars,
        body,
        ensures,
        invariants,
    })
}

const BUILTINS: [&str; 42] = [
    "value",
    "take",
    "put",
    "zero",
    "discard",
    "mint",
    "burn",
    "retire",
    "pay",
    "owe",
    "settle",
    "supply",
    "paid",
    "paid_into",
    "signed",
    "now",
    "after",
    "before",
    "self_id",
    "units",
    "amount",
    "wide",
    "narrow",
    "sqrt",
    "div_down",
    "div_up",
    "rem",
    "mul_div_down",
    "mul_div_up",
    "shl",
    "shr",
    "sha3",
    "len",
    "push",
    "remove",
    "has",
    "old",
    "key",
    "check",
    "stop",
    "keep",
    "close",
];

impl<'w> Checker<'w> {
    fn show(&self, t: &Type) -> String {
        self.w.show(t)
    }
    fn fresh(&mut self, ty: Type, live: bool) -> Var {
        self.vars.push(ty);
        self.live.push(live);
        self.vars.len() - 1
    }
    fn ty_of(&self, v: Var) -> Type {
        self.vars.get(v).cloned().unwrap_or(Type::Bool)
    }
    fn is_live(&self, v: Var) -> bool {
        self.live.get(v).copied().unwrap_or(false)
    }
    fn set_live(&mut self, v: Var, on: bool) {
        if let Some(l) = self.live.get_mut(v) {
            *l = on;
        }
    }
    /// Terms, state and held values as the first variables.
    fn fixed(&mut self, live: bool) -> Result<()> {
        let w = self.w;
        let pos = Pos::default();
        for (place, fields) in [
            (Place::Term, &w.terms),
            (Place::State, &w.state),
            (Place::Held, &w.holds),
        ] {
            for f in fields {
                let mutable = place != Place::Term || !live;
                self.define(&f.name, f.ty.clone(), pos, place, mutable)?;
                let there = live || matches!(f.ty, Type::Right(_));
                self.set_live(self.vars.len() - 1, there);
            }
        }
        Ok(())
    }
    fn define(
        &mut self,
        name: &str,
        ty: Type,
        pos: Pos,
        place: Place,
        mutable: bool,
    ) -> Result<()> {
        let taken = self.names.iter().any(|n| n.name == name)
            || self.w.consts.iter().any(|c| c.name == name)
            || self.w.maps.iter().any(|m| m.name == name)
            || self.w.funcs.contains_key(name)
            || self.w.assets.iter().any(|a| asset_name(a) == name)
            || BUILTINS.contains(&name);
        if taken {
            return Err(Error::new(pos, format!("`{name}` already exists here"))
                .help("names cannot be reused; choose another"));
        }
        let var = self.fresh(ty, true);
        self.names.push(Name {
            name: name.into(),
            var,
            pos,
            place,
            mutable,
        });
        Ok(())
    }
    /// The parameters of an action. In `create`, one named like a field
    /// fills it; the statements that do so are returned.
    fn parameters(&mut self, params: &[Field], at: &[Pos]) -> Result<Vec<Stmt>> {
        let mut fill = Vec::new();
        for (p, pos) in params.iter().zip(at) {
            let pos = *pos;
            if matches!(p.ty, Type::Right(_) | Type::Owed(_)) {
                return Err(Error::new(pos, "an action takes data and coins only"));
            }
            let field = self.names.iter().find(|n| n.name == p.name).cloned();
            let Some(f) = field.filter(|_| self.creating) else {
                self.define(&p.name, p.ty.clone(), pos, Place::Param, false)?;
                continue;
            };
            let want = self.ty_of(f.var);
            if want != p.ty {
                return Err(Error::new(
                    pos,
                    format!(
                        "`{}` has the name of a field but not its type {}",
                        p.name,
                        self.show(&want)
                    ),
                ));
            }
            let var = self.fresh(p.ty.clone(), !p.ty.linear());
            let e = Expr {
                pos,
                ty: p.ty.clone(),
                kind: ExprKind::Var(var),
            };
            fill.push(Stmt {
                pos,
                kind: StmtKind::Set(f.var, e),
            });
            self.set_live(f.var, true);
        }
        Ok(fill)
    }
    /// `ensures`, `invariant`, and the values at the start they ask for.
    #[allow(clippy::type_complexity)]
    fn promises(
        &mut self,
        ensures: &[Claim],
        invariants: &[Claim],
    ) -> Result<(
        Vec<(Expr, String)>,
        Vec<(Expr, String)>,
        Vec<(Var, Expr)>,
    )> {
        self.at_start = self.live.clone();
        self.olds = Some(Vec::new());
        self.mode = Mode::Promise;
        let mut all = |v: &[Claim]| -> Result<Vec<(Expr, String)>> {
            v.iter()
                .map(|n| Ok((self.typed(&n.expr, &Type::Bool)?, spelled(self.w, n)?)))
                .collect()
        };
        let ensures = all(ensures)?;
        let mut lasting = Vec::new();
        for n in invariants {
            let before = std::mem::take(&mut self.effects);
            let one = (self.typed(&n.expr, &Type::Bool)?, spelled(self.w, n)?);
            // True when it is checked and false a moment later: that is
            // no property of the contract, and could lock it.
            if self.effects & (effect::TIME | effect::SIGNERS | effect::PAY) != 0 {
                return Err(Error::new(
                    n.expr.pos,
                    "an invariant is about what the contract keeps, not about one call",
                )
                .help("time, signatures and payments belong in `needs` and `ensures`"));
            }
            self.effects |= before;
            lasting.push(one);
        }
        let olds = self.olds.take().unwrap_or_default();
        Ok((ensures, lasting, olds))
    }
    fn unknown(&self, name: &str, pos: Pos) -> Error {
        let known = self
            .names
            .iter()
            .map(|n| n.name.as_str())
            .chain(self.w.consts.iter().map(|c| c.name.as_str()))
            .chain(self.w.maps.iter().map(|m| m.name.as_str()))
            .chain(self.w.funcs.keys().map(String::as_str))
            .chain(BUILTINS);
        let e = Error::new(pos, format!("unknown name `{name}`"));
        match closest(name, known) {
            Some(k) => e.help(format!("did you mean `{k}`?")),
            None => e,
        }
    }

    // ---- coins ----

    fn coin_error(&self, n: &Name, pos: Pos) -> Error {
        let what = match self.ty_of(n.var) {
            Type::Coin(_) => "coin",
            Type::Right(_) => "mint right",
            Type::Owed(_) => "debt",
            _ => return Error::new(pos, format!("`{}` has no value yet", n.name)),
        };
        Error::new(pos, format!("the {what} `{}` was already used", n.name))
            .help("each coin can be used once; `take(coin, amount)` splits off a part")
    }
    /// Every coin declared from name `from` on was used.
    fn no_coin_left(&self, from: usize, pos: Pos, when: &str) -> Result<()> {
        for n in self.names.iter().skip(from) {
            if self.is_live(n.var) && self.ty_of(n.var).linear() {
                return Err(Error::new(
                    pos,
                    format!("`{}` from line {} would be lost {when}", n.name, n.pos.line),
                )
                .help("pay it, put it into another coin, or hold it"));
            }
        }
        Ok(())
    }
    fn nothing_left(&self, pos: Pos, when: &str) -> Result<()> {
        self.no_coin_left(0, pos, when)
    }

    // ---- statements ----

    fn block(&mut self, b: &[ast::Stmt]) -> Result<(Vec<Stmt>, bool)> {
        let start = self.names.len();
        let mut out = Vec::new();
        let mut ended = false;
        for s in b {
            if ended {
                return Err(Error::new(s.pos, "this can never run"));
            }
            ended = self.stmt(s, &mut out)?;
        }
        if !ended {
            let pos = b.last().map_or(Pos::default(), |s| s.pos);
            self.no_coin_left(start, pos, "at the end of this block")?;
        }
        self.names.truncate(start);
        Ok((out, ended))
    }

    fn stmt(&mut self, s: &ast::Stmt, out: &mut Vec<Stmt>) -> Result<bool> {
        let pos = s.pos;
        let mut push = |kind| out.push(Stmt { pos, kind });
        match &s.kind {
            ast::StmtKind::Let(names, mutable, ty, value) => {
                if let [(name, at)] = names.as_slice() {
                    let want = ty.as_ref().map(|t| self.w.ty(t)).transpose()?;
                    let e = match &want {
                        Some(t) => self.typed(value, t)?,
                        None => self.expr(value, None)?,
                    };
                    self.define(name, e.ty.clone(), *at, Place::Local, *mutable)?;
                    push(StmtKind::Set(self.vars.len() - 1, e));
                    return Ok(false);
                }
                let A::Call(f, None, args) = &value.kind else {
                    return Err(Error::new(
                        value.pos,
                        "only a function call gives several values",
                    ));
                };
                let Some(k) = self.w.funcs.get(f).cloned() else {
                    return Err(self.unknown(f, value.pos));
                };
                if k.results.len() != names.len() || ty.is_some() {
                    return Err(Error::new(
                        value.pos,
                        format!("`{f}` returns {} values", k.results.len()),
                    ));
                }
                let args = self.arguments(f, &k, args, value.pos)?;
                let first = self.vars.len();
                for ((n, at), t) in names.iter().zip(&k.results) {
                    self.define(n, t.clone(), *at, Place::Local, *mutable)?;
                }
                push(StmtKind::Call(
                    k.index,
                    args,
                    (first..self.vars.len()).collect(),
                ));
            }
            ast::StmtKind::Assign(target, op, value) => {
                let kind = self.assign(target, *op, value)?;
                push(kind);
            }
            ast::StmtKind::Expr(e) => {
                let kind = self.effect_stmt(e)?;
                push(kind);
            }
            ast::StmtKind::Check(c, words) => {
                let e = self.typed(&c.expr, &Type::Bool)?;
                push(StmtKind::Check(
                    e,
                    words.clone().unwrap_or_else(|| short(&c.text)),
                ));
            }
            ast::StmtKind::Stop(m) => {
                push(StmtKind::Stop(m.clone()));
                return Ok(true);
            }
            ast::StmtKind::If(cond, yes, no) => {
                let cond = self.typed(cond, &Type::Bool)?;
                let before = self.live.clone();
                let (yes, e1) = self.block(yes)?;
                let after = std::mem::replace(&mut self.live, before);
                // Variables made in the first block are out of sight.
                self.live.resize(self.vars.len(), false);
                let (no, e2) = self.block(no)?;
                match (e1, e2) {
                    (_, true) => self.live = after,
                    (true, false) => {}
                    (false, false) => {
                        for n in &self.names {
                            let (a, b) = (after.get(n.var) == Some(&true), self.is_live(n.var));
                            if a != b && self.ty_of(n.var).linear() {
                                return Err(Error::new(
                                    pos,
                                    format!("`{}` is used on only one side of this `if`", n.name),
                                )
                                .help("use it on both sides, or on neither"));
                            }
                        }
                        for (a, b) in self.live.iter_mut().zip(&after) {
                            *a = *a && *b;
                        }
                    }
                }
                self.live.resize(self.vars.len(), false);
                push(StmtKind::If(cond, yes, no));
                return Ok(e1 && e2);
            }
            ast::StmtKind::Each(name, list, body) => {
                let list = self.expr(list, None)?;
                let Type::List(t, max) = &list.ty else {
                    return Err(Error::new(
                        list.pos,
                        format!("expected a list, found {}", self.show(&list.ty)),
                    )
                    .help("for a range write `for i in 0..n max 16`"));
                };
                let (t, max) = ((**t).clone(), u32::from(*max));
                let (item, body) = self.looped(name, t, pos, body)?;
                push(StmtKind::Each {
                    item,
                    list,
                    max,
                    body,
                });
            }
            ast::StmtKind::Range(name, from, to, max, body) => {
                let (f, t) = (self.typed(from, &Type::Int)?, self.typed(to, &Type::Int)?);
                let most = match (&f.kind, &t.kind, max) {
                    (_, _, Some(m)) => {
                        let m = self.typed(m, &Type::Int)?;
                        match m.kind {
                            ExprKind::Lit(Value::Int(n)) => n,
                            _ => {
                                return Err(Error::new(
                                    m.pos,
                                    "the maximum must be a plain number or a constant",
                                ))
                            }
                        }
                    }
                    (ExprKind::Lit(Value::Int(a)), ExprKind::Lit(Value::Int(b)), None) => {
                        b.saturating_sub(*a)
                    }
                    _ => {
                        return Err(Error::new(pos, "this loop has no known maximum")
                            .help("for i in 0..n max 16 { ... }"))
                    }
                };
                let max = u32::try_from(most)
                    .ok()
                    .filter(|m| *m <= MAX_LOOP)
                    .ok_or_else(|| {
                        Error::new(pos, format!("a loop runs at most {MAX_LOOP} times"))
                    })?;
                let (i, body) = self.looped(name, Type::Int, pos, body)?;
                push(StmtKind::Range {
                    i,
                    from: f,
                    to: t,
                    max,
                    body,
                });
            }
            ast::StmtKind::Return(v) => {
                if self.action {
                    return Err(Error::new(pos, "an action does not return")
                        .help("end it with `keep;` or `close;`"));
                }
                let want = self.results.clone();
                if v.len() != want.len() {
                    return Err(Error::new(
                        pos,
                        format!("this function returns {} values", want.len()),
                    ));
                }
                let v = v
                    .iter()
                    .zip(&want)
                    .map(|(e, t)| self.typed(e, t))
                    .collect::<Result<_>>()?;
                self.nothing_left(pos, "here")?;
                push(StmtKind::Return(v));
                return Ok(true);
            }
            ast::StmtKind::Keep | ast::StmtKind::Close => {
                let keep = matches!(s.kind, ast::StmtKind::Keep);
                if !self.action {
                    return Err(Error::new(pos, "only an action can end the call"));
                }
                if !keep && self.creating {
                    return Err(Error::new(pos, "`create` must end with `keep;`"));
                }
                for n in &self.names {
                    let fixed = matches!(n.place, Place::Term | Place::State | Place::Held);
                    if keep && fixed && !self.is_live(n.var) {
                        let e = Error::new(pos, format!("`{}` has no value at the end", n.name));
                        return Err(match (n.place, self.creating) {
                            (Place::Held, true) => e.help(format!("give `create` a parameter `{}`, or start empty with `{} = zero<...>();`", n.name, n.name)),
                            (_, true) => e.help(format!("give `create` a parameter `{}`, or write `{} = ...;`", n.name, n.name)),
                            _ => e.help("use `take(coin, amount)` to pay out a part, or assign a new coin to it"),
                        });
                    }
                    if self.is_live(n.var) && self.ty_of(n.var).linear() && !(keep && fixed) {
                        let e = Error::new(pos, format!("`{}` would be lost here", n.name));
                        return Err(match self.ty_of(n.var) {
                            Type::Right(_) => {
                                e.help(format!("`retire({});` gives up minting for ever", n.name))
                            }
                            _ => e.help("pay it, or put it into a held coin"),
                        });
                    }
                }
                push(if keep {
                    StmtKind::Keep
                } else {
                    StmtKind::Close
                });
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn looped(
        &mut self,
        name: &str,
        ty: Type,
        pos: Pos,
        body: &[ast::Stmt],
    ) -> Result<(Var, Vec<Stmt>)> {
        let before = self.live.clone();
        self.define(name, ty, pos, Place::Local, false)?;
        let item = self.vars.len() - 1;
        let (body, ended) = self.block(body)?;
        self.names.pop();
        for n in self.names.iter().filter(|_| !ended) {
            if self.ty_of(n.var).linear() && before.get(n.var) != self.live.get(n.var) {
                return Err(Error::new(
                    pos,
                    format!(
                        "`{}` changes hands inside the loop, which may run again or never",
                        n.name
                    ),
                )
                .help("use `take` and `put` inside loops"));
            }
        }
        self.live = before;
        self.live.resize(self.vars.len(), false);
        Ok((item, body))
    }

    fn assign(
        &mut self,
        target: &ast::Expr,
        op: Option<char>,
        value: &ast::Expr,
    ) -> Result<StmtKind> {
        // `a op= b` means `a = a op b`.
        let sum;
        let value = match op {
            None => value,
            Some(c) => {
                sum = ast::Expr {
                    pos: value.pos,
                    kind: A::Binary(
                        if c == '+' { Bin::Add } else { Bin::Sub },
                        Box::new(target.clone()),
                        Box::new(value.clone()),
                    ),
                };
                &sum
            }
        };
        let mut steps = Vec::new();
        let mut at = target;
        let (name, pos) = loop {
            match &at.kind {
                A::Name(n) => break (n, at.pos),
                A::Field(e, _) | A::Index(e, _) => {
                    steps.push(at);
                    at = e;
                }
                _ => return Err(Error::new(at.pos, "this cannot be changed")),
            }
        };
        steps.reverse();
        let mut steps = steps.into_iter();
        let (base, mut ty);
        let map = self.w.maps.iter().position(|m| m.name == *name);
        if let Some(i) = map {
            let m = self.map(i);
            let Some(A::Index(_, k)) = steps.next().map(|s| &s.kind) else {
                return Err(Error::new(pos, format!("`{name}` is a map"))
                    .help(format!("{name}[key] = ...;")));
            };
            let k = self.typed(k, &m.key)?;
            self.effects |= effect::MAPS;
            base = Base::Map(u16::try_from(i).unwrap_or(u16::MAX), k);
            ty = m.value;
        } else {
            let n = self.names.iter().find(|n| n.name == *name).cloned();
            let Some(n) = n else {
                return Err(self.unknown(name, pos));
            };
            if !n.mutable {
                let e = Error::new(pos, format!("`{name}` cannot be changed"));
                return Err(match n.place {
                    Place::Term => {
                        e.help("terms are fixed at creation; use `state` for what changes")
                    }
                    Place::Local => e.help(format!("declare it with `var {name} = ...;`")),
                    _ => e.help("parameters are fixed; copy it with `var`"),
                });
            }
            ty = self.ty_of(n.var);
            base = Base::Var(n.var);
            if steps.len() == 0 {
                let e = self.typed(value, &ty)?;
                // Looked at after the value, which may use the coin.
                if ty.linear() && self.is_live(n.var) {
                    return Err(Error::new(
                        pos,
                        format!("this would overwrite the coin in `{name}`"),
                    )
                    .help(format!("`put({name}, other);` adds to it")));
                }
                self.set_live(n.var, true);
                return Ok(StmtKind::Set(n.var, e));
            }
            if !self.is_live(n.var) {
                return Err(self.coin_error(&n, pos));
            }
        }
        let mut path = Vec::new();
        for s in steps {
            match (&s.kind, &ty) {
                (A::Field(_, f), Type::Struct(i)) => {
                    let (at, t) = self.field(*i, f, s.pos)?;
                    path.push(Step::Field(at));
                    ty = t;
                }
                (A::Index(_, i), Type::List(t, _)) => {
                    let t = (**t).clone();
                    path.push(Step::Index(self.typed(i, &Type::Int)?));
                    ty = t;
                }
                _ => {
                    return Err(Error::new(
                        s.pos,
                        format!("{} has no such part", self.show(&ty)),
                    ))
                }
            }
        }
        let value = self.typed(value, &ty)?;
        Ok(StmtKind::Change { base, path, value })
    }
    fn map(&self, i: usize) -> MapDef {
        self.w.maps.get(i).cloned().unwrap_or(MapDef {
            name: String::new(),
            key: Type::Bool,
            value: Type::Bool,
        })
    }
    fn field(&self, i: u8, name: &str, pos: Pos) -> Result<(u16, Type)> {
        let fields = self
            .w
            .structs
            .get(usize::from(i))
            .map_or(&[] as &[Field], |s| &s.fields);
        for (k, f) in fields.iter().enumerate() {
            if f.name == name {
                return Ok((u16::try_from(k).unwrap_or(u16::MAX), f.ty.clone()));
            }
        }
        let e = Error::new(
            pos,
            format!("{} has no field `{name}`", self.show(&Type::Struct(i))),
        );
        Err(
            match closest(name, fields.iter().map(|f| f.name.as_str())) {
                Some(k) => e.help(format!("did you mean `{k}`?")),
                None => e,
            },
        )
    }

    /// A call used for what it does.
    fn effect_stmt(&mut self, e: &ast::Expr) -> Result<StmtKind> {
        let A::Call(name, None, args) = &e.kind else {
            return Err(Error::new(e.pos, "this value is not used"));
        };
        let wrong = |n: usize| Error::new(e.pos, format!("`{name}` takes {n} values"));
        let done = |op, args| Ok(StmtKind::Do(op, 0, args));
        match (name.as_str(), args.as_slice()) {
            ("put", [c, other]) => {
                let c = self.borrow(c)?;
                let Type::Coin(_) = c.ty else {
                    return Err(Error::new(c.pos, "only coins can be put together"));
                };
                let ty = c.ty.clone();
                let other = self.typed(other, &ty)?;
                if let ExprKind::Var(v) = c.kind {
                    if !self.is_live(v) {
                        return Err(Error::new(c.pos, "a coin cannot be put into itself"));
                    }
                }
                done(Op::Put, vec![c, other])
            }
            ("put", _) => Err(wrong(2)),
            ("pay", [c, k]) => {
                self.effects |= effect::PAY;
                let c = self.coin(c)?;
                done(Op::Pay, vec![c, self.typed(k, &Type::Key)?])
            }
            ("pay", [c, k, h]) => {
                self.effects |= effect::PAY;
                let c = self.coin(c)?;
                let k = self.typed(k, &Type::Key)?;
                done(Op::PayInto, vec![c, k, self.typed(h, &Type::Hash)?])
            }
            ("pay", _) => Err(wrong(2).help("pay(coin, key), or pay(coin, key, contract)")),
            ("burn", [c]) => {
                self.effects |= effect::PAY;
                done(Op::Burn, vec![self.coin(c)?])
            }
            ("discard", [c]) => done(Op::Discard, vec![self.coin(c)?]),
            ("retire", [c]) => {
                let c = self.expr(c, None)?;
                let Type::Right(_) = c.ty else {
                    return Err(Error::new(c.pos, "only a mint right can be retired"));
                };
                done(Op::Retire, vec![c])
            }
            ("settle", [o, c]) => {
                self.effects |= effect::PAY;
                let o = self.expr(o, None)?;
                let Type::Owed(a) = o.ty else {
                    return Err(Error::new(
                        o.pos,
                        "the first value must be a debt from `owe`",
                    ));
                };
                let c = self.typed(c, &Type::Coin(a))?;
                done(Op::Settle, vec![o, c])
            }
            ("burn" | "discard" | "retire", _) => Err(wrong(1)),
            ("settle", _) => Err(wrong(2)),
            ("push", [l, v]) => {
                let (l, t) = self.list_var(l)?;
                let v = self.typed(v, &t)?;
                done(Op::Push, vec![l, v])
            }
            ("push", _) => Err(wrong(2)),
            ("remove", [m, k]) => {
                let map = match &m.kind {
                    A::Name(n) => self.w.maps.iter().position(|m| m.name == *n),
                    _ => None,
                };
                if let Some(i) = map {
                    self.effects |= effect::MAPS;
                    let k = self.typed(k, &self.map(i).key)?;
                    return Ok(StmtKind::Do(
                        Op::MapDel,
                        u16::try_from(i).unwrap_or(u16::MAX),
                        vec![k],
                    ));
                }
                let (l, _) = self.list_var(m)?;
                done(Op::RemoveAt, vec![l, self.typed(k, &Type::Int)?])
            }
            ("remove", _) => Err(wrong(2)),
            _ => {
                let Some(k) = self.w.funcs.get(name).cloned() else {
                    // Say what is wrong with it, or that it is not used.
                    let v = self.expr(e, None)?;
                    return Err(Error::new(
                        e.pos,
                        format!("the {} from `{name}` is not used", self.show(&v.ty)),
                    )
                    .help("store it with `let`"));
                };
                if !k.results.is_empty() {
                    return Err(
                        Error::new(e.pos, format!("the result of `{name}` is not used"))
                            .help("store it with `let`"),
                    );
                }
                Ok(StmtKind::Call(
                    k.index,
                    self.arguments(name, &k, args, e.pos)?,
                    Vec::new(),
                ))
            }
        }
    }
    /// A list variable that may be changed, and its element type.
    fn list_var(&mut self, e: &ast::Expr) -> Result<(Expr, Type)> {
        let A::Name(name) = &e.kind else {
            return Err(Error::new(e.pos, "name a list variable here")
                .help("copy the inner list with `var`, change it, and store it back"));
        };
        let n = self.names.iter().find(|n| n.name == *name).cloned();
        let v = self.expr(e, None)?;
        match (&v.ty, n) {
            (Type::List(t, _), Some(n)) if n.mutable => {
                let t = (**t).clone();
                Ok((v, t))
            }
            (Type::List(..), _) => Err(Error::new(e.pos, format!("`{name}` cannot be changed"))
                .help("declare it with `var`")),
            _ => Err(Error::new(
                e.pos,
                format!("expected a list, found {}", self.show(&v.ty)),
            )),
        }
    }

    // ---- expressions ----

    fn typed(&mut self, e: &ast::Expr, want: &Type) -> Result<Expr> {
        let v = self.expr(e, Some(want))?;
        if v.ty != *want {
            let err = Error::new(
                e.pos,
                format!("expected {}, found {}", self.show(want), self.show(&v.ty)),
            );
            return Err(match (want, &v.ty) {
                (Type::Coin(_), Type::Amount(_)) => {
                    err.help("an amount is only a number; `take(coin, amount)` gives a coin")
                }
                (Type::Amount(a), Type::Coin(b)) if a == b => {
                    err.help("`value(coin)` is how much is in it")
                }
                (Type::Amount(a), Type::Int) => {
                    let n = self.w.assets.get(usize::from(*a)).map_or("?", asset_name);
                    err.help(format!("write `1.50 {n}`, or `amount<{n}>(units)`"))
                }
                (Type::Int, Type::Amount(_)) => err.help("`units(amount)` gives the plain number"),
                (Type::Int, Type::Wide) => err.help("`narrow(x)` checks that it fits"),
                (Type::Wide, Type::Int) => err.help("`wide(x)`"),
                _ => err,
            });
        }
        Ok(v)
    }
    /// A coin to use up.
    fn coin(&mut self, e: &ast::Expr) -> Result<Expr> {
        let v = self.expr(e, None)?;
        match v.ty {
            Type::Coin(_) => Ok(v),
            _ => Err(Error::new(
                e.pos,
                format!("expected a coin, found {}", self.show(&v.ty)),
            )),
        }
    }
    /// A coin or right variable, looked at but not used up.
    fn borrow(&mut self, e: &ast::Expr) -> Result<Expr> {
        let A::Name(name) = &e.kind else {
            return Err(Error::new(e.pos, "name a coin variable here")
                .help("store it with `let` first, so that it is not lost"));
        };
        let Some(n) = self.names.iter().find(|n| n.name == *name).cloned() else {
            return Err(self.unknown(name, e.pos));
        };
        let ty = self.ty_of(n.var);
        if !ty.linear() {
            return Err(Error::new(
                e.pos,
                format!("`{name}` is {}, not a coin", self.show(&ty)),
            ));
        }
        if self.mode == Mode::Promise {
            if n.place != Place::Held {
                return Err(
                    Error::new(e.pos, format!("`{name}` is gone when this is checked"))
                        .help(format!("old(value({name}))")),
                );
            }
            return Ok(Expr {
                pos: e.pos,
                ty,
                kind: ExprKind::Held(n.var),
            });
        }
        if !self.is_live(n.var) {
            return Err(self.coin_error(&n, e.pos));
        }
        Ok(Expr {
            pos: e.pos,
            ty,
            kind: ExprKind::Var(n.var),
        })
    }
    fn arguments(
        &mut self,
        name: &str,
        k: &Known,
        args: &[ast::Expr],
        pos: Pos,
    ) -> Result<Vec<Expr>> {
        if args.len() != k.params.len() {
            return Err(Error::new(
                pos,
                format!(
                    "`{name}` takes {} values, found {}",
                    k.params.len(),
                    args.len()
                ),
            ));
        }
        if self.mode != Mode::Code && k.effects & (effect::MAPS | effect::PAY) != 0 {
            return Err(Error::new(
                pos,
                format!("`{name}` can change things and cannot be used here"),
            ));
        }
        self.effects |= k.effects;
        args.iter()
            .zip(&k.params)
            .map(|(a, p)| self.typed(a, &p.ty))
            .collect()
    }

    fn expr(&mut self, e: &ast::Expr, want: Option<&Type>) -> Result<Expr> {
        let pos = e.pos;
        let ok = |ty: Type, kind| Ok(Expr { pos, ty, kind });
        let lit = |ty: Type, v| {
            Ok(Expr {
                pos,
                ty,
                kind: ExprKind::Lit(v),
            })
        };
        let op = |o, ty, args| {
            Ok(Expr {
                pos,
                ty,
                kind: ExprKind::Op(o, 0, args),
            })
        };
        match &e.kind {
            A::Number(d) => {
                if d.contains('.') {
                    return Err(Error::new(pos, "a number with a point needs its asset")
                        .help(format!("{d} {NATIVE}")));
                }
                if want == Some(&Type::Wide) {
                    let n = d
                        .parse()
                        .map_err(|_| Error::new(pos, "this number is too large"))?;
                    return lit(Type::Wide, Value::Wide(n));
                }
                lit(Type::Int, Value::Int(scaled(d, 0, pos)?))
            }
            A::Money(d, asset) => {
                let i = self.w.asset(asset, pos)?;
                let decimals = match self.w.assets.get(usize::from(i)) {
                    Some(Asset::Native) => NATIVE_DECIMALS,
                    Some(Asset::Own { decimals, .. }) => *decimals,
                    _ => {
                        return Err(Error::new(
                            pos,
                            format!("the decimals of `{asset}` are not known here"),
                        )
                        .help(format!("amount<{asset}>(units)")))
                    }
                };
                lit(Type::Amount(i), Value::Amount(scaled(d, decimals, pos)?))
            }
            A::Duration(n) => lit(Type::Int, Value::Int(*n)),
            A::Bool(b) => lit(Type::Bool, Value::Bool(*b)),
            A::Key(k) => lit(Type::Key, Value::Key(*k)),
            A::Hash(h) => lit(Type::Hash, Value::Hash(*h)),
            A::Text(_) | A::Hex(_) => {
                let b = match &e.kind {
                    A::Hex(b) => b.clone(),
                    A::Text(t) => t.as_bytes().to_vec(),
                    _ => Vec::new(),
                };
                let n = match want {
                    Some(Type::Bytes(n)) if b.len() <= usize::from(*n) => *n,
                    _ => u16::try_from(b.len().max(1)).unwrap_or(u16::MAX),
                };
                lit(Type::Bytes(n), Value::Bytes(b))
            }
            A::Name(name) => self.name(name, pos),
            A::List(items) => {
                let (t, max) = match want {
                    Some(Type::List(t, max)) => ((**t).clone(), *max),
                    _ => {
                        return Err(Error::new(pos, "the type of this list is not known")
                            .help("let xs: List<Int, 8> = [...];"))
                    }
                };
                if items.len() > usize::from(max) {
                    return Err(Error::new(pos, format!("more than {max} elements")));
                }
                let v = items
                    .iter()
                    .map(|i| self.typed(i, &t))
                    .collect::<Result<_>>()?;
                ok(Type::List(Box::new(t), max), ExprKind::List(v))
            }
            A::Field(inner, f) => {
                if let A::Name(n) = &inner.kind {
                    let found = self.w.enums.iter().position(|e| e.name == *n);
                    if let Some((i, d)) = found.and_then(|i| self.w.enums.get(i).map(|d| (i, d))) {
                        let v = d.variants.iter().position(|v| v == f);
                        let (Some(v), Ok(i)) =
                            (v.and_then(|v| u8::try_from(v).ok()), u8::try_from(i))
                        else {
                            return Err(Error::new(pos, format!("`{n}` has no variant `{f}`"))
                                .help(d.variants.join(", ")));
                        };
                        return lit(Type::Enum(i), Value::Enum(v));
                    }
                }
                let v = self.expr(inner, None)?;
                let Type::Struct(i) = v.ty else {
                    return Err(Error::new(
                        pos,
                        format!("{} has no fields", self.show(&v.ty)),
                    ));
                };
                let (at, ty) = self.field(i, f, pos)?;
                ok(ty, ExprKind::Op(Op::GetField, at, vec![v]))
            }
            A::Index(inner, i) => {
                if let A::Name(n) = &inner.kind {
                    if let Some(m) = self.w.maps.iter().position(|m| m.name == *n) {
                        self.effects |= effect::MAPS;
                        let d = self.map(m);
                        let k = self.typed(i, &d.key)?;
                        return ok(
                            d.value,
                            ExprKind::Op(Op::MapGet, u16::try_from(m).unwrap_or(u16::MAX), vec![k]),
                        );
                    }
                }
                let v = self.expr(inner, None)?;
                let i = self.typed(i, &Type::Int)?;
                match v.ty.clone() {
                    Type::List(t, _) => op(Op::Get, *t, vec![v, i]),
                    Type::Bytes(_) => op(Op::ByteAt, Type::Int, vec![v, i]),
                    t => Err(Error::new(
                        pos,
                        format!("{} has no elements", self.show(&t)),
                    )),
                }
            }
            A::Make(name, fields) => {
                let Some(i) = self.w.structs.iter().position(|s| s.name == *name) else {
                    return Err(Error::new(pos, format!("unknown struct `{name}`")));
                };
                let def = self.w.structs.get(i).map_or(&[] as &[Field], |s| &s.fields);
                let names: Vec<&str> = def.iter().map(|f| f.name.as_str()).collect();
                if fields
                    .iter()
                    .map(|f| f.0.as_str())
                    .ne(names.iter().copied())
                {
                    return Err(Error::new(
                        pos,
                        format!("give every field of `{name}` once, in order"),
                    )
                    .help(names.join(", ")));
                }
                let v = fields
                    .iter()
                    .zip(def)
                    .map(|((_, e), f)| self.typed(e, &f.ty))
                    .collect::<Result<_>>()?;
                op(
                    Op::Pack,
                    Type::Struct(u8::try_from(i).unwrap_or(u8::MAX)),
                    v,
                )
            }
            A::Not(inner) => {
                let v = self.typed(inner, &Type::Bool)?;
                op(Op::Not, Type::Bool, vec![v])
            }
            A::Binary(b, x, y) => self.binary(*b, x, y, pos, want),
            A::Call(name, asset, args) => self.call(name, asset.as_deref(), args, pos, want),
        }
    }

    fn name(&mut self, name: &str, pos: Pos) -> Result<Expr> {
        let Some(n) = self.names.iter().find(|n| n.name == name).cloned() else {
            if let Some(c) = self.w.consts.iter().find(|c| c.name == name) {
                // A constant is its expression, checked where nothing
                // else is visible.
                let t = self.w.ty(&c.ty)?;
                let mut v = checker(self.w).typed(&c.value, &t)?;
                if !matches!(v.kind, ExprKind::Lit(_)) {
                    return Err(Error::new(
                        c.value.pos,
                        "a constant must be a single literal",
                    ));
                }
                v.pos = pos;
                return Ok(v);
            }
            if self.w.maps.iter().any(|m| m.name == name) {
                return Err(
                    Error::new(pos, format!("`{name}` is a map")).help(format!("{name}[key]"))
                );
            }
            return Err(self.unknown(name, pos));
        };
        let ty = self.ty_of(n.var);
        if ty.linear() {
            if self.mode != Mode::Code {
                return Err(Error::new(pos, format!("`{name}` cannot be used up here"))
                    .help(format!("value({name})")));
            }
            if !self.is_live(n.var) {
                return Err(self.coin_error(&n, pos));
            }
            self.set_live(n.var, false);
        } else if self.mode != Mode::Promise && !self.is_live(n.var) {
            return Err(self.coin_error(&n, pos));
        }
        Ok(Expr {
            pos,
            ty,
            kind: ExprKind::Var(n.var),
        })
    }

    fn binary(
        &mut self,
        b: Bin,
        x: &ast::Expr,
        y: &ast::Expr,
        pos: Pos,
        want: Option<&Type>,
    ) -> Result<Expr> {
        use Type as T;
        let make = |ty, kind| Ok(Expr { pos, ty, kind });
        if matches!(b, Bin::And | Bin::Or) {
            let x = self.typed(x, &T::Bool)?;
            // The right side may not run.
            let mode = self.mode;
            if mode == Mode::Code {
                self.mode = Mode::Look;
            }
            let y = self.typed(y, &T::Bool);
            self.mode = mode;
            let (x, y) = (Box::new(x), Box::new(y?));
            return make(
                T::Bool,
                if b == Bin::And {
                    ExprKind::And(x, y)
                } else {
                    ExprKind::Or(x, y)
                },
            );
        }
        let sum = matches!(b, Bin::Add | Bin::Sub | Bin::Mul);
        // A bare number takes the type of the other side.
        let hint = if sum {
            want.filter(|t| **t == T::Wide)
        } else {
            None
        };
        let number = |e: &ast::Expr| matches!(e.kind, A::Number(_) | A::List(_));
        let (l, r);
        if number(x) && !number(y) {
            let right = self.expr(y, hint)?;
            l = self.expr(x, Some(&right.ty))?;
            r = right;
        } else {
            l = self.expr(x, hint)?;
            let other = l.ty.clone();
            r = self.expr(y, Some(&other))?;
        }
        let bad = |c: &Self| {
            let e = Error::new(
                pos,
                format!(
                    "{} and {} do not go together here",
                    c.show(&l.ty),
                    c.show(&r.ty)
                ),
            );
            match (&l.ty, &r.ty) {
                (T::Amount(a), T::Amount(b)) if a != b => e.help("these are different assets"),
                (T::Amount(_), T::Int) | (T::Int, T::Amount(_)) => {
                    e.help("`units(amount)` or `amount<Asset>(n)` converts on purpose")
                }
                (T::Coin(_), _) | (_, T::Coin(_)) => e.help("`value(coin)` is how much is in it"),
                _ => e,
            }
        };
        let ty = match (b, &l.ty, &r.ty) {
            (Bin::Eq | Bin::Ne, a, b) if a == b && !a.linear() => T::Bool,
            (Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge, a, b)
                if a == b && matches!(a, T::Int | T::Wide | T::Time | T::Amount(_)) =>
            {
                T::Bool
            }
            (Bin::Add | Bin::Sub, a, b)
                if a == b && matches!(a, T::Int | T::Wide | T::Amount(_)) =>
            {
                a.clone()
            }
            (Bin::Add | Bin::Sub, T::Time, T::Int) => T::Time,
            (Bin::Sub, T::Time, T::Time) => T::Int,
            (Bin::Mul, a, b) if a == b && matches!(a, T::Int | T::Wide) => a.clone(),
            (Bin::Mul, T::Amount(a), T::Int) => T::Amount(*a),
            _ => return Err(bad(self)),
        };
        let op = |o, l, r| ExprKind::Op(o, 0, vec![l, r]);
        let kind = match b {
            Bin::Eq => op(Op::Eq, l, r),
            Bin::Ne => {
                let e = Expr {
                    pos,
                    ty: T::Bool,
                    kind: op(Op::Eq, l, r),
                };
                ExprKind::Op(Op::Not, 0, vec![e])
            }
            Bin::Lt => op(Op::Lt, l, r),
            Bin::Le => op(Op::Le, l, r),
            Bin::Gt => ExprKind::Greater(Box::new(l), Box::new(r), false),
            Bin::Ge => ExprKind::Greater(Box::new(l), Box::new(r), true),
            Bin::Add => op(Op::Add, l, r),
            Bin::Sub => op(Op::Sub, l, r),
            _ => op(Op::Mul, l, r),
        };
        make(ty, kind)
    }

    /// The asset a call is about: written in `<...>`, or the only one.
    fn which(&self, name: &str, asset: Option<&str>, pos: Pos) -> Result<u8> {
        match (asset, self.w.assets.as_slice()) {
            (Some(a), _) => self.w.asset(a, pos),
            (None, [_]) => Ok(0),
            _ => Err(
                Error::new(pos, format!("`{name}` needs to know the asset")).help(format!(
                    "{name}<{}>(...)",
                    self.w.assets.first().map_or("Asset", asset_name)
                )),
            ),
        }
    }

    fn call(
        &mut self,
        name: &str,
        asset: Option<&str>,
        args: &[ast::Expr],
        pos: Pos,
        want: Option<&Type>,
    ) -> Result<Expr> {
        use Type as T;
        let op = |o, ty, args| {
            Ok(Expr {
                pos,
                ty,
                kind: ExprKind::Op(o, 0, args),
            })
        };
        if asset.is_some() && !matches!(name, "zero" | "amount" | "paid" | "paid_into") {
            return Err(Error::new(
                pos,
                format!("`{name}` does not take an asset in `<...>`"),
            ));
        }
        if self.mode != Mode::Code && matches!(name, "take" | "zero" | "mint" | "owe") {
            return Err(Error::new(
                pos,
                format!("`{name}` cannot be used here: this place only looks"),
            ));
        }
        match (name, args) {
            ("value", [c]) => {
                let c = self.borrow(c)?;
                let T::Coin(a) = c.ty else {
                    return Err(Error::new(c.pos, "only a coin has a value"));
                };
                if let ExprKind::Held(v) = c.kind {
                    return Ok(Expr {
                        pos,
                        ty: T::Amount(a),
                        kind: ExprKind::Held(v),
                    });
                }
                op(Op::ValueOf, T::Amount(a), vec![c])
            }
            ("take", [c, n]) => {
                let c = self.borrow(c)?;
                let T::Coin(a) = c.ty else {
                    return Err(Error::new(c.pos, "only a coin can be split"));
                };
                let n = self.typed(n, &T::Amount(a))?;
                op(Op::Take, T::Coin(a), vec![c, n])
            }
            ("mint", [r, n]) => {
                let r = self.borrow(r)?;
                let T::Right(a) = r.ty else {
                    return Err(Error::new(r.pos, "minting needs the asset's mint right"));
                };
                let n = self.typed(n, &T::Amount(a))?;
                op(Op::Mint, T::Coin(a), vec![r, n])
            }
            ("zero", []) => {
                let a = match (asset, want) {
                    (None, Some(T::Coin(a))) => *a,
                    _ => self.which(name, asset, pos)?,
                };
                op(Op::Zero, T::Coin(a), vec![])
            }
            ("owe", [k, n, tag]) => {
                let k = self.typed(k, &T::Key)?;
                let n = self.expr(n, None)?;
                let T::Amount(a) = n.ty else {
                    return Err(Error::new(
                        n.pos,
                        format!("expected an amount, found {}", self.show(&n.ty)),
                    ));
                };
                let tag = self.tag(tag)?;
                op(Op::Owe, T::Owed(a), vec![k, n, tag])
            }
            ("supply", [a]) => {
                let A::Name(n) = &a.kind else {
                    return Err(Error::new(a.pos, "name an asset here"));
                };
                let i = self.w.asset(n, a.pos)?;
                if !matches!(self.w.assets.get(usize::from(i)), Some(Asset::Own { .. })) {
                    return Err(Error::new(
                        a.pos,
                        "a contract only knows the supply of its own assets",
                    ));
                }
                self.effects |= effect::SUPPLY;
                op(Op::Supply, T::Amount(i), vec![])
            }
            ("paid", [k]) => {
                self.effects |= effect::PAY;
                let k = self.typed(k, &T::Key)?;
                op(Op::Paid, T::Amount(self.which(name, asset, pos)?), vec![k])
            }
            ("paid", [k, tag]) => {
                self.effects |= effect::PAY;
                let k = self.typed(k, &T::Key)?;
                let tag = self.tag(tag)?;
                op(
                    Op::PaidFor,
                    T::Amount(self.which(name, asset, pos)?),
                    vec![k, tag],
                )
            }
            ("paid_into", [h, k]) => {
                self.effects |= effect::PAY;
                let h = self.typed(h, &T::Hash)?;
                let k = self.typed(k, &T::Key)?;
                op(
                    Op::PaidInto,
                    T::Amount(self.which(name, asset, pos)?),
                    vec![h, k],
                )
            }
            ("signed", [k]) => {
                self.effects |= effect::SIGNERS;
                let k = self.typed(k, &T::Key)?;
                op(Op::Signed, T::Bool, vec![k])
            }
            ("now", []) => {
                self.effects |= effect::TIME;
                op(Op::Now, T::Time, vec![])
            }
            ("after" | "before", [t]) => {
                self.effects |= effect::TIME;
                let t = self.typed(t, &T::Time)?;
                let now = Expr {
                    pos,
                    ty: T::Time,
                    kind: ExprKind::Op(Op::Now, 0, vec![]),
                };
                if name == "after" {
                    op(Op::Le, T::Bool, vec![t, now])
                } else {
                    op(Op::Lt, T::Bool, vec![now, t])
                }
            }
            ("self_id", []) => op(Op::SelfId, T::Hash, vec![]),
            ("units", [a]) => {
                let a = self.expr(a, None)?;
                if !matches!(a.ty, T::Amount(_)) {
                    return Err(Error::new(
                        a.pos,
                        format!("expected an amount, found {}", self.show(&a.ty)),
                    ));
                }
                op(Op::Units, T::Int, vec![a])
            }
            ("amount", [n]) => {
                let a = match (asset, want) {
                    (None, Some(T::Amount(a))) => *a,
                    _ => self.which(name, asset, pos)?,
                };
                let n = self.typed(n, &T::Int)?;
                op(Op::ToAmount, T::Amount(a), vec![n])
            }
            ("wide", [n]) => {
                let n = self.typed(n, &T::Int)?;
                op(Op::Widen, T::Wide, vec![n])
            }
            ("narrow", [n]) => {
                let n = self.typed(n, &T::Wide)?;
                op(Op::Narrow, T::Int, vec![n])
            }
            ("sqrt", [n]) => {
                let n = self.expr(n, None)?;
                if !matches!(n.ty, T::Int | T::Wide) {
                    return Err(Error::new(
                        n.pos,
                        format!("expected Int or Wide, found {}", self.show(&n.ty)),
                    ));
                }
                op(Op::Sqrt, T::Int, vec![n])
            }
            ("div_down" | "div_up" | "rem", [a, b]) => {
                let a = self.expr(a, want.filter(|t| **t == T::Wide))?;
                let second = match &a.ty {
                    T::Int | T::Amount(_) => T::Int,
                    T::Wide => T::Wide,
                    t => {
                        return Err(Error::new(
                            a.pos,
                            format!("{} cannot be divided", self.show(t)),
                        ))
                    }
                };
                let b = self.typed(b, &second)?;
                let o = match name {
                    "div_down" => Op::DivDown,
                    "div_up" => Op::DivUp,
                    _ => Op::Rem,
                };
                op(o, a.ty.clone(), vec![a, b])
            }
            ("mul_div_down" | "mul_div_up", [a, b, c]) => {
                let a = self.expr(a, None)?;
                let b = self.expr(b, None)?;
                if !matches!(a.ty, T::Int | T::Amount(_)) || !matches!(b.ty, T::Int | T::Amount(_))
                {
                    return Err(Error::new(pos, format!("`{name}` takes Int or amounts")));
                }
                let c = self.typed(c, &b.ty.clone()).map_err(|e| {
                    e.help(format!(
                        "{name}(a, b, c) is a * b / c: b and c have one type"
                    ))
                })?;
                let o = if name == "mul_div_down" {
                    Op::MulDivDown
                } else {
                    Op::MulDivUp
                };
                op(o, a.ty.clone(), vec![a, b, c])
            }
            ("shl" | "shr", [a, n]) => {
                let a = self.expr(a, want.filter(|t| **t == T::Wide))?;
                if !matches!(a.ty, T::Int | T::Wide) {
                    return Err(Error::new(
                        a.pos,
                        format!("expected Int or Wide, found {}", self.show(&a.ty)),
                    ));
                }
                let n = self.typed(n, &T::Int)?;
                op(
                    if name == "shl" { Op::Shl } else { Op::Shr },
                    a.ty.clone(),
                    vec![a, n],
                )
            }
            ("sha3", [b]) => {
                let b = self.expr(b, None)?;
                if !matches!(b.ty, T::Bytes(_)) {
                    return Err(Error::new(
                        b.pos,
                        format!("expected bytes, found {}", self.show(&b.ty)),
                    ));
                }
                op(Op::Sha3, T::Hash, vec![b])
            }
            ("len", [l]) => {
                let l = self.expr(l, None)?;
                if !matches!(l.ty, T::Bytes(_) | T::List(..)) {
                    return Err(Error::new(
                        l.pos,
                        format!("{} has no length", self.show(&l.ty)),
                    ));
                }
                op(Op::Len, T::Int, vec![l])
            }
            ("has", [m, k]) => {
                let i = match &m.kind {
                    A::Name(n) => self.w.maps.iter().position(|m| m.name == *n),
                    _ => None,
                };
                let Some(i) = i else {
                    return Err(Error::new(m.pos, "name a map here"));
                };
                self.effects |= effect::MAPS;
                let k = self.typed(k, &self.map(i).key)?;
                Ok(Expr {
                    pos,
                    ty: T::Bool,
                    kind: ExprKind::Op(Op::MapHas, u16::try_from(i).unwrap_or(u16::MAX), vec![k]),
                })
            }
            ("old", [e]) => {
                if self.mode != Mode::Promise || self.olds.is_none() {
                    return Err(Error::new(pos, "`old` belongs in `ensures`"));
                }
                self.mode = Mode::Look;
                let live = std::mem::replace(&mut self.live, self.at_start.clone());
                self.live.resize(self.vars.len(), false);
                let v = self.expr(e, want);
                self.live = live;
                self.mode = Mode::Promise;
                let v = v?;
                let var = self.fresh(v.ty.clone(), false);
                let ty = v.ty.clone();
                if let Some(o) = &mut self.olds {
                    o.push((var, v));
                }
                Ok(Expr {
                    pos,
                    ty,
                    kind: ExprKind::Var(var),
                })
            }
            ("key", [k]) if self.test => match &k.kind {
                A::Text(t) => Ok(Expr {
                    pos,
                    ty: T::Key,
                    kind: ExprKind::Lit(Value::Key(crate::scenario::key(t))),
                }),
                _ => Err(Error::new(k.pos, "expected a name in quotes")),
            },
            _ => {
                let Some(k) = self.w.funcs.get(name).cloned() else {
                    if BUILTINS.contains(&name) {
                        let e = Error::new(pos, format!("`{name}` cannot be used like this"));
                        return Err(match name {
                            "pay" | "put" | "burn" | "settle" | "discard" | "retire" | "push"
                            | "remove" => e.help("it is a statement and gives no value"),
                            "key" => e.help("keys from a name exist only in tests"),
                            _ => e.help("check the number of values"),
                        });
                    }
                    return Err(self.unknown(name, pos));
                };
                let [ty] = k.results.as_slice() else {
                    return Err(Error::new(
                        pos,
                        format!("`{name}` returns {} values", k.results.len()),
                    )
                    .help(format!("let (a, b) = {name}(...);")));
                };
                let args = self.arguments(name, &k, args, pos)?;
                if self.mode != Mode::Code && ty.linear() {
                    return Err(Error::new(pos, "a coin would be lost here"));
                }
                Ok(Expr {
                    pos,
                    ty: ty.clone(),
                    kind: ExprKind::Call(k.index, args),
                })
            }
        }
    }
    fn tag(&mut self, e: &ast::Expr) -> Result<Expr> {
        let v = self.expr(e, None)?;
        match v.ty {
            Type::Bool
            | Type::Int
            | Type::Wide
            | Type::Time
            | Type::Key
            | Type::Hash
            | Type::Enum(_) => Ok(v),
            _ => Err(Error::new(
                e.pos,
                format!("a payment tag is a simple value, not {}", self.show(&v.ty)),
            )),
        }
    }
}

/// A test after checking. Variables: terms, state, held values, then the
/// names of the test.
pub(crate) struct Test {
    pub name: String,
    pub vars: Vec<Type>,
    pub steps: Vec<(Pos, TestStep)>,
}
pub(crate) enum TestStep {
    Let(Var, Expr),
    Wait(Expr),
    Run {
        fails: Option<Option<String>>,
        action: Option<u8>,
        args: Vec<Expr>,
        by: Vec<Expr>,
    },
    Expect(Expr, String),
    ExpectClosed,
}
pub(crate) fn test(w: &World, p: &Program, t: &ast::Test) -> Result<Test> {
    let mut c = checker(w);
    c.test = true;
    c.mode = Mode::Promise;
    c.fixed(true)?;
    let mut steps = Vec::new();
    for s in &t.steps {
        let step = match &s.kind {
            ast::StepKind::Let(n, e) => {
                let e = c.expr(e, None)?;
                c.define(n, e.ty.clone(), s.pos, Place::Local, false)?;
                TestStep::Let(c.vars.len() - 1, e)
            }
            ast::StepKind::Wait(e) => TestStep::Wait(c.typed(e, &Type::Int)?),
            ast::StepKind::Expect(x) => {
                TestStep::Expect(c.typed(&x.expr, &Type::Bool)?, x.text.clone())
            }
            ast::StepKind::ExpectClosed => TestStep::ExpectClosed,
            ast::StepKind::Run {
                fails,
                action,
                args,
                by,
            } => {
                let (i, f) = match action {
                    None => (None, &p.create),
                    Some(n) => match p.actions.iter().position(|a| a.name == *n) {
                        Some(i) => match (u8::try_from(i), p.actions.get(i)) {
                            (Ok(i), Some(a)) => (Some(i), a),
                            _ => return Err(Error::new(s.pos, "too many actions")),
                        },
                        None => {
                            let e = Error::new(s.pos, format!("no action `{n}`"));
                            return Err(
                                match closest(n, p.actions.iter().map(|a| a.name.as_str())) {
                                    Some(k) => e.help(format!("did you mean `{k}`?")),
                                    None => e,
                                },
                            );
                        }
                    },
                };
                if args.len() != f.params.len() {
                    return Err(Error::new(
                        s.pos,
                        format!("`{}` takes {} values", f.name, f.params.len()),
                    ));
                }
                let args = args
                    .iter()
                    .zip(&f.params)
                    .map(|(a, p)| match &p.ty {
                        // The coin a caller attaches, written as its amount.
                        Type::Coin(x) => c.typed(a, &Type::Amount(*x)),
                        t => c.typed(a, t),
                    })
                    .collect::<Result<_>>()?;
                let by = by
                    .iter()
                    .map(|k| c.typed(k, &Type::Key))
                    .collect::<Result<_>>()?;
                TestStep::Run {
                    fails: fails.clone(),
                    action: i,
                    args,
                    by,
                }
            }
        };
        steps.push((s.pos, step));
    }
    Ok(Test {
        name: t.name.clone(),
        vars: c.vars,
        steps,
    })
}

// ---- reading a package back, see `promises` ----

/// The names of a package, as a contract's own.
pub(crate) fn world(p: &Package) -> Result<World> {
    let none = Pos::default();
    let own = |a: &&Asset| **a != Asset::Native;
    let names = p
        .assets
        .iter()
        .filter(own)
        .map(asset_name)
        .chain(p.enums.iter().map(|e| e.name.as_str()))
        .chain(p.structs.iter().map(|e| e.name.as_str()))
        .chain(
            [&p.terms, &p.state, &p.holds]
                .into_iter()
                .flatten()
                .map(|f| f.name.as_str()),
        )
        .chain(p.maps.iter().map(|m| m.name.as_str()))
        .chain(p.funcs.iter().map(|f| f.name.as_str()));
    unique(names.map(|n| (n, none)))?;
    let known = |(index, f): (usize, &bhram_vm::Func)| {
        let k = Known {
            index,
            params: f.params.clone(),
            results: f.results.clone(),
            effects: f.effects,
        };
        (f.name.clone(), k)
    };
    Ok(World {
        assets: p.assets.clone(),
        enums: p.enums.clone(),
        structs: p.structs.clone(),
        terms: p.terms.clone(),
        state: p.state.clone(),
        maps: p.maps.clone(),
        holds: p.holds.clone(),
        consts: Vec::new(),
        funcs: p.funcs.iter().enumerate().map(known).collect(),
    })
}
/// What the code of an action must contain for its promises to hold.
pub(crate) struct Skeleton {
    pub vars: Vec<Type>,
    pub fill: Vec<Stmt>,
    pub olds: Vec<(Var, Expr)>,
    pub ensures: Vec<(Expr, String)>,
    pub invariants: Vec<(Expr, String)>,
}
pub(crate) fn skeleton(
    w: &World,
    params: &[Field],
    creating: bool,
    ensures: &[Claim],
    invariants: &[Claim],
) -> Result<Skeleton> {
    let mut c = checker(w);
    (c.action, c.creating) = (true, creating);
    c.fixed(!creating)?;
    let fill = c.parameters(params, &vec![Pos::default(); params.len()])?;
    let (ensures, invariants, olds) = c.promises(ensures, invariants)?;
    Ok(Skeleton {
        vars: c.vars,
        fill,
        olds,
        ensures,
        invariants,
    })
}
/// One condition at the start of an action.
pub(crate) fn condition(
    w: &World,
    params: &[Field],
    creating: bool,
    e: &ast::Expr,
) -> Result<(Vec<Type>, Expr)> {
    let mut c = checker(w);
    (c.action, c.creating) = (true, creating);
    c.fixed(!creating)?;
    c.parameters(params, &vec![Pos::default(); params.len()])?;
    c.mode = Mode::Look;
    let e = c.typed(e, &Type::Bool)?;
    Ok((c.vars, e))
}
