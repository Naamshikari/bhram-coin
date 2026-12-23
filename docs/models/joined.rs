// Stage 1 of docs/CHRONOFOLD-VOTE.md: the joined rules, every order of events inside small bounds.
// ONE RULE HERE IS OLDER THAN THE TEXT: it frees all notes of a quarrel together. Since 23 Dec each note has its own week
// (section 6); that is proved in Lean (branch lean) and not checked here.
// It checks the RULES, not the code of any program. One round of votes, the records at the end of an
// epoch, the week after a double signature, payments with several notes, payments on payments,
// lost disks, changing member lists with weights, and the steps of a zone.
//
//   rustc --edition 2021 -O -C target-cpu=native docs/models/joined.rs -o /tmp/joined
//   joined rules          every case with 4 members, all rules on
//   joined faults         the same with one rule broken at a time: each must be caught, with the shortest story
//   joined disks          a lost disk, member silent for two epochs (or, the same for the others: gone and back with a new key)
//   joined expiry         a payment with a last epoch that did not finish in time
//   joined reach          that the good ends (a freed note paid again, and so on) really occur in the search
//   joined weights 2      every table of weights 0..2 for three honest identities in three epochs
//   joined seven          7 members, 2 crooked (large)
//   joined big            the cases that were too large for the others, with 64-bit fingerprints (2.5 GB)
//   joined zones          steps of a zone
//
// Crooked weight: signs everything for everybody at any time, shows or hides what it likes, and picks which
// reports go into a record. A member that is slow, off or dead is a member that takes no more steps.
// Knowledge is modelled loosely on purpose: a member may act on ANY record he could have. That adds
// behaviour and never hides one, so "no fault" stays true for real members.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

const ME: usize = 5; // most epochs
const MH: usize = 6; // most honest identities
const MN: usize = 2; // most notes

#[derive(Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord, Debug, Hash)]
struct Rec { ver: u8, spent: u8, mask: u8 } // spent: payment number + 1; mask: payments seen without a count
#[derive(Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord, Hash)]
struct Mem { cur: u8, lost: u8, page: [u8; ME] } // page: payments echoed per epoch; lost: epoch of a lost disk + 1
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
struct St { m: [Mem; MH], seal: [[Rec; MN]; ME], d: u8, ever: u8, acc: u8, old: u8 } // old: votes of epochs below this are more than a day old

struct Pay { name: &'static str, notes: u8, ver: u8, parent: u8, until: u8 } // parent: payment number + 1; until: last epoch in which it may be echoed
struct Case { label: String, e: usize, h: usize, w: [[u8; MH]; ME], bad: [u8; ME], notes: usize, pays: Vec<Pay>,
    swap: Option<(usize, usize)>, week: bool, live: Vec<usize>, total: [u32; ME] }

#[derive(Clone, Copy)]
struct Rules {
    both_lists: bool,   // C3: with an old record both member lists must have signed
    payee_looks: bool,  // C1, C3: the payee looks into the record
    book: bool,         // E2: my own echo of the last epoch binds until the record is silent
    member_looks: bool, // E1: a member refuses what his newest record forbids
    stop: bool,         // E3: no echo for an epoch after my report on it
    hold: bool,         // S2: payments seen without a count are written down
    only_open: bool,    // S2: a payment that neither of the two records before permits had no chance in this epoch and is not held
    promote: bool,      // (wrong short cut) one payment seen alone counts as paid
    one_open: bool,     // S5: epoch e+1 opens only with record e-1 (off: members echo on any older record)
    parent_final: bool, // E4: a payment on a payment needs the count of the first
    leaver_helps: bool, // E5: who leaves echoes one epoch longer
    fresh: bool,        // P3: a payee refuses votes older than a day
    wait: usize,        // the week starts so many records after the one that found the quarrel (rule: 2)
    payee_shows: bool,  // B5: whoever was paid shows his count within the week
    together: bool,     // S4: all notes tied by the quarrel are freed together
    strike: bool,       // S3: a payment that lost one of its notes is struck from the others
    seek: Option<usize>, // not a rule: show the way to a state in which this payment is final (the check is not empty)
    loss: Option<u8>,   // a disk can be restored; silent for so many epochs (counting the running one)
}
const ALL: Rules = Rules { both_lists: true, payee_looks: true, book: true, member_looks: true, stop: true, hold: true, only_open: true, promote: false, one_open: true,
    parent_final: true, leaver_helps: true, fresh: true, wait: 2, payee_shows: true, together: true, strike: true, seek: None, loss: None };

#[derive(Default)]
struct Fx(u64);
impl Hasher for Fx {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, _: &[u8]) { unreachable!() }
    fn write_u128(&mut self, v: u128) { let a = (v as u64 ^ (v >> 64) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15); self.0 = a ^ a >> 32; }
}
type Set = HashSet<u128, BuildHasherDefault<Fx>>;

