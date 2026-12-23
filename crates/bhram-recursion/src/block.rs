//! One BLAKE3 compression as a block of 256 words that satisfies a fixed [`Triple`]:
//! docs/RECURSION-SPEC.md, section 7.
//!
//! Two 32-bit values share a word (lane 0 in bits 0..32, lane 1 in bits 32..64), so two G functions run
//! side by side. An addition of three values commits their majority v and the carries c; of two, the
//! carries. Rows of the triple (bit i of each side, for all i at once):
//!   majority: (x + m)(y + m) = v + m;
//!   carries:  (s + c)(y + c) = c + (c >> 1), except at bits 31 and 63, which instead force the carry into
//!             bit 0 of each lane to be 0;
//!   equality: (f + w)(f + w) = 0 for a form f and a committed word w (a bit squared is itself).
//! The sum is s + y + c, a linear form. After each round the 16 state values are committed again, so that
//! no form grows across rounds.
//!
//! Layout: words 0..8 the message before the swap (p); 8..12 the chaining value; 12..20 the message;
//! 20 = (counter low, counter high); 21 = (length, flags, and bit 63 the swap bit s); 22..24 the constants
//! IV0..IV3, which the circuit's glue fixes; round r (r < 7) uses words 24 + 32 r .. 56 + 32 r: 24 words of
//! majorities and carries, then 8 of state; 248..256 the 64-byte output.
//!
//! Swap rows (for Merkle paths, where an index bit puts the current digest left or right): with
//! d_k = p_k + p_{k+4}, message word k is p_k + s d_k and word k + 4 is p_{k+4} + s d_k, k < 4. A plain hash
//! has s = 0 and p equal to the message. Bit 63 of word 21 is not part of the flags the compression reads.
use crate::bits::{Op, Triple};
use std::sync::OnceLock;

pub const IV: [u32; 8] =
    [0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19];
const PERM: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
pub const CV: usize = 8;
pub const MSG: usize = 12;
pub const TB: usize = 20;
pub const LF: usize = 21;
pub const IVW: usize = 22;
pub const OUT: usize = 248;

const LO: u64 = 0xffff_ffff;
const ALL: u64 = u64::MAX;
/// All bits but 31 and 63.
const MAIN: u64 = !((1 << 31) | (1 << 63));

const COLS: [[usize; 4]; 4] = [[0, 4, 8, 12], [1, 5, 9, 13], [2, 6, 10, 14], [3, 7, 11, 15]];
const DIAG: [[usize; 4]; 4] = [[0, 5, 10, 15], [1, 6, 11, 12], [2, 7, 8, 13], [3, 4, 9, 14]];

type Form = Vec<Op>;

fn norm(mut f: Form) -> Form {
    f.sort_by_key(|o| (o.word, o.shift));
    let mut out: Form = vec![];
    for o in f {
        match out.last_mut() {
            Some(l) if l.word == o.word && l.shift == o.shift => l.mask ^= o.mask,
            _ => out.push(o),
        }
    }
    out.retain(|o| o.mask != 0);
    out
}
fn xor(a: &Form, b: &Form) -> Form {
    norm(a.iter().chain(b).copied().collect())
}
fn and(f: &Form, m: u64) -> Form {
    norm(f.iter().map(|o| Op { mask: o.mask & m, ..*o }).collect())
}
/// Shift of a form, left by s if positive.
fn shift(f: &Form, s: i32) -> Form {
    norm(
        f.iter()
            .filter_map(|o| {
                let ns = o.shift as i32 + s;
                let m = if s >= 0 { o.mask << s } else { o.mask >> -s };
                (ns.abs() < 64 && m != 0).then_some(Op { word: o.word, shift: ns as i8, mask: m })
            })
            .collect(),
    )
}
/// Rotation right by r inside each 32-bit lane.
fn rotr(f: &Form, r: i32) -> Form {
    let keep = (LO >> r) | ((LO >> r) << 32);
    let top = !keep;
    xor(&and(&shift(f, -r), keep), &and(&shift(f, 32 - r), top))
}
fn word(w: usize) -> Form {
    vec![Op { word: w as u8, shift: 0, mask: ALL }]
}
fn pack(lo: &Form, hi: &Form) -> Form {
    xor(&and(lo, LO), &shift(&and(hi, LO), 32))
}
fn lane(f: &Form, l: u32) -> Form {
    if l == 0 { and(f, LO) } else { and(&shift(f, -32), LO) }
}

