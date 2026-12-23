//! Leaves, merges of two proofs into one, and the last check: docs/RECURSION-SPEC.md, sections 10 and 11.
//!
//! Circuit 1 is the leaf (one payment), circuit 2 merges two leaves, circuit 3 merges two merges (of circuit
//! 2 or 3). A proof of layer L stands for a full binary tree of 2^L payments; what it proves is the root
//! `d` of that tree over the leaves' statement digests. The layer is held as x^L in K: a merge multiplies it
//! by x, so no proof can stand below itself.
use crate::block;
use crate::field::K;
use crate::gadget::{Builder, Circuit, Size};
use crate::pcs::{Level, Shape};
use crate::payment::{self, Statement, Witness};
use crate::prover;
use crate::table::{Entry, Table};
use crate::verify::{fold, id_factors, statement, verify, Acc, Backend, Claim, Dims, Factor, Native, Refused, System, ID_BITS, PUBLIC};

pub const LEAF: u64 = 1;
pub const MERGE_LEAVES: u64 = 2;
pub const MERGE_MERGES: u64 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    pub leaf: System,
    /// Of circuits 2 and 3.
    pub merge: System,
}

impl Params {
    /// At least 128 bits in each round by unique decoding ([`Shape::bits`]).
    pub fn standard() -> Params {
        let v = |kappa, strata| Level { kappa, strata, queries: 128, grind: 22 };
        Params {
            leaf: System { shape: Shape { log_len: 15, levels: vec![v(6, 5)] }, log_c: 13, pairs: 8, store: 2 },
            merge: System { shape: Shape { log_len: 22, levels: vec![v(6, 12), v(4, 8), v(3, 5)] }, log_c: 19, pairs: 8, store: 4 },
        }
    }
    pub fn dims(&self) -> Dims {
        let (a, b) = (&self.leaf, &self.merge);
        // circuit 0, the hash blocks' triple, has 2^14 rows and columns
        Dims { cols: a.log_len().max(b.log_len()).max(14), rows: (a.log_c.max(b.log_c) as usize).max(14) }
    }
    pub fn valid(&self) -> bool {
        self.leaf.valid() && self.merge.valid()
    }
    fn system(&self, id: u64) -> &System {
        if id == LEAF { &self.leaf } else { &self.merge }
    }
}

/// A proof and all it is a proof of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: u64,
    pub layer: u32,
    pub d: [K; 4],
    /// The accumulator's point and value; empty for a leaf.
    pub acc: Vec<u64>,
    pub proof: Vec<u64>,
}

/// What the check of a proof leaves: claims about matrices and what binds them.
struct Pending<B: Backend> {
    claims: Vec<Claim<B>>,
    states: Vec<[B::W; 4]>,
    layer: B::W,
    d: Vec<[B::W; 4]>,
}

/// Reads and checks two proofs, of circuits 2 or 3 if `merges`, else leaves.
fn children<B: Backend>(b: &mut B, p: &Params, merges: bool) -> Result<Pending<B>, Refused> {
    let dims = p.dims();
    let layer = if merges { b.read()? } else { b.k(K::ONE) };
    let mut out = Pending { claims: vec![], states: vec![], layer, d: vec![] };
    for _ in 0..2 {
        let (id, factors) = if merges {
            // 2 + c with c = 0 or 1
            let c = b.read()?;
            b.check(&[(c.clone(), c.clone())], &c, Refused::Circuit)?;
            let two = b.k(K(2));
            let z = b.k(K::ZERO);
            let mut f = id_factors(b, 2);
            f[0] = Factor::Eq([c.clone(), z.clone(), z]);
            (b.plus(&two, &c), f)
        } else {
            (b.k(K(LEAF)), id_factors(b, LEAF))
        };
        let d = b.read4()?;
        let acc = if merges { Some(Acc::read(b, dims)?) } else { None };
        let h = statement(b, &id, &out.layer, &d, acc.as_ref());
        let left = verify(b, if merges { &p.merge } else { &p.leaf }, &id, factors, &h)?;
        out.claims.extend(left.claims);
        out.claims.extend(acc.map(|a| a.claim(dims)));
        out.states.push(left.state);
        out.d.push(d);
    }
    Ok(out)
}