// Exact 128-bit key where the state fits, else a 128-bit fingerprint.
fn key(c: &Case, r: &Rules, s: &St) -> u128 {
    let p = c.pays.len();
    let bits = c.h * (3 + if r.loss.is_some() { 3 } else { 0 } + c.e * p) + c.e * c.notes * (p + 3) + 3 + 2 * p + 3;
    let mut k = [0u128; 2]; let mut at = 0;
    let mut put = |v: u128, n: usize| { if at + n > 128 * 2 { unreachable!() } let (i, o) = (at / 128, at % 128);
        k[i] |= v << o; if o + n > 128 { k[i + 1] |= v >> (128 - o); } at += n; };
    for m in &s.m[..c.h] { put(m.cur as u128, 3); if r.loss.is_some() { put(m.lost as u128, 3); } for e in 0..c.e { put(m.page[e] as u128, p); } }
    for e in 0..c.e { for n in 0..c.notes { let x = s.seal[e][n];
        // spent and mask never stand together
        put(x.ver as u128, 1); put((x.spent > 0) as u128, 1); put(if x.spent > 0 { x.spent as u128 } else { x.mask as u128 }, p + 1); } }
    put(s.d as u128, 3); put(s.ever as u128, p); put(s.acc as u128, p); put(s.old as u128, 3);
    if bits <= 128 { return k[0]; }
    let mix = |mut a: u64, b: u64| { a ^= b; a ^= a >> 32; a = a.wrapping_mul(0xd6e8_feb8_6659_fd93); a ^= a >> 32; a = a.wrapping_mul(0xd6e8_feb8_6659_fd93); a ^ a >> 32 };
    let (mut a, mut b) = (1u64, 0x1234_5678_9abc_def1u64);
    for w in [k[0] as u64, (k[0] >> 64) as u64, k[1] as u64, (k[1] >> 64) as u64] { a = mix(a.wrapping_add(0x9E37_79B9_7F4A_7C15), w); b = mix(b.rotate_left(23) ^ 0xA5A5, w.wrapping_mul(0x5851_F42D_4C95_7F2D) ^ a); }
    (a as u128) << 64 | b as u128
}

fn rivals(c: &Case, a: usize, b: usize) -> bool { a != b && c.pays[a].notes & c.pays[b].notes != 0 && c.pays[a].ver == c.pays[b].ver }
fn quorum(c: &Case, e: usize, w: u32) -> bool { 3 * w > 2 * c.total[e] }
fn weight(c: &Case, l: usize, bad: bool, f: impl Fn(usize) -> bool) -> u32 { (0..c.h).filter(|&i| f(i)).map(|i| c.w[l][i] as u32).sum::<u32>() + if bad { c.bad[l] as u32 } else { 0 } }
// Record `s`, where 0 is the empty record before the first epoch.
fn record(st: &St, s: usize) -> Option<[Rec; MN]> { if s == 0 { Some([Rec::default(); MN]) } else if s <= st.d as usize { Some(st.seal[s - 1]) } else { None } }
fn permits(c: &Case, r: &[Rec; MN], j: usize) -> bool {
    (0..c.notes).all(|n| c.pays[j].notes >> n & 1 == 0 || (r[n].ver == c.pays[j].ver && r[n].spent == 0 && r[n].mask & !(1 << j) == 0))
}
fn names(c: &Case, r: &[Rec; MN], j: usize) -> bool { (0..c.notes).all(|n| c.pays[j].notes >> n & 1 == 0 || r[n].spent as usize == j + 1 || r[n].mask >> j & 1 == 1) }
fn spent(c: &Case, r: &[Rec; MN], j: usize) -> bool { (0..c.notes).all(|n| c.pays[j].notes >> n & 1 == 0 || r[n].spent as usize == j + 1) }

// Is there a valid count for payment j in epoch e? (rules C1 and C3)
fn valid(c: &Case, r: &Rules, s: &St, j: usize, e: usize, bad: bool) -> bool {
    let echo = |i: usize| s.m[i].page[e] >> j & 1 == 1;
    if e > c.pays[j].until as usize || !quorum(c, e, weight(c, e, bad, echo)) { return false; }
    if !r.payee_looks { return true; }
    if record(s, e).is_some_and(|x| permits(c, &x, j)) { return true; }
    e > 0 && record(s, e - 1).is_some_and(|x| permits(c, &x, j)) && (!r.both_lists || quorum(c, e - 1, weight(c, e - 1, bad, echo)))
}
fn all_valid(c: &Case, r: &Rules, s: &St) -> u8 {
    let mut v = s.ever;
    for j in 0..c.pays.len() { if v >> j & 1 == 0 && (0..c.e).any(|e| valid(c, r, s, j, e, true)) { v |= 1 << j; } }
    v
}
// May a payee (or a member) still rely on it today? P3: no vote older than a day.
fn trusted(c: &Case, r: &Rules, s: &St, j: usize) -> bool {
    if s.old == 0 || !r.fresh { return all_valid(c, r, s) >> j & 1 == 1; }
    (s.old as usize..c.e).any(|e| valid(c, r, s, j, e, true))
}
// Notes tied by a quarrel: two payments on one note, and every note that hangs on one of those payments.
// A payment that ran out unfinished counts as a quarrel too. `k` is the number of the record.
fn quarrel(c: &Case, r: &Rules, x: &[Rec; MN], k: usize) -> u8 {
    let mut q = 0u8;
    for n in 0..c.notes { if x[n].mask.count_ones() > 1 || (0..c.pays.len()).any(|j| x[n].mask >> j & 1 == 1 && k >= c.pays[j].until as usize) { q |= 1 << n; } }
    if q == 0 || !r.together { return q; }
    loop { let old = q;
        for n in 0..c.notes { if q >> n & 1 == 1 { for j in 0..c.pays.len() { if x[n].mask >> j & 1 == 1 { q |= c.pays[j].notes; } } } }
        if q == old { return q; } }
}
// How many records in a row already show exactly this quarrel.
fn standing(c: &Case, r: &Rules, s: &St) -> usize {
    let d = s.d as usize; if d == 0 { return 0; }
    let q = quarrel(c, r, &s.seal[d - 1], d - 1); if q == 0 { return 0; }
    let mut k = 1;
    while k < d && quarrel(c, r, &s.seal[d - 1 - k], d - 1 - k) == q && (0..c.notes).all(|n| q >> n & 1 == 0 || s.seal[d - 1 - k][n] == s.seal[d - 1][n]) { k += 1; }
    k
}