struct Builder {
    w: [u64; 256],
    rows: Vec<[Form; 3]>,
    next: usize,
}

impl Builder {
    fn eval(&self, f: &Form) -> u64 {
        f.iter().fold(0, |x, o| {
            let v = self.w[o.word as usize];
            let s = if o.shift >= 0 { v << o.shift } else { v >> -o.shift };
            x ^ (s & o.mask)
        })
    }
    fn commit(&mut self, v: u64) -> Form {
        let i = self.next;
        self.next += 1;
        self.w[i] = v;
        word(i)
    }
    /// Packed x + y (+ m), lane by lane, mod 2^32.
    fn add(&mut self, x: &Form, y: &Form, m: Option<&Form>) -> Form {
        let (s, yy) = match m {
            Some(m) => {
                let (xv, yv, mv) = (self.eval(x), self.eval(y), self.eval(m));
                let v = self.commit((xv & yv) | (xv & mv) | (yv & mv));
                self.rows.push([xor(x, m), xor(y, m), xor(&v, m)]);
                (xor(&xor(x, y), m), and(&shift(&v, 1), !((1 << 32) | 1)))
            }
            None => (x.clone(), y.clone()),
        };
        let (sv, yv) = (self.eval(&s), self.eval(&yy));
        let lanes = |a: u64, b: u64, l: u32| -> u64 {
            let (a, b) = ((a >> (32 * l)) & LO, (b >> (32 * l)) & LO);
            ((a.wrapping_add(b) & LO) ^ a ^ b) << (32 * l)
        };
        let c = self.commit(lanes(sv, yv, 0) | lanes(sv, yv, 1));
        let ends = xor(&and(&shift(&c, -1), 1 << 31), &and(&shift(&c, 63), 1 << 63));
        self.rows.push([
            xor(&and(&xor(&s, &c), MAIN), &ends),
            xor(&and(&xor(&yy, &c), MAIN), &ends),
            and(&xor(&c, &shift(&c, -1)), MAIN),
        ]);
        xor(&xor(&s, &yy), &c)
    }
    fn equal(&mut self, f: &Form, w: &Form) {
        let d = xor(f, w);
        self.rows.push([d.clone(), d, vec![]]);
    }
    /// Two G functions side by side on packed (a, b, c, d) and message words.
    fn g2(&mut self, mut s: [Form; 4], mx: &Form, my: &Form) -> [Form; 4] {
        s[0] = self.add(&s[0], &s[1], Some(mx));
        s[3] = rotr(&xor(&s[3], &s[0]), 16);
        s[2] = self.add(&s[2], &s[3], None);
        s[1] = rotr(&xor(&s[1], &s[2]), 12);
        s[0] = self.add(&s[0], &s[1], Some(my));
        s[3] = rotr(&xor(&s[3], &s[0]), 8);
        s[2] = self.add(&s[2], &s[3], None);
        s[1] = rotr(&xor(&s[1], &s[2]), 7);
        s
    }
}

