//! Low degree (section 7.5): the batch combination at each query, the
//! folds (by 8, or by 4 in the last round of a self-naming proof), the
//! final polynomial, then the fold trees.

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

/// The value at `beta` of the polynomial of degree < points.len() through
/// (points[j], y[j]), by Lagrange's formula.
pub fn interpolate_at(points: &[F], y: &[E], beta: E) -> E {
    let mut acc = E::ZERO;
    for (j, (pj, yj)) in points.iter().zip(y).enumerate() {
        let mut term = *yj;
        for (kk, pk) in points.iter().enumerate() {
            if kk != j {
                let num = beta.sub_f(*pk);
                // Distinct points of a subgroup coset: never zero.
                let den = pj.sub(*pk).inv();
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
    let mut fold_leaves: Vec<Vec<(usize, Vec<u8>)>> = vec![Vec::new(); dims.folds.len()];

    let bits = dims.bits();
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
        let mut h = bits;
        for (r, ((round, beta), e)) in p.folds.iter().zip(ch.betas.iter()).zip(dims.folds).enumerate() {
            let (e, n) = (*e, 1usize << e);
            h -= e;
            let sib = round.siblings.get(qn).ok_or(Reason::Shape)?;
            let salt = round.salts.get(qn).ok_or(Reason::Shape)?;
            let place = i % n;
            let mut y = vec![E::ZERO; n];
            let mut s = sib.iter();
            for (j, yj) in y.iter_mut().enumerate() {
                *yj = if j == place { f } else { *s.next().ok_or(Reason::Shape)? };
            }
            if s.next().is_some() {
                return Err(Reason::Shape);
            }
            i /= n;
            let base = g(h + e).pow(rev(i, h) as u64);
            let points: Vec<F> = (0..n).map(|j| base.mul(g(e).pow(rev(j, e) as u64))).collect();
            f = interpolate_at(&points, &y, *beta);
            log.e(f);

            let mut bytes = Vec::with_capacity(20 * n + 20);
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
        // i is below 2^h now.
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

    let mut h = bits;
    for (r, ((round, leaves), e)) in p.folds.iter().zip(fold_leaves.iter()).zip(dims.folds).enumerate() {
        h -= e;
        let root = p.fold_roots.get(r).ok_or(Reason::Shape)?;
        merkle::check(root, h, leaves, &round.hashes, Reason::FoldTree, log)?;
    }
    Ok(())
}
