//! One layout for everybody. Line breaks stay where the author put them;
//! spaces, indentation and blank lines follow fixed rules. The words of
//! the program never change: the result is checked for that.

use crate::error::{Error, Pos, Result};
use crate::lex::{lex, Kind, Token};

/// Words followed by a space even before `(`.
const SPACED: [&str; 22] = [
    "if",
    "and",
    "or",
    "not",
    "needs",
    "ensures",
    "return",
    "in",
    "by",
    "check",
    "invariant",
    "let",
    "var",
    "expect",
    "wait",
    "else",
    "max",
    "for",
    "uses",
    "after",
    "fails",
    "const",
];

fn plain(t: &Token<'_>) -> bool {
    matches!(t.kind, Kind::Name | Kind::Number)
}

/// For `<` at `i`: the matching `>` if these are asset or type
/// arguments, not comparisons.
fn generic(t: &[Token<'_>], i: usize) -> Option<usize> {
    let before = i.checked_sub(1).and_then(|p| t.get(p))?;
    if before.kind != Kind::Name || SPACED.contains(&before.text) {
        return None;
    }
    let mut depth = 0usize;
    let mut item = false;
    for (j, x) in t.iter().enumerate().skip(i) {
        match (x.kind, x.text) {
            (Kind::Sign, "<") if depth == 0 || item => {
                depth += 1;
                item = false;
            }
            (Kind::Sign, ">") if item => {
                depth -= 1;
                if depth == 0 {
                    let next = t.get(j + 1).map(|n| n.text);
                    let type_like = before.text.starts_with(|c: char| c.is_ascii_uppercase());
                    return (type_like || next == Some("(")).then_some(j);
                }
            }
            (Kind::Sign, ",") if item => item = false,
            _ if plain(x) && !item => item = true,
            _ => return None,
        }
    }
    None
}

/// Is there a space between token `i - 1` and `i`?
fn space(t: &[Token<'_>], i: usize, generics: &[bool]) -> bool {
    let (Some(a), Some(b)) = (i.checked_sub(1).and_then(|p| t.get(p)), t.get(i)) else {
        return false;
    };
    let is_generic = |i: usize| generics.get(i) == Some(&true);
    let (ag, bg) = (is_generic(i - 1), is_generic(i));
    if b.kind == Kind::Comment || a.kind == Kind::Comment {
        return true;
    }
    if a.kind == Kind::Sign && (matches!(a.text, "(" | "[" | "." | "..") || a.text == "<" && ag) {
        return false;
    }
    if b.kind != Kind::Sign {
        return true;
    }
    match b.text {
        ")" | "]" | "," | ";" | "." | ".." | ":" => false,
        "<" | ">" if bg => false,
        "(" => {
            !(a.kind == Kind::Name && !SPACED.contains(&a.text)
                || a.text == ">" && ag
                || a.text == "after" && call_like(t, i))
        }
        "[" => !(a.kind == Kind::Name && !SPACED.contains(&a.text) || matches!(a.text, ")" | "]")),
        _ => true,
    }
}
/// `after(t)` the function, not `after 7 days`.
fn call_like(t: &[Token<'_>], i: usize) -> bool {
    i.checked_sub(2).and_then(|p| t.get(p)).is_none_or(|p| {
        p.kind != Kind::Name
            || matches!(
                p.text,
                "and"
                    | "or"
                    | "not"
                    | "needs"
                    | "ensures"
                    | "check"
                    | "if"
                    | "invariant"
                    | "expect"
                    | "return"
            )
    })
}

fn marks(t: &[Token<'_>]) -> Vec<bool> {
    let mut g = vec![false; t.len()];
    for i in 0..t.len() {
        if t.get(i)
            .is_some_and(|x| x.kind == Kind::Sign && x.text == "<")
        {
            if let Some(end) = generic(t, i) {
                for k in [i, end] {
                    if let Some(x) = g.get_mut(k) {
                        *x = true;
                    }
                }
            }
        }
    }
    g
}

/// Tokens on one line.
pub(crate) fn join(t: &[Token<'_>]) -> String {
    let g = marks(t);
    let mut s = String::new();
    for (i, x) in t.iter().enumerate() {
        if space(t, i, &g) {
            s.push(' ');
        }
        s.push_str(x.text);
    }
    s
}

pub fn format(source: &str) -> Result<String> {
    let all = lex(source)?;
    let tokens = all.strip_suffix(&[last(&all)]).unwrap_or(&all);
    let g = marks(tokens);
    let mut out = String::new();
    let mut depth = 0usize;
    // Whether the statement of the line before goes on here.
    let mut open = false;
    let mut line = 0u32;
    let mut i = 0;
    while let Some(first) = tokens.get(i) {
        let mut end = i;
        while tokens
            .get(end)
            .is_some_and(|t| t.pos.line == first.pos.line)
        {
            end += 1;
        }
        let row = tokens.get(i..end).unwrap_or(&[]);
        if line != 0 && first.pos.line > line + 1 && !out.ends_with("\n\n") {
            out.push('\n');
        }
        line = first.pos.line;
        let closes = row
            .iter()
            .take_while(|t| t.kind == Kind::Sign && matches!(t.text, "}" | ")" | "]"))
            .count();
        // A comment is laid out like the code it stands before.
        let code = tokens
            .iter()
            .skip(i)
            .find(|t| t.kind != Kind::Comment)
            .map_or("{", |t| t.text);
        let more = open && closes == 0 && code != "{";
        let indent = depth.saturating_sub(closes) + usize::from(more);
        out.push_str(&"  ".repeat(indent));
        for (k, t) in row.iter().enumerate() {
            if k > 0 {
                if t.kind == Kind::Comment {
                    out.push_str("  ");
                } else if space(tokens, i + k, &g) {
                    out.push(' ');
                }
            }
            out.push_str(t.text.trim_end());
            if t.kind == Kind::Sign {
                match t.text {
                    "{" | "(" | "[" => depth += 1,
                    "}" | ")" | "]" => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
        out.push('\n');
        if let Some(t) = row.iter().rev().find(|t| t.kind != Kind::Comment) {
            open = !matches!(t.text, ";" | "{" | "}" | "," | "(" | "[");
        }
        i = end;
    }
    let same = |a: &[Token<'_>], b: &[Token<'_>]| {
        a.iter()
            .map(|t| (t.kind, t.text.trim_end()))
            .eq(b.iter().map(|t| (t.kind, t.text.trim_end())))
    };
    if !same(&all, &lex(&out)?) {
        return Err(Error::new(
            Pos { line: 1, col: 1 },
            "internal: formatting would change the program",
        ));
    }
    Ok(out)
}
fn last<'s>(t: &[Token<'s>]) -> Token<'s> {
    t.last().copied().unwrap_or(Token {
        kind: Kind::End,
        text: "",
        pos: Pos::default(),
    })
}