fn fault(c: &Case, r: &Rules, s: &St) -> Option<String> {
    let v = all_valid(c, r, s);
    let name = |j: usize| c.pays[j].name;
    if let Some(j) = r.seek { if v >> j & 1 == 1 { return Some(format!("REACHED: {} is final", name(j))); } }
    for a in 0..c.pays.len() { if v >> a & 1 == 1 {
        for b in a + 1..c.pays.len() { if v >> b & 1 == 1 && rivals(c, a, b) { return Some(format!("DOUBLE PAYMENT: {} and {} both have a valid count", name(a), name(b))); } }
        if let p @ 1.. = c.pays[a].parent { if v >> (p - 1) & 1 == 0 && !(1..=s.d as usize).any(|k| spent(c, &s.seal[k - 1], p as usize - 1)) {
            return Some(format!("{} is final but {}, which made its note, is not", name(a), name(p as usize - 1))); } }
        for e in 0..c.e { if s.ever >> a & 1 == 1 && e > 0 { break; }
            if s.ever >> a & 1 == 0 && !valid(c, r, s, a, e, true) { continue; }
            // an `ever` count is from an epoch whose record is closed; its later records were checked when made
            let from = if s.ever >> a & 1 == 1 { s.d as usize } else { e + 1 };
            for k in from.max(1)..=s.d as usize { let x = &s.seal[k - 1];
                let freed = (0..c.notes).any(|n| c.pays[a].notes >> n & 1 == 1 && x[n].ver > c.pays[a].ver);
                if !freed && !names(c, x, a) { return Some(format!("LOST: {} was final in epoch {e}, record {} does not know it", name(a), k - 1)); } } }
    } }
    if s.d > 0 { let x = &s.seal[s.d as usize - 1];
        for j in 0..c.pays.len() { if s.acc >> j & 1 == 1 { for n in 0..c.notes { if c.pays[j].notes >> n & 1 == 1 && x[n].ver > c.pays[j].ver {
            return Some(format!("PAID TWICE: somebody accepted {}, and note {n} is free again", name(j))); } } } }
        for n in 0..c.notes { for j in 0..c.pays.len() { if x[n].spent == 0 && x[n].mask >> j & 1 == 1 { for o in 0..c.notes { if c.pays[j].notes >> o & 1 == 1
            && (x[o].ver != c.pays[j].ver || (x[o].spent > 0 && x[o].spent as usize != j + 1)) { return Some(format!("STRANDED: note {n} waits for ever for {}, which can no longer finish", name(j))); } } } } }
        for j in 0..c.pays.len() { if let p @ 1.. = c.pays[j].parent { if spent(c, x, j) && !spent(c, x, p as usize - 1) { return Some(format!("record books {} without {}", name(j), name(p as usize - 1))); } } }
    }
    // Nobody can stop an honest owner: from here, honest members alone finish his payment, without any new record.
    for &j in &c.live { if v >> j & 1 == 0 {
        if s.m[..c.h].iter().any(|m| m.cur as usize >= c.e) { continue; }
        let mut t = *s;
        let top = (0..c.h).filter(|&i| { let k = t.m[i].cur as usize; c.w[k][i] > 0 || (k > 0 && c.w[k - 1][i] > 0) }).filter(|&i| s.d + 1 >= t.m[i].cur) // a newcomer opens his first epoch with record e-2, like everybody
            .map(|i| t.m[i].cur).max().unwrap_or(0) as usize;
        for i in 0..c.h { if c.w[top][i] > 0 || (top > 0 && c.w[top - 1][i] > 0) { t.m[i].cur = t.m[i].cur.max(top as u8); } }
        for _ in 0..2 { for i in 0..c.h { if can_echo(c, r, &t, i, j, top, 0) { t.m[i].page[top] |= 1 << j; } } }
        if !valid(c, r, &t, j, top, false) { return Some(format!("STUCK: {} was signed once by an honest owner, but the honest members cannot finish it in epoch {top}", name(j))); }
    } }
    None
}

fn can_echo(c: &Case, r: &Rules, s: &St, i: usize, j: usize, e: usize, firm: u8) -> bool {
    let me = &s.m[i];
    if me.cur as usize != e && !(!r.stop && me.cur as usize == e + 1) { return false; }
    if e >= c.e || !(c.w[e][i] > 0 || (r.leaver_helps && e > 0 && c.w[e - 1][i] > 0)) { return false; }
    let gone = |k: usize| me.lost > 0 && k + 1 <= me.lost as usize; // pages up to the loss are forgotten
    if let (Some(q), true) = (r.loss, me.lost > 0) { if e < me.lost as usize - 1 + q as usize { return false; } }
    if me.page[e] >> j & 1 == 1 || e > c.pays[j].until as usize { return false; }
    let clash = |k: usize| !gone(k) && (0..c.pays.len()).any(|b| me.page[k] >> b & 1 == 1 && rivals(c, j, b));
    if clash(e) { return false; }
    let bound = r.book && e > 0 && clash(e - 1);
    let low = if bound { e } else if !r.one_open { 0 } else { e.saturating_sub(1) }; // record numbers count from 1; record e closes epoch e-1
    if !(low..=(s.d as usize).max(low)).any(|k| record(s, k).is_some_and(|x| permits(c, &x, j) || (!r.member_looks && !bound))) { return false; }
    if let p @ 1.. = c.pays[j].parent { let p = p as usize - 1;
        let sealed = s.d > 0 && spent(c, &s.seal[s.d as usize - 1], p);
        let known = if r.parent_final { firm >> p & 1 == 1 } else { true /* he has seen it signed, no more */ };
        if !sealed && !known { return false; } }
    true
}

