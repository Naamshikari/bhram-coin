//! Arguments as a person types them, for wallets and tools. Works from
//! the package alone, so nobody needs the source to call a contract.
//! Reads what [`crate::show_value`] writes. Nothing is computed: only
//! literals are taken.

use crate::ast::{Expr, ExprKind as A};
use crate::error::{Error, Pos, Result};
use crate::{check, parse, show_type};
use bhram_vm::{Asset, Field, Package, Type, Value};

/// One value of a type. For a coin: the amount to put in.
pub fn read_value(p: &Package, t: &Type, text: &str) -> Result<Value> {
    value(p, t, &parse::expression(text)?)
}

/// The arguments of `create` or an action, one text for each.
pub fn read_arguments(p: &Package, fields: &[Field], texts: &[String]) -> Result<Vec<Value>> {
    if fields.len() != texts.len() {
        return Err(Error::new(
            Pos { line: 1, col: 1 },
            format!("{} values are needed, not {}", fields.len(), texts.len()),
        ));
    }
    fields
        .iter()
        .zip(texts)
        .map(|(f, s)| {
            read_value(p, &f.ty, s).map_err(|mut e| {
                e.message = format!("`{}`: {}", f.name, e.message);
                e
            })
        })
        .collect()
}

fn units(p: &Package, asset: u8, e: &Expr) -> Result<Option<u64>> {
    let Some(a) = p.assets.get(usize::from(asset)) else {
        return Ok(None);
    };
    let name = check::asset_name(a);
    Ok(match (&e.kind, a) {
        (A::Money(d, n), Asset::Native) if n == name => Some(check::scaled(d, 6, e.pos)?),
        (A::Money(d, n), Asset::Own { decimals, .. }) if n == name => {
            Some(check::scaled(d, *decimals, e.pos)?)
        }
        (A::Call(f, Some(n), args), _) if f == "amount" && n == name => match args.as_slice() {
            [x] => match &x.kind {
                A::Number(d) => Some(check::scaled(d, 0, x.pos)?),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    })
}

fn value(p: &Package, t: &Type, e: &Expr) -> Result<Value> {
    let v = match (t, &e.kind) {
        (Type::Bool, A::Bool(b)) => Some(Value::Bool(*b)),
        (Type::Int, A::Number(d)) => Some(Value::Int(check::scaled(d, 0, e.pos)?)),
        (Type::Int, A::Duration(n)) => Some(Value::Int(*n)),
        (Type::Wide, A::Number(d)) => d.parse().ok().map(Value::Wide),
        // Milliseconds since 1970; a bare number could be seconds.
        (Type::Time, A::Duration(n)) => Some(Value::Time(*n)),
        (Type::Key, A::Key(k)) => Some(Value::Key(*k)),
        (Type::Hash, A::Hash(h)) => Some(Value::Hash(*h)),
        (Type::Bytes(n), A::Hex(b)) if b.len() <= usize::from(*n) => Some(Value::Bytes(b.clone())),
        (Type::Bytes(n), A::Text(s)) if s.len() <= usize::from(*n) => {
            Some(Value::Bytes(s.as_bytes().to_vec()))
        }
        (Type::Amount(a), _) => units(p, *a, e)?.map(Value::Amount),
        (Type::Coin(a), _) => units(p, *a, e)?.map(|amount| Value::Coin { asset: *a, amount }),
        (Type::Enum(i), A::Field(of, variant)) => match (&of.kind, p.enums.get(usize::from(*i))) {
            (A::Name(n), Some(d)) if *n == d.name => d
                .variants
                .iter()
                .position(|v| v == variant)
                .and_then(|i| u8::try_from(i).ok())
                .map(Value::Enum),
            _ => None,
        },
        (Type::Struct(i), A::Make(n, given)) => match p.structs.get(usize::from(*i)) {
            Some(d) if *n == d.name && given.len() == d.fields.len() => {
                let mut v = Vec::new();
                for (f, (name, x)) in d.fields.iter().zip(given) {
                    if f.name != *name {
                        return Err(Error::new(
                            x.pos,
                            format!("expected the field `{}`", f.name),
                        ));
                    }
                    v.push(value(p, &f.ty, x)?);
                }
                Some(Value::Struct(v))
            }
            _ => None,
        },
        (Type::List(t, max), A::List(items)) if items.len() <= usize::from(*max) => {
            Some(Value::List(
                items
                    .iter()
                    .map(|x| value(p, t, x))
                    .collect::<Result<_>>()?,
            ))
        }
        _ => None,
    };
    v.ok_or_else(|| {
        let e = Error::new(
            e.pos,
            format!("expected a value of type {}", show_type(p, t)),
        );
        match example(p, t) {
            Some(x) => e.help(format!("for example {x}")),
            None => e,
        }
    })
}

fn example(p: &Package, t: &Type) -> Option<String> {
    Some(match t {
        Type::Bool => "true".into(),
        Type::Int | Type::Wide => "250".into(),
        Type::Time => "1800000000000 ms".into(),
        Type::Key => "@bhr1...".into(),
        Type::Hash => "# and 64 hex digits".into(),
        Type::Bytes(_) => "x\"00ff\" or \"text\"".into(),
        Type::Amount(a) | Type::Coin(a) => crate::show_amount(p, *a, 1_000_000),
        _ => return None,
    })
}
