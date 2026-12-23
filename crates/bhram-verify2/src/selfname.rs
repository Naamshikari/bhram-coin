//! The arming proof of the self-naming note, from docs/SELFNAME-SPEC.md
//! alone. Same proof system as the pool's; another table (8192 x 377,
//! 966 constraints), rate 1/16, 44 queries, four folds (8, 8, 8, 4).

use crate::air::{compression, key_words, short_at, Lagrange, Ring, Short};
use crate::field::{g, E, F};
use crate::hashes::selfname_key;
use crate::proof::Dims;
use crate::trace::Log;
use crate::{check, limbs, Reason};

pub const CONSTRAINTS: usize = 966;
pub const WIDTH: usize = 377;
pub const ROWS: usize = 8192;
pub const PUBLICS: usize = 66;
pub const MAX_PROOF_BYTES: usize = 225_280;
/// Pairs (x[i][0], x[i][1]).
pub const PAIRS: usize = 77;

pub const DIMS: Dims = Dims {
    start: "selfname-arm-proof-v1",
    max_bytes: MAX_PROOF_BYTES,
    n: 13,
    cols: WIDTH,
    log_blowup: 4,
    folds: &[3, 3, 3, 2],
    final_len: 8,
    queries: 44,
    query_work: 20,
    batch_work: 16,
    fold_work: 12,
    seeds: [SEED_STARK, SEED_PCS, SEED_FRI],
};

/// Section 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelfnameStatement {
    pub r: [u8; 32],
    pub bond_root: [u8; 32],
    pub tag: [u8; 32],
    pub epoch: u32,
    pub context: [u8; 32],
}

/// Section 3.
pub fn public_values(st: &SelfnameStatement) -> [F; PUBLICS] {
    let mut v = Vec::with_capacity(PUBLICS);
    limbs(&st.r, &mut v);
    limbs(&st.bond_root, &mut v);
    limbs(&st.tag, &mut v);
    v.push(F::new((st.epoch & 0xFFFF) as u64));
    v.push(F::new((st.epoch >> 16) as u64));
    limbs(&st.context, &mut v);
    let mut out = [F::ZERO; PUBLICS];
    for (o, x) in out.iter_mut().zip(v) {
        *o = x;
    }
    out
}

/// `tagged("selfname context", genesis hash, record)`, section 1.
pub fn context(genesis: &[u8; 32], record: &[u8]) -> [u8; 32] {
    crate::hashes::tagged(b"selfname context", &[genesis, record])
}

/// ACCEPT or the first failing rule, in the order of section 7.
pub fn verify_selfname(st: &SelfnameStatement, proof: &[u8]) -> Result<(), Reason> {
    if proof.len() > MAX_PROOF_BYTES {
        return Err(Reason::Size);
    }
    let pubv = public_values(st);
    check(&DIMS, &pubv, proof, &mut Log::off(), &|p, zeta| {
        let cur: &[E; WIDTH] = p.trace_zeta.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let next: &[E; WIDTH] = p.trace_next.as_slice().try_into().map_err(|_| Reason::Shape)?;
        let (short, sel) = sel_at(zeta).ok_or(Reason::BadChallenge)?;
        Ok(constraints(cur, next, &pubv, &short, &sel))
    })
}

// ---- 4.3 selectors ----

const fn row(s: usize, r: usize) -> usize {
    32 * s + r
}

/// The selectors of period 8192, in the order of 4.3.
pub struct Sel<T> {
    pub k_leaf: T,
    pub k_chain: T,
    pub k_bond: T,
    pub k_node: T,
    pub k_tag: T,
    pub leaf_r1: T,
    pub leaf_i: T,
    pub leaf_b: T,
    pub leaf0_end: T,
    pub leaf1_end: T,
    pub keep_hold: T,
    pub chain_end: T,
    pub last_chain: T,
    pub keep_nk: T,
    pub keep_s: T,
    pub first: T,
    pub bond_r1: T,
    pub bond_end: T,
    pub node_end: T,
    pub tree_end: T,
    pub tag_r1: T,
    pub tag_end: T,
}

