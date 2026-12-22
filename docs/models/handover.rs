// Check of the epoch rules in docs/ROOT-CAUSE.md by trying every order of events.
//
// One note with two rival payments x and y. With `child` on, payment d spends what x created.
// Three epochs. The crooked members sign everything for everybody and report what suits them.
//
//   rustc -O docs/models/handover.rs -o /tmp/handover
//   /tmp/handover            small cases, all orders, and the same with one rule switched off
//   /tmp/handover big        the case with a changing member list, all orders (about 1 GB)
//   /tmp/handover walk 60    random orders with 7 and 8 members for 60 seconds
//   /tmp/handover final      the protocol of round 2: members never look into old seals (the payee does),
//                            and a confirmation whose proof is missing only holds the note
//   /tmp/handover one        the one-round way: the first count is final, a note with two
//                            payments stays locked and is handed on from seal to seal
//
// With all rules on it must find no fault. With one rule off it must find one,
// otherwise the check proves nothing about that rule.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

const E: usize = 3; // epochs 0, 1, 2
const X: u8 = 1;
const Y: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
struct Page {
    echo: u8,    // 0 nothing, 1 x, 2 y: written once, never changed
    early: bool, // written before the seal of the epoch before was installed
    conf: u8,    // 0 nothing, 1 x, 2 y: this member saw the count of the echoes
    late: bool,  // confirmed after its own report for this epoch (only if a rule is off)
    echo_d: bool,
    conf_d: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
struct M {
    cur: u8,  // epoch the member is in; it has reported for all earlier ones
    inst: u8, // seals 0..inst are installed
    page: [Page; E],
}
const OPEN: u8 = 0; // seal values: still open, note unspent, spent by x, by y, by x and d too
const FREE: u8 = 1;
const SX: u8 = 2;
const SY: u8 = 3;
const SXD: u8 = 4;
const OX: u8 = 5; // one-round way only: no count known; payment x was seen, y was seen, both were seen
const OY: u8 = 6;
const OXY: u8 = 7;

#[derive(Clone, PartialEq, Eq)]
struct S { m: Vec<M>, seal: [u8; E] }

type Key = [u32; 7];
fn pack(s: &S) -> Key {
    let mut k = [0u32; 7];
    for (i, m) in s.m.iter().enumerate() {
        let mut w = m.cur as u32 | (m.inst as u32) << 2;
        for (e, p) in m.page.iter().enumerate() {
            let b = p.echo as u32 | (p.early as u32) << 2 | (p.conf as u32) << 3 | (p.late as u32) << 5
                | (p.echo_d as u32) << 6 | (p.conf_d as u32) << 7;
            w |= b << (4 + 8 * e);
        }
        k[i] = w;
    }
    k[6] = s.seal[0] as u32 | (s.seal[1] as u32) << 3 | (s.seal[2] as u32) << 6;
    k
}
fn unpack(k: &Key, n: usize) -> S {
    let m = (0..n).map(|i| {
        let w = k[i];
        let mut page = [Page::default(); E];
        for (e, p) in page.iter_mut().enumerate() {
            let b = w >> (4 + 8 * e);
            *p = Page { echo: (b & 3) as u8, early: b >> 2 & 1 == 1, conf: (b >> 3 & 3) as u8, late: b >> 5 & 1 == 1,
                        echo_d: b >> 6 & 1 == 1, conf_d: b >> 7 & 1 == 1 };
        }
        M { cur: (w & 3) as u8, inst: (w >> 2 & 3) as u8, page }
    }).collect();
    S { m, seal: [(k[6] & 7) as u8, (k[6] >> 3 & 7) as u8, (k[6] >> 6 & 7) as u8] }
}
#[derive(Default)]
struct Fx(u64);
impl Hasher for Fx {
    fn finish(&self) -> u64 { self.0 ^ self.0 >> 29 }
    fn write(&mut self, b: &[u8]) { for c in b.chunks(4) { let mut a = [0u8; 4]; a[..c.len()].copy_from_slice(c); self.write_u32(u32::from_le_bytes(a)); } }
    fn write_u32(&mut self, v: u32) { self.0 = (self.0.rotate_left(5) ^ v as u64).wrapping_mul(0x517c_c1b7_2722_0a95); }
    fn write_usize(&mut self, _: usize) {}
}
type Build = BuildHasherDefault<Fx>;

#[derive(Clone, Copy)]
struct Rules {
    newest_seal: bool,  // an early echo checks the newest seal the member has
    own_books: bool,    // and the member's own echoes in every epoch after that seal
    joint: bool,        // while the old epoch is open, a count needs two thirds of BOTH member lists
    stop: bool,         // nothing is confirmed for an epoch after the report for it
    one_open: bool,     // epoch e+1 is opened only with seal e-1 installed
    second_round: bool, // Final needs the second round, not only the first count
    final_parent: bool, // across an epoch border a new payment builds only on a final or sealed one
    one_round: bool,    // the first count is final (needs the two rules below)
    hand_on: bool,      // payments seen without a count are written into the seal, not forgotten
    frozen: bool,       // where both were seen, nobody signs either of them again
    blind: bool,        // members echo without looking into seals; whoever is paid checks the seal
    claims: bool,       // a claimed confirmation without a proof is written down as "held", not believed and not dropped
    payee_looks: bool,  // (with blind) the payee does check the newest seal he has
    keep_books: bool,   // (with blind) an own older echo binds until a seal names the note as released
    forget: bool,       // (with blind) books older than one epoch are gone unless the note is held
    first_hold: bool,   // the two-list way past a hold works only in the epoch right after the hold began
    hold_seen: bool,    // a payment only seen at the close is held as well (needed if the first count is final)
    promote: bool,      // tempting short cut: a payment seen alone at the close counts as spent
}
const ALL: Rules = Rules { newest_seal: true, own_books: true, joint: true, stop: true, one_open: true, second_round: true, final_parent: true, one_round: false, hand_on: true, frozen: true, blind: false, claims: false, payee_looks: true, keep_books: true, forget: false, first_hold: true, hold_seen: false, promote: false };
const ONE: Rules = Rules { second_round: false, one_round: true, ..ALL };
const FAST: Rules = Rules { second_round: false, hold_seen: true, ..FINAL };
const FINAL: Rules = Rules { blind: true, claims: true, forget: true, ..ALL };

struct Net { lists: [Vec<usize>; E], bad: usize, class: Vec<usize>, child: bool }
impl Net {
    fn quorum(&self, e: usize) -> usize { 2 * (self.lists[e].len() + self.bad) / 3 + 1 }
    fn has(&self, i: usize, e: usize) -> bool { self.lists[e].contains(&i) }
}

fn votes(n: &Net, s: &S, l: usize, f: impl Fn(&M) -> bool) -> usize {
    n.bad + n.lists[l].iter().filter(|&&i| f(&s.m[i])).count()
}
// Is the first count for x or y in epoch e valid for somebody who installed `inst` seals?
fn certified(n: &Net, s: &S, r: &Rules, z: u8, e: usize, inst: usize) -> bool { counted(n, s, r, z, e, inst, !r.blind) }
fn counted(n: &Net, s: &S, r: &Rules, z: u8, e: usize, inst: usize, look: bool) -> bool {
    if votes(n, s, e, |m| m.page[e].echo == z) < n.quorum(e) { return false; }
    if e == 0 { return true; }
    // One round: a seal that saw only this payment is as good as an empty one. If it saw the rival,
    // early echoes prove nothing about the older epoch and both lists must have signed.
    let held = r.one_round || r.claims;
    let fits = |v: u8| !look || v == FREE || (held && v == if z == X { OX } else { OY });
    let both_lists = votes(n, s, e - 1, |m| m.page[e].echo == z) >= n.quorum(e - 1);
    if inst >= e { return fits(s.seal[e - 1]) || (held && s.seal[e - 1] >= OX && both_lists && (!r.claims || !r.first_hold || e == 1 || s.seal[e - 2] < OX)); }
    if inst > 0 && r.newest_seal && !fits(s.seal[inst - 1]) { return false; }
    !r.joint
        || (!r.blind && votes(n, s, e, |m| m.page[e].echo == z && !m.page[e].early) >= n.quorum(e)) // a late echo looked into the seal
        || both_lists
}
fn certified_d(n: &Net, s: &S, e: usize) -> bool { votes(n, s, e, |m| m.page[e].echo_d) >= n.quorum(e) }
fn is_final(n: &Net, s: &S, r: &Rules, z: u8, e: usize) -> bool {
    if !r.second_round && !r.blind { return (0..=e).any(|k| certified(n, s, r, z, e, k)); }
    (if r.second_round { votes(n, s, e, |m| m.page[e].conf == z) >= n.quorum(e) } else { certified(n, s, r, z, e, e) }) && (!r.blind || !r.payee_looks || e == 0 || {
        // The payee knows the seal before this epoch, or only the one before that. In the second case
        // he needs the first count under both member lists.
        (e - 1..=e).any(|k| (0..k).all(|j| s.seal[j] != OPEN) && counted(n, s, r, z, e, k, true))
    })
}
fn is_final_d(n: &Net, s: &S, e: usize) -> bool { votes(n, s, e, |m| m.page[e].conf_d) >= n.quorum(e) }

fn fault(n: &Net, s: &S, r: &Rules) -> Option<String> {
    let when = |z: u8| (0..E).find(|&e| is_final(n, s, r, z, e));
    let (fx, fy) = (when(X), when(Y));
    if let (Some(a), Some(b)) = (fx, fy) { return Some(format!("both payments final (x in epoch {a}, y in epoch {b})")); }
    for (z, fe, bad) in [("x", fx, [FREE, SY, OY]), ("y", fy, [FREE, SX, OX])] {
        if let Some(fe) = fe {
            for e in fe..E {
                if bad.contains(&s.seal[e]) || (z == "y" && s.seal[e] == SXD) { return Some(format!("{z} was final in epoch {fe} but is missing in seal {e}")); }
            }
        }
    }
    if n.child {
        if let Some(fd) = (0..E).find(|&e| is_final_d(n, s, e)) {
            if let Some(b) = fy { return Some(format!("d final in epoch {fd} although y, the rival of its parent, is final in epoch {b}")); }
            for e in fd..E {
                if s.seal[e] != OPEN && s.seal[e] != SXD { return Some(format!("d was final in epoch {fd} but is missing in seal {e}")); }
            }
        }
    }
    None
}

fn canon(n: &Net, s: &mut S) {
    let k = s.m.len();
    for a in 0..k { for b in a + 1..k { if n.class[a] == n.class[b] && s.m[b] < s.m[a] { s.m.swap(a, b); } } }
}

fn steps(n: &Net, s: &S, r: &Rules, out: &mut Vec<(String, S)>) {
    out.clear();
    let name = |z: u8| if z == X { "x" } else { "y" };
    for i in 0..s.m.len() {
        let me = s.m[i];
        let (e, inst) = (me.cur as usize, me.inst as usize);
        let mut put = |what: String, f: &dyn Fn(&mut M)| { let mut t = s.clone(); f(&mut t.m[i]); out.push((format!("member {i} {what}"), t)); };
        let member = n.has(i, e) || (e > 0 && n.has(i, e - 1)); // who leaves helps one epoch longer
        let early = inst < e;
        let base = if inst == 0 { FREE } else { s.seal[inst - 1] }; // what the newest seal says
        for z in [X, Y] {
            if member && me.page[e].echo == 0 {
                let free = r.blind || base == FREE || (r.one_round && match base { OX => z == X, OY => z == Y, OXY => !r.frozen, _ => false });
                let ok = (free || (early && !r.newest_seal))
                    && (!r.own_books || (if r.blind && r.keep_books { 0 } else { inst }..e).all(|k| me.page[k].echo == 0
                        // Books older than the last epoch are thrown away, except for notes the seal holds.
                        || (r.forget && k + 1 < e && k < inst && s.seal[inst - 1] < OX)
                        || me.page[k].echo == z
                        || (k..inst).any(|j| s.seal[j] == FREE)));
                if ok { put(format!("echoes {} in epoch {e}{}", name(z), if early { ", early" } else { "" }), &|m| { m.page[e].echo = z; m.page[e].early = early; }); }
            }
            for c in 0..=e {
                if (c == e || !r.stop) && n.has(i, c) && me.page[c].conf == 0 && certified(n, s, r, z, c, inst) {
                    put(format!("confirms {} in epoch {c}", name(z)), &|m| { m.page[c].conf = z; m.page[c].late = c < e; });
                }
            }
        }
        if n.child && member {
            // d may be echoed when its parent x is known: confirmed in this epoch, final in the epoch before, or sealed
            let old = e > 0 && if r.final_parent { is_final(n, s, r, X, e - 1) } else { certified(n, s, r, X, e - 1, inst) };
            let parent = me.page[e].conf == X || matches!(base, SX) || (early && base == FREE && old);
            if !me.page[e].echo_d && base != SXD && parent { put(format!("echoes d in epoch {e}"), &|m| m.page[e].echo_d = true); }
            if n.has(i, e) && !me.page[e].conf_d && certified_d(n, s, e) && parent { put(format!("confirms d in epoch {e}"), &|m| m.page[e].conf_d = true); }
        }
        if e + 1 < E && (!r.one_open || inst >= e) { put(format!("reports epoch {e} and opens epoch {}", e + 1), &|m| m.cur += 1); }
        if inst < E && s.seal[inst] != OPEN && e > inst { put(format!("installs seal {inst}"), &|m| m.inst += 1); }
    }
    // Close an epoch from any two thirds of the reports.
    for e in 0..E {
        if s.seal[e] != OPEN || (e > 0 && s.seal[e - 1] == OPEN) { continue; }
        let before = if e == 0 { FREE } else { s.seal[e - 1] };
        let ready: Vec<usize> = n.lists[e].iter().copied().filter(|&i| s.m[i].cur as usize > e).collect();
        let need = n.quorum(e).saturating_sub(n.bad);
        let mut results: HashSet<u8> = HashSet::new();
        for mask in 0u32..1 << ready.len() {
            if (mask.count_ones() as usize) < need { continue; }
            let (mut x, mut y, mut d) = (before == SX || before == SXD, before == SY, before == SXD);
            let (mut seen_x, mut seen_y) = (before == OX || before == OXY, before == OY || before == OXY);
            for (b, &i) in ready.iter().enumerate() {
                let p = s.m[i].page[e];
                if mask >> b & 1 == 1 { x |= p.conf == X && !p.late; y |= p.conf == Y && !p.late; d |= p.conf_d; seen_x |= p.echo == X; seen_y |= p.echo == Y; }
            }
            for lie in 0..8u8 {
                let (lx, ly, ld) = (lie & 1 == 1, lie & 2 == 2, lie & 4 == 4);
                if n.bad == 0 && lie > 0 { continue; }
                if (lx && !certified(n, s, r, X, e, e)) || (ly && !certified(n, s, r, Y, e, e)) || (ld && !(n.child && certified_d(n, s, e))) { continue; }
                let v = match (x || lx, y || ly, d || ld) {
                    (true, _, true) => SXD, (true, _, false) => SX, (false, true, _) => SY, (false, false, _) => FREE,
                };
                if v != FREE || !r.one_round || !r.hand_on { results.insert(v); continue; }
                for show in 0..4u8 { // the crooked may also show the owner's signed payments, or not
                    if n.bad == 0 && show > 0 { continue; }
                    results.insert(match (seen_x || show & 1 == 1, seen_y || show & 2 == 2) {
                        (true, true) => OXY, (true, false) => OX, (false, true) => OY, _ => FREE,
                    });
                }
            }
        }
        if r.claims {
            results.clear();
            for mask in 0u32..1 << ready.len() {
                if (mask.count_ones() as usize) < need { continue; }
                let on = |f: &dyn Fn(&Page) -> bool| ready.iter().enumerate().any(|(b, &i)| mask >> b & 1 == 1 && f(&s.m[i].page[e]));
                let (cx, cy) = (on(&|p| p.conf == X), on(&|p| p.conf == Y));
                let (sx, sy) = (on(&|p| p.echo == X), on(&|p| p.echo == Y));
                if before == SX || before == SY { results.insert(before); continue; } // an older entry always stands
                for lie in 0..4u8 {
                    if n.bad == 0 && lie > 0 { continue; }
                    let x = cx || (r.hold_seen && sx) || lie & 1 == 1 || before == OX || before == OXY;
                    let y = cy || (r.hold_seen && sy) || lie & 2 == 2 || before == OY || before == OXY;
                    // A proof can be shown only for what was really counted.
                    // It is checked with the seal before in hand; a proof from the epoch before may also arrive late,
                    // but only for a payment that the seal holds.
                    let shown = |z: u8| counted(n, s, r, z, e, e, true) || ((before == OXY || before == if z == X { OX } else { OY }) && e > 0 && counted(n, s, r, z, e - 1, e - 1, true));
                    if x && shown(X) { results.insert(SX); }
                    if y && shown(Y) { results.insert(SY); }
                    results.insert(match (x, y) { (true, true) => OXY, (true, false) => OX, (false, true) => OY, _ => {
                        if r.promote && sx && !sy { SX } else if r.promote && sy && !sx { SY } else { FREE } } });
                }
            }
        }
        for v in results {
            let mut t = s.clone();
            t.seal[e] = v;
            out.push((format!("seal {e} decided: {}", ["", "note unspent", "x", "y", "x and d", "x seen, not counted", "y seen, not counted", "both seen, not counted"][v as usize]), t));
        }
    }
    for (_, t) in out.iter_mut() { canon(n, t); }
}

fn start(n: &Net) -> S {
    S { m: (0..n.class.len()).map(|i| M { cur: (0..E).find(|&e| n.has(i, e)).unwrap_or(0) as u8, ..M::default() }).collect(), seal: [OPEN; E] }
}

fn everything(label: &str, n: &Net, r: Rules, limit: usize) -> bool {
    let k = n.class.len();
    let mut from: HashMap<Key, Key, Build> = HashMap::default();
    let first = pack(&start(n));
    from.insert(first, first);
    let (mut now, mut then, mut out) = (vec![first], vec![], vec![]);
    while !now.is_empty() {
        for key in now.drain(..) {
            let s = unpack(&key, k);
            if let Some(f) = fault(n, &s, &r) {
                println!("{label}: FAULT, {f}");
                let (mut path, mut c) = (vec![key], key);
                while from[&c] != c { c = from[&c]; path.push(c); }
                path.reverse();
                for w in path.windows(2) {
                    steps(n, &unpack(&w[0], k), &r, &mut out);
                    if let Some((what, _)) = out.iter().find(|(_, t)| pack(t) == w[1]) { println!("      {what}"); }
                }
                return false;
            }
            steps(n, &s, &r, &mut out);
            for (_, t) in &out { if let Entry::Vacant(v) = from.entry(pack(t)) { v.insert(key); then.push(pack(t)); } }
            if from.len() > limit { println!("{label}: stopped at {} states, no fault so far", from.len()); return true; }
        }
        std::mem::swap(&mut now, &mut then);
    }
    println!("{label}: no fault, all {} states tried", from.len());
    true
}

// Only the visited set, no path back: a third of the memory.
fn everything_big(label: &str, n: &Net, r: Rules, limit: usize) {
    let k = n.class.len();
    let mut seen: HashSet<Key, Build> = HashSet::default();
    let first = pack(&start(n));
    seen.insert(first);
    let (mut now, mut then, mut out, mut depth) = (vec![first], vec![], vec![], 0);
    while !now.is_empty() {
        for key in now.drain(..) {
            let s = unpack(&key, k);
            if let Some(f) = fault(n, &s, &r) { println!("{label}: FAULT at depth {depth}, {f}"); return; }
            steps(n, &s, &r, &mut out);
            for (_, t) in &out { let p = pack(t); if seen.insert(p) { then.push(p); } }
            if seen.len() > limit { println!("{label}: stopped at {} states, depth {depth}, no fault so far", seen.len()); return; }
        }
        std::mem::swap(&mut now, &mut then);
        depth += 1;
    }
    println!("{label}: no fault, all {} states tried, longest run {} steps", seen.len(), depth - 1);
}

fn walk(label: &str, n: &Net, r: Rules, seconds: u64) {
    let (t0, mut z, mut runs, mut finals, mut out) = (std::time::Instant::now(), 0x9E37_79B9_7F4A_7C15u64, 0u64, 0u64, vec![]);
    let mut rnd = |m: usize| { z ^= z << 13; z ^= z >> 7; z ^= z << 17; (z % m as u64) as usize };
    while t0.elapsed().as_secs() < seconds {
        let mut s = start(n);
        let mut path: Vec<String> = vec![];
        let lazy = rnd(4); // some runs hold back reports and seals longer
        loop {
            if let Some(f) = fault(n, &s, &r) { println!("{label}: FAULT in run {runs}, {f}"); for w in &path { println!("      {w}"); } return; }
            steps(n, &s, &r, &mut out);
            if out.is_empty() { break; }
            let mut c = rnd(out.len());
            for _ in 0..lazy { if out[c].0.contains("report") || out[c].0.contains("seal") { c = rnd(out.len()); } }
            let (what, next) = out.swap_remove(c);
            path.push(what);
            s = next;
        }
        runs += 1;
        finals += (0..E).any(|e| is_final(n, &s, &r, X, e) || is_final(n, &s, &r, Y, e)) as u64;
    }
    println!("{label}: no fault in {runs} random runs, {finals} of them with a final payment");
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mode = a.get(1).map(String::as_str).unwrap_or("small");
    let same = |child| Net { lists: [vec![0, 1, 2], vec![0, 1, 2], vec![0, 1, 2]], bad: 1, class: vec![0, 0, 0], child };
    let swap = Net { lists: [vec![0, 1, 2], vec![0, 1, 3], vec![0, 1, 3]], bad: 1, class: vec![0, 0, 1, 2], child: false };
    let off = [
        ("newest seal not checked", Rules { newest_seal: false, ..ALL }),
        ("own books of open epochs not checked", Rules { own_books: false, ..ALL }),
        ("one list is enough while the old epoch is open", Rules { joint: false, ..ALL }),
        ("confirms after its own report", Rules { stop: false, ..ALL }),
        ("two epochs open behind the current one", Rules { one_open: false, ..ALL }),
        ("first count taken as final", Rules { second_round: false, ..ALL }),
        ("builds on a merely certified payment of the last epoch", Rules { final_parent: false, ..ALL }),
    ];
    match mode {
        "small" => {
            everything("4 members, 1 crooked, ALL RULES", &same(false), ALL, 12_000_000);
            everything("the same with a payment on top, ALL RULES", &same(true), ALL, 12_000_000);
            for (what, r) in &off {
                let quiet = everything(&format!("rule off: {what}"), &same(false), *r, 4_000_000)
                    && everything(&format!("rule off, payment on top: {what}"), &same(true), *r, 4_000_000)
                    && everything(&format!("rule off, one member replaced: {what}"), &swap, *r, 4_000_000);
                if quiet { println!("   >>> this rule was not shown to be needed"); }
            }
            let half = Net { lists: [vec![0, 1], vec![0, 1], vec![0, 1]], bad: 2, class: vec![0, 0], child: false };
            everything("2 of 4 crooked, all rules (must fail)", &half, ALL, 1_000_000);
        }
        "one" => {
            everything("one round, 4 members, 1 crooked, ALL RULES", &same(false), ONE, 12_000_000);
            everything("one round, one member replaced, ALL RULES", &swap, ONE, 12_000_000);
            for (what, r) in [
                ("seen payments are forgotten at the close", Rules { hand_on: false, ..ONE }),
                ("signing goes on where both were seen", Rules { frozen: false, ..ONE }),
                ("newest seal not checked", Rules { newest_seal: false, ..ONE }),
                ("own books of open epochs not checked", Rules { own_books: false, ..ONE }),
                ("one list is enough while the old epoch is open", Rules { joint: false, ..ONE }),
                ("two epochs open behind the current one", Rules { one_open: false, ..ONE }),
            ] {
                if everything(&format!("one round, rule off: {what}"), &same(false), r, 4_000_000)
                    && everything(&format!("one round, rule off, one member replaced: {what}"), &swap, r, 4_000_000) { println!("   >>> this rule was not shown to be needed"); }
            }
        }
        "final" => {
            let cap = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(12_000_000);
            everything("round 2 protocol, 4 members, 1 crooked, ALL RULES", &same(false), FINAL, cap);
            everything("round 2 protocol, one member replaced, ALL RULES", &swap, FINAL, cap);
            for (what, r) in [
                ("the payee does not look into the seal", Rules { payee_looks: false, ..FINAL }),
                ("own books of open epochs not checked", Rules { own_books: false, ..FINAL }),
                ("own older echoes dropped once a seal is there, released or not", Rules { keep_books: false, ..FINAL }),
                ("one list is enough while the old epoch is open", Rules { joint: false, ..FINAL }),
                ("confirms after its own report", Rules { stop: false, ..FINAL }),
                ("two epochs open behind the current one", Rules { one_open: false, ..FINAL }),
                ("first count taken as final", Rules { second_round: false, ..FINAL }),
                ("short cut: seen alone at the close counts as spent", Rules { promote: true, ..FINAL }),
            ] {
                if everything(&format!("rule off: {what}"), &same(false), r, 4_000_000)
                    && everything(&format!("rule off, one member replaced: {what}"), &swap, r, 4_000_000) { println!("   >>> this rule was not shown to be needed"); }
            }
        }
        "fast" => {
            let cap = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(12_000_000);
            everything("first count final, 4 members, 1 crooked, ALL RULES", &same(false), FAST, cap);
            everything("first count final, one member replaced, ALL RULES", &swap, FAST, cap);
        }
        "hunt" => {
            // One note, members replaced, random orders: how fast is a missing rule found?
            let sec = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(30);
            let turn = Net { lists: [vec![0, 1, 2], vec![0, 1, 3], vec![1, 3, 4]], bad: 1, class: (0..5).collect(), child: false };
            for (what, r) in [
                ("ALL RULES", FINAL),
                ("rule off: two-list way past an old hold", Rules { first_hold: false, ..FINAL }),
                ("rule off: the payee does not look into the seal", Rules { payee_looks: false, ..FINAL }),
                ("rule off: two epochs open behind the current one", Rules { one_open: false, ..FINAL }),
                ("FIRST COUNT FINAL, ALL RULES", FAST),
                ("first count final, rule off: seen payments held", Rules { hold_seen: false, ..FAST }),
                ("first count final, rule off: two-list way past an old hold", Rules { first_hold: false, ..FAST }),
                ("first count final, rule off: the payee looks", Rules { payee_looks: false, ..FAST }),
                ("first count final, rule off: books kept", Rules { keep_books: false, ..FAST }),
                ("first count final, rule off: both lists", Rules { joint: false, ..FAST }),
            ] { walk(&format!("4 members, 1 crooked, one replaced per epoch, {what}"), &turn, r, sec); }
        }
        "big" => everything_big("4 members, 1 crooked, one replaced, ALL RULES", &swap, ALL, a.get(2).and_then(|x| x.parse().ok()).unwrap_or(40_000_000)),
        _ => {
            let sec = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(30);
            let seven = Net { lists: [vec![0, 1, 2, 3, 4], vec![0, 1, 2, 3, 4], vec![0, 1, 2, 3, 4]], bad: 2, class: vec![0; 5], child: true };
            walk("7 members, 2 crooked, payment on top", &seven, ALL, sec);
            let plain = Net { child: false, lists: seven.lists.clone(), class: seven.class.clone(), bad: 2 };
            walk("7 members, 2 crooked, round 2 protocol", &plain, FINAL, sec);
            let turn = Net { lists: [vec![0, 1, 2, 3, 4], vec![1, 2, 3, 4, 5], vec![2, 3, 4, 5, 0]], bad: 2, class: (0..6).collect(), child: false };
            walk("7 members, 2 crooked, one replaced in every epoch, round 2 protocol", &turn, FINAL, sec);
            let moving = Net { lists: [vec![0, 1, 2, 3, 4], vec![1, 2, 3, 4, 5], vec![2, 3, 4, 5, 0]], bad: 2, class: (0..6).collect(), child: true };
            walk("7 members, 2 crooked, one replaced in every epoch, payment on top", &moving, ALL, sec);
            // 3 of 7: two counts of 5 may share only crooked members. (3 of 8 stops payments but cannot double them: 6 + 6 - 8 = 4.)
            walk("7 members, 2 crooked, first count final", &plain, FAST, sec);
            walk("7 members, 2 crooked, one replaced in every epoch, first count final", &turn, FAST, sec);
            let over = Net { lists: [vec![0, 1, 2, 3], vec![0, 1, 2, 3], vec![0, 1, 2, 3]], bad: 3, class: vec![0; 4], child: false };
            walk("7 members, 3 crooked (over one third, must fail)", &over, ALL, sec);
        }
    }
}
