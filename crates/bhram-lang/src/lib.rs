//! BHRAM Script: from source text to BHRAM Core.
//!
//! [`compile`] is the whole compiler. Its output is a function of the
//! source alone: no time, path, random number or hash order goes in, so
//! anyone can compile the same text and compare the bytes.
#![forbid(unsafe_code)]

mod ast;
mod check;
mod error;
mod eval;
mod format;
mod gen;
mod hir;
mod lex;
mod parse;
mod promises;
pub mod prove;
mod read;
pub mod scenario;

pub use error::{Error, Pos, Result};
pub use format::format;
pub use promises::{conditions, promises};
pub use read::{read_arguments, read_value};

use bhram_vm::{Asset, Entry, Env, Instance, Outcome, Package, Trap, Type, Value};

pub const LANGUAGE_VERSION: u64 = 1;
pub const MAX_SOURCE_BYTES: usize = 128 * 1024;

/// The standard library: source text, copied into the packages that use
/// it. Nothing is linked on the network.
pub const LIBRARY: [(&str, &str); 3] = [
    ("math", include_str!("std/math.bhs")),
    ("time", include_str!("std/time.bhs")),
    ("keys", include_str!("std/keys.bhs")),
];

/// Contracts to start from.
pub const TEMPLATES: [(&str, &str); 12] = [
    ("escrow", include_str!("../examples/escrow.bhs")),
    ("loyalty", include_str!("../examples/loyalty.bhs")),
    ("subscription", include_str!("../examples/subscription.bhs")),
    ("vault", include_str!("../examples/vault.bhs")),
    ("safe", include_str!("../examples/safe.bhs")),
    ("savings", include_str!("../examples/savings.bhs")),
    ("pocket", include_str!("../examples/pocket.bhs")),
    ("clearing", include_str!("../examples/clearing.bhs")),
    ("auction", include_str!("../examples/auction.bhs")),
    ("pool", include_str!("../examples/pool.bhs")),
    ("lending", include_str!("../examples/lending.bhs")),
    ("flip", include_str!("../examples/flip.bhs")),
];

/// A compiled source file.
pub struct Compiled {
    pub package: Package,
    /// What is published.
    pub bytes: Vec<u8>,
    pub hash: [u8; 32],
    program: hir::Program,
    tests: Vec<check::Test>,
}

pub fn compile(source: &str) -> Result<Compiled> {
    let file = parse::parse(source, false)?;
    let mut library = Vec::new();
    let mut used: Vec<&str> = Vec::new();
    for (name, pos) in &file.uses {
        let Some((n, text)) = LIBRARY.iter().find(|l| l.0 == name) else {
            let known: Vec<&str> = LIBRARY.iter().map(|l| l.0).collect();
            return Err(
                Error::new(*pos, format!("there is no `std.{name}`")).help(known.join(", "))
            );
        };
        if used.contains(n) {
            return Err(Error::new(*pos, format!("`std.{name}` is used twice")));
        }
        used.push(n);
        library.extend(parse::parse(text, true)?.funcs);
    }
    let (world, program) = check::check(&file, &library)?;
    let package = gen::generate(&program)?;
    let start = file
        .contract
        .as_ref()
        .map_or(Pos { line: 1, col: 1 }, |c| c.pos);
    // Limits of size and cost are found here; anything else would be a
    // fault of this compiler, and is refused just the same.
    let bounds = bhram_vm::verify(&package)
        .map_err(|e| Error::new(start, format!("the compiled code is refused: {e}")))?;
    many(&package, &bounds, start)?;
    promises(&package).map_err(|why| {
        Error::new(start, format!("a promise cannot be read back: {why}"))
            .help("write it more simply, with values in the place of constants")
    })?;
    let bytes = package.to_bytes();
    if Package::from_bytes(&bytes).as_ref() != Ok(&package) {
        return Err(Error::new(start, "the compiled package is too large"));
    }
    let tests = file
        .tests
        .iter()
        .map(|t| check::test(&world, &program, t))
        .collect::<Result<_>>()?;
    Ok(Compiled {
        hash: Package::hash(&bytes),
        package,
        bytes,
        program,
        tests,
    })
}

/// A call that would pay or change more than one call may is refused when
/// it happens, perhaps for ever; the author learns it here.
fn many(p: &Package, bounds: &[bhram_vm::verify::Bounds], pos: Pos) -> Result<()> {
    for (f, b) in std::iter::once(&p.create).chain(&p.actions).zip(bounds) {
        for (n, max, what) in [
            (b.payments, bhram_vm::MAX_PAYMENTS, "make {n} payments"),
            (b.writes, bhram_vm::MAX_WRITES, "change {n} map entries"),
        ] {
            if n > max as u64 {
                let what = what.replace("{n}", &n.to_string());
                return Err(Error::new(
                    pos,
                    format!("`{}` could {what}, and one call may do {max}", f.name),
                )
                .help("make the list or the loop shorter, or let each person take their own part"));
            }
        }
    }
    Ok(())
}

