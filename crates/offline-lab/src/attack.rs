//! The owner's case and its bigger brothers: a note made on the spot,
//! then copies in one shop after another, by one thief or a gang, with
//! or without a jammer, liars, a broken chip.

use crate::law::{most_payees, needed, Terms};
use crate::rng::Rng;
use crate::settle::{settle, Lock};
use crate::today;
use crate::world::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    /// Docs/OFFLINE.md without a chip: 5 times bond, 30 minutes.
    Plain,
    /// The same with a chip that was broken: 3 times bond, 6 hours.
    Chip,
    /// "Nobody objects" counts as yes.
    Shout,
    /// Seven keepers, five votes; with fewer and no objection the bond of
    /// 5 times, for 30 minutes.
    Island,
    /// The echo law with this deposit.
    Echo(u32),
    /// Second lock of the echo note, chip broken: no deposit, strangers.
    BrokenChip,
}
#[derive(Debug, Clone, Copy)]
pub struct Gang {
    /// Each of them is in a new shop every six minutes.
    pub people: usize,
    /// Members of the circle who echo everybody and never warn.
    pub liars: usize,
    /// Honest warnings are lost, echoes are not: the worst radio.
    pub mute_warnings: bool,
    pub hours: f64,
    /// The liars are shops the thief planted in the circle: boxes that
    /// stood in drawers long enough to be signed in, and that the gang
    /// now carries along. Every victim hears them, and they are never
    /// paid themselves. Where circles are drawn, `liars` counts his shops
    /// among those the circle was drawn from.
    pub planted: bool,
}
/// In notes.
#[derive(Debug, Clone, Copy, Default)]
pub struct Raid {
    pub sold: f64,
    pub net: f64,
    /// What honest shops miss at the end.
    pub lost: f64,
    /// What the bonds of the note's circle pay to other circles.
    pub bonds: f64,
    /// Sold to shops of the note's circle, and to others.
    pub inside: f64,
    pub outside: f64,
    /// Crooks in the note's circle, and the most that Claims 9 and 10
    /// allow him to sell with them.
    pub crooks: f64,
    pub bound: f64,
}
/// Most honest payees of a note of `circle` with these crooks.
fn bound(w: &World, circle: usize, crooks: &[usize]) -> f64 {
    let most = |c: &Circle| {
        let p = c.members.iter().filter(|m| crooks.contains(m)).count() as u32;
        let a = needed(c.n(), 1, c.s).unwrap_or(c.n());
        (p < a, most_payees(c.n(), a, p, true).unwrap_or(0))
    };
    let (safe, inside) = most(&w.circles[circle]);
    if safe {
        return f64::from(inside);
    }
    if !w.set.home_too {
        return f64::INFINITY;
    }
    // Everybody else has his own circle to remind him.
    let homes: u32 = w.homes.iter().map(|h| most(h).1).sum();
    let homes = if w.circles[circle].n() < w.set.least {
        0
    } else {
        homes
    };
    f64::from(inside + homes)
}
/// The note, in BHRAM. Matters only for the shares of bonds.
pub const NOTE: f64 = 10.0;

/// Visitors carry word from shop to shop: every shop gets this many an
/// hour from another shop near by.
const CARRIERS: f64 = 6.0;

struct Word {
    /// Shops that know the note was used.
    knows: Vec<bool>,
}
impl Word {
    /// Six minutes of people walking about, in both directions.
    fn spread(&mut self, w: &World, r: &mut Rng) {
        let n = self.knows.len();
        for j in 0..n {
            if r.chance(CARRIERS * 0.1) {
                let from = r.below(n);
                let (a, b) = (w.at(j), w.at(from));
                let near = 1.0 / (1.0 + ((a.0 - b.0).hypot(a.1 - b.1) / 300.0).powi(2));
                if r.chance(near) && (self.knows[from] || self.knows[j]) {
                    self.knows[from] = true;
                    self.knows[j] = true;
                }
            }
        }
    }
}