const BOND: usize = 231;
const NODE: usize = 232;
const LEVELS: usize = 20;
const TAG: usize = 252;

/// Each selector as its (row, value) list; KEEP_NK and KEEP_S as the rows
/// where they are 0. Used at zeta and, in tests, on single rows.
pub fn table() -> Sel<Vec<(usize, u64)>> {
    let at = |rows: Vec<usize>| -> Vec<(usize, u64)> { rows.into_iter().map(|r| (r, 1)).collect() };
    let pairs = |f: &dyn Fn(usize) -> Vec<usize>| at((0..PAIRS).flat_map(f).collect());
    let mut k_leaf: Vec<usize> = (0..PAIRS).flat_map(|i| [row(3 * i, 2), row(3 * i + 1, 2)]).collect();
    k_leaf.extend([row(253, 2), row(254, 2), row(255, 2)]);
    Sel {
        k_leaf: at(k_leaf),
        k_chain: pairs(&|i| vec![row(3 * i + 2, 2)]),
        k_bond: at(vec![row(BOND, 2)]),
        k_node: at((0..LEVELS).map(|l| row(NODE + l, 2)).collect()),
        k_tag: at(vec![row(TAG, 2)]),
        leaf_r1: pairs(&|i| vec![row(3 * i, 1), row(3 * i + 1, 1)]),
        leaf_i: (0..PAIRS)
            .flat_map(|i| [(row(3 * i, 1), i as u64), (row(3 * i + 1, 1), i as u64)])
            .collect(),
        leaf_b: pairs(&|i| vec![row(3 * i + 1, 1)]),
        leaf0_end: pairs(&|i| vec![row(3 * i, 31)]),
        leaf1_end: pairs(&|i| vec![row(3 * i + 1, 31)]),
        keep_hold: pairs(&|i| (0..31).map(|r| row(3 * i + 1, r)).collect()),
        chain_end: pairs(&|i| vec![row(3 * i + 2, 31)]),
        last_chain: at(vec![row(230, 31)]),
        // Complements: listed are the rows where they are 0.
        keep_nk: {
            let mut v: Vec<usize> = (0..PAIRS).map(|i| row(3 * i + 2, 31)).collect();
            v.push(ROWS - 1);
            at(v)
        },
        keep_s: at(vec![ROWS - 1]),
        first: at(vec![0]),
        bond_r1: at(vec![row(BOND, 1)]),
        bond_end: at(vec![row(BOND, 31)]),
        node_end: at((0..LEVELS - 1).map(|l| row(NODE + l, 31)).collect()),
        tree_end: at(vec![row(NODE + LEVELS - 1, 31)]),
        tag_r1: at(vec![row(TAG, 1)]),
        tag_end: at(vec![row(TAG, 31)]),
    }
}

fn map_sel<A, B>(s: &Sel<A>, mut f: impl FnMut(&A) -> B, mut not: impl FnMut(&A) -> B) -> Sel<B> {
    Sel {
        k_leaf: f(&s.k_leaf),
        k_chain: f(&s.k_chain),
        k_bond: f(&s.k_bond),
        k_node: f(&s.k_node),
        k_tag: f(&s.k_tag),
        leaf_r1: f(&s.leaf_r1),
        leaf_i: f(&s.leaf_i),
        leaf_b: f(&s.leaf_b),
        leaf0_end: f(&s.leaf0_end),
        leaf1_end: f(&s.leaf1_end),
        keep_hold: f(&s.keep_hold),
        chain_end: f(&s.chain_end),
        last_chain: f(&s.last_chain),
        keep_nk: not(&s.keep_nk),
        keep_s: not(&s.keep_s),
        first: f(&s.first),
        bond_r1: f(&s.bond_r1),
        bond_end: f(&s.bond_end),
        node_end: f(&s.node_end),
        tree_end: f(&s.tree_end),
        tag_r1: f(&s.tag_r1),
        tag_end: f(&s.tag_end),
    }
}

