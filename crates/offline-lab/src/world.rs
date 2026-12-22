//! Three places without internet: a village, a market day, a dark city.
//!
//! Radio is a graph: two devices hear each other or not, by distance and
//! chance. Messages may travel through other shops and, if wanted, the
//! phones of people in the street. Distances in metres, times in hours.
//! The numbers are assumptions, not measurements; `main` varies the ones
//! that matter.

use crate::law::{covered, needed, proven_liars};
use crate::rng::Rng;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Village,
    Market,
    City,
}
/// Heard for certain up to `sure`, never beyond `max`, linear between.
#[derive(Debug, Clone, Copy)]
pub struct Radio {
    pub name: &'static str,
    pub sure: f64,
    pub max: f64,
}
pub const PHONES: Radio = Radio {
    name: "phones only",
    sure: 25.0,
    max: 60.0,
};
pub const WIFI: Radio = Radio {
    name: "+ Wi-Fi",
    sure: 50.0,
    max: 120.0,
};
pub const LORA: Radio = Radio {
    name: "+ LoRa",
    sure: 800.0,
    max: 2_500.0,
};
/// Turned down, because a city's air would be full otherwise.
pub const LORA_LOW: Radio = Radio {
    name: "+ LoRa low",
    sure: 200.0,
    max: 400.0,
};
impl Radio {
    fn hears(&self, d: f64, r: &mut Rng) -> bool {
        d < self.max && r.unit() < (self.max - d) / (self.max - self.sure)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Setup {
    pub kind: Kind,
    pub radio: Radio,
    /// City: part of the 1,000 shops per square kilometre that take part.
    pub adoption: f64,
    /// Phones in the street that pass messages on, per square kilometre.
    pub helpers: f64,
    /// Money a person has locked, as a multiple of what he plans to spend.
    pub pocket: f64,
    /// Part of the phones with a chip lock: poor, middle, rich.
    pub chips: [f64; 3],
    /// Part of purchases in shops the wallet did not expect.
    pub surprise: f64,
    /// A jammer in the middle of the place with this reach.
    pub jam: f64,
    pub hours: f64,
    /// Bond of one shop. Some of a circle's bonds stand behind its notes in
    /// other circles, see [`World::behind`]; 0 switches this off.
    pub bond: f64,
    /// Wallets may lock 3 or 5 times deposits where a circle is hard to
    /// hear.
    pub deposits: bool,
    /// A shop outside the note's circle also asks its own circle, which
    /// writes the note down (Claim 10).
    pub home_too: bool,
    /// Notes are locked for a circle of twelve that the chain draws from
    /// this many neighbouring shops; 0: for the circles shops formed.
    pub drawn: usize,
    /// Liars a drawn circle of twelve allows for: 2 asks for 8 echoes, 4
    /// for 9, 6 for 10, 8 for 11.
    pub strict: u32,
    /// Smallest circle whose notes a shop outside takes.
    pub least: u32,
}
impl Setup {
    pub fn new(kind: Kind, radio: Radio) -> Self {
        Self {
            kind,
            radio,
            adoption: 0.3,
            helpers: 0.0,
            pocket: 2.0,
            chips: [0.3, 0.6, 0.9],
            surprise: match kind {
                Kind::Village => 0.2,
                Kind::Market | Kind::City => 0.5,
            },
            jam: 0.0,
            hours: match kind {
                Kind::Village | Kind::Market => 8.0,
                Kind::City => 12.0,
            },
            bond: 0.0,
            deposits: true,
            home_too: false,
            drawn: 0,
            least: 2,
            strict: 2,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Shop {
    pub x: f64,
    pub y: f64,
    /// Its device goes dark at this hour.
    pub dies: f64,
}
#[derive(Debug, Clone)]
pub struct Circle {
    pub members: Vec<usize>,
    pub s: u32,
}
impl Circle {
    pub fn n(&self) -> u32 {
        self.members.len() as u32
    }
}
/// Liars a circle allows for (proposal in the document).
pub fn allowance(n: usize) -> u32 {
    match n {
        0..=1 => 0,
        2..=11 => 1,
        12..=19 => 2,
        _ => 3,
    }
}
pub const MAX_CIRCLE: usize = 12;
/// Copies the lock can pay, for no deposit, three times, five times.
pub const MS: [u32; 3] = [1, 3, 5];
const DAYS: usize = 10;

pub struct World {
    pub set: Setup,
    pub side: f64,
    pub shops: Vec<Shop>,
    /// Who hears whom on an ordinary day.
    pub links: Vec<Vec<usize>>,
    /// Shops with the same number reach each other through others.
    pub group: Vec<usize>,
    /// The circles notes are locked for.
    pub circles: Vec<Circle>,
    /// The circles shops formed themselves. The same, unless drawn.
    pub homes: Vec<Circle>,
    /// Drawn circles: the shops each was drawn from.
    pub pools: Vec<Vec<usize>>,
    /// The home of a shop, if any.
    pub own: Vec<Option<usize>>,
    /// Circles whose notes a shop takes: its own and up to two more it
    /// hears well.
    pub takes: Vec<Vec<usize>>,
    /// How often the law held on ordinary days, by shop and by place in
    /// `takes`, for the three `m`.
    pub usual: Vec<Vec<[f64; 3]>>,
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn law_of(circle: &Circle, j: usize, m: u32, heard: &[bool]) -> bool {
    let own = circle.members.contains(&j);
    let others = circle.members.iter().filter(|m| **m != j && heard[**m]);
    // A name is good only in the hands of the one who is named: a circle
    // of one has no room for a liar.
    (own || circle.s > 0) && covered(circle.n(), m, own, others.count() as u32, circle.s)
}

impl World {
    pub fn new(set: Setup, r: &mut Rng) -> Self {
        let mut at: Vec<(f64, f64)> = Vec::new();
        let side = match set.kind {
            Kind::Village => {
                // Seven shops around the square, five on farms and roads.
                for i in 0..12 {
                    let far = if i < 7 {
                        r.between(0.0, 80.0)
                    } else {
                        r.between(150.0, 900.0)
                    };
                    let turn = r.unit() * std::f64::consts::TAU;
                    at.push((900.0 + far * turn.cos(), 900.0 + far * turn.sin()));
                }
                1_800.0
            }
            Kind::Market => {
                for i in 0..100 {
                    at.push((f64::from(i % 10) * 10.0, f64::from(i / 10) * 10.0));
                }
                100.0
            }
            Kind::City => {
                for _ in 0..(1_000.0 * set.adoption) as usize {
                    at.push((r.unit() * 1_000.0, r.unit() * 1_000.0));
                }
                1_000.0
            }
        };
        let shops: Vec<Shop> = at
            .iter()
            .map(|p| Shop {
                x: p.0,
                y: p.1,
                dies: r.between(6.0, 24.0),
            })
            .collect();
        let n = shops.len();
        let mut links = vec![Vec::new(); n];
        for a in 0..n {
            for b in a + 1..n {
                if set.radio.hears(dist(at[a], at[b]), r) {
                    links[a].push(b);
                    links[b].push(a);
                }
            }
        }
        let mut w = Self {
            set,
            side,
            shops,
            links,
            group: vec![usize::MAX; n],
            circles: Vec::new(),
            homes: Vec::new(),
            pools: Vec::new(),
            own: vec![None; n],
            takes: Vec::new(),
            usual: Vec::new(),
        };
        w.find_groups();
        w.form_circles(r);
        w.homes = w.circles.clone();
        if set.kind == Kind::Market && (set.home_too || set.drawn > 0) {
            w.homes = w.neighbours(MAX_CIRCLE);
        }
        if set.drawn > 0 {
            w.draw(r);
        }
        for (c, circle) in w.homes.iter().enumerate() {
            for m in &circle.members {
                w.own[*m] = Some(c);
            }
        }
        w.measure(r);
        w
    }
    pub fn at(&self, i: usize) -> (f64, f64) {
        (self.shops[i].x, self.shops[i].y)
    }

    fn find_groups(&mut self) {
        for i in 0..self.shops.len() {
            if self.group[i] != usize::MAX {
                continue;
            }
            let mut todo = vec![i];
            self.group[i] = i;
            while let Some(a) = todo.pop() {
                for b in self.links[a].clone() {
                    if self.group[b] == usize::MAX {
                        self.group[b] = i;
                        todo.push(b);
                    }
                }
            }
        }
    }
    /// Neighbours who hear each other sign for each other, up to twelve.
    /// A market has one circle of twelve stalls everybody knows.
    fn form_circles(&mut self, r: &mut Rng) {
        let n = self.shops.len();
        if self.set.kind == Kind::Market {
            let mut all: Vec<usize> = (0..n).collect();
            r.shuffle(&mut all);
            all.truncate(MAX_CIRCLE);
            self.circles.push(Circle {
                s: allowance(all.len()),
                members: all,
            });
            return;
        }
        self.circles = self.neighbours(MAX_CIRCLE);
    }
    /// Shops that reach each other, nearest first, in groups up to `most`.
    fn neighbours(&self, most: usize) -> Vec<Circle> {
        let n = self.shops.len();
        let mut out = Vec::new();
        let mut free = vec![true; n];
        for i in 0..n {
            if !free[i] {
                continue;
            }
            // Nearest first, through shops that still have no circle.
            let mut members = vec![i];
            free[i] = false;
            let mut k = 0;
            while k < members.len() && members.len() < most {
                let a = self.at(members[k]);
                let mut near = self.links[members[k]].clone();
                near.sort_by(|p, q| dist(a, self.at(*p)).total_cmp(&dist(a, self.at(*q))));
                for b in near {
                    if free[b] && members.len() < most {
                        free[b] = false;
                        members.push(b);
                    }
                }
                k += 1;
            }
            out.push(Circle {
                s: allowance(members.len()),
                members,
            });
        }
        out
    }
    /// One circle of twelve by lot from every group of `set.drawn`
    /// neighbours.
    fn draw(&mut self, r: &mut Rng) {
        self.circles.clear();
        for pool in self.neighbours(self.set.drawn) {
            let mut members = pool.members.clone();
            r.shuffle(&mut members);
            members.truncate(MAX_CIRCLE);
            self.circles.push(Circle {
                s: match members.len() {
                    MAX_CIRCLE => self.set.strict,
                    n => allowance(n),
                },
                members,
            });
            self.pools.push(pool.members);
        }
    }

    /// Which shops hear a call from shop `from` at hour `t`, and can
    /// answer. Every use of a link fails with 3%.
    pub fn hearers(&self, from: usize, t: f64, street: &Street, r: &mut Rng) -> Vec<bool> {
        self.hearers_and_way(from, t, street, r).0
    }
    /// Also who passed the call to whom.
    pub fn hearers_and_way(
        &self,
        from: usize,
        t: f64,
        street: &Street,
        r: &mut Rng,
    ) -> (Vec<bool>, Vec<usize>) {
        let n = self.shops.len();
        let mut way = vec![usize::MAX; n + street.at.len()];
        let mut seen = vec![false; n + street.at.len()];
        let mid = (self.side / 2.0, self.side / 2.0);
        let deaf = |i: usize| {
            let p = if i < n { self.at(i) } else { street.at[i - n] };
            (i < n && t > self.shops[i].dies) || dist(p, mid) < self.set.jam
        };
        seen[from] = true;
        if !deaf(from) {
            // Nearest first, so that the ways are short.
            let mut todo = std::collections::VecDeque::from([from]);
            while let Some(a) = todo.pop_front() {
                let own: &[usize] = if a < n { &self.links[a] } else { &[] };
                let extra: &[usize] = street.links.get(a).map_or(&[], |v| v);
                for b in own.iter().chain(extra) {
                    if !seen[*b] && !deaf(*b) && r.unit() < 0.97 {
                        seen[*b] = true;
                        way[*b] = a;
                        todo.push_back(*b);
                    }
                }
            }
        }
        seen.truncate(n);
        (seen, way)
    }
    /// Sendings for one payment: every device that must forward the call
    /// to a heard member of these circles sends once, every echo is sent
    /// once per step back.
    pub fn sendings(&self, circles: &[usize], j: usize, heard: &[bool], way: &[usize]) -> u64 {
        let mut forward = std::collections::BTreeSet::new();
        let mut back = 0;
        for c in circles {
            for m in self.circles[*c].members.iter().filter(|m| heard[**m]) {
                let mut at = *m;
                while at != j && way[at] != usize::MAX {
                    at = way[at];
                    forward.insert(at);
                    back += 1;
                }
            }
        }
        forward.len() as u64 + back
    }
    pub fn law(&self, c: usize, j: usize, m: u32, heard: &[bool]) -> bool {
        let circle = &self.circles[c];
        let inside = circle.members.contains(&j);
        (inside || circle.n() >= self.set.least) && law_of(circle, j, m, heard)
    }
    /// The shop's own circle hears it well enough to remember for it. A
    /// shop without neighbours is a circle of one and remembers itself.
    pub fn home(&self, j: usize, heard: &[bool]) -> bool {
        self.own[j].is_none_or(|b| law_of(&self.homes[b], j, 1, heard))
    }

    /// What stands behind the notes of circle `a` in all other circles:
    /// the bonds of the fewest liars who can make the law fail. So only
    /// liars ever pay, never the honest members.
    pub fn behind(&self, a: usize) -> f64 {
        let c = &self.circles[a];
        let echoes = needed(c.n(), 1, c.s).unwrap_or(0);
        f64::from(proven_liars(c.n(), echoes)) * self.set.bond
    }
    /// The part of it set aside for circle `b`, by its number of shops.
    pub fn share(&self, a: usize, b: usize) -> f64 {
        let (na, nb) = (self.circles[a].n(), self.homes[b].n());
        let others = self.shops.len() as f64 - f64::from(na);
        self.behind(a) * f64::from(nb) / others.max(1.0)
    }

    /// Ordinary days, before the event: which circles does a shop hear
    /// well enough to take their notes?
    fn measure(&mut self, r: &mut Rng) {
        let calm = Street::default();
        for j in 0..self.shops.len() {
            let near: Vec<usize> = (0..self.circles.len())
                .filter(|c| {
                    let m = &self.circles[*c].members;
                    m.iter().any(|m| self.group[*m] == self.group[j])
                })
                .collect();
            let mut good = vec![[0.0; 3]; near.len()];
            for _ in 0..DAYS {
                let heard = self.hearers(j, 0.0, &calm, r);
                for (g, c) in good.iter_mut().zip(&near) {
                    for (g, m) in g.iter_mut().zip(MS) {
                        if self.law(*c, j, m, &heard) {
                            *g += 1.0 / DAYS as f64;
                        }
                    }
                }
            }
            let own = |i: usize| self.circles[near[i]].members.contains(&j);
            let mut order: Vec<usize> = (0..near.len()).collect();
            order.retain(|i| own(*i) || good[*i][2] > 0.8);
            order.sort_by_key(|i| (!own(*i), 100 - (good[*i][0] * 100.0) as i32));
            order.truncate(3);
            self.takes.push(order.iter().map(|i| near[*i]).collect());
            self.usual.push(order.iter().map(|i| good[*i]).collect());
        }
    }
}

/// Phones in the street that pass messages on, for half an hour.
#[derive(Default)]
pub struct Street {
    pub at: Vec<(f64, f64)>,
    /// Extra links, by node: shops first, then helpers.
    pub links: Vec<Vec<usize>>,
}
impl Street {
    pub fn new(w: &World, r: &mut Rng) -> Self {
        let count = (w.set.helpers * (w.side / 1_000.0).powi(2)) as usize;
        let at: Vec<(f64, f64)> = (0..count)
            .map(|_| (r.unit() * w.side, r.unit() * w.side))
            .collect();
        let n = w.shops.len();
        let mut links = vec![Vec::new(); n + count];
        for (i, p) in at.iter().enumerate() {
            for j in 0..n + i {
                let q = if j < n { w.at(j) } else { at[j - n] };
                if PHONES.hears(dist(*p, q), r) {
                    links[n + i].push(j);
                    links[j].push(n + i);
                }
            }
        }
        Self { at, links }
    }
}

/// Where a wallet has put its money.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Home {
    /// A circle, with `m` copies paid by the lock.
    Circle(usize, u32),
    Name(usize),
    Chip,
}
#[derive(Debug, Clone, Copy)]
pub struct Part {
    pub home: Home,
    /// What can be spent from it, not counting the deposit.
    pub left: f64,
}
pub struct Person {
    pub class: usize,
    pub chip: bool,
    pub plan: f64,
    /// Liking for each shop, sums to 1.
    pub taste: Vec<f64>,
    pub parts: Vec<Part>,
    /// The same money under today's rule.
    pub today: f64,
}
/// Planned spending of the day by class, and share of people.
pub const PLAN: [f64; 3] = [10.0, 30.0, 100.0];
const PEOPLE: [f64; 3] = [0.4, 0.4, 0.2];
/// Most a stranger's chip is good for at once, and in all.
pub const CHIP_ONCE: f64 = 25.0;
const CHIP_ALL: f64 = 100.0;

impl Person {
    pub fn new(w: &World, r: &mut Rng) -> Self {
        let class = r.pick(&PEOPLE).unwrap_or(0);
        let home = (r.unit() * w.side, r.unit() * w.side);
        // Favourite shops: near ones first with some taste; visits by
        // rank as 1, 1/2, 1/3 ... (measured exponents: 0.80 and 1.13).
        let mut rank: Vec<(f64, usize)> = (0..w.shops.len())
            .map(|j| {
                let far = match w.set.kind {
                    Kind::Market => 1.0,
                    Kind::Village => 300.0 + dist(home, w.at(j)),
                    Kind::City => 50.0 + dist(home, w.at(j)),
                };
                (far * r.between(0.3, 1.0), j)
            })
            .collect();
        rank.sort_by(|a, b| a.0.total_cmp(&b.0));
        let sum: f64 = (1..=rank.len()).map(|k| 1.0 / k as f64).sum();
        let mut taste = vec![0.0; w.shops.len()];
        for (k, (_, j)) in rank.iter().enumerate() {
            taste[*j] = 1.0 / ((k + 1) as f64 * sum);
        }
        let mut p = Self {
            class,
            chip: r.chance(w.set.chips[class]),
            plan: PLAN[class] * r.between(0.6, 1.4),
            taste,
            parts: Vec::new(),
            today: 0.0,
        };
        p.fill(w, p.plan * w.set.pocket);
        p
    }
    /// Spread `money` before the internet goes away.
    fn fill(&mut self, w: &World, money: f64) {
        // Today a chip phone locks 4 to spend 1, another phone 6.
        self.today = money / if self.chip { 4.0 } else { 6.0 };
        let mut rest = money;
        if self.chip {
            let left = (0.3 * money).min(CHIP_ALL);
            self.parts.push(Part {
                home: Home::Chip,
                left,
            });
            rest -= left;
        }
        // For every shop the cheapest home that works there on most days.
        let mut want: Vec<(Home, f64)> = Vec::new();
        for (j, liking) in self.taste.iter().enumerate() {
            let mut best = Home::Name(j);
            let many = if w.set.deposits { MS.len() } else { 1 };
            'found: for (k, m) in MS.iter().enumerate().take(many) {
                for (c, usual) in w.takes[j].iter().zip(&w.usual[j]) {
                    if w.circles[*c].members.len() > 1 && usual[k] >= 0.9 {
                        best = Home::Circle(*c, *m);
                        break 'found;
                    }
                }
            }
            match want.iter_mut().find(|e| e.0 == best) {
                Some(e) => e.1 += liking,
                None => want.push((best, *liking)),
            }
        }
        want.sort_by(|a, b| b.1.total_cmp(&a.1));
        want.truncate(6);
        let all: f64 = want.iter().map(|e| e.1).sum();
        for (home, share) in want {
            let locked = rest * share / all;
            let left = match home {
                Home::Circle(_, m) if m > 1 => locked / f64::from(m + 1),
                _ => locked,
            };
            self.parts.push(Part { home, left });
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Tally {
    pub tries: u32,
    pub covered: u32,
    pub named: u32,
    pub chip: u32,
    /// He has money, but not for this shop.
    pub elsewhere: u32,
    /// The circle was not heard well enough.
    pub quiet: u32,
    /// Too little left in all.
    pub empty: u32,
    pub today: u32,
    /// Today's rule if notes never aged.
    pub ageless: u32,
    /// Purchases where the shop heard enough of some circle, whatever the
    /// buyer's money: no deposit, three times, five times.
    pub hear: [u32; 3],
    /// The same for seven fixed keepers and five votes.
    pub keepers: u32,
    /// Devices that had to send so that one payment was made: the call
    /// forwarded to the circle, and its echoes back.
    pub sends: u64,
}
impl Tally {
    pub fn ok(&self) -> u32 {
        self.covered + self.named + self.chip
    }
    pub fn share(&self, x: u32) -> f64 {
        100.0 * f64::from(x) / f64::from(self.tries.max(1))
    }
    pub fn add(&mut self, o: &Self) {
        self.tries += o.tries;
        self.covered += o.covered;
        self.named += o.named;
        self.chip += o.chip;
        self.elsewhere += o.elsewhere;
        self.quiet += o.quiet;
        self.empty += o.empty;
        self.today += o.today;
        self.ageless += o.ageless;
        for (a, b) in self.hear.iter_mut().zip(o.hear) {
            *a += b;
        }
        self.keepers += o.keepers;
        self.sends += o.sends;
    }
}

/// Used shares, by the note's circle and the shop's circle.
pub type Shares = std::collections::BTreeMap<(usize, usize), f64>;

/// How a payment of `price` in shop `j` is made: names first, they need
/// nobody; then circles; the chip last. Uses up the parts if it works.
/// The error says whether a circle was too quiet.
///
/// A stranger's circle is taken if its echoes satisfy the law and the
/// shop's own circle, by the law without deposit, writes down the use of
/// the share set aside for it.
pub fn pay(
    w: &World,
    p: &mut Person,
    j: usize,
    price: f64,
    heard: &[bool],
    used: &mut Shares,
) -> Result<Home, bool> {
    let mut quiet = false;
    let mut plan: Vec<(usize, f64)> = Vec::new();
    let mut need = price;
    let mut most = (0.0, Home::Chip);
    let mut order: Vec<usize> = (0..p.parts.len()).collect();
    order.sort_by_key(|i| match p.parts[*i].home {
        Home::Name(_) => 0,
        Home::Circle(..) => 1,
        Home::Chip => 2,
    });
    for i in order {
        let part = p.parts[i];
        if need <= 1e-9 || part.left <= 1e-9 {
            continue;
        }
        let mut most_here = f64::MAX;
        let good = match part.home {
            Home::Name(k) => k == j,
            Home::Circle(c, m) => {
                let known = w.takes[j].contains(&c);
                let inside = w.circles[c].members.contains(&j);
                let ok = w.law(c, j, m, heard) && (!w.set.home_too || inside || w.home(j, heard));
                quiet |= known && !ok;
                match w.own[j] {
                    _ if known || !ok => {}
                    Some(_) if !w.home(j, heard) => most_here = 0.0,
                    Some(b) => {
                        let gone = used.get(&(c, b)).copied().unwrap_or(0.0);
                        most_here = (w.share(c, b) - gone).max(0.0);
                    }
                    _ => most_here = 0.0,
                }
                ok
            }
            Home::Chip => need <= CHIP_ONCE,
        };
        if good && most_here > 1e-9 {
            let take = need.min(part.left).min(most_here);
            if take > most.0 {
                most = (take, part.home);
            }
            plan.push((i, take));
            need -= take;
        }
    }
    if need > 1e-9 {
        return Err(quiet);
    }
    for (i, take) in plan {
        p.parts[i].left -= take;
        if let (Home::Circle(c, _), Some(b)) = (p.parts[i].home, w.own[j]) {
            if !w.takes[j].contains(&c) {
                *used.entry((c, b)).or_default() += take;
            }
        }
    }
    Ok(most.1)
}

/// The shop somebody walks into at hour `t`.
pub fn choose(w: &World, p: &Person, t: f64, r: &mut Rng) -> Option<usize> {
    let alive = |j: usize| t <= w.shops[j].dies;
    let weights: Vec<f64> = if r.chance(w.set.surprise) {
        let here = (r.unit() * w.side, r.unit() * w.side);
        (0..w.shops.len())
            .map(|j| match (alive(j), w.set.kind) {
                (false, _) => 0.0,
                (_, Kind::Market) => 1.0,
                _ => 1.0 / (100.0 + dist(here, w.at(j))).powi(2),
            })
            .collect()
    } else {
        let t = &p.taste;
        (0..w.shops.len())
            .map(|j| if alive(j) { t[j] } else { 0.0 })
            .collect()
    };
    r.pick(&weights)
}

/// One day without internet, three purchases a person, by class.
pub fn day(set: Setup, people: usize, r: &mut Rng) -> [Tally; 3] {
    let w = World::new(set, r);
    let mut folk: Vec<Person> = (0..people).map(|_| Person::new(&w, r)).collect();
    let mut buys: Vec<(f64, usize)> = (0..people * 3)
        .map(|k| (r.unit() * set.hours, k % people))
        .collect();
    buys.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = [Tally::default(); 3];
    let mut street = Street::default();
    let mut slot = -1;
    let mut used = Shares::new();
    for (t, who) in buys {
        if set.helpers > 0.0 && (t * 2.0) as i32 != slot {
            slot = (t * 2.0) as i32;
            street = Street::new(&w, r);
        }
        let p = &mut folk[who];
        let Some(j) = choose(&w, p, t, r) else {
            continue;
        };
        let price = p.plan / 3.0 * r.between(0.5, 1.5);
        let (heard, way) = w.hearers_and_way(j, t, &street, r);
        let c = &mut out[p.class];
        c.tries += 1;
        let ask: Vec<usize> = w.takes[j].first().copied().into_iter().collect();
        c.sends += w.sendings(&ask, j, &heard, &way);
        // Today: 25 for 30 minutes without a chip; with one 100, after the
        // first hour half of it every 30 minutes, dead after six hours.
        if p.today >= price {
            p.today -= price;
            c.ageless += 1;
            let (limit, life) = if p.chip {
                (100.0 * 0.5f64.powf(((t - 1.0) / 0.5).max(0.0)), 6.0)
            } else {
                (25.0, 0.5)
            };
            c.today += u32::from(price <= limit && t < life);
        }
        let near = &w.takes[j];
        for (hear, m) in c.hear.iter_mut().zip(MS) {
            let big = |c: &&usize| w.circles[**c].members.len() > 1;
            let any = near.iter().filter(big).any(|c| w.law(*c, j, m, &heard));
            *hear += u32::from(any);
        }
        c.keepers += u32::from(near.iter().any(|c| {
            let m = &w.circles[*c].members;
            m.len() >= 7 && m.iter().take(7).filter(|k| heard[**k]).count() >= 5
        }));
        let left: f64 = p.parts.iter().map(|x| x.left).sum();
        match pay(&w, p, j, price, &heard, &mut used) {
            Ok(Home::Circle(..)) => c.covered += 1,
            Ok(Home::Name(_)) => c.named += 1,
            Ok(Home::Chip) => c.chip += 1,
            Err(_) if left < price => c.empty += 1,
            Err(true) => c.quiet += 1,
            Err(false) => c.elsewhere += 1,
        }
    }
    out
}

/// A dark week in a village. Every evening the shops pay most of what
/// they took to people who work for them or bring goods, in the same
/// money. Returns the part of purchases that went through, day by day.
/// Without `pass_on` a note changes hands once, as today.
pub fn week(set: Setup, people: usize, pass_on: bool, r: &mut Rng) -> Vec<f64> {
    let w = World::new(set, r);
    let mut folk: Vec<Person> = (0..people).map(|_| Person::new(&w, r)).collect();
    let calm = Street::default();
    let mut used = Shares::new();
    // What a shop holds for its circle and can hand on.
    let mut till = vec![0.0; w.shops.len()];
    let mut out = Vec::new();
    for _ in 0..7 {
        let (mut ok, mut tries) = (0u32, 0u32);
        for p in &mut folk {
            let Some(j) = choose(&w, p, 0.0, r) else {
                continue;
            };
            let price = p.plan / 3.0 * r.between(0.5, 1.5);
            let heard = w.hearers(j, 0.0, &calm, r);
            tries += 1;
            if pay(&w, p, j, price, &heard, &mut used).is_ok() {
                ok += 1;
                till[j] += price;
            }
        }
        out.push(100.0 * f64::from(ok) / f64::from(tries.max(1)));
        if !pass_on {
            continue;
        }
        for (j, held) in till.iter_mut().enumerate() {
            let heard = w.hearers(j, 0.0, &calm, r);
            let Some(c) = w.takes[j]
                .iter()
                .find(|c| w.circles[**c].members.contains(&j))
                .copied()
                .filter(|c| w.circles[*c].n() > 1 && w.law(*c, j, 1, &heard))
            else {
                continue;
            };
            // Ten people get the shop's money of the day but a tenth.
            let each = *held * 0.9 / 10.0;
            *held *= 0.1;
            for _ in 0..10 {
                let p = &mut folk[r.below(people)];
                let home = Home::Circle(c, 1);
                match p.parts.iter_mut().find(|x| x.home == home) {
                    Some(x) => x.left += each,
                    None => p.parts.push(Part { home, left: each }),
                }
            }
        }
    }
    out
}
