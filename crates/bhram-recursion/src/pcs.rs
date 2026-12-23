//! The shape of the table's proof (levels of row folds, Ligero and Ligerito style, unique decoding), its
//! error, and the prover's commitments. See docs/RECURSION-SPEC.md, section 4.
//!
//! The vector T (2^m words of K) is laid out as a table: row i holds T[i 2^m0 + j], j < 2^m0. Each row is
//! encoded on the points omega(0), omega(1), ..., and the columns are committed. Sum rounds fold the rows
//! into one row f; spot checks at random points become linear claims about f, which is cut into rows and
//! committed again, until the last row is short enough to send in the clear.
use crate::basis::fft;
use crate::fast::{par, pieces};
use crate::field::{F, K};
use crate::transcript::hash_words;

/// The challenge field has 2^192 elements.
const LOG_Q: f64 = 192.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// Row folds at this level: the table has 2^kappa rows.
    pub kappa: u32,
    /// The code lives on `queries` strata of 2^strata consecutive points, one query in each.
    pub strata: u32,
    pub queries: usize,
    pub grind: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The committed vector has 2^log_len words.
    pub log_len: u32,
    pub levels: Vec<Level>,
}

impl Level {
    /// Number of points of the code.
    pub fn points(&self) -> u64 {
        (self.queries as u64) << self.strata
    }
    /// Depth of the Merkle tree: leaves at the points, padded to a power of two with zero digests.
    pub fn depth(&self) -> u32 {
        self.points().next_power_of_two().trailing_zeros()
    }
}

impl Shape {
    /// Variables left after the folds of level l: rows of level l have 2^left(l) entries.
    pub fn left(&self, l: usize) -> u32 {
        self.log_len - self.levels[..=l].iter().map(|v| v.kappa).sum::<u32>()
    }
    /// Words in a column of level l.
    pub fn width(&self, l: usize) -> usize {
        (if l == 0 { 1 } else { 3 }) << self.levels[l].kappa
    }
    pub fn valid(&self) -> bool {
        !self.levels.is_empty()
            && self.levels.iter().all(|v| (1..=7).contains(&v.kappa) && (1..=1024).contains(&v.queries) && v.grind < 64 && v.strata < 40)
            && self.levels.iter().map(|v| v.kappa).sum::<u32>() <= self.log_len
            // rate at most 1/2, and at most 2^40 points
            && (0..self.levels.len()).all(|l| {
                let v = &self.levels[l];
                v.points() >= 2u64 << self.left(l) && v.depth() <= 40
            })
            // a column with its salt fits one chunk of BLAKE3 (128 words), and never has 4 words
            && (0..self.levels.len()).all(|l| {
                let w = self.width(l);
                w + 4 <= 128 && w != 4
            })
    }
    /// log2 of the error of every round, by unique decoding (docs/RECURSION-SPEC.md, section 6).
    pub fn rounds(&self) -> Vec<(String, f64)> {
        let mut out = vec![];
        for (l, v) in self.levels.iter().enumerate() {
            let m = self.left(l);
            let n = v.points() as f64;
            let k = 2f64.powi(m as i32);
            let a = ((n + k) / 2.0).ceil();
            for i in 0..v.kappa {
                // E = s n bad challenges (BCIKS20 Theorem 4.1, times the s rows), and 2 for the sum round
                let s = 2f64.powi((v.kappa - 1 - i) as i32);
                out.push((format!("level {l} fold {i}"), (s * n + 2.0).log2() - LOG_Q));
            }
            let hit = v.queries as f64 * ((a - 1.0) / n).log2();
            let merge = ((v.queries + 1) as f64).log2() - LOG_Q;
            let m2 = hit.max(merge);
            let sum = m2 + (1.0 + 2f64.powf(hit.min(merge) - m2)).log2();
            out.push((format!("level {l} test"), sum - v.grind as f64));
        }
        for i in 0..self.left(self.levels.len() - 1) {
            out.push((format!("last sum round {i}"), 1.0 - LOG_Q));
        }
        out
    }
    /// Bits of the weakest round.
    pub fn bits(&self) -> f64 {
        -self.rounds().iter().map(|r| r.1).fold(f64::MIN, f64::max)
    }
}


/// A level's table, encoded and committed.
pub struct Committed {
    /// Row r of the encoded table is `code[r * points ..]`.
    code: Vec<K>,
    points: usize,
    seed: [u64; 4],
    level: u64,
    /// Leaves first; those beyond the code's points are zero.
    tree: Vec<Vec<[u64; 4]>>,
}