fn steps(c: &Case, r: &Rules, s: &St, out: &mut Vec<(St, [u8; 4])>) {
    out.clear();
    let v = all_valid(c, r, s);
    let firm = (0..c.pays.len()).fold(0u8, |a, j| a | (trusted(c, r, s, j) as u8) << j);
    for i in 0..c.h {
        let cur = s.m[i].cur as usize;
        for e in cur.saturating_sub(!r.stop as usize)..=cur { for j in 0..c.pays.len() { if can_echo(c, r, s, i, j, e, firm) {
            let mut t = *s; t.m[i].page[e] |= 1 << j;
            if let p @ 1.. = c.pays[j].parent { if v >> (p - 1) & 1 == 1 { t.acc |= 1 << (p - 1); } }
            out.push((t, [1, i as u8, j as u8, e as u8]));
        } } }
        let later = (cur + 1..c.e).any(|e| c.w[e][i] > 0) || (cur < c.e && c.w[cur][i] > 0);
        if later && (cur == 0 || !r.one_open || s.d as usize >= cur) { let mut t = *s; t.m[i].cur += 1; out.push((t, [2, i as u8, cur as u8, 0])); }
        if r.loss.is_some() && s.m[i].lost == 0 && cur < c.e && s.m[i].page.iter().any(|&p| p > 0) && (0..c.h).all(|k| s.m[k].lost == 0) {
            let mut t = *s; t.m[i].lost = cur as u8 + 1; out.push((t, [3, i as u8, cur as u8, 0]));
        }
    }
    if c.week {
        for j in 0..c.pays.len() { if s.acc >> j & 1 == 0 && firm >> j & 1 == 1 { let mut t = *s; t.acc |= 1 << j; out.push((t, [4, j as u8, 0, 0])); } }
        let q = standing(c, r, s);
        if s.old == 0 && q >= 1 + r.wait { let mut t = *s; t.old = (s.d as usize - q + 1 + r.wait) as u8; out.push((t, [5, 0, 0, 0])); }
    }
    let k = s.d as usize;
    if k < c.e {
        let ready: Vec<usize> = (0..c.h).filter(|&i| c.w[k][i] > 0 && s.m[i].cur as usize > k
            && !(s.m[i].lost > 0 && r.loss.is_some_and(|q| k + 1 < s.m[i].lost as usize + q as usize && k + 1 >= s.m[i].lost as usize && q > 0))).collect();
        let (mut unions, mut made): (Vec<u8>, Vec<[Rec; MN]>) = (Vec::with_capacity(8), Vec::with_capacity(16));
        for pick in 0u32..1 << ready.len() {
            let on = |i: usize| ready.iter().position(|&x| x == i).is_some_and(|b| pick >> b & 1 == 1);
            if !quorum(c, k, weight(c, k, true, on)) { continue; }
            let u = (0..c.h).filter(|&i| on(i)).fold(0u8, |a, i| a | if s.m[i].lost as usize == k + 1 { 0 /* forgotten; what he reported before the loss stands */ } else { s.m[i].page[k] });
            if !unions.contains(&u) { unions.push(u); }
        }
        let prev = record(s, k).unwrap();
        let held = standing(c, r, s);
        let np = 1u8 << c.pays.len();
        for &u in &unions { for lie in 0..np { if c.bad[k] == 0 && lie > 0 { continue; } for show in 0..np { if show & !v != 0 { continue; }
            let mut show = show; let mut seen = u | lie;
            if r.only_open { for j in 0..c.pays.len() { if k > c.pays[j].until as usize || !(k.saturating_sub(1)..=k).any(|q| record(s, q).is_some_and(|x| permits(c, &x, j))) { seen &= !(1 << j); } } }
            // who names a payment on a payment brings the count of the first with it
            for j in 0..c.pays.len() { if let p @ 1.. = c.pays[j].parent { if (seen | show) >> j & 1 == 1 && !spent(c, &prev, p as usize - 1) {
                if v >> (p - 1) & 1 == 1 { show |= 1 << (p - 1); } else if r.parent_final { seen &= !(1 << j); show &= !(1 << j); } } } }
            let mut x = prev;
            for n in 0..c.notes { if x[n].spent > 0 { continue; }
                for j in 0..c.pays.len() { if c.pays[j].notes >> n & 1 == 1 && c.pays[j].ver == x[n].ver && r.hold && seen >> j & 1 == 1 { x[n].mask |= 1 << j; } }
                if r.promote && x[n].mask.count_ones() == 1 { x[n].spent = x[n].mask.trailing_zeros() as u8 + 1; x[n].mask = 0; } }
            for j in 0..c.pays.len() { if show >> j & 1 == 1 { for n in 0..c.notes { if c.pays[j].notes >> n & 1 == 1 && c.pays[j].ver == x[n].ver && x[n].spent == 0 { x[n].spent = j as u8 + 1; x[n].mask = 0; } } } }
            if r.strike { for n in 0..c.notes { for j in 0..c.pays.len() { if x[n].mask >> j & 1 == 1 && (0..c.notes).any(|o| c.pays[j].notes >> o & 1 == 1 && x[o].spent > 0 && x[o].spent as usize != j + 1) { x[n].mask &= !(1 << j); } } } }
            if !made.contains(&x) { made.push(x); }
            if c.week && s.old > 0 && held >= 1 + r.wait {
                let q = quarrel(c, r, &x, k);
                let same = q != 0 && k > 0 && q == quarrel(c, r, &prev, k - 1) && (0..c.notes).all(|n| q >> n & 1 == 0 || x[n] == prev[n]);
                let paid = (0..c.pays.len()).any(|j| s.acc >> j & 1 == 1 && c.pays[j].notes & q != 0 && c.pays[j].ver == 0);
                if same && (!paid || !r.payee_shows) { let mut y = x; for n in 0..c.notes { if q >> n & 1 == 1 { y[n] = Rec { ver: 1, spent: 0, mask: 0 }; } } if !made.contains(&y) { made.push(y); } }
            }
        } } }
        for x in made { let mut t = *s; t.seal[k] = x; t.d += 1;
            let (q, before) = (quarrel(c, r, &x, k), if k > 0 { quarrel(c, r, &prev, k - 1) } else { 0 });
            if t.old > 0 && (q != 0 && q != before || (0..c.notes).any(|n| q >> n & 1 == 1 && x[n] != prev[n])) { t.old = 0; }
            out.push((t, [6, k as u8, 0, 0])); }
    }
    for (t, _) in out.iter_mut() { tidy(c, r, t); }
}