/// The rest of a merge: folds the claims; gives the new layer, digest, accumulator.
fn close<B: Backend>(b: &mut B, p: &Params, c: &Pending<B>) -> Result<(B::W, [B::W; 4], Acc<B>), Refused> {
    let acc = fold(b, p.dims(), &c.states.iter().collect::<Vec<_>>(), &c.claims)?;
    let layer = b.lin(&[(&c.layer, K(2))]);
    let d = b.node(&c.d[0], &c.d[1], None);
    Ok((layer, d, acc))
}

fn layer_word(l: u32) -> K {
    K(2).pow(l as u128)
}

fn child_words(r: &Record, merges: bool, out: &mut Vec<u64>) {
    if merges {
        out.push(r.id - 2);
    }
    out.extend(r.d.map(|k| k.0));
    out.extend(&r.acc);
    out.extend(&r.proof);
}

/// A merge's circuit with its witness, not yet laid out.
fn merge_builder(p: &Params, stream: &[u64], merges: bool) -> Result<(Builder, K, [K; 4], Vec<u64>), Refused> {
    let mut c = Circuit::new(stream);
    let ch = children(&mut c, p, merges)?;
    let (layer, d, acc) = close(&mut c, p, &ch)?;
    c.done()?;
    let id = c.k(K(if merges { MERGE_MERGES } else { MERGE_LEAVES }));
    let h = statement(&mut c, &id, &layer, &d, Some(&acc));
    let mut b = c.b;
    let acc: Vec<u64> = acc.point.iter().chain([&acc.value]).flatten().map(|w| b.eval(w).0).collect();
    let (layer, dv) = (b.eval(&layer), [0, 1, 2, 3].map(|i| b.eval(&d[i])));
    h.iter().for_each(|w| b.public(w));
    Ok((b, layer, dv, acc))
}

fn leaf_builder(s: &Statement, w: &Witness) -> Builder {
    let (b, d) = payment::circuit(Builder::new(), s, w);
    let mut c = Circuit::new(&[]);
    c.b = b;
    let (id, one) = (c.k(K(LEAF)), c.k(K::ONE));
    let h = statement(&mut c, &id, &one, &d, None);
    h.iter().for_each(|w| c.b.public(w));
    c.b
}

/// The matrices of all circuits. The circuits do not depend on the witness, but building one needs values:
/// they are built from real proofs, made on the way with `seed`.
pub struct Prover {
    pub params: Params,
    pub table: Table,
    pub sizes: Vec<(u64, Size)>,
}