/// Builds the block for one compression: message before the swap, swap bit, chaining value, counter,
/// length, flags.
fn build(pre: [u64; 8], swap: bool, cv: [u32; 8], t: u64, len: u32, flags: u32) -> Builder {
    assert!(flags < 1 << 31);
    let mut b = Builder { w: [0; 256], rows: vec![], next: CV };
    b.w[..8].copy_from_slice(&pre);
    let pk = |x: u32, y: u32| x as u64 | (y as u64) << 32;
    for k in 0..4 {
        b.commit(pk(cv[2 * k], cv[2 * k + 1]));
    }
    let msg: [u64; 8] = if swap { std::array::from_fn(|k| pre[(k + 4) % 8]) } else { pre };
    for w in msg {
        b.commit(w);
    }
    b.commit(t);
    b.commit(pk(len, flags) | (swap as u64) << 63);
    // the swap rows
    let s: Form = (0..64i8).map(|i| Op { word: LF as u8, shift: i - 63, mask: 1 << i }).collect();
    for k in 0..4 {
        let d = xor(&word(k), &word(k + 4));
        b.rows.push([s.clone(), d.clone(), xor(&word(MSG + k), &word(k))]);
        b.rows.push([s.clone(), d, xor(&word(MSG + k + 4), &word(k + 4))]);
    }
    b.commit(pk(IV[0], IV[1]));
    b.commit(pk(IV[2], IV[3]));
    debug_assert_eq!(b.next, 24);
    let val = |w: usize, l: u32| lane(&word(w), l);
    let mut v: Vec<Form> = (0..8).map(|i| val(CV + i / 2, (i % 2) as u32)).collect();
    v.extend((0..4).map(|i| val(IVW + i / 2, (i % 2) as u32)));
    v.extend([val(TB, 0), val(TB, 1), val(LF, 0), and(&val(LF, 1), 0x7fff_ffff)]);
    let mut msg: Vec<Form> = (0..16).map(|i| val(MSG + i / 2, (i % 2) as u32)).collect();
    for round in 0..7 {
        for (step, gs) in [COLS, DIAG].iter().enumerate() {
            for pair in 0..2 {
                let (g0, g1) = (gs[2 * pair], gs[2 * pair + 1]);
                let (k0, k1) = (8 * step + 4 * pair, 8 * step + 4 * pair + 2);
                let st: [Form; 4] = std::array::from_fn(|i| pack(&v[g0[i]], &v[g1[i]]));
                let mx = pack(&msg[k0], &msg[k1]);
                let my = pack(&msg[k0 + 1], &msg[k1 + 1]);
                let out = b.g2(st, &mx, &my);
                for i in 0..4 {
                    v[g0[i]] = lane(&out[i], 0);
                    v[g1[i]] = lane(&out[i], 1);
                }
            }
        }
        // commit the state again
        for k in 0..8 {
            let f = pack(&v[2 * k], &v[2 * k + 1]);
            let val = b.eval(&f);
            let w = b.commit(val);
            b.equal(&f, &w);
            v[2 * k] = lane(&w, 0);
            v[2 * k + 1] = lane(&w, 1);
        }
        debug_assert_eq!(b.next, 24 + 32 * (round + 1));
        msg = PERM.iter().map(|&p| msg[p].clone()).collect();
    }
    let cvf: Vec<Form> = (0..8).map(|i| val(CV + i / 2, (i % 2) as u32)).collect();
    let h: Vec<Form> = (0..16).map(|i| if i < 8 { xor(&v[i], &v[i + 8]) } else { xor(&v[i], &cvf[i - 8]) }).collect();
    for k in 0..8 {
        let f = pack(&h[2 * k], &h[2 * k + 1]);
        let val = b.eval(&f);
        let w = b.commit(val);
        b.equal(&f, &w);
    }
    debug_assert_eq!(b.next, 256);
    b
}

/// The triple that every compression block satisfies (240 rows used, the rest empty).
pub fn triple() -> &'static Triple {
    static T: OnceLock<Triple> = OnceLock::new();
    T.get_or_init(|| {
        let b = build([0; 8], false, [0; 8], 0, 0, 0);
        let mut rows = b.rows;
        assert!(rows.len() <= 256);
        rows.resize(256, [vec![], vec![], vec![]]);
        Triple { rows }
    })
}

/// The 256 words of the block of one compression of the message m.
pub fn fill(cv: [u32; 8], m: [u32; 16], t: u64, len: u32, flags: u32) -> [u64; 256] {
    let pre: [u64; 8] = std::array::from_fn(|k| m[2 * k] as u64 | (m[2 * k + 1] as u64) << 32);
    fill_swapped(pre, false, cv, t, len, flags)
}

