//! The Fiat-Shamir transcript of section 6.

use crate::field::{E, F, P};
use crate::hashes::tagged;

pub struct Transcript {
    input: Vec<u8>,
    out: Vec<u8>,
}

impl Transcript {
    /// start: in = tagged(start), out empty; "pool-proof-v1" for kind 1.
    pub fn new(start: &str) -> Transcript {
        Transcript {
            input: tagged(start.as_bytes(), &[]).to_vec(),
            out: Vec::new(),
        }
    }

    /// absorb(s): if s is not empty, clear out and append s to in.
    pub fn absorb(&mut self, s: &[u8]) {
        if !s.is_empty() {
            self.out.clear();
            self.input.extend_from_slice(s);
        }
    }

    pub fn absorb_f(&mut self, x: F) {
        self.absorb(&x.to_bytes());
    }

    pub fn absorb_e(&mut self, x: E) {
        for c in x.0 {
            self.absorb_f(c);
        }
    }

    /// absorb seed(s): F(len), then each 3 bytes (the last piece may be
    /// shorter) as a little-endian number.
    pub fn absorb_seed(&mut self, s: &[u8]) {
        self.absorb_f(F::new(s.len() as u64));
        for piece in s.chunks(3) {
            let mut v = 0u64;
            for (i, b) in piece.iter().enumerate() {
                v |= (*b as u64) << (8 * i);
            }
            self.absorb_f(F::new(v));
        }
    }

    /// next byte: if out is empty, h = BLAKE3(in), in = h, out = h; then
    /// remove and return the LAST byte of out.
    fn next_byte(&mut self) -> u8 {
        if self.out.is_empty() {
            let h = *blake3::hash(&self.input).as_bytes();
            self.input = h.to_vec();
            self.out = h.to_vec();
        }
        // `out` holds 32 bytes after the refill above, so pop gives a byte.
        self.out.pop().unwrap_or(0)
    }

    fn next_u32(&mut self) -> u32 {
        let b = [
            self.next_byte(),
            self.next_byte(),
            self.next_byte(),
            self.next_byte(),
        ];
        u32::from_le_bytes(b)
    }

    /// challenge F: repeat u32 & 0x7FFFFFFF until below p; the number is
    /// the element itself.
    pub fn challenge_f(&mut self) -> F {
        loop {
            let v = self.next_u32() & 0x7FFF_FFFF;
            if v < P {
                return F::new(v as u64);
            }
        }
    }

    pub fn challenge_e(&mut self) -> E {
        let mut c = [F::ZERO; 5];
        for ci in c.iter_mut() {
            *ci = self.challenge_f();
        }
        E(c)
    }

    pub fn bits(&mut self, n: u32) -> u32 {
        self.next_u32() & ((1u32 << n) - 1)
    }

    /// work(w, n): next byte (discarded); absorb F(w); true if the n bits
    /// that follow are all zero.
    pub fn work(&mut self, w: F, n: u32) -> bool {
        let _ = self.next_byte();
        self.absorb_f(w);
        self.bits(n) == 0
    }
}

/// The three constant seeds of section 6, as printed there.
pub const SEED_STARK: &str = concat!(
    "0170332d756e692d737461726b0000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000cee9c640b504f9f0a80a6d820e580372d11b601fd075de187bc2c8b1da9567977",
    "0000006000000008000000000000000c00000008000000000000000b00000008000000000000014d0000000800000000",
    "000000000000000800000000000000200000000800000000000000080000000800000000000000010000000800000000",
    "0000000080"
);
pub const SEED_PCS: &str = concat!(
    "0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000af68ea0652510f9c45f1c82d3d86885bbd3fdcedfde77066a4592b719ca105844",
    "000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000",
    "000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000",
    "000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000",
    "0000000100000008000000000000000100000008000000000000000180"
);
pub const SEED_FRI: &str = concat!(
    "0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000060571ce9ff06a1ab2d6f98140bc7423a015d43dc4d99b4daf3df769f02b3bb62b",
    "0000003c0000000800000000000000050000000800000000000000030000000800000000000000030000000800000000",
    "0000000300000008000000000000000380"
);

/// Hex to bytes for the constants above (and for tests). None on bad hex.
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let digit = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    s.as_bytes()
        .chunks(2)
        .map(|p| Some(digit(*p.first()?)? * 16 + digit(*p.get(1)?)?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_have_the_stated_lengths() {
        assert_eq!(unhex(SEED_STARK).map(|s| s.len()), Some(197));
        assert_eq!(unhex(SEED_PCS).map(|s| s.len()), Some(269));
        assert_eq!(unhex(SEED_FRI).map(|s| s.len()), Some(161));
    }
}