/// One note, one evening. The gang walks the shops in the order `route`.
pub fn raid(w: &World, rule: Rule, g: &Gang, route: &[usize], r: &mut Rng) -> Raid {
    let n = w.shops.len();
    let calm = Street::default();
    let mut word = Word {
        knows: vec![false; n],
    };
    // The circle the note is made for: the one most shops of the route
    // take. Its first members are the liars.
    let mut circle = (0..w.circles.len())
        .max_by_key(|c| route.iter().filter(|j| w.takes[**j].contains(c)).count())
        .unwrap_or(0);
    let mut crooks: Vec<usize> = w.circles[circle].members.clone();
    if g.planted && w.set.drawn > 0 {
        crooks = w.pools[circle].clone();
        r.shuffle(&mut crooks);
    }
    crooks.truncate(g.liars);
    if g.planted && w.set.drawn > 0 {
        // He goes where the lot favoured him.
        circle = (0..w.circles.len())
            .max_by_key(|c| {
                let m = &w.circles[*c].members;
                (
                    m.iter().filter(|x| crooks.contains(x)).count(),
                    *c == circle,
                )
            })
            .unwrap_or(circle);
    }
    let members = &w.circles[circle].members;
    let keepers: Vec<usize> = members.iter().take(7).copied().collect();
    let terms = match rule {
        Rule::Echo(0) => Terms::NOTE_ONLY,
        Rule::Echo(d) => Terms::deposit(d),
        _ => Terms::NOTE_ONLY,
    };
    let mut first: Vec<Option<u32>> = vec![None; n];
    let mut echoes: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut accepted: Vec<u32> = Vec::new();
    // Taken by shops of other circles, on the bonds behind the note.
    let mut on_bonds: BTreeSet<u32> = BTreeSet::new();
    let mut used = Shares::new();
    let (mut inside, mut outside) = (0.0, 0.0);
    let mut finals = 0;
    let mut bonded = 0;
    let steps = (g.hours * 10.0).ceil() as usize;
    for (step, visit) in route.chunks(g.people.max(1)).take(steps).enumerate() {
        let t = step as f64 * 0.1;
        // Everybody of the gang pays in the same moment.
        let mut heard: Vec<Vec<bool>> = visit.iter().map(|j| w.hearers(*j, t, &calm, r)).collect();
        if g.planted {
            for h in heard.iter_mut() {
                for m in &crooks {
                    h[*m] = true;
                }
            }
        }
        let id = |k: usize| (step * g.people.max(1) + k) as u32;
        let mut warned = vec![false; visit.len()];
        let mut got = vec![0u32; visit.len()];
        let mut echoed = vec![vec![false; n]; visit.len()];
        let mut asks: Vec<(usize, usize)> = Vec::new();
        for (k, h) in heard.iter().enumerate() {
            let voters = if rule == Rule::Island {
                &keepers
            } else {
                members
            };
            asks.extend(voters.iter().filter(|m| h[**m]).map(|m| (k, *m)));
            let own = w.own[visit[k]].filter(|_| w.set.home_too);
            let home = own.map_or(&[][..], |b| &w.homes[b].members);
            let more = home.iter().filter(|m| h[**m] && !voters.contains(m));
            asks.extend(more.map(|m| (k, *m)));
        }
        r.shuffle(&mut asks);
        for (k, m) in asks {
            let liar = crooks.contains(&m) && visit[k] != m;
            if liar || first[m].is_none_or(|c| c == id(k)) {
                first[m].get_or_insert(id(k));
                echoed[k][m] = true;
                if members.contains(&m) {
                    echoes.insert((place_of(members, m), id(k)));
                    got[k] += 1;
                }
            } else {
                warned[k] = true;
            }
        }
        for (k, j) in visit.iter().enumerate() {
            if t > w.shops[*j].dies || (g.planted && crooks.contains(j)) {
                continue;
            }
            let own = members.contains(j);
            let others =
                got[k] - u32::from(own && echoes.contains(&(place_of(members, *j), id(k))));
            let warn = warned[k] && !g.mute_warnings;
            let radio_knows = (0..n).any(|x| heard[k][x] && word.knows[x]) && !g.mute_warnings;
            let yes = match rule {
                Rule::Echo(_) => {
                    // His own book must be free, too.
                    let own_free = !own || first[*j] == Some(id(k));
                    // Shops of other circles take it on the bonds behind
                    // it, if their own circle writes that down.
                    let known = w.takes[*j].contains(&circle);
                    let behind = w.own[*j].filter(|b| {
                        let gone = used.get(&(circle, *b)).copied().unwrap_or(0.0);
                        !known && w.home(*j, &echoed[k]) && w.share(circle, *b) - gone >= NOTE
                    });
                    let c = &w.circles[circle];
                    let yes = (known || behind.is_some())
                        && own_free
                        && (own
                            || !w.set.home_too
                            || (first[*j].is_none_or(|x| x == id(k)) && w.home(*j, &echoed[k])))
                        && !warn
                        && (own || (c.s > 0 && c.n() >= w.set.least))
                        && crate::law::covered(c.n(), terms.m(), own, others, c.s);
                    if let (true, Some(b)) = (yes, behind) {
                        *used.entry((circle, b)).or_default() += NOTE;
                        on_bonds.insert(id(k));
                    }
                    yes
                }
                Rule::Island => {
                    let five = got[k] >= 5 && keepers.len() == 7;
                    let fall = t < 0.5 && !warn && !word.knows[*j];
                    finals += u32::from(five);
                    bonded += u32::from(!five && fall);
                    five || fall
                }
                Rule::Plain => t < 0.5 && !radio_knows && !word.knows[*j],
                Rule::Chip => t < 6.0 && !radio_knows && !word.knows[*j],
                Rule::BrokenChip => !radio_knows && !word.knows[*j],
                Rule::Shout => !radio_knows,
            };
            if yes {
                accepted.push(id(k));
                *(if own { &mut inside } else { &mut outside }) += 1.0;
                word.knows[*j] = true;
            }
        }
        word.spread(w, r);
    }
    let sold = accepted.len() as f64;
    let mut out = outcome(
        w,
        rule,
        circle,
        &accepted,
        &echoes,
        &on_bonds,
        (finals, bonded),
    );
    let p = members.iter().filter(|m| crooks.contains(m)).count();
    (out.inside, out.outside, out.crooks) = (inside, outside, p as f64);
    if g.planted && matches!(rule, Rule::Echo(0)) {
        out.bound = bound(w, circle, &crooks);
        assert!(
            sold <= out.bound,
            "{sold} sold, Claims 9 and 10 allow {}",
            out.bound
        );
    }
    out
}
/// What the chain makes of it.
fn outcome(
    w: &World,
    rule: Rule,
    circle: usize,
    accepted: &[u32],
    echoes: &BTreeSet<(u32, u32)>,
    on_bonds: &BTreeSet<u32>,
    (finals, bonded): (u32, u32),
) -> Raid {
    let sold = accepted.len() as f64;
    let terms = match rule {
        Rule::Echo(d) if d > 0 => Terms::deposit(d),
        _ => Terms::NOTE_ONLY,
    };
    match rule {
        Rule::Echo(_) => {
            let lock = Lock {
                n: w.circles[circle].n(),
                value: 1_000,
                terms,
            };
            let mut orders: BTreeSet<u32> = accepted.iter().copied().collect();
            // His own false names take what is left over.
            orders.extend(1_000_000..1_000_010);
            let out = settle(&lock, &orders, echoes);
            let paid = |honest: bool| -> f64 {
                out.paid
                    .iter()
                    .filter(|(p, _)| (**p < 1_000_000) == honest)
                    .map(|(_, v)| *v as f64 / 1_000.0)
                    .sum()
            };
            let short = |o: &&u32| !out.paid.contains_key(*o);
            let bonds = on_bonds.iter().filter(short).count() as f64;
            Raid {
                sold,
                // He signs before the shops answer, so every refused try is
                // one more order against him: the fine is certain.
                net: sold + paid(false) - f64::from(terms.locked()),
                lost: sold - paid(true) - bonds,
                bonds,
                ..Raid::default()
            }
        }
        Rule::Plain | Rule::Chip => {
            let tier = if rule == Rule::Chip {
                today::CHIP
            } else {
                today::PLAIN
            };
            // His false names ask only if that pays; a refused try leaves
            // no signature, so a single sale is no copy.
            let with = |names| today::gain(tier, sold as i64, names) as f64 / 1_000.0;
            let net = with(0).max(if sold > 1.0 { with(100) } else { 0.0 });
            Raid {
                sold,
                // He need not claim if that is worse than going home.
                net,
                lost: if sold > 1.0 { sold } else { 0.0 },
                ..Raid::default()
            }
        }
        Rule::Island => {
            // Six are locked, four burn. A certificate takes the note
            // itself; his false names draw nearly all of the rest.
            let orders = f64::from(finals + bonded);
            let rest = 2.0 - f64::from(finals.min(1));
            let net = if orders > 1.0 {
                orders + rest - 6.0
            } else {
                0.0
            };
            Raid {
                sold,
                net,
                lost: if orders > 1.0 { f64::from(bonded) } else { 0.0 },
                ..Raid::default()
            }
        }
        Rule::Shout | Rule::BrokenChip => Raid {
            sold,
            net: if sold > 1.0 { sold - 1.0 } else { 0.0 },
            lost: (sold - 1.0).max(0.0),
            ..Raid::default()
        },
    }
}
fn place_of(members: &[usize], j: usize) -> u32 {
    members.iter().position(|x| *x == j).unwrap_or(usize::MAX) as u32
}