// Same state, one form: members with the same weights are sorted, the two names of a rival pair may be exchanged,
// pages that nobody can still change or look at are reduced to "a valid count existed".
fn tidy(c: &Case, r: &Rules, s: &mut St) {
    if r.stop && r.one_open && r.loss.is_none() {
        for e in 0..c.e.saturating_sub(1) {
            let past = (0..c.h).all(|i| { let cur = s.m[i].cur as usize; cur >= e + 2 || (cur > e && !(cur..c.e).any(|k| c.w[k][i] > 0 || (k > 0 && c.w[k - 1][i] > 0))) });
            let needed = c.week && (s.old > 0 || standing(c, r, s) > 0) && e + 1 >= s.d as usize - standing(c, r, s).min(s.d as usize);
            if past && !needed && s.d as usize > e && s.m[..c.h].iter().any(|m| m.page[e] > 0) {
                for j in 0..c.pays.len() { if valid(c, r, s, j, e, true) { s.ever |= 1 << j; } }
                for i in 0..c.h { s.m[i].page[e] = 0; }
            }
        }
    }
    let sort = |t: &mut St| for a in 0..c.h { for b in a + 1..c.h { if !(0..c.e).all(|e| c.w[e][a] == c.w[e][b]) { continue; } if t.m[b] < t.m[a] { t.m.swap(a, b); } } };
    sort(s);
    if let Some((a, b)) = c.swap {
        let f = |m: u8| m & !(1 << a | 1 << b) | (m >> a & 1) << b | (m >> b & 1) << a;
        let mut t = *s;
        for m in &mut t.m[..c.h] { for p in &mut m.page { *p = f(*p); } }
        for x in &mut t.seal { for n in x.iter_mut() { n.mask = f(n.mask); n.spent = if n.spent as usize == a + 1 { b as u8 + 1 } else if n.spent as usize == b + 1 { a as u8 + 1 } else { n.spent }; } }
        t.ever = f(t.ever); t.acc = f(t.acc);
        sort(&mut t);
        if key(c, r, &t) < key(c, r, s) { *s = t; }
    }
}

fn start(c: &Case) -> St { let mut s = St::default(); for i in 0..c.h { s.m[i].cur = (0..c.e).find(|&e| c.w[e][i] > 0).unwrap_or(0) as u8; } s }

fn say(c: &Case, a: &[u8; 4], t: &St) -> String {
    let rec = |x: &[Rec; MN]| (0..c.notes).map(|n| { let y = x[n]; let p = |m: u8| (0..c.pays.len()).filter(|&j| m >> j & 1 == 1).map(|j| c.pays[j].name).collect::<Vec<_>>().join(",");
        if y.spent > 0 { format!("note {n} spent by {}", c.pays[y.spent as usize - 1].name) } else if y.mask > 0 { format!("note {n} held for {}", p(y.mask)) } else if y.ver > 0 { format!("note {n} free again") } else { format!("note {n} nothing") } }).collect::<Vec<_>>().join("; ");
    match a[0] { 1 => format!("a member echoes {} in epoch {}", c.pays[a[2] as usize].name, a[3]), 2 => format!("a member reports on epoch {} and goes on", a[2]),
        3 => format!("a member's disk is restored in epoch {}", a[2]), 4 => format!("somebody is shown the count of {} and accepts", c.pays[a[1] as usize].name),
        5 => "a day passes: old votes are no longer accepted".into(), _ => format!("record {}: {}", a[1], rec(&t.seal[a[1] as usize])) }
}

struct Seen { states: usize, story: Option<(String, Vec<String>)>, whole: bool }
// Breadth first, keeps the way back: shortest story.
fn broad(c: &Case, r: &Rules, limit: usize) -> Seen {
    let mut at: HashMap<u128, u32, BuildHasherDefault<Fx>> = HashMap::default();
    let mut all: Vec<(St, u32, [u8; 4])> = vec![(start(c), 0, [0; 4])];
    at.insert(key(c, r, &all[0].0), 0);
    let (mut i, mut out) = (0, vec![]);
    while i < all.len() {
        let s = all[i].0;
        if let Some(f) = fault(c, r, &s) {
            let mut path = vec![]; let mut k = i; while k > 0 { path.push(say(c, &all[k].2, &all[k].0)); k = all[k].1 as usize; } path.reverse();
            return Seen { states: all.len(), story: Some((f, path)), whole: false };
        }
        if all.len() > limit { return Seen { states: all.len(), story: None, whole: false }; }
        steps(c, r, &s, &mut out);
        for (t, a) in &out { let k = key(c, r, t); if !at.contains_key(&k) { at.insert(k, all.len() as u32); all.push((*t, i as u32, *a)); } }
        i += 1;
    }
    Seen { states: all.len(), story: None, whole: true }
}
// Depth first, only the visited keys: for large cases.
fn deep(c: &Case, r: &Rules, limit: usize) -> Seen {
    let mut seen = Set::default(); let mut stack = vec![start(c)]; seen.insert(key(c, r, &stack[0])); let mut out = vec![];
    while let Some(s) = stack.pop() {
        if let Some(f) = fault(c, r, &s) { return Seen { states: seen.len(), story: Some((f, vec![])), whole: false }; }
        if seen.len() > limit { return Seen { states: seen.len(), story: None, whole: false }; }
        steps(c, r, &s, &mut out);
        for (t, _) in &out { if seen.insert(key(c, r, t)) { stack.push(*t); } }
    }
    Seen { states: seen.len(), story: None, whole: true }
}