fn short_of(v: [E; 10]) -> Short<E> {
    let [r0, r1, r2, h0, h1, h2, h3, keep_m, fin, _] = v;
    Short { r0, r1, r2, h: [h0, h1, h2, h3], keep_m, fin }
}

/// All selectors at zeta. None if zeta^8192 = 1.
pub fn sel_at(zeta: E) -> Option<(Short<E>, Sel<E>)> {
    let basis = Lagrange::new(zeta, ROWS, g(13));
    let t = table();
    let mut ok = true;
    let sel = {
        let mut sum = |list: &Vec<(usize, u64)>, start: E, sign: bool| -> E {
            let mut acc = start;
            for (r, v) in list {
                match basis.at(*r) {
                    Some(l) if sign => acc = acc.sub(l),
                    Some(l) => acc = acc.add(l.mul_f(F::new(*v))),
                    None => ok = false,
                }
            }
            acc
        };
        let ones = map_sel(&t, |l| sum(l, E::ZERO, false), |_| E::ZERO);
        // The complements: 1 minus the rows where they are 0.
        let keep_nk = sum(&t.keep_nk, E::ONE, true);
        let keep_s = sum(&t.keep_s, E::ONE, true);
        Sel { keep_nk, keep_s, ..ones }
    };
    if !ok {
        return None;
    }
    Some((short_of(short_at(zeta, ROWS)?), sel))
}

/// The selectors at one row of the table, for tests on a trace.
pub fn sel_at_row(t: &Sel<Vec<(usize, u64)>>, rw: usize) -> (Short<F>, Sel<F>) {
    let v = |list: &Vec<(usize, u64)>| {
        list.iter().filter(|(r, _)| *r == rw).fold(F::ZERO, |a, (_, x)| a.add(F::new(*x)))
    };
    let not = |list: &Vec<(usize, u64)>| if list.iter().any(|(r, _)| *r == rw) { F::ZERO } else { F::ONE };
    let s = crate::air::short_rows(rw % 32);
    let short = Short { r0: s[0], r1: s[1], r2: s[2], h: [s[3], s[4], s[5], s[6]], keep_m: s[7], fin: s[8] };
    (short, map_sel(t, v, not))
}

// ---- 4.4 constraints ----

const DIR: usize = 328;
const NK: usize = 312;
const S: usize = 329;
const HOLD: usize = 345;
const XC: usize = 361;
const DIG: usize = 256;
const MSG: usize = 280;

