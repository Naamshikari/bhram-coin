// The pocket (docs/POCKET.md): small payments while more than a third of the network is silent.
// Every order of events in small networks: signing, freezing, showing, quick and slow closing, a lost disk.
//
//   rustc --edition 2021 -O docs/models/pocket.rs -o /tmp/pocket && /tmp/pocket
//
// Crooked weight signs everything for everybody at any time, and leaves out of its reports what it likes.
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Rules { cap: bool, stop: bool, quick: bool, end: bool, shows: bool, lost: Option<bool>, all_seen: bool } // lost: Some(true) signs on after a lost disk
const ALL: Rules = Rules { cap: true, stop: true, quick: true, end: true, shows: true, lost: Some(false), all_seen: true };

struct Net { w: Vec<u32>, bad: u32, accept: u32, cover: u32, pay: Vec<u32>, spread: bool }
impl Net {
    fn total(&self) -> u32 { self.w.iter().sum::<u32>() + self.bad }
    // What one member signs at most: cover * (a - 1/3) / (2/3), with a = accept / total. The true crooked weight is not known.
    fn cap(&self, r: &Rules) -> u32 { if r.cap { self.cover * (3 * self.accept - self.total()) / (2 * self.total()) } else { self.cover } }
    // Quick closing: reports of more than 1 + 1/3 - a. (Fault: an ordinary quorum.)
    fn enough(&self, r: u32, q: bool) -> bool { if q { 3 * r > 4 * self.total() - 3 * self.accept } else { 3 * r > 2 * self.total() } }
    fn sum(&self, m: u8) -> u32 { (0..self.pay.len()).filter(|&j| m >> j & 1 == 1).map(|j| self.pay[j]).sum() }
}
// signed: everything ever signed; book: what he remembers; frozen: he has reported and signs no more
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
struct M { signed: u8, book: u8, frozen: bool, lost: bool }
#[derive(Clone, PartialEq, Eq, Hash)]
struct S { m: Vec<M>, taken: u8, paid: u8, over: bool, closed: bool } // taken: a payee accepted; paid: booked out of the cover; over: the pocket's last hour is past