// The same with 64-bit fingerprints in a table made at the start. With 230 million states the chance that one
// state is taken for another, and so missed, is about 1 in 700 for the whole run.
fn deep64(c: &Case, r: &Rules, limit: usize) -> Seen {
    #[derive(Default)] struct Id(u64);
    impl Hasher for Id { fn finish(&self) -> u64 { self.0 } fn write(&mut self, _: &[u8]) { unreachable!() } fn write_u64(&mut self, v: u64) { self.0 = v; } }
    let fold = |k: u128| { let mix = |mut a: u64| { a ^= a >> 32; a = a.wrapping_mul(0xd6e8_feb8_6659_fd93); a ^= a >> 32; a = a.wrapping_mul(0xd6e8_feb8_6659_fd93); a ^ a >> 32 }; mix(mix(k as u64 ^ 0x9E37_79B9_7F4A_7C15).wrapping_add((k >> 64) as u64)) };
    let mut seen: HashSet<u64, BuildHasherDefault<Id>> = HashSet::with_capacity_and_hasher(limit, BuildHasherDefault::default());
    let mut stack = vec![start(c)]; seen.insert(fold(key(c, r, &stack[0]))); let mut out = vec![];
    while let Some(s) = stack.pop() {
        if let Some(f) = fault(c, r, &s) { return Seen { states: seen.len(), story: Some((f, vec![])), whole: false }; }
        if seen.len() + 1000 > limit { return Seen { states: seen.len(), story: None, whole: false }; }
        steps(c, r, &s, &mut out);
        for (t, _) in &out { if seen.insert(fold(key(c, r, t))) { stack.push(*t); } }
    }
    Seen { states: seen.len(), story: None, whole: true }
}