impl Prover {
    fn table(params: &Params, circuits: Vec<Vec<Entry>>) -> Result<Table, Refused> {
        Table::new(params.dims(), block::triple(), circuits)
    }
    /// The words of a merge's witness: both children, then the fold's proof.
    fn stream(params: &Params, table: &Table, kids: [&Record; 2]) -> Result<Vec<u64>, Refused> {
        let merges = kids[0].id != LEAF;
        if (kids[1].id != LEAF) != merges || kids[0].layer != kids[1].layer {
            return Err(Refused::Circuit);
        }
        let mut s = if merges { vec![layer_word(kids[0].layer).0] } else { vec![] };
        kids.iter().for_each(|k| child_words(k, merges, &mut s));
        let mut n = Native::new(&s);
        let c = children(&mut n, params, merges)?;
        n.done()?;
        let f = prover::prove_fold(table, &c.states.iter().collect::<Vec<_>>(), &c.claims);
        s.extend(f);
        Ok(s)
    }
    /// Lays out and proves; gives the entries too.
    fn finish(params: &Params, id: u64, b: Builder, rest: (u32, [K; 4], Vec<u64>), seed: &[u64; 4]) -> Result<(Record, Vec<Entry>), Refused> {
        let sys = params.system(id);
        let built = b.finish(sys).ok_or(Refused::Circuit)?;
        let proof = prover::prove(sys, block::triple(), &built.entries, id, &built.z, seed);
        let (layer, d, acc) = rest;
        Ok((Record { id, layer, d, acc, proof }, built.entries))
    }
    pub fn new(params: Params, seed: &[u64; 4]) -> Result<Prover, Refused> {
        if !params.valid() {
            return Err(Refused::Circuit);
        }
        let mut sizes = vec![];
        let (s, w) = payment::example(1);
        let b = leaf_builder(&s, &w);
        sizes.push((LEAF, b.size()));
        let (leaf, e1) = Self::finish(&params, LEAF, b, (0, s.digest(), vec![]), seed)?;
        let mut circuits = vec![e1];
        let mut kid = leaf;
        for id in [MERGE_LEAVES, MERGE_MERGES] {
            let table = Self::table(&params, circuits.clone())?;
            let s = Self::stream(&params, &table, [&kid, &kid])?;
            let (b, _, d, acc) = merge_builder(&params, &s, id == MERGE_MERGES)?;
            sizes.push((id, b.size()));
            let next = if id == MERGE_LEAVES {
                let (r, e) = Self::finish(&params, id, b, (1, d, acc), seed)?;
                circuits.push(e);
                r
            } else {
                circuits.push(b.finish(&params.merge).ok_or(Refused::Circuit)?.entries);
                break;
            };
            kid = next;
        }
        let table = Self::table(&params, circuits)?;
        Ok(Prover { params, table, sizes })
    }
    /// Proves one payment. `seed` must be secret and used once.
    pub fn leaf(&self, s: &Statement, w: &Witness, seed: &[u64; 4]) -> Result<Record, Refused> {
        Ok(Self::finish(&self.params, LEAF, leaf_builder(s, w), (0, s.digest(), vec![]), seed)?.0)
    }
    /// Merges two proofs of the same layer; refuses children that do not pass.
    pub fn merge(&self, kids: [&Record; 2], seed: &[u64; 4]) -> Result<Record, Refused> {
        let merges = kids[0].id != LEAF;
        let s = Self::stream(&self.params, &self.table, kids)?;
        let (b, layer, d, acc) = merge_builder(&self.params, &s, merges)?;
        debug_assert_eq!(layer, layer_word(kids[0].layer + 1));
        let id = if merges { MERGE_MERGES } else { MERGE_LEAVES };
        Ok(Self::finish(&self.params, id, b, (kids[0].layer + 1, d, acc), seed)?.0)
    }
}

/// The last check of a proof, with the table of all matrices. The caller compares `r.d` with the root of the
/// tree over the digests of the 2^layer payments that it has itself.
pub fn check(params: &Params, table: &Table, r: &Record) -> Result<(), Refused> {
    let dims = params.dims();
    let merge = r.id == MERGE_LEAVES || r.id == MERGE_MERGES;
    let layers = if r.id == LEAF { 0..1 } else if r.id == MERGE_LEAVES { 1..2 } else { 2..64 };
    if !params.valid() || table.dims != dims || !(merge || r.id == LEAF) || !layers.contains(&r.layer) {
        return Err(Refused::Circuit);
    }
    let sys = params.system(r.id);
    if r.acc.len() != if merge { 3 * dims.vars() + 3 } else { 0 } || r.proof.len() != sys.proof_words() {
        return Err(Refused::Length);
    }
    let acc = if merge { Some(Acc::read(&mut Native::new(&r.acc), dims)?) } else { None };
    let mut n = Native::new(&r.proof);
    let h = statement(&mut n, &K(r.id), &layer_word(r.layer), &r.d, acc.as_ref());
    let f = id_factors(&mut n, r.id);
    let left = verify(&mut n, sys, &K(r.id), f, &h)?;
    n.done()?;
    let mut claims: Vec<Claim<Native>> = left.claims.into();
    claims.extend(acc.map(|a| a.claim(dims)));
    table.decide(&claims)
}

const _: () = assert!(ID_BITS >= 2 && PUBLIC == 4);
