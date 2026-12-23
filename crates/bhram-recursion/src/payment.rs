//! The leaf: a circuit for the statement of one private payment, docs/PRIVATE-SPEC.md, sections 1 and 1a,
//! kind 1. What it proves is the statement's digest S1.
use crate::field::K;
use crate::gadget::{add, constant, lc, scale, Builder, Lc};
use crate::transcript::words_of;
use std::sync::OnceLock;

pub type Bytes32 = [u8; 32];
/// Depth of the note tree.
pub const DEPTH: usize = 28;
/// Values are below 2^49.
pub const VALUE_BITS: usize = 49;

#[derive(Clone, Debug)]
pub struct Statement {
    pub root: Bytes32,
    pub tree: u32,
    pub nullifiers: [Bytes32; 2],
    pub commitments: [Bytes32; 2],
    pub value_in: u64,
    pub value_out: u64,
    pub context: Bytes32,
}
#[derive(Clone, Debug)]
pub struct Spent {
    pub ask: Bytes32,
    pub nk: Bytes32,
    pub value: u64,
    pub blinding: [u8; 24],
    pub pos: u32,
    pub path: Vec<Bytes32>,
}
#[derive(Clone, Debug)]
pub struct Made {
    pub owner: Bytes32,
    pub value: u64,
    pub blinding: [u8; 24],
}
#[derive(Clone, Debug)]
pub struct Witness {
    pub spent: [Spent; 2],
    pub made: [Made; 2],
}

pub struct Keys {
    pub owner: Bytes32,
    pub note: Bytes32,
    pub node: Bytes32,
    pub statement: Bytes32,
}
pub fn keys() -> &'static Keys {
    static K: OnceLock<Keys> = OnceLock::new();
    K.get_or_init(|| {
        let k = |x: &str| blake3::derive_key(&format!("BHRAM2 bhram-testnet-4 private pool v1 {x}"), &[]);
        Keys { owner: k("owner"), note: k("note"), node: k("node"), statement: k("statement") }
    })
}

impl Statement {
    /// The 212 bytes of section 1a.
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = self.root.to_vec();
        b.extend(self.tree.to_le_bytes());
        self.nullifiers.iter().chain(&self.commitments).for_each(|d| b.extend(d));
        b.extend(self.value_in.to_le_bytes());
        b.extend(self.value_out.to_le_bytes());
        b.extend(self.context);
        b
    }
    /// S1.
    pub fn digest(&self) -> [K; 4] {
        words_of(blake3::keyed_hash(&keys().statement, &self.bytes()).as_bytes()).map(K)
    }
}

fn word(b: &[u8]) -> K {
    K(u64::from_le_bytes(b.try_into().expect("8 bytes")))
}

/// A word and its 64 bits.
struct Bits {
    word: Lc,
    bits: Vec<Lc>,
}
impl Bits {
    /// The combination sum of bit i times x^(i + by - from) over from <= i < to.
    fn part(&self, from: usize, to: usize, by: usize) -> Lc {
        (from..to).fold(vec![], |s, i| add(&s, &scale(&self.bits[i], K(1 << (i + by - from)))))
    }
}

struct Leaf {
    b: Builder,
}
impl Leaf {
    fn digest(&mut self, d: &Bytes32) -> [Lc; 4] {
        std::array::from_fn(|i| lc(self.b.alloc(word(&d[8 * i..8 * i + 8]))))
    }
    fn key(d: &Bytes32) -> [Lc; 4] {
        std::array::from_fn(|i| constant(word(&d[8 * i..8 * i + 8])))
    }
    /// A new word below 2^n.
    fn number(&mut self, v: u64, n: usize) -> Bits {
        let bits: Vec<Lc> = (0..64).map(|i| if i < n { lc(self.b.bit(v >> i & 1 == 1)) } else { vec![] }).collect();
        let mut me = Bits { word: vec![], bits };
        me.word = me.part(0, n, 0);
        me
    }
    fn split(&mut self, w: &Lc) -> Bits {
        let s = self.number(self.b.eval(w).0, 64);
        self.b.equal(&s.word, w);
        s
    }
    fn equal(&mut self, a: &[Lc; 4], b: &[Lc; 4]) {
        for (a, b) in a.iter().zip(b) {
            self.b.equal(a, b);
        }
    }
    /// The bits of a + b, both below 2^n.
    fn sum(&mut self, a: &[Lc], b: &[Lc]) -> Vec<Lc> {
        let mut carry: Lc = vec![];
        let mut out = vec![];
        for (a, b) in a.iter().zip(b) {
            let ab = add(a, b);
            out.push(add(&ab, &carry));
            carry = self.b.dot(&[(a.clone(), b.clone()), (ab, carry)]);
        }
        out.push(carry);
        out
    }
    fn note(&mut self, owner: &[Lc; 4], value: &Lc, blinding: &[u8; 24]) -> [Lc; 4] {
        let r: [Lc; 4] = std::array::from_fn(|i| if i == 0 { value.clone() } else { lc(self.b.alloc(word(&blinding[8 * i - 8..8 * i]))) });
        self.b.keyed_node(&Self::key(&keys().note), owner, &r, None)
    }
}