fn pay(name: &'static str, notes: u8, ver: u8, parent: u8) -> Pay { Pay { name, notes, ver, parent, until: 9 } }
#[derive(Clone, Copy, PartialEq)]
enum Kind { Fork, Multi, Child, Honest, Chain, Joint, Pair, Expire }
fn case(kind: Kind, e: usize, lists: &[&[u8]], bad: &[u8]) -> Case {
    let h = lists[0].len(); let mut w = [[0; MH]; ME]; let mut b = [0; ME];
    for k in 0..e { let l = lists[k.min(lists.len() - 1)]; w[k][..h].copy_from_slice(l); b[k] = bad[k.min(bad.len() - 1)]; }
    let (notes, pays, swap, week, live) = match kind {
        Kind::Fork => (1, vec![pay("x", 1, 0, 0), pay("y", 1, 0, 0), pay("z(new)", 1, 1, 0)], Some((0, 1)), true, vec![]),
        Kind::Multi => (2, vec![pay("P(a+b)", 3, 0, 0), pay("Q(a)", 1, 0, 0), pay("R(b)", 2, 0, 0)], None, true, vec![]),
        Kind::Expire => (1, vec![pay("x", 1, 0, 0), pay("z(new)", 1, 1, 0)], None, true, vec![]),
        Kind::Pair => (2, vec![pay("P(a+b)", 3, 0, 0), pay("Q(a)", 1, 0, 0)], None, true, vec![]),
        Kind::Child => (2, vec![pay("x", 1, 0, 0), pay("y", 1, 0, 0), pay("d(on x)", 2, 0, 1)], None, true, vec![]),
        Kind::Honest => (1, vec![pay("x", 1, 0, 0)], None, false, vec![0]),
        Kind::Chain => (2, vec![pay("x", 1, 0, 0), pay("d(on x)", 2, 0, 1)], None, false, vec![0]),
        // Bob owns note b and signs once; the crook owns note a and signs a rival.
        Kind::Joint => (2, vec![pay("J(a+b)", 3, 0, 0), pay("Q(a)", 1, 0, 0)], None, false, vec![0]),
    };
    let mut pays = pays; if kind == Kind::Expire { pays[0].until = 0; }
    let label = format!("{} | weights {} | crooked {}", match kind { Kind::Fork => "one note signed twice, freed after the week", Kind::Multi => "one owner, two notes, three payments", Kind::Child => "payment on a payment, first one signed twice",
        Kind::Honest => "honest owner", Kind::Chain => "honest owner, payment on a payment", Kind::Joint => "two owners in one payment", Kind::Expire => "payment ran out unfinished, freed after the week", Kind::Pair => "one owner, two notes, two payments, freed after the week" },
        (0..e).map(|k| w[k][..h].iter().map(|x| x.to_string()).collect::<String>()).collect::<Vec<_>>().join(","), b[..e].iter().map(|x| x.to_string()).collect::<String>());
    let week = week && e >= 5; // a note can be free again in record 3 at the earliest, so shorter runs need no week
    Case { label, e, h, w, bad: b, notes, pays, swap, week, live, total: std::array::from_fn(|k| w[k].iter().map(|&x| x as u32).sum::<u32>() + b[k] as u32) }
}
fn tell(what: &str, c: &Case, s: &Seen, want: bool) -> bool {
    match &s.story { None => { println!("{} {what}{} | {} states{}", if want { "NOT CAUGHT" } else if s.whole { "ok " } else { "ok?" }, c.label, s.states, if s.whole { ", all orders" } else { ", STOPPED at the limit" }); !want && s.whole }
        Some((f, p)) => { println!("{} {what}{} | {f}", if want { "caught" } else { "FAULT " }, c.label); for l in p { println!("        {l}"); } want } }
}
const SAME: &[&[u8]] = &[&[1, 1, 1]];
const TURN: &[&[u8]] = &[&[1, 1, 1, 0, 0], &[1, 1, 0, 1, 0], &[1, 0, 0, 1, 1], &[0, 0, 1, 1, 1]];
const ONE: &[&[u8]] = &[&[1, 1, 1, 0], &[1, 1, 0, 1]];
const WAVE: &[&[u8]] = &[&[2, 1, 1], &[1, 1, 2], &[1, 2, 1]];

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let num = |k: usize, d: usize| a.get(k).and_then(|x| x.parse().ok()).unwrap_or(d);
    let mut good = true;
    match a.get(1).map(String::as_str).unwrap_or("rules") {
        "rules" => { let cap = num(2, 58_000_000);
            // cases with a changing list that are too large here stand in "big"
            for (kind, e) in [(Kind::Honest, 4), (Kind::Fork, 3), (Kind::Child, 3), (Kind::Multi, 3), (Kind::Chain, 3), (Kind::Fork, 4), (Kind::Honest, 5), (Kind::Fork, 5), (Kind::Pair, 5)] {
                for (l, b) in [(SAME, 1), (ONE, 1), (WAVE, 1), (TURN, 1)] { if (l == TURN && kind != Kind::Honest && (kind != Kind::Fork || e > 3)) || (l == ONE && ([Kind::Child, Kind::Multi, Kind::Pair].contains(&kind) || (kind == Kind::Fork && e > 3))) { continue; } let c = case(kind, e, l, &[b]); good &= tell("", &c, &deep(&c, &ALL, cap), false); } }
        }
        "faults" => { let cap = num(2, 6_000_000);
            let list: Vec<(&str, Rules, Kind, usize, &[&[u8]], u8)> = vec![
                ("C3 with one list only", Rules { both_lists: false, ..ALL }, Kind::Fork, 3, TURN, 1),
                ("payee does not look into the record", Rules { payee_looks: false, ..ALL }, Kind::Fork, 3, TURN, 1),
                ("own book of the last epoch ignored", Rules { book: false, ..ALL }, Kind::Fork, 3, SAME, 1),
                ("echo after the report", Rules { stop: false, ..ALL }, Kind::Fork, 3, SAME, 1),
                ("record forgets what it saw", Rules { hold: false, ..ALL }, Kind::Fork, 3, SAME, 1),
                ("seen alone counts as paid", Rules { promote: true, ..ALL }, Kind::Fork, 3, SAME, 1),
                ("disk restored, votes on at once", Rules { loss: Some(0), ..ALL }, Kind::Fork, 3, SAME, 1),
                ("disk restored, silent for the running epoch only", Rules { loss: Some(1), ..ALL }, Kind::Fork, 3, SAME, 1),
                ("paid, but silent for the whole week", Rules { payee_shows: false, ..ALL }, Kind::Fork, 5, SAME, 1),
                ("payee takes votes of any age", Rules { fresh: false, ..ALL }, Kind::Fork, 5, SAME, 1),
                ("the week starts at once", Rules { wait: 0, ..ALL }, Kind::Fork, 5, SAME, 1),
                ("only the quarrelled note is freed", Rules { together: false, ..ALL }, Kind::Multi, 5, SAME, 1),
                ("beaten payment not struck from its other note", Rules { strike: false, ..ALL }, Kind::Multi, 3, SAME, 1),
                ("payment built on a payment without its count", Rules { parent_final: false, ..ALL }, Kind::Child, 3, SAME, 1),
                ("leaving member stops at once", Rules { leaver_helps: false, ..ALL }, Kind::Honest, 3, ONE, 1),
                ("two owners in one payment", ALL, Kind::Joint, 3, SAME, 1),
                ("crooked weight above one third", ALL, Kind::Fork, 3, &[&[1, 1]], 2),
            ];
            for (what, r, k, e, l, b) in list { let c = case(k, e, l, &[b]); good &= tell(&format!("{what} | "), &c, &broad(&c, &r, cap), true); }
            // Two rules are courtesy, not safety: the proof does not use them and leaving them out finds nothing.
            for (what, r) in [("not needed for safety: a member looks into the record", Rules { member_looks: false, ..ALL }), ("not needed for safety: a member's record is at most two epochs old", Rules { one_open: false, ..ALL })] {
                for (l, e) in [(SAME, 3)] { let c = case(Kind::Fork, e, l, &[1]); good &= tell(&format!("{what} | "), &c, &deep(&c, &r, 58_000_000), false); } }
        }
        "disks" => { let cap = num(2, 58_000_000);
            let r = Rules { loss: Some(2), ..ALL };
            for l in [SAME, ONE] { let c = case(Kind::Fork, 5, l, &[1]); good &= tell("disk restored, silent for two epochs | ", &c, &deep(&c, &r, cap), false); }
        }
        "expiry" => { let cap = num(2, 58_000_000);
            for (e, l) in [(5, SAME), (5, WAVE), (5, ONE)] { let c = case(Kind::Expire, e, l, &[1]); good &= tell("", &c, &deep(&c, &ALL, cap), false); }
            for (what, r) in [("reached? new payment final | ", Rules { seek: Some(1), ..ALL }), ("votes of any age | ", Rules { fresh: false, ..ALL }), ("paid but silent | ", Rules { payee_shows: false, ..ALL })] {
                let c = case(Kind::Expire, 5, SAME, &[1]); good &= tell(what, &c, &broad(&c, &r, 6_000_000), true); }
        }
        "reach" => for (k, e, j, l) in [(Kind::Fork, 5, 2, SAME), (Kind::Expire, 5, 1, ONE), (Kind::Child, 3, 2, SAME), (Kind::Multi, 3, 0, SAME), (Kind::Multi, 3, 2, SAME)] {
            let c = case(k, e, l, &[1]); good &= tell("can the good end be reached? | ", &c, &broad(&c, &Rules { seek: Some(j), ..ALL }, 3_000_000), true); },
        "weights" => { let top = num(2, 2) as u8; let (mut n, mut states, mut most) = (0u64, 0u64, 0);
            // every table of weights for three honest identities and three epochs, the largest crooked weight below one third
            let rows: Vec<[u8; 3]> = (0..(top as u32 + 1).pow(3)).map(|k| { let q = top as u32 + 1; [(k % q) as u8, (k / q % q) as u8, (k / q / q) as u8] }).filter(|r| r.iter().sum::<u8>() > 0).collect();
            let kinds = [Kind::Fork, Kind::Child, Kind::Multi, Kind::Honest];
            'all: for x in &rows { for y in &rows { for z in &rows {
                let col = |i: usize| (x[i], y[i], z[i]); if !(col(0) >= col(1) && col(1) >= col(2)) { continue; } // order of names does not matter
                let b = |r: &[u8; 3]| { let h: u8 = r.iter().sum(); (h - 1) / 2 }; // 3b < h + b
                for k in kinds { let c = case(k, 3, &[x, y, z], &[b(x), b(y), b(z)]); let s = deep(&c, &ALL, 50_000_000); n += 1; if n % 20 == 0 { eprintln!("  {n} cases, {states} states"); } states += s.states as u64; most = most.max(s.states);
                    if s.story.is_some() || !s.whole { good = false; tell("", &c, &broad(&c, &ALL, 5_000_000), false); break 'all; } } } } }
            println!("{} {n} cases, {states} states in all, largest {most}, all orders", if good { "ok " } else { "FAULT" });
        }
        "seven" => { let cap = num(2, 58_000_000);
            if a.get(3).is_none() { println!("(3 epochs with one member replaced is large: add the word all)"); }
            const S7: &[&[u8]] = &[&[1, 1, 1, 1, 1]]; const T7: &[&[u8]] = &[&[1, 1, 1, 1, 1, 0], &[0, 1, 1, 1, 1, 1]];
            for (k, e, l) in [(Kind::Honest, 4, S7), (Kind::Honest, 4, T7), (Kind::Fork, 2, S7), (Kind::Fork, 2, T7), (Kind::Fork, 3, S7), (Kind::Fork, 3, T7)] { if l == T7 && e == 3 && a.get(3).is_none() { continue; } let c = case(k, e, l, &[2]); good &= tell("", &c, &deep(&c, &ALL, cap), false); } }
        "big" => { let cap = num(2, 230_000_000); const FIVE: &[&[u8]] = &[&[1, 1, 1, 1, 1]];
            for (k, e, l, b) in [(Kind::Child, 3, ONE, 1), (Kind::Multi, 3, ONE, 1), (Kind::Fork, 3, FIVE, 2), (Kind::Fork, 4, ONE, 1), (Kind::Pair, 4, ONE, 1), (Kind::Multi, 4, SAME, 1), (Kind::Child, 4, SAME, 1)] { let c = case(k, e, l, &[b]); good &= tell("", &c, &deep64(&c, &ALL, cap), false); } }
        "zones" => good = zones(),
        other => panic!("unknown: {}", other),
    }
    println!("{}", if good { "RESULT: as expected" } else { "RESULT: NOT as expected" });
    std::process::exit(!good as i32);
}

// A zone: seven witnesses, all crooked, may write anything. Main members sign a next root; a block books one
// signed successor of the last booked root. Roots: 0 true, 1 also true but different, 2 false, 3 true but its data is hidden.
fn zones() -> bool {
    #[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
    struct Z { sign: [[u8; 3]; 2], booked: [u8; 2] } // three honest members of four, two steps
    let mut good = true;
    for (what, recheck, data, once, want) in [("all rules", true, true, false, ""), ("members sign without checking", false, true, false, "THEFT"), ("members sign without the data", true, false, false, "TRAPPED"), ("one signature per step, as for a note", true, true, true, "STUCK")] {
        let mut seen = HashSet::new(); let mut stack = vec![Z::default()]; let mut found = std::collections::BTreeSet::new(); seen.insert(stack[0]);
        while let Some(z) = stack.pop() {
            for v in 0..2 { match z.booked[v] { 3 => { found.insert("THEFT"); } 4 => { found.insert("TRAPPED"); } _ => {} } }
            let v = if z.booked[0] == 0 { 0 } else { 1 }; if z.booked[1] > 0 { continue; }
            let may = |m: u8, r: u8| m >> r & 1 == 0 && (r != 2 || !recheck) && (r != 3 || !data) && !(once && m != 0);
            let mut next = vec![];
            for i in 0..3 { for r in 0..4 { if may(z.sign[v][i], r) { let mut t = z; t.sign[v][i] |= 1 << r; t.sign[v].sort(); next.push(t); } } }
            for r in 0..4u8 { if z.sign[v].iter().filter(|m| **m >> r & 1 == 1).count() + 1 >= 3 { let mut t = z; t.booked[v] = r + 1; next.push(t); } }
            // honest members alone (3 of 4) must be able to book some true root
            if !(0..2).any(|r| z.sign[v].iter().all(|&m| m >> r & 1 == 1 || may(m, r))) { found.insert("STUCK"); }
            for t in next { if seen.insert(t) { stack.push(t); } }
        }
        let ok = if want.is_empty() { found.is_empty() } else { found.contains(want) }; good &= ok;
        println!("{} zone, {what}: {} states, {}", if ok { if want.is_empty() { "ok " } else { "caught" } } else { "WRONG" }, seen.len(), if found.is_empty() { "nothing wrong".into() } else { format!("{found:?}") });
    }
    good
}
