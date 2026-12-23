//! One key for one start, between a program and the one it runs beside it.
//!
//! A port on this computer belongs to nobody: a web page can send to it, and
//! another program can take it in the moment it is free. So whoever starts
//! `bhram` or `bhram-route` may write 32 random bytes to its standard input.
//! From then on every question has to be marked with that key, and so is every
//! answer. The key itself is never sent.
//!
//! This one file is used by `bhram-rpc` and, by its path, by `bhram-privnet`.
use sha3::{Digest, Sha3_256};

/// On a question: `<number>.<mark>`.
pub const ASK: &str = "x-bhram-ask";
/// On the answer to it.
pub const TOLD: &str = "x-bhram-told";

#[derive(Clone)]
pub struct Key([u8; 32]);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
/// Takes the same time wherever the first difference is.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |n, (a, b)| n | (a ^ b)) == 0
}

impl Key {
    pub fn new(b: [u8; 32]) -> Self {
        Self(b)
    }
    /// The first line of standard input: 64 hexadecimal digits.
    pub fn from_line(line: &str) -> Option<Self> {
        let l = line.trim();
        if l.len() != 64 || !l.is_ascii() {
            return None;
        }
        let mut k = [0u8; 32];
        for (to, from) in k.iter_mut().zip(l.as_bytes().chunks(2)) {
            *to = u8::from_str_radix(std::str::from_utf8(from).ok()?, 16).ok()?;
        }
        Some(Self(k))
    }
    pub fn to_line(&self) -> String {
        hex(&self.0)
    }
    /// SHA3 has no length extension: a key in front makes a keyed hash.
    /// Every part has its length before it.
    fn mark(&self, what: &str, parts: &[&[u8]]) -> String {
        let mut h = Sha3_256::new();
        h.update(b"bhram-door-v1");
        h.update(self.0);
        for p in std::iter::once(&what.as_bytes()).chain(parts) {
            h.update(u64::try_from(p.len()).unwrap_or(u64::MAX).to_le_bytes());
            h.update(p);
        }
        hex(&h.finalize())
    }
    /// The header of a question. `number` is random, new for each.
    pub fn ask(&self, number: [u8; 16], method: &str, path: &str) -> String {
        let n = hex(&number);
        format!("{n}.{}", self.mark("ask", &[n.as_bytes(), method.as_bytes(), path.as_bytes()]))
    }
    /// The number of a question that has the right mark.
    pub fn asked(&self, header: &str, method: &str, path: &str) -> Option<String> {
        let (n, mark) = header.split_once('.')?;
        let right = n.len() == 32 && same(mark, &self.mark("ask", &[n.as_bytes(), method.as_bytes(), path.as_bytes()]));
        right.then(|| n.to_string())
    }
    pub fn told(&self, number: &str, status: u16, body: &[u8]) -> String {
        self.mark("told", &[number.as_bytes(), &status.to_le_bytes(), body])
    }
    /// Is this answer the one to the question with that header?
    pub fn is_answer(&self, ask: &str, told: &str, status: u16, body: &[u8]) -> bool {
        ask.split_once('.').is_some_and(|(n, _)| same(told, &self.told(n, status, body)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_makes_marks_and_they_fit_one_question() {
        let (k, other) = (Key::new([7; 32]), Key::new([8; 32]));
        assert_eq!(Key::from_line(&format!("{}\n", k.to_line())).unwrap().to_line(), k.to_line());
        for bad in ["", "07", &"zz".repeat(32), &"é".repeat(32)] {
            assert!(Key::from_line(bad).is_none(), "{bad}");
        }
        let q = k.ask([1; 16], "GET", "/v1/status");
        let n = k.asked(&q, "GET", "/v1/status").unwrap();
        assert!(k.asked(&q, "POST", "/v1/status").is_none() && k.asked(&q, "GET", "/v1/status?x").is_none());
        assert!(other.asked(&q, "GET", "/v1/status").is_none() && k.asked("", "GET", "/v1/status").is_none());
        let a = k.told(&n, 200, b"{}");
        assert!(k.is_answer(&q, &a, 200, b"{}"));
        assert!(!k.is_answer(&q, &a, 200, b"{} ") && !k.is_answer(&q, &a, 404, b"{}") && !other.is_answer(&q, &a, 200, b"{}"));
        assert!(!k.is_answer(&k.ask([2; 16], "GET", "/v1/status"), &a, 200, b"{}"), "an old answer");
        assert!(!q.contains(&k.to_line()) && !a.contains(&k.to_line()));
    }
}