/// Mean and worst of many raids; the gang tries another route each time.
pub fn raids(set: Setup, rule: Rule, g: &Gang, runs: u64) -> (Raid, Raid) {
    let (mut mean, mut worst) = (Raid::default(), Raid::default());
    worst.net = f64::MIN;
    for seed in 0..runs {
        let mut r = Rng(seed * 104_729 + 5);
        let w = World::new(set, &mut r);
        let mut route: Vec<usize> = (0..w.shops.len()).collect();
        r.shuffle(&mut route);
        let x = raid(&w, rule, g, &route, &mut r);
        mean.sold += x.sold / runs as f64;
        mean.net += x.net / runs as f64;
        mean.lost += x.lost / runs as f64;
        mean.bonds += x.bonds / runs as f64;
        mean.inside += x.inside / runs as f64;
        mean.outside += x.outside / runs as f64;
        mean.crooks += x.crooks / runs as f64;
        worst.inside = worst.inside.max(x.inside);
        worst.outside = worst.outside.max(x.outside);
        worst.crooks = worst.crooks.max(x.crooks);
        worst.bound = worst.bound.max(x.bound);
        worst.sold = worst.sold.max(x.sold);
        worst.net = worst.net.max(x.net);
        worst.lost = worst.lost.max(x.lost);
        worst.bonds = worst.bonds.max(x.bonds);
    }
    (mean, worst)
}

