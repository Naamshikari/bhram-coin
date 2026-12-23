//! Ways to damage bytes that were good. All of them come from how the
//! formats are built: tags, little-endian numbers, u32 length prefixes,
//! lists, hashes at the end, and text.
use crate::Rng;

/// Where to strike: half the time near the start, where tags and lengths
/// are, sometimes near the end, else anywhere.
fn place(r: &mut Rng, len: usize) -> usize {
    match r.below(8) {
        0..=3 => r.below(len.min(96)),
        4 => len.saturating_sub(1 + r.below(64)),
        _ => r.below(len),
    }
}
fn put(b: &mut [u8], at: usize, bytes: &[u8]) {
    for (to, from) in b.iter_mut().skip(at).zip(bytes) {
        *to = *from;
    }
}
fn slice(r: &mut Rng, b: &[u8], most: usize) -> std::ops::Range<usize> {
    let from = place(r, b.len());
    let n = 1 + r.below(most);
    from..(from + n).min(b.len())
}

/// Places where a little-endian u32 could be a length: it is no more than
/// what follows it.
fn lengths(b: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, w) in b.windows(4).enumerate().take(4096) {
        let n = u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize;
        if n > 0 && n <= b.len() - i - 4 {
            out.push(i);
        }
    }
    out
}

const NASTY: &[&str] = &[
    "-1", "0", "00", "+1", " 1", "1 ", "0x10", "1e999", "NaN", "0.0000001", "1.", ".5",
    "18446744073709551615", "18446744073709551616", "369000000.000001", "٣", "１",
    "%", "%0", "%00", "%zz", "%F0%9F%98%80", "&amount=1", "?", "#", "\0", "\n", "\r\n", "\t",
    "\u{202e}", "\u{feff}", "é", "e\u{301}", "ß", "İ", "😀", "\\u0000", "\\ud800", "\"", "\\",
    "{", "}", "[", "]", ",", ":", "null", "true", "/", "../", "//", "/*", ";",
];

fn once(r: &mut Rng, b: &mut Vec<u8>, other: &[u8]) {
    if b.is_empty() {
        let n = r.below(40);
        *b = r.bytes(n);
        return;
    }
    let i = place(r, b.len());
    match r.below(20) {
        0 | 1 => b[i] ^= 1 << r.below(8),
        2 => b[i] = *r.pick(&[0, 1, 2, 3, 0x7f, 0x80, 0xfe, 0xff]),
        3 => b[i] = r.next() as u8,
        4 => b.truncate(i),
        5 => b.insert(i, r.next() as u8),
        6 => {
            let n = 1 + r.below(12);
            let tail = r.bytes(n);
            b.extend(tail);
        }
        // Lengths and counts that promise what is not there.
        7 => put(b, i, &u32::MAX.to_le_bytes()),
        8 => {
            let n = r.number() as u32;
            put(b, i, &n.to_le_bytes());
        }
        9 => {
            let n = r.number();
            put(b, i, &n.to_le_bytes());
        }
        10 | 11 => {
            let all = lengths(b);
            if !all.is_empty() {
                let at = *r.pick(&all);
                let old = u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
                let new = match r.below(4) {
                    0 => old.wrapping_add(1),
                    1 => old.wrapping_sub(1),
                    2 => 0,
                    _ => old.wrapping_mul(2),
                };
                put(b, at, &new.to_le_bytes());
            }
        }
        // The same piece twice in a row, in the wrong place, missing.
        12 => {
            let part = b[slice(r, b, 200)].to_vec();
            b.splice(i..i, part);
        }
        13 => drop(b.drain(slice(r, b, 200))),
        14 => {
            let part = b[slice(r, b, 64)].to_vec();
            put(b, i, &part);
        }
        15 if !other.is_empty() => {
            // The start of one message and the end of another.
            let cut = r.below(other.len());
            b.truncate(i);
            b.extend_from_slice(&other[cut..]);
        }
        16 => {
            let part = b[slice(r, b, 40)].to_vec();
            let times = 1 << r.below(10);
            let long = part.repeat(times);
            b.splice(i..i, long);
        }
        17 | 18 => {
            let word = r.pick(NASTY).as_bytes().to_vec();
            if r.one_in(2) {
                b.splice(i..i, word);
            } else {
                put(b, i, &word);
            }
        }
        _ => {
            let range = slice(r, b, 40);
            let with = *r.pick(&[0u8, 0xff]);
            b[range].fill(with);
        }
    }
}

/// One to eight damages, mostly few: too many and only the first check of
/// a reader is ever reached.
pub fn mangle(r: &mut Rng, good: &[u8], other: &[u8]) -> Vec<u8> {
    let mut b = good.to_vec();
    let times = [1, 1, 1, 2, 2, 3, 5, 8][r.below(8)];
    for _ in 0..times {
        once(r, &mut b, other);
    }
    b
}

/// Not made from anything good.
pub fn junk(r: &mut Rng) -> Vec<u8> {
    let n = [0, 1, 4, 33, 300, 5_000][r.below(6)];
    match r.below(6) {
        0 => vec![0; n],
        1 => vec![0xff; n],
        2 => {
            // Nested deeper than any stack would like.
            let open = *r.pick(&["[", "{\"a\":", "(", "((1+", "!", "-", "<", "if x {", "/*"]);
            open.repeat(1 + n * 4).into_bytes()
        }
        3 => (0..n / 4)
            .flat_map(|_| (r.number() as u32).to_le_bytes())
            .collect(),
        4 => (0..n).map(|_| 0x20 + (r.next() % 0x5f) as u8).collect(),
        _ => r.bytes(n),
    }
}
