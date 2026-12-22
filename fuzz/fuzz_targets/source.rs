#![no_main]
//! Any text as a contract: the compiler answers, what it accepts the
//! verifier accepts, and one layout keeps its meaning. The tests in the
//! text run as well.
//!
//! The first byte chooses an example contract whose words are then
//! changed; above that range the rest is the text itself.
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

/// Words, numbers, texts and signs, each with a line end where one was.
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in s.lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut c = line.char_indices().peekable();
        while let Some((i, x)) = c.next() {
            let mut end = i + x.len_utf8();
            if x == '"' {
                end = line[i + 1..].find('"').map_or(line.len(), |n| i + n + 2);
            } else if x.is_ascii_alphanumeric() || x == '_' {
                let word = |y: char| {
                    y.is_ascii_alphanumeric() || y == '_' || y == '.' && x.is_ascii_digit()
                };
                end = line[i..].find(|y| !word(y)).map_or(line.len(), |n| i + n);
            } else if ["=>", "->", "==", "!=", "<=", ">=", "+=", "-=", ".."]
                .iter()
                .any(|s| line[i..].starts_with(s))
            {
                end = i + 2;
            } else if x.is_whitespace() {
                continue;
            }
            while c.peek().is_some_and(|(j, _)| *j < end) {
                c.next();
            }
            out.push(line[i..end].into());
        }
        if let Some(w) = out.last_mut() {
            w.push('\n');
        }
    }
    out
}
fn examples() -> &'static [Vec<String>] {
    static ALL: OnceLock<Vec<Vec<String>>> = OnceLock::new();
    ALL.get_or_init(|| {
        let all: Vec<_> = bhram_lang::TEMPLATES.iter().map(|t| words(t.1)).collect();
        for (w, t) in all.iter().zip(&bhram_lang::TEMPLATES) {
            let same = bhram_lang::compile(&w.join(" ")).map(|c| c.hash);
            assert_eq!(
                same.unwrap(),
                bhram_lang::compile(t.1).unwrap().hash,
                "{}",
                t.0
            );
        }
        all
    })
}

fuzz_target!(|input: &[u8]| {
    let Some((first, rest)) = input.split_first() else {
        return;
    };
    let changed = examples().get(usize::from(*first)).map(|w| {
        let mut w = w.clone();
        for c in rest.chunks_exact(5).take(12) {
            let two = |i: usize| usize::from(u16::from_le_bytes([c[i], c[i + 1]]));
            let (i, j) = (two(1) % w.len(), two(3) % w.len());
            match c[0] % 5 {
                0 => drop(w.remove(i)),
                1 => w.insert(i, w[j].clone()),
                2 => w.swap(i, j),
                // A part of an example somewhere else.
                3 => {
                    let part = w[j..(j + 1 + usize::from(c[0] / 5)).min(w.len())].to_vec();
                    drop(w.splice(i..i, part));
                }
                _ => w[i] = w[j].clone(),
            }
            if w.is_empty() {
                break;
            }
        }
        w.join(" ")
    });
    let source = match &changed {
        Some(s) => s,
        None => match std::str::from_utf8(rest) {
            Ok(s) => s,
            Err(_) => return,
        },
    };
    if let Ok(c) = bhram_lang::compile(source) {
        bhram_vm::verify(&c.package).unwrap();
        for r in c.test() {
            if let Some((_, why)) = r.failed {
                assert!(!why.contains("internal"), "{why}");
            }
        }
        let tidy = bhram_lang::format(source).unwrap();
        assert_eq!(bhram_lang::compile(&tidy).unwrap().hash, c.hash);
        assert_eq!(bhram_lang::format(&tidy).unwrap(), tidy);
    }
});