/// The block of one compression whose message is `pre`, its two halves exchanged if `swap`: the words that
/// `build` commits, computed directly.
pub fn fill_swapped(pre: [u64; 8], swap: bool, cv: [u32; 8], t: u64, len: u32, flags: u32) -> [u64; 256] {
    assert!(flags < 1 << 31);
    let pk = |x: [u32; 2]| x[0] as u64 | (x[1] as u64) << 32;
    let msg: [u64; 8] = if swap { std::array::from_fn(|k| pre[(k + 4) % 8]) } else { pre };
    let mut w = [0u64; 256];
    w[..8].copy_from_slice(&pre);
    for k in 0..4 {
        w[CV + k] = pk([cv[2 * k], cv[2 * k + 1]]);
    }
    w[MSG..MSG + 8].copy_from_slice(&msg);
    w[TB] = t;
    w[LF] = pk([len, flags]) | (swap as u64) << 63;
    w[IVW] = pk([IV[0], IV[1]]);
    w[IVW + 1] = pk([IV[2], IV[3]]);
    let mut at = 24;
    let mut put = |x: [u32; 2]| {
        w[at] = pk(x);
        at += 1;
    };
    let mut v = [0u32; 16];
    v[..8].copy_from_slice(&cv);
    v[8..12].copy_from_slice(&IV[..4]);
    v[12..].copy_from_slice(&[t as u32, (t >> 32) as u32, len, flags]);
    let mut m: [u32; 16] = std::array::from_fn(|i| (msg[i / 2] >> (32 * (i % 2))) as u32);
    let add2 = |x: u32, y: u32| (x.wrapping_add(y), x.wrapping_add(y) ^ x ^ y);
    let add3 = |x: u32, y: u32, m: u32| {
        let maj = (x & y) | (x & m) | (y & m);
        let (s, c) = add2(x ^ y ^ m, maj << 1);
        (s, maj, c)
    };
    for _ in 0..7 {
        for (step, gs) in [COLS, DIAG].iter().enumerate() {
            for pair in 0..2 {
                let g = [gs[2 * pair], gs[2 * pair + 1]];
                let k = 8 * step + 4 * pair;
                for (half, rot) in [(0, [16, 12]), (1, [8, 7])] {
                    let (mut maj, mut c0, mut c1) = ([0; 2], [0; 2], [0; 2]);
                    for l in 0..2 {
                        let [a, b, c, d] = g[l];
                        (v[a], maj[l], c0[l]) = add3(v[a], v[b], m[k + 2 * l + half]);
                        v[d] = (v[d] ^ v[a]).rotate_right(rot[0]);
                        (v[c], c1[l]) = add2(v[c], v[d]);
                        v[b] = (v[b] ^ v[c]).rotate_right(rot[1]);
                    }
                    put(maj);
                    put(c0);
                    put(c1);
                }
            }
        }
        for k in 0..8 {
            put([v[2 * k], v[2 * k + 1]]);
        }
        m = PERM.map(|p| m[p]);
    }
    for k in 0..8 {
        put(std::array::from_fn(|l| {
            let i = 2 * k + l;
            if i < 8 { v[i] ^ v[i + 8] } else { v[i] ^ cv[i - 8] }
        }));
    }
    w
}