/// The 966 constraints in order, at one point.
pub fn constraints<T: Ring>(
    cur: &[T; WIDTH],
    next: &[T; WIDTH],
    pubv: &[F; PUBLICS],
    short: &Short<T>,
    s: &Sel<T>,
) -> Vec<T> {
    let c = |x: u64| T::c(F::new(x));
    let one = c(1);
    let p = |i: usize| T::c(pubv[i]);
    let mut out = Vec::with_capacity(CONSTRAINTS);

    // A to E. A.2: dir, then the 16 xc.
    let mut flags = vec![DIR];
    flags.extend(XC..XC + 16);
    let keys = [
        (s.k_leaf, key_words(&selfname_key("leaf"))),
        (s.k_bond, key_words(&selfname_key("bond"))),
        (s.k_node, key_words(&selfname_key("node"))),
        (s.k_tag, key_words(&selfname_key("tag"))),
    ];
    compression(cur, next, short, &flags, &keys, Some(s.k_chain), &mut out);

    // F. Links.
    let aft = crate::air::after();
    let was = |y: usize| cur[MSG + 2 * aft[y / 2] + y % 2];
    let m = |y: usize| cur[MSG + y];
    let mn = |y: usize| next[MSG + y];
    let chain = key_words(&selfname_key("chain"));
    let dirn = next[DIR];
    for x in 0..16 {
        let dig = cur[DIG + x];
        let side = one.sub(dirn).mul(mn(x).sub(dig)).add(dirn.mul(mn(16 + x).sub(dig)));
        let k = (chain[x / 2] >> (16 * (x % 2))) & 0xFFFF;
        out.push(s.keep_s.mul(next[S + x].sub(cur[S + x])));
        out.push(s.first.mul(cur[NK + x].sub(c(k as u64))));
        out.push(s.keep_nk.mul(next[NK + x].sub(cur[NK + x])));
        out.push(s.chain_end.mul(next[NK + x].sub(dig)));
        out.push(s.last_chain.mul(dig.sub(p(x))));
        out.push(s.leaf0_end.mul(mn(x).add(c(1 << 16).mul(next[XC + x])).sub(was(x)).sub(cur[S + x])));
        out.push(s.leaf0_end.mul(next[HOLD + x].sub(dig)));
        out.push(s.keep_hold.mul(next[HOLD + x].sub(cur[HOLD + x])));
        out.push(s.leaf1_end.mul(mn(x).sub(cur[HOLD + x])));
        out.push(s.leaf1_end.mul(mn(16 + x).sub(dig)));
        out.push(s.bond_r1.mul(m(x).sub(cur[S + x])));
        out.push(s.bond_r1.mul(m(16 + x)));
        out.push(s.tag_r1.mul(m(x).sub(cur[S + x])));
        out.push(s.bond_end.mul(side));
        out.push(s.node_end.mul(side));
        out.push(s.tree_end.mul(dig.sub(p(16 + x))));
        out.push(s.tag_end.mul(dig.sub(p(32 + x))));
    }

    // G. Rest of the messages.
    out.push(s.leaf_r1.mul(m(16).sub(s.leaf_i)));
    out.push(s.leaf_r1.mul(m(18).sub(s.leaf_b)));
    out.push(s.leaf_r1.mul(m(17)));
    for y in 19..32 {
        out.push(s.leaf_r1.mul(m(y)));
    }
    for h in 0..2 {
        out.push(s.tag_r1.mul(m(16 + h).sub(p(48 + h))));
    }
    for i in 1..32 {
        out.push(s.tag_r1.mul(cur[32 + i]));
    }
    for y in 20..32 {
        out.push(s.tag_r1.mul(m(y)));
    }
    out
}

// ---- Seeds of section 6 ----

const SEED_STARK: &str = concat!(
    "0170332d756e692d737461726b0000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000c8d1f5330199d5ccd422efc00477e88ba342a6ecf7d88c4145c1834759c66f68e",
    "0000006000000008000000000000000e00000008000000000000000d0000000800000000000001790000000800000000",
    "0000000000000008000000000000001f0000000800000000000000080000000800000000000000010000000800000000",
    "0000000080"
);
const SEED_PCS: &str = concat!(
    "0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000aff91a5babc0fe5d5b140f073e0b4dc2f97b51d8b3617ccef1d1ffb1280bcfeef",
    "000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000",
    "000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000",
    "000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000",
    "0000000100000008000000000000000100000008000000000000000180"
);
const SEED_FRI: &str = concat!(
    "0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000680581a87dd7f3176992fa5aa83f015e8e63e9af90b8c37dd2b24d8914982d4b0",
    "000000480000000800000000000000040000000800000000000000030000000800000000000000030000000800000000",
    "0000000300000008000000000000000300000008000000000000000280"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_is_966() {
        let t = table();
        let (short, sel) = sel_at_row(&t, 5);
        let z = [F::ZERO; WIDTH];
        assert_eq!(constraints(&z, &z, &[F::ZERO; PUBLICS], &short, &sel).len(), CONSTRAINTS);
    }

    #[test]
    fn seeds_have_the_stated_lengths() {
        let len = |s: &str| crate::transcript::unhex(s).map(|b| b.len());
        assert_eq!(len(SEED_STARK), Some(197));
        assert_eq!(len(SEED_PCS), Some(269));
        assert_eq!(len(SEED_FRI), Some(173));
    }
}
