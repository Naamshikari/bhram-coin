//! What the chain does with one note when it is closed.

use crate::law::Terms;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy)]
pub struct Lock {
    /// Shops in the circle; they are numbered 0 to `n - 1`.
    pub n: u32,
    pub value: u64,
    pub terms: Terms,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub paid: BTreeMap<u32, u64>,
    pub fined: u64,
    pub returned: u64,
    /// Shops that echoed two payments of this note.
    pub liars: BTreeSet<u32>,
}

/// `orders`: payments signed by the payer. `echoes`: pairs of shop and
/// payment, from the shops' reports and the payees' proofs.
///
/// An echo counts if its shop echoed no other payment of the note.
/// Payments are ranked by counted echoes; the first `m` are paid in full.
pub fn settle(lock: &Lock, orders: &BTreeSet<u32>, echoes: &BTreeSet<(u32, u32)>) -> Outcome {
    let mut out = Outcome::default();
    let mut of: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (shop, pay) in echoes {
        if *shop < lock.n && orders.contains(pay) {
            of.entry(*shop).or_default().push(*pay);
        }
    }
    let mut count: BTreeMap<u32, u32> = orders.iter().map(|o| (*o, 0)).collect();
    for (shop, pays) in &of {
        if let [one] = pays[..] {
            *count.entry(one).or_default() += 1;
        } else {
            out.liars.insert(*shop);
        }
    }
    let mut rank: Vec<(Reverse<u32>, u32)> = count.iter().map(|(p, c)| (Reverse(*c), *p)).collect();
    rank.sort_unstable();
    for (_, pay) in rank.iter().take(lock.terms.m() as usize) {
        out.paid.insert(*pay, lock.value);
    }
    let left = u64::from(lock.terms.locked()) * lock.value - out.paid.values().sum::<u64>();
    if orders.len() > 1 {
        out.fined = left;
    } else {
        out.returned = left;
    }
    out
}

/// One step of a part that is passed on: number of the step, who gives,
/// who gets. `from` signs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Step {
    pub hop: u32,
    pub from: u32,
    pub to: u32,
}
/// Who owns a part at the end (no deposit, `m = 1`). At every step the
/// order with the most echoes given only once is the real one. Also
/// returns the steps taken.
pub fn owner(
    n: u32,
    payer: u32,
    orders: &BTreeSet<Step>,
    echoes: &BTreeSet<(u32, Step)>,
) -> (u32, Vec<Step>) {
    let mut at = payer;
    let mut way = Vec::new();
    loop {
        let hop = way.len() as u32;
        let here: Vec<Step> = orders
            .iter()
            .filter(|o| o.hop == hop && o.from == at)
            .copied()
            .collect();
        let count = |o: &Step| {
            (0..n)
                .filter(|shop| {
                    let gave = |x: &Step| echoes.contains(&(*shop, *x));
                    gave(o) && here.iter().filter(|x| gave(x)).count() == 1
                })
                .count()
        };
        let Some(real) = here.iter().max_by_key(|o| (count(o), Reverse(o.to))) else {
            return (at, way);
        };
        way.push(*real);
        at = real.to;
    }
}
