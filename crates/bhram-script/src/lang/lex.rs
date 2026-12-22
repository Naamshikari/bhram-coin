//! Text to tokens. ASCII outside strings and comments; errors never
//! repeat unbounded input.

use super::{LangError, Pos, Result, Stage, MAX_SOURCE_BYTES};
use alloc::{string::String, vec::Vec};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    Name(String),
    Int(i64),
    Str(String),
    /// Punctuation and operators, by their text.
    Sym(&'static str),
    End,
}

/// Longest first, so `==` is never read as `=` `=`.
const SYMBOLS: [&str; 23] = [
    "->", "==", "!=", "<=", ">=", "&&", "||", "(", ")", "{", "}", ";", ",", ":", "=", "+", "-",
    "*", "/", "%", "<", ">", "!",
];

pub(super) fn lex(source: &str) -> Result<Vec<(Tok, Pos)>> {
    let fail = |pos, msg: &str| Err(LangError::new(Stage::Parse, pos, msg));
    if source.len() > MAX_SOURCE_BYTES {
        return fail((1, 1), "program is too long");
    }
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = Vec::new();
    let mut rest = source;
    let (mut line, mut col) = (1u32, 1u32);
    while let Some(c) = rest.chars().next() {
        let pos = (line, col);
        let used = match c {
            '\n' | ' ' | '\t' | '\r' => 1,
            '/' if rest.starts_with("//") => rest.find('\n').unwrap_or(rest.len()),
            '0'..='9' => {
                let used = rest.bytes().take_while(|b| is_word(*b)).count();
                let text = rest.get(..used).unwrap_or("");
                if text.ends_with('_') || text.contains("__") {
                    return fail(pos, "`_` in a number must stand between digits");
                }
                let clean: String = text.chars().filter(|c| *c != '_').collect();
                match clean.parse::<i64>() {
                    Ok(v) => out.push((Tok::Int(v), pos)),
                    Err(_) => return fail(pos, "not a 64-bit whole number"),
                }
                used
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                let used = rest.bytes().take_while(|b| is_word(*b)).count();
                if used > 64 {
                    return fail(pos, "name is longer than 64 characters");
                }
                out.push((Tok::Name(rest.get(..used).unwrap_or("").into()), pos));
                used
            }
            '"' => {
                // No escapes: a string is exactly the characters shown.
                let body = rest.get(1..).unwrap_or("");
                let end = match body.find(['"', '\n']) {
                    Some(end) if body.get(end..).unwrap_or("").starts_with('"') => end,
                    _ => return fail(pos, "string is not closed"),
                };
                let text = body.get(..end).unwrap_or("");
                if text.chars().any(|c| c.is_control() || c == '\\') {
                    return fail(pos, "strings cannot hold control characters or `\\`");
                }
                out.push((Tok::Str(text.into()), pos));
                end + 2
            }
            _ => match SYMBOLS.iter().find(|s| rest.starts_with(**s)) {
                Some(sym) => {
                    out.push((Tok::Sym(sym), pos));
                    sym.len()
                }
                None => return fail(pos, "unexpected character"),
            },
        };
        let (done, next) = rest.split_at_checked(used).unwrap_or((rest, ""));
        if c == '\n' {
            (line, col) = (line + 1, 1);
        } else {
            col += done.chars().count() as u32;
        }
        rest = next;
    }
    out.push((Tok::End, (line, col)));
    Ok(out)
}