/// The three sides of every constraint word on any block, as [`Triple::sides`] gives them, by replaying the
/// compression on the block's own words: many times faster than the forms.
pub fn sides(w: &[u64; 256]) -> [[u64; 3]; 256] {
    let mut out = [[0u64; 3]; 256];
    let mut row = 0;
    let mut put = |s: [u64; 3]| {
        out[row] = s;
        row += 1;
    };
    let s = 0u64.wrapping_sub(w[LF] >> 63);
    for k in 0..4 {
        let d = w[k] ^ w[k + 4];
        put([s, d, w[MSG + k] ^ w[k]]);
        put([s, d, w[MSG + k + 4] ^ w[k + 4]]);
    }
    let carries = |s: u64, y: u64, c: u64| {
        let ends = (c >> 1 & 1 << 31) ^ (c << 63);
        [((s ^ c) & MAIN) ^ ends, ((y ^ c) & MAIN) ^ ends, (c ^ (c >> 1)) & MAIN]
    };
    let rotr = |x: u64, r: u32| {
        let keep = (LO >> r) | ((LO >> r) << 32);
        (x >> r & keep) | (x << (32 - r) & !keep)
    };
    let half = |x: u64, l: usize| x >> (32 * l) & LO;
    let mut v: [u64; 16] = [0; 16];
    for i in 0..8 {
        v[i] = half(w[CV + i / 2], i % 2);
    }
    for i in 0..4 {
        v[8 + i] = half(w[IVW + i / 2], i % 2);
    }
    v[12] = half(w[TB], 0);
    v[13] = half(w[TB], 1);
    v[14] = half(w[LF], 0);
    v[15] = half(w[LF], 1) & 0x7fff_ffff;
    let mut m: [u64; 16] = std::array::from_fn(|i| half(w[MSG + i / 2], i % 2));
    let mut at = 24;
    for _ in 0..7 {
        for (step, gs) in [COLS, DIAG].iter().enumerate() {
            for pair in 0..2 {
                let (g0, g1) = (gs[2 * pair], gs[2 * pair + 1]);
                let k = 8 * step + 4 * pair;
                let mut s: [u64; 4] = std::array::from_fn(|i| v[g0[i]] | v[g1[i]] << 32);
                for (h, r) in [(0, [16, 12]), (1, [8, 7])] {
                    let mx = m[k + h] | m[k + 2 + h] << 32;
                    let (x, y, maj, c) = (s[0], s[1], w[at], w[at + 1]);
                    put([x ^ mx, y ^ mx, maj ^ mx]);
                    let (t, yy) = (x ^ y ^ mx, maj << 1 & !((1 << 32) | 1));
                    put(carries(t, yy, c));
                    s[0] = t ^ yy ^ c;
                    s[3] = rotr(s[3] ^ s[0], r[0]);
                    let c = w[at + 2];
                    put(carries(s[2], s[3], c));
                    s[2] ^= s[3] ^ c;
                    s[1] = rotr(s[1] ^ s[2], r[1]);
                    at += 3;
                }
                for i in 0..4 {
                    v[g0[i]] = s[i] & LO;
                    v[g1[i]] = s[i] >> 32;
                }
            }
        }
        for k in 0..8 {
            let d = v[2 * k] ^ v[2 * k + 1] << 32 ^ w[at];
            put([d, d, 0]);
            v[2 * k] = w[at] & LO;
            v[2 * k + 1] = w[at] >> 32;
            at += 1;
        }
        m = PERM.map(|p| m[p]);
    }
    for k in 0..8 {
        let h = |i: usize| if i < 8 { v[i] ^ v[i + 8] } else { v[i] ^ half(w[CV + (i - 8) / 2], i % 2) };
        let d = h(2 * k) ^ h(2 * k + 1) << 32 ^ w[at];
        put([d, d, 0]);
        at += 1;
    }
    out
}

