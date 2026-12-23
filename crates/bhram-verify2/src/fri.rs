//! Low degree (section 7.5): the batch combination at each query, three
//! folds by 8, the final polynomial, then the fold trees.

use crate::field::{g, rev, E, F, SHIFT};
use crate::merkle;
use crate::proof::{Dims, Proof};
use crate::trace::Log;
use crate::Reason;

/// One (matrix, point) opening. The combination of section 7.5,
/// sum gamma^k (claimed_k - opened_k), is taken apart into its claimed
/// half, the same for every query, and its opened half.
struct Opening<'a> {
    z: E,
    tree: usize,
    matrix: usize,
    /// gamma^k for the values of this opening.
    powers: &'a [E],
    /// sum gamma^k claimed_k
    claimed: E,
}

/// The value at `beta` of the polynomial of degree < 8 through
/// (points[j], y[j]), by Lagrange's formula.
pub fn interpolate_at(points: &[F; 8], y: &[E; 8], beta: E) -> E {
    let mut acc = E::ZERO;
    for j in 0..8 {
        let mut term = y[j];
        for kk in 0..8 {
            if kk != j {
                let num = beta.sub_f(points[kk]);
                // Distinct points of a subgroup coset: never zero.
                let den = points[j].sub(points[kk]).inv();
                term = term.mul(num).mul_f(den);
            }
        }
        acc = acc.add(term);
    }
    acc
}

pub struct Challenges {
    pub zeta: E,
    pub gamma: E,
    pub betas: Vec<E>,
    pub queries: Vec<usize>,
}

pub(crate) fn check(dims: &Dims, p: &Proof, ch: &Challenges, log: &mut Log) -> Result<(), Reason> {
    let zeta_next = ch.zeta.mul_f(g(dims.n));
    // Powers of gamma for the claimed values, 766 in a proof of kind 1.
    let total = 10 + 2 * (dims.cols + 5) + 80;
    let mut gp = Vec::with_capacity(total);
    let mut acc = E::ONE;
    for _ in 0..total {
        gp.push(acc);
        acc = acc.mul(ch.gamma);
    }

    let mut openings = Vec::with_capacity(11);
    let mut start = 0;
    let mut open = |z: E, tree: usize, matrix: usize, a: &[E], b: &[E]| -> Result<(), Reason> {
        let end = start + a.len() + b.len();
        let powers = gp.get(start..end).ok_or(Reason::Shape)?;
        start = end;
        let claimed = powers
            .iter()
            .zip(a.iter().chain(b.iter()))
            .fold(E::ZERO, |sum, (g, v)| sum.add(g.mul(*v)));
        openings.push(Opening { z, tree, matrix, powers, claimed });
        Ok(())
    };
    open(ch.zeta, 0, 0, &p.mask_zeta, &p.extra_mask)?;
    open(ch.zeta, 1, 0, &p.trace_zeta, &p.extra_trace_zeta)?;
    open(zeta_next, 1, 0, &p.trace_next, &p.extra_trace_next)?;
    for (i, (qz, qx)) in p.quotient_zeta.iter().zip(p.extra_quotient.iter()).enumerate() {
        open(ch.zeta, 2, i, qz, qx)?;
    }

    // All values are computed before any is compared with the final
    // polynomial.
    let mut finals_agree = true;
    // Leaves of the fold trees, per round: (index, bytes).
    let mut fold_leaves: Vec<Vec<(usize, Vec<u8>)>> = vec![Vec::new(); dims.rounds];

    let bits = dims.n + 6;
    for (qn, &q) in ch.queries.iter().enumerate() {
        let x = F::new(SHIFT).mul(g(bits).pow(rev(q, bits) as u64));
        let mut f = E::ZERO;
        for o in &openings {
            let row = p
                .inputs
                .get(o.tree)
                .and_then(|tree| tree.leaves.get(qn))
                .and_then(|leaf| leaf.rows.get(o.matrix))
                .ok_or(Reason::Shape)?;
            if o.powers.len() != row.len() {
                return Err(Reason::Shape);
            }
            let opened = o
                .powers
                .iter()
                .zip(row.iter())
                .fold(E::ZERO, |sum, (g, u)| sum.add(g.mul_f(*u)));
            let den = o.z.sub_f(x).inv().ok_or(Reason::BadChallenge)?;
            f = f.add(o.claimed.sub(opened).mul(den));
        }

        log.e(f);
        let mut i = q;
        for (r, (round, beta)) in p.folds.iter().zip(ch.betas.iter()).enumerate() {
            let h = dims.n + 3 - 3 * r as u32;
            let sib = round.siblings.get(qn).ok_or(Reason::Shape)?;
            let salt = round.salts.get(qn).ok_or(Reason::Shape)?;
            let place = i % 8;
            let mut y = [E::ZERO; 8];
            let mut s = sib.iter();
            for (j, yj) in y.iter_mut().enumerate() {
                *yj = if j == place { f } else { *s.next().ok_or(Reason::Shape)? };
            }
            i /= 8;
            let base = g(h + 3).pow(rev(i, h) as u64);
            let points: [F; 8] = core::array::from_fn(|j| base.mul(g(3).pow(rev(j, 3) as u64)));
            f = interpolate_at(&points, &y, *beta);
            log.e(f);

            let mut bytes = Vec::with_capacity(180);
            for yj in &y {
                bytes.extend_from_slice(&yj.to_bytes());
            }
            for sv in salt {
                bytes.extend_from_slice(&sv.to_bytes());
            }
            if let Some(list) = fold_leaves.get_mut(r) {
                list.push((i, bytes));
            }
        }
        // i < 2^(n + 6 - 3 rounds) now.
        let xf = g(bits).pow(rev(i, bits) as u64);
        let mut fin = E::ZERO;
        for c in p.final_poly.iter().rev() {
            fin = fin.mul_f(xf).add(*c);
        }
        finals_agree &= fin == f;
    }
    if !finals_agree {
        return Err(Reason::FinalPolynomial);
    }

    for (r, (round, leaves)) in p.folds.iter().zip(fold_leaves.iter()).enumerate() {
        let root = p.fold_roots.get(r).ok_or(Reason::Shape)?;
        merkle::check(root, dims.n + 3 - 3 * r as u32, leaves, &round.hashes, Reason::FoldTree, log)?;
    }
    Ok(())
}
