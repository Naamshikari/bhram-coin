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
