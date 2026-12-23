//! The Fiat-Shamir transcript. The state is a running BLAKE3 hash (plain calls, no data in the key) of
//! a domain string, the statement, and every message in order, each with a one-byte label and its
//! length. A challenge is read from the extendable output of the state so far, then absorbed back, so
//! that later challenges depend on it.
use crate::field::{F, K};

pub struct Transcript {
    h: blake3::Hasher,
}

impl Transcript {
    pub fn new(domain: &str, statement: &[u8]) -> Transcript {
        let mut t = Transcript { h: blake3::Hasher::new() };
        t.absorb(b'D', domain.as_bytes());
        t.absorb(b'S', statement);
        t
    }
    pub fn absorb(&mut self, label: u8, bytes: &[u8]) {
        self.h.update(&[label]);
        self.h.update(&(bytes.len() as u64).to_le_bytes());
        self.h.update(bytes);
    }
    pub fn absorb_words(&mut self, label: u8, w: &[K]) {
        let b: Vec<u8> = w.iter().flat_map(|x| x.0.to_le_bytes()).collect();
        self.absorb(label, &b);
    }
    fn squeeze(&mut self, n: usize) -> Vec<u8> {
        let mut out = vec![0; n];
        self.h.finalize_xof().fill(&mut out);
        self.absorb(b'C', &out);
        out
    }
    pub fn challenge_f(&mut self) -> F {
        let b = self.squeeze(24);
        let w = |i: usize| K(u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap()));
        F([w(0), w(1), w(2)])
    }
    /// A uniform number below 2^bits, bits <= 64.
    pub fn index(&mut self, bits: u32) -> u64 {
        let b = self.squeeze(8);
        let x = u64::from_le_bytes(b.try_into().unwrap());
        if bits == 64 { x } else { x & ((1 << bits) - 1) }
    }
    /// Proof of work: the smallest nonce such that BLAKE3(state || nonce) has `bits` leading zero bits.
    /// The prover searches; the verifier checks one. Both absorb the nonce afterwards.
    pub fn grind(&mut self, bits: u32) -> u64 {
        (0u64..).find(|&n| self.works(bits, n)).unwrap()
    }
    pub fn works(&self, bits: u32, nonce: u64) -> bool {
        let mut h = self.h.clone();
        h.update(&[b'W']);
        h.update(&nonce.to_le_bytes());
        let d = h.finalize();
        let x = u64::from_le_bytes(d.as_bytes()[..8].try_into().unwrap());
        bits == 0 || x.trailing_zeros() >= bits
    }
    pub fn take_nonce(&mut self, nonce: u64) {
        self.absorb(b'W', &nonce.to_le_bytes());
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
        a.absorb(1, b"m");
        b.absorb(1, b"n");
        assert_ne!(a.index(20), b.index(20));
        // two challenges in a row differ
        let mut c = Transcript::new("t", b"x");
        assert_ne!(c.challenge_f(), c.challenge_f());
        // grinding: found nonce works, and the verifier's check agrees
        let t = Transcript::new("t", b"z");
        let n = { let mut t2 = Transcript::new("t", b"z"); t2.grind(8) };
        assert!(t.works(8, n));
        assert!((0..n).all(|m| !t.works(8, m)));
    }
}
