//! The Fiat-Shamir transcript, built so that a circuit can run it with whole compressions
//! (docs/RECURSION-SPEC.md, section 3).
//!
//! The state is a 32-byte digest. Everything is in 64-bit words (little-endian bytes). Absorbing n words
//! under a label replaces the state by the plain BLAKE3 hash of `state (4 words) || tag || the words`,
//! with `tag = label | n << 8`; more than 123 words are absorbed in pieces of 123. A challenge replaces the
//! state by `BLAKE3(state || tag('C', 0))` and reads it: an element of F is words 0..3, and indices take
//! words 0..4, four per squeeze.
use crate::field::{F, K};

pub const MAX_PIECE: usize = 123;

pub fn hash_words(w: &[u64]) -> [u64; 4] {
    assert!(w.len() <= 128);
    let mut buf = [0u8; 1024];
    for (c, x) in buf.chunks_mut(8).zip(w) {
        c.copy_from_slice(&x.to_le_bytes());
    }
    words_of(blake3::hash(&buf[..8 * w.len()]).as_bytes())
}
pub fn words_of(d: &[u8; 32]) -> [u64; 4] {
    std::array::from_fn(|i| u64::from_le_bytes(d[8 * i..8 * i + 8].try_into().unwrap()))
}
pub fn bytes_of(w: &[u64; 4]) -> [u8; 32] {
    let mut d = [0u8; 32];
    for i in 0..4 {
        d[8 * i..8 * i + 8].copy_from_slice(&w[i].to_le_bytes());
    }
    d
}
pub fn tag(label: u8, n: usize) -> u64 {
    label as u64 | (n as u64) << 8
}

/// Bytes as words: zero-padded to a multiple of 8, after a word with the length.
pub fn pad(bytes: &[u8]) -> Vec<u64> {
    let mut w = vec![bytes.len() as u64];
    for c in bytes.chunks(8) {
        let mut b = [0u8; 8];
        b[..c.len()].copy_from_slice(c);
        w.push(u64::from_le_bytes(b));
    }
    w
}

#[derive(Clone, Debug)]
pub struct Transcript {
    s: [u64; 4],
    /// Indices left from the last squeeze.
    spare: Vec<u64>,
}

impl Transcript {
    /// The start: the hash of the padded domain and the padded statement.
    pub fn new(domain: &str, statement: &[u8]) -> Transcript {
        let mut w = pad(domain.as_bytes());
        w.extend(pad(statement));
        Self::from_state(hash_words(&w))
    }
    pub fn from_state(s: [u64; 4]) -> Transcript {
        Transcript { s, spare: vec![] }
    }
    pub fn state(&self) -> [u64; 4] {
        self.s
    }
    pub fn absorb_u64(&mut self, label: u8, w: &[u64]) {
        self.spare.clear();
        let mut pieces = w.chunks(MAX_PIECE).collect::<Vec<_>>();
        if pieces.is_empty() {
            pieces.push(&[]);
        }
        for p in pieces {
            let mut m = self.s.to_vec();
            m.push(tag(label, p.len()));
            m.extend_from_slice(p);
            self.s = hash_words(&m);
        }
    }
    /// Bytes must be a whole number of words.
    pub fn absorb(&mut self, label: u8, bytes: &[u8]) {
        assert!(bytes.len() % 8 == 0);
        let w: Vec<u64> = bytes.chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
        self.absorb_u64(label, &w);
    }
    pub fn absorb_words(&mut self, label: u8, w: &[K]) {
        let v: Vec<u64> = w.iter().map(|k| k.0).collect();
        self.absorb_u64(label, &v);
    }
    fn squeeze(&mut self) -> [u64; 4] {
        let mut m = self.s.to_vec();
        m.push(tag(b'C', 0));
        self.s = hash_words(&m);
        self.s
    }
    pub fn challenge_f(&mut self) -> F {
        self.spare.clear();
        let w = self.squeeze();
        F([K(w[0]), K(w[1]), K(w[2])])
    }
    /// A uniform number below 2^bits, bits <= 64; four come from one squeeze.
    pub fn index(&mut self, bits: u32) -> u64 {
        if self.spare.is_empty() {
            let w = self.squeeze();
            self.spare = w.iter().rev().copied().collect();
        }
        let x = self.spare.pop().unwrap();
        if bits == 64 { x } else { x & ((1 << bits) - 1) }
    }
    /// Proof of work: the smallest nonce whose check passes.
    pub fn grind(&mut self, bits: u32) -> u64 {
        let piece = 1u64 << 14;
        let n = crate::fast::threads() as u64;
        (0u64..)
            .find_map(|r| {
                let work = (r * n..(r + 1) * n).collect();
                crate::fast::par(work, |p: u64| (p * piece..(p + 1) * piece).find(|&n| self.works(bits, n))).into_iter().flatten().next()
            })
            .unwrap()
    }
    /// Word 0 of `BLAKE3(state || tag('W', 1) || nonce)` has at least `bits` trailing zero bits.
    pub fn works(&self, bits: u32, nonce: u64) -> bool {
        let mut m = self.s.to_vec();
        m.push(tag(b'W', 1));
        m.push(nonce);
        bits == 0 || hash_words(&m)[0].trailing_zeros() >= bits
    }
    pub fn take_nonce(&mut self, nonce: u64) {
        self.absorb_u64(b'W', &[nonce]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_depend_on_everything_before() {
        let mut a = Transcript::new("t", b"x");
        let mut b = Transcript::new("t", b"y");
        assert_ne!(a.challenge_f(), b.challenge_f());
        let (mut a, mut b) = (Transcript::new("t", b"x"), Transcript::new("t", b"x"));
        a.absorb(1, b"mmmmmmmm");
        b.absorb(1, b"nnnnnnnn");
        assert_ne!(a.index(20), b.index(20));
        let mut c = Transcript::new("t", b"x");
        assert_ne!(c.challenge_f(), c.challenge_f());
        // four indices per squeeze, all different
        let mut d = Transcript::new("t", b"x");
        let ix: Vec<u64> = (0..8).map(|_| d.index(64)).collect();
        assert_eq!(ix.len(), 8);
        assert!(ix.windows(2).all(|w| w[0] != w[1]));
        // a long absorb is in pieces
        let mut e = Transcript::new("t", b"x");
        e.absorb_u64(2, &vec![5; 300]);
        let n = { let mut t2 = e.clone(); t2.grind(8) };
        assert!(e.works(8, n));
        assert!((0..n).all(|m| !e.works(8, m)));
        // the hash of words is BLAKE3 of their bytes
        assert_eq!(bytes_of(&hash_words(&[1, 2])), *blake3::hash(&[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]).as_bytes());
    }
}