fn count(n: &Net, s: &S, j: usize) -> u32 { n.bad + s.m.iter().enumerate().filter(|(_, m)| m.signed >> j & 1 == 1).map(|(i, _)| n.w[i]).sum::<u32>() }
fn fault(n: &Net, r: &Rules, s: &S) -> Option<String> {
    let valid = (0..n.pay.len()).filter(|&j| count(n, s, j) >= n.accept).fold(0u8, |a, j| a | 1 << j);
    if n.sum(valid | s.paid) > n.cover && n.sum(valid) > n.cover { return Some(format!("payments of {} are good, the cover is {}", n.sum(valid), n.cover)); }
    if s.closed && s.taken & !s.paid != 0 { return Some("somebody accepted a payment and the pocket is closed without paying him".into()); }
    // An honest owner: he spends no more than the cap in all. Then every honest member who answers signs every payment.
    if !n.spread && r.lost.is_none() && !s.over && !s.closed { for j in 0..n.pay.len() { if s.m.iter().any(|m| !m.frozen && m.signed >> j & 1 == 0 && n.sum(m.book | 1 << j) > n.cap(r)) { return Some("an honest owner is refused".into()); } } }
    None
}
fn steps(n: &Net, r: &Rules, s: &S) -> Vec<(String, S)> {
    let mut out = vec![];
    for i in 0..s.m.len() { let m = s.m[i];
        let mut put = |what: String, x: M| { let mut t = s.clone(); t.m[i] = x; out.push((what, t)); };
        for j in 0..n.pay.len() { let b = 1u8 << j;
            if m.signed & b == 0 && n.sum(m.book | b) <= n.cap(r) && (!m.frozen || !r.stop) && (!s.over || !r.end) && (!m.lost || r.lost == Some(true)) {
                put(format!("a member signs payment {j} ({})", n.pay[j]), M { signed: m.signed | b, book: m.book | b, ..m }); } }
        if !m.frozen && !m.lost { put("a member freezes the pocket and reports".into(), M { frozen: true, ..m }); }
        if r.lost.is_some() && !m.lost && !m.frozen && m.book != 0 && s.m.iter().all(|x| !x.lost) { put("a member loses his disk".into(), M { book: 0, lost: true, ..m }); }
    }
    let mut go = |what: String, f: &dyn Fn(&mut S)| { let mut t = s.clone(); f(&mut t); out.push((what, t)); };
    for j in 0..n.pay.len() { let b = 1u8 << j; if count(n, s, j) >= n.accept {
        if s.taken & b == 0 && (!s.over || !r.end) { go(format!("a payee accepts payment {j}"), &|t| t.taken |= b); }
        if s.paid & b == 0 && !s.closed { go(format!("the count of payment {j} is shown and booked"), &|t| t.paid |= b); }
    } }
    if !s.over { go("the pocket's last hour passes".into(), &|t| t.over = true); }
    if !s.closed {
        // Quick: enough reports, everything seen is paid, the rest goes back at once. If more was seen than the cover holds, only the slow way.
        let ready: Vec<usize> = (0..s.m.len()).filter(|&i| s.m[i].frozen).collect();
        for pick in 0u32..1 << ready.len() { let on: Vec<usize> = ready.iter().enumerate().filter(|(b, _)| pick >> b & 1 == 1).map(|(_, &i)| i).collect();
            if !n.enough(n.bad + on.iter().map(|&i| n.w[i]).sum::<u32>(), r.quick) { continue; }
            let seen = on.iter().fold(s.paid, |a, &i| a | s.m[i].signed);
            if n.sum(seen) <= n.cover || !r.all_seen { go("the pocket is closed quickly".into(), &|t| { t.closed = true; if r.all_seen { t.paid = seen; } }); }
        }
        // Slow: a week after the last hour; whoever accepted has shown his count by then.
        if (s.over || !r.end) && (s.taken & !s.paid == 0 || !r.shows) { go("a week later the pocket is closed slowly".into(), &|t| t.closed = true); }
    }
    for (_, t) in &mut out { for a in 0..n.w.len() { for b in a + 1..n.w.len() { if n.w[a] == n.w[b] && t.m[b] < t.m[a] { t.m.swap(a, b); } } } }
    out
}
fn run(what: &str, n: &Net, r: Rules, bad_wanted: bool) -> bool {
    assert!(3 * n.bad < n.total() || bad_wanted);
    let first = S { m: vec![M::default(); n.w.len()], taken: 0, paid: 0, over: false, closed: false };
    let mut at: HashMap<S, usize> = HashMap::new(); let mut all = vec![(first.clone(), 0usize, String::new())]; at.insert(first, 0); let mut i = 0;
    while i < all.len() { let s = all[i].0.clone();
        if let Some(f) = fault(n, &r, &s) { println!("{} {what}: {f}", if bad_wanted { "caught" } else { "FAULT " });
            let mut k = i; let mut way = vec![]; while k > 0 { way.push(all[k].2.clone()); k = all[k].1; } for w in way.iter().rev() { println!("        {w}"); } return bad_wanted; }
        for (w, t) in steps(n, &r, &s) { if !at.contains_key(&t) { at.insert(t.clone(), all.len()); all.push((t, i, w)); } }
        i += 1;
    }
    println!("{} {what}: members {:?}, crooked {} of {}, payee asks {}, cover {}, each signs up to {}, payments {:?}: {} states, all orders", if bad_wanted { "NOT CAUGHT" } else { "ok " }, n.w, n.bad, n.total(), n.accept, n.cover, n.cap(&r), n.pay, all.len());
    !bad_wanted
}
fn main() {
    let net = |w: &[u32], bad, accept, cover, pay: &[u32], spread| Net { w: w.to_vec(), bad, accept, cover, pay: pay.to_vec(), spread };
    let mut good = true;
    // a cheating owner: he signs more than he has cover for and shows each member what he likes
    for n in [net(&[1; 5], 2, 4, 6, &[2, 2, 2, 2], true), net(&[1; 5], 2, 4, 6, &[1, 1, 2, 2], true), net(&[1; 5], 2, 4, 9, &[3, 3, 3, 2], true), net(&[2, 2, 1], 2, 4, 6, &[2, 2, 2, 2], true),
              net(&[3, 1, 1], 2, 4, 6, &[2, 2, 2, 2], true), net(&[1; 7], 3, 5, 8, &[2, 2, 2, 2, 2], true), net(&[2, 2, 2, 1], 3, 5, 8, &[2, 2, 2, 2, 2], true), net(&[1; 7], 3, 6, 5, &[2, 2, 2, 2], true), net(&[3, 1, 1], 2, 4, 14, &[5, 5, 5], true), net(&[1; 3], 1, 2, 8, &[2, 2, 2, 2, 2], true)] { good &= run("cheating owner", &n, ALL, false); }
    good &= run("honest owner", &net(&[1; 5], 2, 4, 9, &[1, 1, 1], false), Rules { lost: None, ..ALL }, false);
    let n = net(&[1; 5], 2, 4, 6, &[2, 2, 2, 2], true);
    for (what, r) in [("members sign up to the whole cover", Rules { cap: false, ..ALL }), ("a member signs after his report", Rules { stop: false, ..ALL }), ("quick closing with two thirds only", Rules { quick: false, ..ALL }),
                      ("quick closing pays only what was shown", Rules { all_seen: false, ..ALL }), ("no last hour", Rules { end: false, ..ALL }), ("paid but silent for the week", Rules { shows: false, ..ALL })] { good &= run(what, &n, r, true); }
    good &= run("lost disk, signs on", &net(&[3, 1, 1], 2, 4, 14, &[5, 5, 5], true), Rules { lost: Some(true), ..ALL }, true);
    good &= run("crooked weight above a third", &net(&[1; 4], 3, 4, 6, &[2, 2, 2, 2], true), ALL, true);
    println!("{}", if good { "RESULT: as expected" } else { "RESULT: NOT as expected" });
    std::process::exit(!good as i32);
}
