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

/// Claim 9: all notes of one circle together, closed on the bonds of the
/// liars. Payees are members. No number of liars is assumed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closing {
    /// By note and payee: what he gets, from the note or the bonds.
    pub paid: BTreeMap<(u32, u32), u64>,
    /// By note and payee: what he should get and the bonds do not cover.
    pub short: BTreeMap<(u32, u32), u64>,
    pub liars: BTreeSet<u32>,
    /// Left of the liars' bonds.
    pub rest: u64,
}
/// A payment of one note: `to` is the shop that is paid, `heard` the shops
/// whose signed echo the chain has for it, his own included.
#[derive(Debug, Clone)]
pub struct Paid {
    pub to: u32,
    pub heard: BTreeSet<u32>,
}
/// `notes`: value and payments. A payment has a claim if at least `a`
/// shops signed for it and the payee himself echoed no other payment of
/// this note. The claim with the most echoes given once gets the note, the
/// other claims the bonds of all shops that echoed twice.
pub fn close(notes: &[(u64, Vec<Paid>)], a: u32, bond: u64) -> Closing {
    let mut out = Closing::default();
    let mut due: BTreeMap<(u32, u32), u64> = BTreeMap::new();
    for (note, (value, pays)) in notes.iter().enumerate() {
        let note = note as u32;
        let times = |shop: u32| pays.iter().filter(|p| p.heard.contains(&shop)).count();
        for p in pays {
            out.liars.extend(p.heard.iter().filter(|s| times(**s) > 1));
        }
        let claim =
            |p: &&Paid| p.heard.len() >= a as usize && p.heard.contains(&p.to) && times(p.to) == 1;
        let count = |p: &Paid| p.heard.iter().filter(|s| times(**s) == 1).count();
        let best = pays
            .iter()
            .max_by_key(|p| (claim(p), count(p), Reverse(p.to)));
        if let Some(best) = best {
            out.paid.insert((note, best.to), *value);
            for p in pays.iter().filter(claim).filter(|p| p.to != best.to) {
                due.insert((note, p.to), *value);
            }
        }
    }
    let pot = out.liars.len() as u64 * bond;
    let all: u64 = due.values().sum();
    for (who, value) in due {
        // Equal shares if the bonds are too small.
        let got = if all <= pot { value } else { value * pot / all };
        out.paid.insert(who, got);
        if got < value {
            out.short.insert(who, value - got);
        }
    }
    out.rest = pot - pot.min(all);
    out
}
