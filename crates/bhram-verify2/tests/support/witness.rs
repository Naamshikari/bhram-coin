//! A trace of 2048 x 333 for a witness, built from sections 1 and 4 only,
//! to evaluate the constraints row by row (no proof is made). Used by the
//! row tests and by the `explore` example.
#![allow(dead_code)]

use bhram_verify2::air::{self, PERM, PUBLICS, ROWS, TAIL, TAKES, WIDTH};
use bhram_verify2::field::F;
use bhram_verify2::{hashes, public_values, Statement};

pub type Trace = Vec<[F; WIDTH]>;

#[derive(Clone)]
pub struct Input {
    pub ask: [u8; 32],
    pub nk: [u8; 32],
    pub value: u64,
    pub blind: [u8; 24],
    pub pos: u32,
    pub real: bool,
}

#[derive(Clone)]
pub struct Output {
    pub owner: [u8; 32],
    pub value: u64,
    pub blind: [u8; 24],
}

#[derive(Clone)]
pub struct Witness {
    pub inputs: [Input; 2],
    pub outputs: [Output; 2],
    pub tree: u32,
    pub value_in: u64,
    pub value_out: u64,
    pub context: [u8; 32],
}

const IV8: [u32; 8] = [
    0x6A09_E667, 0xBB67_AE85, 0x3C6E_F372, 0xA54F_F53A, 0x510E_527F, 0x9B05_688C, 0x1F83_D9AB, 0x5BE0_CD19,
];

