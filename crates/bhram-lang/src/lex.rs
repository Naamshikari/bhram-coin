//! Source text to tokens.

use crate::error::{Error, Pos, Result};
use crate::MAX_SOURCE_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Name,
    /// Digits with `_`, perhaps one decimal point.
    Number,
    /// `"..."`
    Text,
    /// `x"00ff"`
    Hex,
    /// `@bhr1...`
    Address,
    /// `#` and 64 hex digits
    Hash,
    Sign,
    Comment,
    End,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token<'s> {
    pub kind: Kind,
    pub text: &'s str,
    pub pos: Pos,
}

const SIGNS: [&str; 30] = [
    "=>", "->", "==", "!=", "<=", ">=", "+=", "-=", "..", "{", "}", "(", ")", "<", ">", "[", "]",
    ",", ";", ":", ".", "=", "+", "-", "*", "/", "%", "&", "|", "!",
];

/// All tokens, comments included, ending with [`Kind::End`].
pub fn lex(source: &str) -> Result<Vec<Token<'_>>> {
    let mut pos = Pos { line: 1, col: 1 };
    if source.len() > MAX_SOURCE_BYTES {
        return Err(Error::new(pos, "the source is too long"));
    }
    let mut out = Vec::new();
    let mut rest = source;
    loop {
        let blank = rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
        rest = skip(rest, blank, &mut pos);
        let Some(first) = rest.chars().next() else {
            out.push(Token {
                kind: Kind::End,
                text: "",
                pos,
            });
            return Ok(out);
        };
        let word = |s: &str| {
            s.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(s.len())
        };
        let (kind, len) = if rest.starts_with("//") {
            (Kind::Comment, rest.find('\n').unwrap_or(rest.len()))
        } else if let Some(after) = rest.strip_prefix("x\"") {
            (Kind::Hex, 2 + closing(after, pos)?)
        } else if let Some(after) = rest.strip_prefix('"') {
            (Kind::Text, 1 + closing(after, pos)?)
        } else if first.is_ascii_alphabetic() || first == '_' {
            (Kind::Name, word(rest))
        } else if first.is_ascii_digit() {
            let whole = word(rest);
            // `0..10` is a range, `1.5` a number.
            let part = rest
                .get(whole..)
                .and_then(|r| r.strip_prefix('.'))
                .filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))
                .map_or(0, |r| 1 + word(r));
            (Kind::Number, whole + part)
        } else if let Some(after) = rest.strip_prefix('@') {
            (Kind::Address, 1 + word(after))
        } else if let Some(after) = rest.strip_prefix('#') {
            (Kind::Hash, 1 + word(after))
        } else if let Some(s) = SIGNS.iter().find(|s| rest.starts_with(**s)) {
            (Kind::Sign, s.len())
        } else if !first.is_ascii() {
            return Err(not_ascii(pos));
        } else {
            return Err(Error::new(
                pos,
                format!("`{}` has no meaning here", first.escape_debug()),
            ));
        };
        let text = rest.get(..len).unwrap_or("");
        if kind != Kind::Comment && !text.is_ascii() {
            return Err(not_ascii(pos));
        }
        if kind == Kind::Comment
            && text
                .chars()
                .any(|c| c.is_control() && c != '\t' && c != '\r' || is_direction(c))
        {
            return Err(Error::new(
                pos,
                "this comment contains invisible control characters",
            ));
        }
        out.push(Token { kind, text, pos });
        rest = skip(rest, len, &mut pos);
    }
}

/// Characters that make text display in another order than it is read.
fn is_direction(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn not_ascii(pos: Pos) -> Error {
    Error::new(pos, "only plain ASCII text is allowed outside comments")
        .help("look-alike letters could hide what a contract does")
}

fn closing(after: &str, pos: Pos) -> Result<usize> {
    match after.find(['"', '\n']) {
        Some(i) if after[i..].starts_with('"') => Ok(i + 1),
        _ => Err(Error::new(pos, "this text has no closing `\"` on its line")),
    }
}

fn skip<'s>(s: &'s str, n: usize, pos: &mut Pos) -> &'s str {
    let (gone, rest) = s.split_at_checked(n).unwrap_or((s, ""));
    for c in gone.chars() {
        if c == '\n' {
            pos.line += 1;
            pos.col = 1;
        } else {
            pos.col += 1;
        }
    }
    rest
}