/// Adds the leaf's constraints to `b` and returns S1. The circuit does not depend on the values; if the
/// witness does not fit the statement, the proof made from it is refused.
pub fn circuit(b: Builder, s: &Statement, w: &Witness) -> (Builder, [Lc; 4]) {
    let mut c = Leaf { b };
    let k = keys();
    let root = c.digest(&s.root);
    let tree = c.number(s.tree as u64, 32);
    let mut public = vec![];
    let mut values = vec![];
    for (i, n) in w.spent.iter().enumerate() {
        let (ask, nk) = (c.digest(&n.ask), c.digest(&n.nk));
        let owner = c.b.keyed_node(&Leaf::key(&k.owner), &ask, &nk, None);
        let value = c.number(n.value, VALUE_BITS);
        let cm = c.note(&owner, &value.word, &n.blinding);
        let pos = c.number(n.pos as u64, DEPTH);
        let place: [Lc; 4] = [add(&pos.word, &scale(&tree.word, K(1 << 32))), vec![], vec![], vec![]];
        let null = c.digest(&s.nullifiers[i]);
        let got = c.b.keyed_node(&nk, &cm, &place, None);
        c.equal(&got, &null);
        public.push(null);
        let mut cur = cm;
        for l in 0..DEPTH {
            let sib = c.digest(n.path.get(l).unwrap_or(&[0; 32]));
            cur = c.b.keyed_node(&Leaf::key(&k.node), &cur, &sib, Some(&pos.bits[l]));
        }
        // the value is 0 or the path ends at the root
        for (x, r) in cur.iter().zip(&root) {
            c.b.sum_is(&[(value.word.clone(), add(x, r))], &vec![]);
        }
        values.push(value);
    }
    for (i, n) in w.made.iter().enumerate() {
        let owner = c.digest(&n.owner);
        let value = c.number(n.value, VALUE_BITS);
        let cm = c.digest(&s.commitments[i]);
        let got = c.note(&owner, &value.word, &n.blinding);
        c.equal(&got, &cm);
        public.push(cm);
        values.push(value);
    }
    let (vin, vout) = (c.number(s.value_in, VALUE_BITS), c.number(s.value_out, VALUE_BITS));
    let sides = [[&values[0], &values[1], &vin], [&values[2], &values[3], &vout]].map(|v| {
        let two = c.sum(&v[0].bits[..VALUE_BITS], &v[1].bits[..VALUE_BITS]);
        c.sum(&two, &v[2].bits[..VALUE_BITS + 1])
    });
    for (a, b) in sides[0].iter().zip(&sides[1]) {
        c.b.equal(a, b);
    }
    // the 212 bytes: after the tree's 4 bytes every word is shifted by half a word
    let context = c.digest(&s.context);
    let mut rest: Vec<Bits> = vec![];
    for w in public.iter().flatten() {
        rest.push(c.split(w));
    }
    rest.extend([vin, vout]);
    for w in &context {
        rest.push(c.split(w));
    }
    let mut words = root.to_vec();
    let mut low = tree.word.clone();
    for r in &rest {
        words.push(add(&low, &r.part(0, 32, 32)));
        low = r.part(32, 64, 0);
    }
    words.push(low);
    let d = c.b.keyed_hash(&Leaf::key(&k.statement), &words, 212);
    (c.b, d)
}

/// A payment that fits its statement: for tests and measurements. The two spent notes are the only leaves.
pub fn example(seed: u64) -> (Statement, Witness) {
    let h = |n: u8| *blake3::hash(&[&seed.to_le_bytes()[..], &[n]].concat()).as_bytes();
    let k = keys();
    let join = |a: &[u8], b: &[u8]| -> [u8; 64] { [a, b].concat().try_into().expect("64 bytes") };
    let bk = |k: &Bytes32, m: [u8; 64]| *blake3::keyed_hash(k, &m).as_bytes();
    let blind = |n: u8| -> [u8; 24] { h(n)[..24].try_into().expect("24 bytes") };
    let note = |o: &Bytes32, v: u64, b: &[u8; 24]| bk(&k.note, join(o, &[&v.to_le_bytes()[..], b].concat()));
    let tree = 7u32;
    let pos = [2u32, 3];
    let vals = [5_000_000 + seed % 1000, 9];
    let cms: Vec<Bytes32> = (0..2)
        .map(|i| note(&bk(&k.owner, join(&h(i), &h(i + 2))), vals[i as usize], &blind(i + 4)))
        .collect();
    let empty = h(20);
    let mut paths = [vec![cms[1]], vec![cms[0]]];
    let mut cur = bk(&k.node, join(&cms[0], &cms[1]));
    for l in 1..DEPTH {
        paths.iter_mut().for_each(|p| p.push(empty));
        cur = bk(&k.node, if pos[0] >> l & 1 == 1 { join(&empty, &cur) } else { join(&cur, &empty) });
    }
    let null = |i: usize| {
        let place = [&pos[i].to_le_bytes()[..], &tree.to_le_bytes(), &[0; 24]].concat();
        bk(&h(i as u8 + 2), join(&cms[i], &place))
    };
    let (value_in, value_out) = (11, 20);
    let made = [Made { owner: h(8), value: 1_000_000, blinding: blind(9) }, Made { owner: h(10), value: vals[0] + vals[1] + value_in - value_out - 1_000_000, blinding: blind(11) }];
    let [p0, p1] = paths;
    let spent = [(0u8, p0), (1, p1)].map(|(i, path)| Spent { ask: h(i), nk: h(i + 2), value: vals[i as usize], blinding: blind(i + 4), pos: pos[i as usize], path });
    let commitments = [0, 1].map(|i| note(&made[i].owner, made[i].value, &made[i].blinding));
    (Statement { root: cur, tree, nullifiers: [null(0), null(1)], commitments, value_in, value_out, context: h(12) }, Witness { spent, made })
}