fn words(b: &[u8]) -> Vec<u32> {
    b.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn fl(x: u64) -> F {
    F::new(x)
}

fn put_bits(row: &mut [F; WIDTH], base: usize, w: u32) {
    for i in 0..32 {
        row[base + i] = fl(((w >> i) & 1) as u64);
    }
}

fn put_limbs(row: &mut [F; WIDTH], base: usize, w: u32) {
    row[base] = fl((w & 0xFFFF) as u64);
    row[base + 1] = fl((w >> 16) as u64);
}

/// Lane l's four state indices in the column or the diagonal layout.
fn lane(l: usize, diag: bool) -> [usize; 4] {
    if diag {
        [l, 4 + (l + 1) % 4, 8 + (l + 2) % 4, 12 + (l + 3) % 4]
    } else {
        [l, 4 + l, 8 + l, 12 + l]
    }
}

fn put_state(row: &mut [F; WIDTH], v: &[u32; 16], diag: bool) {
    for l in 0..4 {
        let [ia, ib, ic, id] = lane(l, diag);
        put_limbs(row, 256 + 2 * l, v[ia]);
        put_bits(row, 32 * l, v[ib]);
        put_limbs(row, 264 + 2 * l, v[ic]);
        put_bits(row, 128 + 32 * l, v[id]);
    }
}

fn put_msg(row: &mut [F; WIDTH], m: &[u32; 16]) {
    for (w, x) in m.iter().enumerate() {
        put_limbs(row, 280 + 2 * w, *x);
    }
}

/// Fills one slot with the compression of the 64-byte `msg` under `key`;
/// returns the 32-byte digest.
pub fn fill_slot(t: &mut Trace, s: usize, key: &[u8; 32], msg: &[u8; 64]) -> [u8; 32] {
    let base = 32 * s;
    let kw = words(key);
    let mw = words(msg);
    let mut m: [u32; 16] = core::array::from_fn(|i| mw[i]);
    // Rows 0, 1: message bits; m columns hold the original message.
    for w in 0..8 {
        put_bits(&mut t[base], 32 * w, m[w]);
        put_bits(&mut t[base + 1], 32 * w, m[8 + w]);
    }
    put_msg(&mut t[base], &m);
    put_msg(&mut t[base + 1], &m);
    // Row 2: starting state, diagonal layout.
    let mut v = [0u32; 16];
    v[..8].copy_from_slice(&kw);
    v[8..12].copy_from_slice(&IV8[..4]);
    v[12..16].copy_from_slice(&TAIL);
    put_state(&mut t[base + 2], &v, true);
    put_msg(&mut t[base + 2], &m);
    for hr in 0..28 {
        let j = hr % 4;
        let diag = j >= 2;
        let (r1, r2) = if j % 2 == 0 { (16, 12) } else { (8, 7) };
        let row = base + 3 + hr;
        for l in 0..4 {
            let [ia, ib, ic, id] = lane(l, diag);
            let mm = m[TAKES[j][l]];
            let lo = (v[ia] & 0xFFFF) + (v[ib] & 0xFFFF) + (mm & 0xFFFF);
            let k0 = lo >> 16;
            let hi = (v[ia] >> 16) + (v[ib] >> 16) + (mm >> 16) + k0;
            let k1 = hi >> 16;
            t[row][272 + 2 * l] = fl(k0 as u64);
            t[row][273 + 2 * l] = fl(k1 as u64);
            v[ia] = v[ia].wrapping_add(v[ib]).wrapping_add(mm);
            v[id] = (v[id] ^ v[ia]).rotate_right(r1);
            v[ic] = v[ic].wrapping_add(v[id]);
            v[ib] = (v[ib] ^ v[ic]).rotate_right(r2);
        }
        if j == 3 {
            m = core::array::from_fn(|i| m[PERM[i]]);
        }
        put_state(&mut t[row], &v, diag);
        put_msg(&mut t[row], &m);
    }
    // Row 31: digest.
    let out: [u32; 8] = core::array::from_fn(|i| v[i] ^ v[i + 8]);
    let r31 = base + 31;
    for j in 0..4 {
        put_limbs(&mut t[r31], 256 + 2 * j, out[j]);
        put_limbs(&mut t[r31], 264 + 2 * j, out[4 + j]);
        put_bits(&mut t[r31], 128 + 32 * j, out[j]);
        put_bits(&mut t[r31], 32 * j, v[j]);
    }
    put_msg(&mut t[r31], &m);
    let mut d = [0u8; 32];
    for (i, w) in out.iter().enumerate() {
        d[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    d
}

fn cat(a: &[u8], b: &[u8]) -> [u8; 64] {
    let mut m = [0u8; 64];
    m[..a.len()].copy_from_slice(a);
    m[a.len()..a.len() + b.len()].copy_from_slice(b);
    m
}

/// Root and the 28 siblings of each position, of a tree holding only the
/// given leaves (others 32 zero bytes).
pub fn tree(leaves: &[(u32, [u8; 32])]) -> ([u8; 32], Vec<Vec<[u8; 32]>>) {
    let mut empty = vec![[0u8; 32]];
    for l in 0..28 {
        let e = empty[l];
        empty.push(hashes::parent(&e, &e));
    }
    fn node(level: usize, idx: u64, leaves: &[(u32, [u8; 32])], empty: &[[u8; 32]]) -> [u8; 32] {
        let lo = idx << level;
        let hi = lo + (1u64 << level);
        let inside: Vec<_> = leaves.iter().filter(|(p, _)| (*p as u64) >= lo && (*p as u64) < hi).collect();
        if inside.is_empty() {
            return empty[level];
        }
        if level == 0 {
            return inside[0].1;
        }
        hashes::parent(&node(level - 1, 2 * idx, leaves, empty), &node(level - 1, 2 * idx + 1, leaves, empty))
    }
    let root = node(28, 0, leaves, &empty);
    let paths = leaves
        .iter()
        .map(|(p, _)| (0..28).map(|l| node(l, ((*p as u64) >> l) ^ 1, leaves, &empty)).collect())
        .collect();
    (root, paths)
}

pub struct Built {
    pub trace: Trace,
    pub statement: Statement,
    pub pubv: [F; PUBLICS],
}

/// The honest trace. `root_override` replaces the computed root in the
/// statement (for dummies, or to try a false one).
pub fn build(w: &Witness) -> Built {
    let mut t: Trace = vec![[F::ZERO; WIDTH]; ROWS];
    let ko = hashes::key("owner");
    let kn = hashes::key("note");
    let kd = hashes::key("node");
    let mut cms = [[0u8; 32]; 2];
    for (i, inp) in w.inputs.iter().enumerate() {
        let owner = hashes::owner(&inp.ask, &inp.nk);
        let mut vb = [0u8; 32];
        vb[..8].copy_from_slice(&inp.value.to_le_bytes());
        vb[8..].copy_from_slice(&inp.blind);
        cms[i] = hashes::note(&owner, inp.value, &inp.blind);
        let _ = vb;
    }
    // Both real notes in one tree.
    let real_leaves: Vec<(u32, [u8; 32])> =
        w.inputs.iter().zip(cms.iter()).filter(|(i, _)| i.real).map(|(i, c)| (i.pos, *c)).collect();
    let (root, _) = tree(&real_leaves);
    let mut nulls = [[0u8; 32]; 2];
    for (n, inp) in w.inputs.iter().enumerate() {
        let i0 = [0usize, 31][n];
        let leaves = if inp.real { real_leaves.clone() } else { vec![(inp.pos, cms[n])] };
        let (_, paths) = tree(&leaves);
        let path = &paths[leaves.iter().position(|(p, _)| *p == inp.pos).unwrap_or(0)];
        let owner = fill_slot(&mut t, i0, &ko, &cat(&inp.ask, &inp.nk));
        let mut vb = [0u8; 32];
        vb[..8].copy_from_slice(&inp.value.to_le_bytes());
        vb[8..].copy_from_slice(&inp.blind);
        let cm = fill_slot(&mut t, i0 + 1, &kn, &cat(&owner, &vb));
        assert_eq!(cm, cms[n]);
        let mut tail = [0u8; 32];
        tail[..4].copy_from_slice(&inp.pos.to_le_bytes());
        tail[4..8].copy_from_slice(&w.tree.to_le_bytes());
        nulls[n] = fill_slot(&mut t, i0 + 2, &inp.nk, &cat(&cm, &tail));
        assert_eq!(nulls[n], hashes::null(&inp.nk, &cm, inp.pos, w.tree));
        let mut cur = cm;
        let mut rest = inp.pos as u64;
        for l in 0..28 {
            let bit = (inp.pos >> l) & 1;
            let msg = if bit == 0 { cat(&cur, &path[l]) } else { cat(&path[l], &cur) };
            let s = i0 + 3 + l;
            cur = fill_slot(&mut t, s, &kd, &msg);
            t[32 * s][328] = fl(bit as u64);
            rest -= (bit as u64) << l;
            for r in 0..32 {
                t[32 * s + r][329] = fl(rest);
            }
        }
        if inp.real {
            assert_eq!(cur, root);
        }
        // nk from the end of OWNER to the end of the input's range.
        let nkw = words(&inp.nk);
        let from = 32 * (i0 + 1);
        let to = if n == 0 { 32 * 32 } else { ROWS };
        for row in t.iter_mut().take(to).skip(from) {
            for (j, x) in nkw.iter().enumerate() {
                put_limbs(row, 312 + 2 * j, *x);
            }
        }
        // real from slot I to (I+30, 31).
        for row in t.iter_mut().take(32 * (i0 + 31)).skip(32 * i0) {
            row[332] = fl(inp.real as u64);
        }
    }
    let mut outs = [[0u8; 32]; 2];
    for (n, o) in w.outputs.iter().enumerate() {
        let mut vb = [0u8; 32];
        vb[..8].copy_from_slice(&o.value.to_le_bytes());
        vb[8..].copy_from_slice(&o.blind);
        outs[n] = fill_slot(&mut t, 62 + n, &kn, &cat(&o.owner, &vb));
    }
    // Running sums: lo' = lo + SIGN V at the four note rows.
    let signed = [
        (32 + 1, w.inputs[0].value, false),
        (32 * 32 + 1, w.inputs[1].value, false),
        (32 * 62 + 1, w.outputs[0].value, true),
        (32 * 63 + 1, w.outputs[1].value, true),
    ];
    let (mut lo, mut hi) = (F::ZERO, F::ZERO);
    for (r, row) in t.iter_mut().enumerate() {
        row[330] = lo;
        row[331] = hi;
        for (sr, v, neg) in signed {
            if sr == r {
                let (a, b) = (fl(v % (1 << 25)), fl((v >> 25) % (1 << 24)));
                if neg {
                    lo = lo.sub(a);
                    hi = hi.sub(b);
                } else {
                    lo = lo.add(a);
                    hi = hi.add(b);
                }
            }
        }
    }
    // y at the last row: (value_in_lo - value_out_lo + lo) / 2^25 + 2.
    let lo_int: i64 = w.inputs.iter().map(|i| (i.value % (1 << 25)) as i64).sum::<i64>()
        - w.outputs.iter().map(|o| (o.value % (1 << 25)) as i64).sum::<i64>()
        + (w.value_in % (1 << 25)) as i64
        - (w.value_out % (1 << 25)) as i64;
    let y = lo_int.div_euclid(1 << 25) + 2;
    let y = y.clamp(0, 4) as u64;
    t[ROWS - 1][272] = fl(y.min(2));
    t[ROWS - 1][273] = fl(y - y.min(2));

    let statement = Statement {
        root,
        tree: w.tree,
        nullifiers: nulls,
        commitments: outs,
        value_in: w.value_in,
        value_out: w.value_out,
        context: w.context,
    };
    let pubv = public_values(&statement).unwrap_or([F::ZERO; PUBLICS]);
    Built { trace: t, statement, pubv }
}

/// Indices (row, constraint) of the constraints that are not zero.
pub fn failures(t: &Trace, pubv: &[F; PUBLICS]) -> Vec<(usize, usize)> {
    let table = air::table();
    let mut bad = Vec::new();
    for r in 0..ROWS {
        let s = air::sel_at_row(&table, r);
        let cs = air::constraints(&t[r], &t[(r + 1) % ROWS], pubv, &s);
        for (i, c) in cs.iter().enumerate() {
            if *c != F::ZERO {
                bad.push((r, i));
            }
        }
    }
    bad
}

/// Failures at the two rows that read row r (r-1 as cur->next, r as cur).
pub fn failures_near(t: &Trace, pubv: &[F; PUBLICS], table: &air::Table, r: usize) -> bool {
    for rr in [(r + ROWS - 1) % ROWS, r] {
        let s = air::sel_at_row(table, rr);
        let cs = air::constraints(&t[rr], &t[(rr + 1) % ROWS], pubv, &s);
        if cs.iter().any(|c| *c != F::ZERO) {
            return true;
        }
    }
    false
}

pub fn sample() -> Witness {
    let inp = |seed: u8, value: u64, pos: u32, real: bool| Input {
        ask: [seed; 32],
        nk: [seed.wrapping_add(100); 32],
        value,
        blind: [seed.wrapping_add(7); 24],
        pos,
        real,
    };
    let out = |seed: u8, value: u64| Output { owner: [seed; 32], value, blind: [seed ^ 0x55; 24] };
    Witness {
        inputs: [inp(1, 700, 5, true), inp(2, 800, 0x0ABC_DEF1, true)],
        outputs: [out(3, 450), out(4, 50)],
        tree: 7,
        value_in: 0,
        value_out: 1000,
        context: [9; 32],
    }
}