impl Compiled {
    /// Run every `test` block.
    pub fn test(&self) -> Vec<scenario::Report> {
        self.tests
            .iter()
            .map(|t| scenario::run_test(&self.program, &self.package, t))
            .collect()
    }
    /// Questions for an SMT solver about the promises of the contract,
    /// see [`prove`].
    pub fn questions(&self, rounds: u32) -> Vec<prove::Question> {
        prove::questions(&self.program, rounds, false)
    }
    /// The same with the ways of every `if` and loop meeting again, as is
    /// otherwise done only where there are too many. For tests of that.
    #[doc(hidden)]
    pub fn questions_meeting(&self, rounds: u32) -> Vec<prove::Question> {
        prove::questions(&self.program, rounds, true)
    }
    /// The same call on the checked source instead of the bytecode, for
    /// comparing the two.
    pub fn run_source(
        &self,
        entry: Entry<'_>,
        args: Vec<Value>,
        env: &Env<'_>,
    ) -> std::result::Result<Outcome, Trap> {
        eval::run(&self.program, &self.package, entry, args, env)
    }
    /// Names and values of the terms and state.
    pub fn describe(&self, i: &Instance) -> Vec<(String, String)> {
        let mut v = eval::named(&self.package, &self.package.terms, &i.terms);
        v.extend(eval::named(&self.package, &self.package.state, &i.state));
        v
    }
}

/// A type as it is written in source.
pub fn show_type(p: &Package, t: &Type) -> String {
    let asset = |i: &u8| p.assets.get(usize::from(*i)).map_or("?", check::asset_name);
    match t {
        Type::Amount(a) => format!("Amount<{}>", asset(a)),
        Type::Coin(a) => format!("Coin<{}>", asset(a)),
        Type::Right(a) => format!("MintRight<{}>", asset(a)),
        Type::Owed(a) => format!("Owed<{}>", asset(a)),
        Type::Enum(i) => p
            .enums
            .get(usize::from(*i))
            .map_or("?".into(), |e| e.name.clone()),
        Type::Struct(i) => p
            .structs
            .get(usize::from(*i))
            .map_or("?".into(), |e| e.name.clone()),
        Type::List(t, n) => format!("List<{}, {n}>", show_type(p, t)),
        Type::Bytes(n) => format!("Bytes<{n}>"),
        t => format!("{t:?}"),
    }
}

/// A value as a person would write it.
pub fn show_value(p: &Package, t: &Type, v: &Value) -> String {
    let hex = bhram_core::hash::to_hex;
    match (t, v) {
        (_, Value::Bool(b)) => b.to_string(),
        (_, Value::Int(n)) => n.to_string(),
        (_, Value::Time(n)) => format!("{n} ms"),
        (_, Value::Wide(n)) => n.to_string(),
        (_, Value::Key(k)) => format!("@{}", bhram_core::Address(bhram_core::OwnerCommit(*k))),
        (_, Value::Hash(h)) => format!("#{}", hex(h)),
        (_, Value::Bytes(b)) => format!("x\"{}\"", hex(b)),
        (Type::Amount(a), Value::Amount(n)) => show_amount(p, *a, *n),
        (Type::Coin(a), Value::Coin { amount, .. }) => show_amount(p, *a, *amount),
        (Type::Enum(i), Value::Enum(n)) => p
            .enums
            .get(usize::from(*i))
            .and_then(|e| Some(format!("{}.{}", e.name, e.variants.get(usize::from(*n))?)))
            .unwrap_or_else(|| "?".into()),
        (Type::Struct(i), Value::Struct(v)) => {
            let Some(s) = p.structs.get(usize::from(*i)) else {
                return "?".into();
            };
            let parts: Vec<String> = s
                .fields
                .iter()
                .zip(v)
                .map(|(f, v)| format!("{}: {}", f.name, show_value(p, &f.ty, v)))
                .collect();
            format!("{}({})", s.name, parts.join(", "))
        }
        (Type::List(t, _), Value::List(v)) => {
            let parts: Vec<String> = v.iter().map(|v| show_value(p, t, v)).collect();
            format!("[{}]", parts.join(", "))
        }
        _ => "?".into(),
    }
}
pub fn show_amount(p: &Package, asset: u8, n: u64) -> String {
    let (name, decimals) = match p.assets.get(usize::from(asset)) {
        Some(Asset::Native) => ("BHRAM", 6),
        Some(Asset::Own {
            symbol, decimals, ..
        }) => (symbol.as_str(), usize::from(*decimals)),
        Some(Asset::Param { name }) => return format!("amount<{name}>({n})"),
        None => return "?".into(),
    };
    if decimals == 0 {
        return format!("{n} {name}");
    }
    let s = format!("{n:0>width$}", width = decimals + 1);
    let (whole, part) = s.split_at(s.len() - decimals);
    format!("{whole}.{part} {name}")
}