impl Committed {
    /// `rows`: rows of 2^left words one after the other. `seed` makes the salts and must be secret.
    pub fn new(rows: &[K], width: usize, v: &Level, seed: &[u64; 4], level: usize) -> Committed {
        let (len, points) = (rows.len() / width, v.points() as usize);
        let mut code = vec![K::ZERO; width * points];
        let work: Vec<(usize, &mut [K])> = code.chunks_mut(len).enumerate().collect();
        // points is a multiple of len only if the strata are; the last piece of a row may be shorter
        if points % len == 0 {
            let per = points / len;
            par(work, |(i, c)| {
                c.copy_from_slice(&rows[i / per * len..][..len]);
                fft(c, ((i % per) * len) as u64);
            });
        } else {
            drop(work);
            par(code.chunks_mut(points).enumerate().collect(), |(r, c): (usize, &mut [K])| {
                for (b, part) in c.chunks_mut(len).enumerate() {
                    let mut x = rows[r * len..][..len].to_vec();
                    fft(&mut x, (b * len) as u64);
                    part.copy_from_slice(&x[..part.len()]);
                }
            });
        }
        let mut me = Committed { code, points, seed: *seed, level: level as u64, tree: vec![] };
        let leaves: Vec<Vec<[u64; 4]>> = par(pieces(points, 1 << 10), |r| {
            let mut m = vec![[0u64; 128]; r.len()];
            for row in 0..width {
                for (m, k) in m.iter_mut().zip(&me.code[row * points..][r.clone()]) {
                    m[4 + row] = k.0;
                }
            }
            r.zip(m).map(|(x, mut m)| {
                m[..4].copy_from_slice(&me.salt(x));
                hash_words(&m[..4 + width])
            }).collect()
        });
        let mut leaves = leaves.concat();
        leaves.resize(1 << v.depth(), [0; 4]);
        let mut tree = vec![leaves];
        while tree[tree.len() - 1].len() > 1 {
            let last = &tree[tree.len() - 1];
            let up = par(pieces(last.len() / 2, 1 << 12), |r| r.map(|i| node(&last[2 * i], &last[2 * i + 1])).collect::<Vec<_>>());
            tree.push(up.concat());
        }
        me.tree = tree;
        me
    }
    fn salt(&self, x: usize) -> [u64; 4] {
        let s = &self.seed;
        hash_words(&[u64::from_le_bytes(*b"bhr-salt"), s[0], s[1], s[2], s[3], self.level, x as u64])
    }
    pub fn root(&self) -> [u64; 4] {
        self.tree[self.tree.len() - 1][0]
    }
    pub fn column(&self, x: usize) -> Vec<K> {
        self.code.chunks(self.points).map(|r| r[x]).collect()
    }
    /// What the verifier reads for one query in each stratum: salt, column and path inside the stratum for
    /// each, then the siblings the tree over the strata lacks.
    pub fn open(&self, v: &Level, at: &[usize], out: &mut Vec<u64>) {
        for &x in at {
            out.extend(self.salt(x));
            out.extend(self.column(x).iter().map(|k| k.0));
            for l in 0..v.strata as usize {
                out.extend(self.tree[l][x >> l ^ 1]);
            }
        }
        let mut n = at.len();
        for l in v.strata as usize..self.tree.len() - 1 {
            if n % 2 == 1 {
                out.extend(self.tree[l][n]);
            }
            n = n.div_ceil(2);
        }
    }
}

pub fn node(l: &[u64; 4], r: &[u64; 4]) -> [u64; 4] {
    hash_words(&[l[0], l[1], l[2], l[3], r[0], r[1], r[2], r[3]])
}

/// A vector over F as rows over K: component e of row i is K row 3 i + e.
pub fn f_rows(f: &[F], kappa: u32) -> Vec<K> {
    f.chunks(f.len() >> kappa).flat_map(|r| (0..3).flat_map(move |e| r.iter().map(move |x| x.0[e]))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_are_counted() {
        let v = |kappa, strata| Level { kappa, strata, queries: 128, grind: 22 };
        let s = Shape { log_len: 22, levels: vec![v(6, 12), v(4, 8), v(3, 5)] };
        assert!(s.valid());
        assert!(s.bits() > 128.0, "{}", s.bits());
        println!("{:.2} bits", s.bits());
    }
}