/// The 64-byte output of a filled block, as 16 values.
pub fn output(w: &[u64; 256]) -> [u32; 16] {
    std::array::from_fn(|i| (w[OUT + i / 2] >> (32 * (i % 2))) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sides_are_those_of_the_forms_on_any_words() {
        for i in 0..40u64 {
            let w: [u64; 256] = std::array::from_fn(|n| (i * 1000 + n as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29).wrapping_mul(0xd6e8_feb8_6659_fd93));
            let s = sides(&w);
            assert!((0..256).all(|j| s[j] == triple().sides(&w, j)));
        }
    }

    #[test]
    fn the_words_are_those_of_the_rows() {
        for i in 0..50u64 {
            let r = |n: u64| (i * 100 + n).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(31).wrapping_mul(0xd6e8_feb8_6659_fd93);
            let (pre, cv) = (std::array::from_fn(|k| r(k as u64)), std::array::from_fn(|k| r(k as u64 + 8) as u32));
            let (s, t, l, f) = (i % 2 == 1, r(16), r(17) as u32, r(18) as u32 >> 1);
            let b = build(pre, s, cv, t, l, f);
            assert_eq!(b.w, fill_swapped(pre, s, cv, t, l, f));
            assert!(b.rows.iter().zip(&triple().rows).all(|(x, y)| x == y), "the triple does not depend on values");
        }
    }

    fn reference(cv: [u32; 8], m: [u32; 16], t: u64, len: u32, flags: u32) -> [u32; 16] {
        let mut v = [0u32; 16];
        v[..8].copy_from_slice(&cv);
        v[8..12].copy_from_slice(&IV[..4]);
        v[12] = t as u32;
        v[13] = (t >> 32) as u32;
        v[14] = len;
        v[15] = flags;
        let mut m = m;
        fn g(v: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, x: u32, y: u32) {
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(12);
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
            v[d] = (v[d] ^ v[a]).rotate_right(8);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(7);
        }
        for _ in 0..7 {
            g(&mut v, 0, 4, 8, 12, m[0], m[1]);
            g(&mut v, 1, 5, 9, 13, m[2], m[3]);
            g(&mut v, 2, 6, 10, 14, m[4], m[5]);
            g(&mut v, 3, 7, 11, 15, m[6], m[7]);
            g(&mut v, 0, 5, 10, 15, m[8], m[9]);
            g(&mut v, 1, 6, 11, 12, m[10], m[11]);
            g(&mut v, 2, 7, 8, 13, m[12], m[13]);
            g(&mut v, 3, 4, 9, 14, m[14], m[15]);
            m = PERM.map(|p| m[p]);
        }
        std::array::from_fn(|i| if i < 8 { v[i] ^ v[i + 8] } else { v[i] ^ cv[i - 8] })
    }

    #[test]
    fn a_block_computes_blake3_and_satisfies_the_triple() {
        // BLAKE3 of 64 bytes 0..63: one compression with flags CHUNK_START | CHUNK_END | ROOT.
        let bytes: Vec<u8> = (0..64).collect();
        let m: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()));
        let w = fill(IV, m, 0, 64, 1 | 2 | 8);
        let out = output(&w);
        assert_eq!(out, reference(IV, m, 0, 64, 11));
        let h: Vec<u8> = out[..8].iter().flat_map(|x| x.to_le_bytes()).collect();
        assert_eq!(&h[..], blake3::hash(&bytes).as_bytes());
        let tr = triple();
        assert!(tr.holds(&w));
        assert!(tr.holds(&[0; 256]), "the zero block satisfies the triple");
        let used = tr.rows.iter().filter(|r| r.iter().any(|f| !f.is_empty())).count();
        assert_eq!(used, 240);
        // every word matters: flipping one bit of any word breaks the triple
        for i in 0..256 {
            for bit in [0, 13, 31, 32, 63] {
                let mut x = w;
                x[i] ^= 1 << bit;
                assert!(!tr.holds(&x), "word {i} bit {bit} is free");
            }
        }
        // a keyed compression with a random message and counter
        let cv: [u32; 8] = std::array::from_fn(|i| 0x0101_0101u32.wrapping_mul(i as u32 + 7));
        let m2: [u32; 16] = std::array::from_fn(|i| 0x9e37_79b9u32.wrapping_mul(i as u32 + 1));
        let w2 = fill(cv, m2, 0x1234_5678_9abc, 64, 16 | 1);
        assert_eq!(output(&w2), reference(cv, m2, 0x1234_5678_9abc, 64, 17));
        assert!(tr.holds(&w2));
        let width = tr.rows.iter().flatten().map(Vec::len).max().unwrap();
        println!("rows 240, widest form {width} ops");
        // a swapped node: the message is (right half, left half)
        let pre: [u64; 8] = std::array::from_fn(|k| 0x0123_4567_89ab_cdefu64.rotate_left(7 * k as u32));
        let w3 = fill_swapped(pre, true, IV, 0, 64, 11);
        let sw: [u32; 16] = std::array::from_fn(|i| (pre[(i / 2 + 4) % 8] >> (32 * (i % 2))) as u32);
        assert_eq!(output(&w3), reference(IV, sw, 0, 64, 11));
        assert!(tr.holds(&w3));
        let mut bad = w3;
        bad[LF] ^= 1 << 63;
        assert!(!tr.holds(&bad), "the swap bit is bound to the message");
    }
}
