//! Low degree (section 7.5): the batch combination at each query, three
//! folds by 8, the final polynomial, then the fold trees.

use crate::field::{g, rev, E, F, SHIFT};
use crate::merkle;
use crate::proof::{Proof, QUERIES, ROUNDS};
use crate::Reason;

/// One (matrix, point) opening: the point, the claimed values (in E) and
/// the opened row (in F) of one query, numbered from `start`.
struct Opening<'a> {
    z: E,
    claimed: Vec<E>,
    row: &'a [F],
    start: usize,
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
    pub betas: [E; ROUNDS],
    pub queries: [usize; QUERIES],
}

pub fn check(p: &Proof, ch: &Challenges) -> Result<(), Reason> {
    let zeta_next = ch.zeta.mul_f(g(11));
    // Powers of gamma for the 766 claimed values.
    let total = 10 + 338 + 338 + 80;
    let mut gp = Vec::with_capacity(total);
    let mut acc = E::ONE;
    for _ in 0..total {
        gp.push(acc);
        acc = acc.mul(ch.gamma);
    }

    // Leaves of the fold trees, per round: (index, bytes).
    let mut fold_leaves: Vec<Vec<(usize, Vec<u8>)>> = vec![Vec::new(); ROUNDS];

    for (qn, &q) in ch.queries.iter().enumerate() {
        let leaf = |t: usize, mtx: usize| -> &[F] {
            p.inputs
                .get(t)
                .and_then(|tree| tree.leaves.get(qn))
                .and_then(|lf| lf.rows.get(mtx))
                .map(|r| r.as_slice())
                .unwrap_or(&[])
        };
        let cat = |a: &[E], b: &[E]| -> Vec<E> { a.iter().chain(b.iter()).copied().collect() };
        let mut openings = vec![
            Opening { z: ch.zeta, claimed: cat(&p.mask_zeta, &p.extra_mask), row: leaf(0, 0), start: 0 },
            Opening {
                z: ch.zeta,
                claimed: cat(&p.trace_zeta, &p.extra_trace_zeta),
                row: leaf(1, 0),
                start: 10,
            },
            Opening {
                z: zeta_next,
                claimed: cat(&p.trace_next, &p.extra_trace_next),
                row: leaf(1, 0),
                start: 348,
            },
        ];
        for (i, (qz, qx)) in p.quotient_zeta.iter().zip(p.extra_quotient.iter()).enumerate() {
            openings.push(Opening { z: ch.zeta, claimed: cat(qz, qx), row: leaf(2, i), start: 686 + 10 * i });
        }

        let x = F::new(SHIFT).mul(g(17).pow(rev(q, 17) as u64));
        let mut f = E::ZERO;
        for o in &openings {
            if o.claimed.len() != o.row.len() {
                return Err(Reason::Shape);
            }
            let mut sum = E::ZERO;
            for (n, (v, u)) in o.claimed.iter().zip(o.row.iter()).enumerate() {
                let gn = gp.get(o.start + n).copied().ok_or(Reason::Shape)?;
                sum = sum.add(gn.mul(v.sub_f(*u)));
            }
            let den = o.z.sub_f(x).inv().ok_or(Reason::BadChallenge)?;
            f = f.add(sum.mul(den));
        }

        let mut i = q;
        for (r, (round, beta)) in p.folds.iter().zip(ch.betas.iter()).enumerate() {
            let h = 14 - 3 * r as u32;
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
        // i < 2^8 now.
        let xf = g(17).pow(rev(i, 17) as u64);
        let mut fin = E::ZERO;
        for c in p.final_poly.iter().rev() {
            fin = fin.mul_f(xf).add(*c);
        }
        if fin != f {
            return Err(Reason::FinalPolynomial);
        }
    }

    for (r, (round, leaves)) in p.folds.iter().zip(fold_leaves.iter()).enumerate() {
        let root = p.fold_roots.get(r).ok_or(Reason::Shape)?;
        merkle::check(root, 14 - 3 * r as u32, leaves, &round.hashes, Reason::FoldTree)?;
    }
    Ok(())
}