/// Every member of one circle is a crook. Their notes are taken in the
/// other circles only up to the share of their bonds. Returns what the
/// gang sells, what its bonds pay out, and what shops miss.
pub fn crooked_circle(w: &World, asked: f64, r: &mut Rng) -> (f64, f64, f64) {
    let a = (0..w.circles.len())
        .max_by_key(|c| w.circles[*c].members.len())
        .unwrap_or(0);
    let calm = Street::default();
    let mut used = Shares::new();
    let (mut sold, mut lost) = (0.0, 0.0);
    let mut shops: Vec<usize> = (0..w.shops.len()).collect();
    r.shuffle(&mut shops);
    for round in 0..5 {
        for j in &shops {
            if w.own[*j] == Some(a) || w.takes[*j].contains(&a) {
                continue; // these know the crooks and trusted them
            }
            let heard = w.hearers(*j, f64::from(round), &calm, r);
            let mut thief = Person {
                class: 0,
                chip: false,
                plan: asked,
                taste: Vec::new(),
                parts: vec![Part {
                    home: Home::Circle(a, 1),
                    left: 1e9,
                }],
                today: 0.0,
            };
            if pay(w, &mut thief, *j, asked, &heard, &mut used).is_ok() {
                sold += asked;
            }
        }
    }
    let bonds = w.behind(a);
    let mut due = 0.0;
    for ((_, b), x) in &used {
        due += x;
        lost += (x - w.share(a, *b)).max(0.0);
    }
    lost += (due - bonds).max(0.0);
    (sold, due, lost)
}
