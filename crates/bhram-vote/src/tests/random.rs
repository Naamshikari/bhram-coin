//! Whole networks: real members, counters, payees and records, in random
//! order, with crooks that echo everything for everybody, hide what they
//! like and pick the reports. After every step a judge who sees all
//! looks for a fault. The same judge has to find faults when a rule or
//! an assumption is broken, or these tests would prove nothing.

use super::*;
use crate::bits::Bits;
use crate::count::payee_accepts;
use crate::counter::{AddError, Counter};
use crate::list::Change;
use crate::member::{Ballot, Disk, LogEntry, Member};
use crate::streams::{Got, StreamError};
use crate::vote::Packet;
use std::format;
use std::string::String;

struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 33) as usize % n
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.roll(n) == 0
    }
}

#[derive(Clone, Copy)]
struct Setup {
    honest: usize,
    crooks: usize,
    /// One member leaves and one joins, every few epochs.
    change: bool,
    /// Disks are lost.
    lose: bool,
    /// Broken on purpose: a lost disk is taken for the newest.
    deny_loss: bool,
    /// Broken on purpose: who was paid shows nothing.
    keep_quiet: bool,
    /// Records in one era.
    era: u64,
    /// Broken on purpose: nobody checks what a payment claims (E3).
    believe: bool,
}
const NORMAL: Setup = Setup {
    honest: 3,
    crooks: 1,
    change: false,
    lose: false,
    deny_loss: false,
    keep_quiet: false,
    era: 1_008,
    believe: false,
};

struct Node {
    m: Member,
    /// The newest record he has.
    view: usize,
    log: Vec<LogEntry>,
}
/// The packets as this voter has them.
fn on_shelf(
    nodes: &BTreeMap<usize, Node>,
    epoch: Epoch,
    voter: &OwnerCommit,
    packer: &OwnerCommit,
) -> Vec<Arc<Packet>> {
    let who = [voter, packer].into_iter().find_map(|k| {
        let node = nodes.get(&(k.0[0] as usize - 1))?;
        node.m.streams(epoch)
    });
    who.map_or(Vec::new(), |s| s.packets(packer).to_vec())
}
struct World {
    s: Setup,
    dice: Dice,
    now: u64,
    history: Vec<Records>,
    /// The newest records with the counts booked since.
    head: Records,
    nodes: BTreeMap<usize, Node>,
    crooks: Vec<usize>,
    slips: BTreeMap<PaymentId, Arc<Slip>>,
    counter: Counter,
    reports: BTreeMap<Epoch, BTreeMap<OwnerCommit, Arc<TrueVote>>>,
    /// Honest echoes, as the judge sees them.
    echoes: BTreeMap<(Epoch, PaymentId), BTreeSet<OwnerCommit>>,
    finals: BTreeMap<PaymentId, Epoch>,
    accepted: BTreeMap<PaymentId, (u64, Opened)>,
    next_key: usize,
    freed: usize,
    /// Lost keys and the new ones, for the next record.
    rekey: Vec<(usize, usize)>,
    found: Option<String>,
    /// Trees of the closed eras.
    archive: Vec<crate::map::Map<NoteKey, Mark, true>>,
}

/// The same quarrels in many eras: every payment with every claim.
fn slips_for_eras() -> Vec<Arc<Slip>> {
    let mut v = Vec::new();
    for ver in 0..2 {
        for until in 0..12 {
            for (i, notes) in [&[1][..], &[1], &[2, 3], &[2]].into_iter().enumerate() {
                let mut p = payment(notes, ver, 900, &[]);
                p.until = vec![until; notes.len()];
                let id = 100 + 100 * ver as usize + 4 * until as usize + i;
                let s = Slip::checked(pid(id), p, &vec![key(0); notes.len()], false);
                v.push(Arc::new(s.unwrap()));
            }
        }
    }
    v
}
fn all_slips() -> Vec<Arc<Slip>> {
    let mut v = Vec::new();
    for ver in 0..2 {
        let b = 10 + 40 * ver as usize;
        v.push(slip(b, &[1], ver, 90, &[]));
        v.push(slip(b + 1, &[1], ver, 90, &[]));
        v.push(slip(b + 2, &[2, 3], ver, 90, &[]));
        v.push(slip(b + 3, &[2], ver, 90, &[]));
        v.push(slip(b + 4, &[3], ver, 90, &[]));
        // Runs out early.
        v.push(slip(b + 5, &[4], ver, 2 + 6 * u64::from(ver), &[]));
        v.push(slip(b + 6, &[4], ver, 90, &[]));
    }
    // Built on 10.
    v.push(slip(30, &[5], 0, 90, &[10]));
    v
}

impl World {
    fn new(s: Setup, seed: u64) -> Self {
        let n = s.honest + s.crooks;
        let mut head = genesis(n);
        let small = s.era < 1_000;
        if small {
            let t = Times {
                era_records: s.era,
                week_records: 2,
                ..times()
            };
            let members: Vec<(usize, u64)> = (0..n).map(|i| (i, 1)).collect();
            head = Records::genesis(GenesisHash([9; 32]), t, list(&members), RULES, T0);
        }
        let slips = if small { slips_for_eras() } else { all_slips() };
        let nodes = (0..s.honest)
            .map(|i| {
                let m = Member::new(key(i));
                (
                    i,
                    Node {
                        m,
                        view: 0,
                        log: Vec::new(),
                    },
                )
            })
            .collect();
        let mut w = Self {
            s,
            dice: Dice(seed.wrapping_mul(2).wrapping_add(1) ^ 0x5EED_0000_1234_5678),
            now: T0,
            history: vec![head.clone()],
            head,
            nodes,
            crooks: (s.honest..n).collect(),
            slips: slips.into_iter().map(|s| (s.id(), s)).collect(),
            counter: Counter::new(),
            reports: BTreeMap::new(),
            echoes: BTreeMap::new(),
            finals: BTreeMap::new(),
            accepted: BTreeMap::new(),
            next_key: n,
            freed: 0,
            rekey: Vec::new(),
            found: None,
            archive: Vec::new(),
        };
        for i in 0..s.honest {
            w.turn(i);
        }
        w
    }
    fn newest(&self) -> Epoch {
        self.head.newest()
    }
    /// Disk first, then the wire.
    fn flush(&mut self, i: usize) {
        let node = self.nodes.get_mut(&i).unwrap();
        let step = node.m.take();
        for e in step.write() {
            let bytes = bhram_core::Encode::to_bytes(e);
            let back: LogEntry = bhram_core::Decode::from_bytes(&bytes).unwrap();
            assert_eq!(&back, e);
            node.log.push(back);
        }
        // Now and then the power goes between the disk and the wire.
        if self.dice.one_in(40) && !node.m.is_retired() {
            drop(step.written());
            let records = &self.history[node.view];
            node.m = Member::restore(key(i), node.log.clone(), Disk::Newest, records);
            return self.flush(i);
        }
        for b in step.written() {
            // What a vote says is what others can count.
            let v = Arc::new(sim::unsigned(&b).unwrap());
            let streams = self.nodes[&i].m.streams(b.vote.epoch).unwrap();
            for id in streams.resolve(v, &|_, _| Vec::new()).unwrap().echoed() {
                self.echoes
                    .entry((b.vote.epoch, *id))
                    .or_default()
                    .insert(key(i));
            }
            self.send(&b);
        }
    }
    fn send(&mut self, b: &Ballot) {
        let vote = Arc::new(sim::unsigned(b).unwrap());
        let (epoch, member) = (vote.vote().epoch, vote.vote().member);
        let mut packets = b.packets.clone();
        let mut proofs = Vec::new();
        for _ in 0..200 {
            let shelf = |v: &OwnerCommit, p: &OwnerCommit| on_shelf(&self.nodes, epoch, v, p);
            let got = Got {
                packets: &packets,
                proofs: &proofs,
                shelf: &shelf,
            };
            let why = match self.counter.add(&self.head, vote.clone(), got, |_| true) {
                Err(AddError::Stream(why)) => why,
                _ => break,
            };
            match why {
                // Everything comes from the voter himself.
                StreamError::Missing { packer, .. } => {
                    packets.retain(|p| p.packer != packer);
                    packets.extend(on_shelf(&self.nodes, epoch, &member, &packer));
                }
                StreamError::NoProof { packer } => {
                    let i = member.0[0] as usize - 1;
                    let streams = self.nodes[&i].m.streams(epoch).unwrap();
                    proofs.push(sim::verify_proof(streams.proof(&packer).unwrap()).unwrap());
                }
                _ => break,
            }
        }
        if vote.vote().report {
            self.reports.entry(epoch).or_default().insert(member, vote);
        }
    }
    fn turn(&mut self, i: usize) {
        let front = if self.dice.one_in(2) {
            self.counter.front(&self.head)
        } else {
            0
        };
        let now = self.now;
        let node = self.nodes.get_mut(&i).unwrap();
        node.m.turn(&self.history[node.view], now, front);
        self.flush(i);
    }
    fn era(&self) -> u64 {
        self.newest() / self.s.era
    }
    /// E3, as the rules check it, with paths from an archive.
    fn claims_hold(&self, slip: &Slip) -> bool {
        self.s.believe
            || slip.payment().claims().all(|(s, until)| {
                until <= self.archive.len() as u64
                    && (0..=until).any(|from| {
                        let eras = (from..until).rev();
                        let paths = eras.map(|e| self.archive[e as usize].prove(&s.note));
                        let proof = crate::eras::ClaimProof(paths.collect());
                        self.head.claim_holds(s, until, None, &proof)
                    })
            })
    }
    fn is_final(&self, id: &PaymentId) -> bool {
        self.finals.contains_key(id)
    }
    fn pick<T: Clone>(&mut self, from: Vec<T>) -> Option<T> {
        if from.is_empty() {
            return None;
        }
        let at = self.dice.roll(from.len());
        Some(from[at].clone())
    }
    /// A crook's vote for everything in all streams but `without`.
    fn forge(&mut self, who: usize, epoch: Epoch, report: bool, without: &[PaymentId]) {
        let Some(streams) = self.counter.streams(epoch) else {
            return;
        };
        let mut heads = Vec::new();
        let mut all = Vec::new();
        for p in streams.packers() {
            let packets = streams.packets(p);
            let mut bits = Bits::default();
            for q in packets {
                let open = (0..q.ids.len()).filter(|i| without.contains(&q.ids[*i]));
                bits.set(open.filter_map(|i| q.place(i)), |_| true);
            }
            heads.extend(streams.head(p, packets.len(), bits.root()));
            all.push(bits);
        }
        self.now += 1;
        let b = Ballot {
            vote: Vote::new(epoch, key(who), self.now, report, &heads, &[]),
            heads,
            bits: all,
            packets: Vec::new(),
            parents: Vec::new(),
            missing: Vec::new(),
        };
        self.send(&b);
    }
    fn step(&mut self) {
        self.now += self.dice.roll(30_000) as u64;
        match self.dice.roll(20) {
            0..=8 => {
                let i = self.pick(self.nodes.keys().copied().collect()).unwrap();
                let mut from: Vec<Arc<Slip>> = self.slips.values().cloned().collect();
                // Mostly the claim that an honest owner makes now.
                let fits = self.era().saturating_sub(1);
                if self.s.era < 1_000 && !self.dice.one_in(8) {
                    from.retain(|s| s.payment().until.iter().all(|u| *u == fits));
                }
                let Some(slip) = self.pick(from) else {
                    return;
                };
                if !self.claims_hold(&slip) {
                    return;
                }
                let parents = slip.payment().parents.iter().all(|p| self.is_final(p));
                let node = self.nodes.get_mut(&i).unwrap();
                let _ = node.m.slip(&self.history[node.view], slip, parents, true);
                self.flush(i);
            }
            9..=11 => {
                let i = self.pick(self.nodes.keys().copied().collect()).unwrap();
                let now = self.now;
                let node = self.nodes.get_mut(&i).unwrap();
                node.m.vote(&self.history[node.view], now);
                self.flush(i);
            }
            12 | 13 => {
                let i = self.pick(self.nodes.keys().copied().collect()).unwrap();
                let top = self.history.len() - 1;
                let node = self.nodes.get_mut(&i).unwrap();
                node.view = (node.view + 1).min(top);
                self.turn(i);
            }
            14 => {
                self.now += 10 * MIN;
                for i in self.nodes.keys().copied().collect::<Vec<_>>() {
                    if self.dice.one_in(2) {
                        self.turn(i);
                    }
                }
            }
            15 => {
                for who in self.crooks.clone() {
                    let e = self.newest() + 1 + self.dice.roll(2) as u64;
                    self.forge(who, e, false, &[]);
                }
            }
            16 | 17 => self.close(),
            18 => self.pay(),
            _ => self.crash(),
        }
        self.look();
    }
    /// Somebody is shown a count and takes it, by the rules.
    fn pay(&mut self) {
        let slip = self.pick(self.slips.values().cloned().collect()).unwrap();
        let Some((epoch, _)) = self.counter.is_final(&self.head, &slip) else {
            return;
        };
        let one = std::slice::from_ref(&slip);
        let count = self.counter.count(&self.head, one, epoch).unwrap();
        let bytes = bhram_core::Encode::to_bytes(&count);
        assert_eq!(count, bhram_core::Decode::from_bytes(&bytes).unwrap());
        let find = |_: &PaymentId| Some(slip.clone());
        let opened = sim::open_unsigned(&count, find, &self.head)
            .unwrap()
            .remove(0);
        let view = self.dice.roll(self.history.len());
        if payee_accepts(&self.history[view], &opened, self.now).is_ok() {
            self.accepted.entry(slip.id()).or_insert((self.now, opened));
        }
    }
    fn close(&mut self) {
        let e = self.newest() + 1;
        // Crooks: any report, but not with two rivals in it, which would
        // be refused.
        for who in self.crooks.clone() {
            let mut kept: Vec<Arc<Slip>> = Vec::new();
            let mut without = Vec::new();
            for s in self.slips.values().cloned().collect::<Vec<_>>() {
                if self.dice.one_in(2) || kept.iter().any(|k| k.is_rival_of(&s)) {
                    without.push(s.id());
                } else {
                    kept.push(s);
                }
            }
            if self
                .reports
                .get(&e)
                .is_none_or(|r| !r.contains_key(&key(who)))
            {
                self.forge(who, e, true, &without);
            }
        }
        let list = self.head.list(e).unwrap().clone();
        let mut votes: Vec<Arc<TrueVote>> = Vec::new();
        for (m, v) in self.reports.get(&e).into_iter().flatten() {
            if !list.has(m) {
                continue;
            }
            // A member with an old disk makes a second stream. Every
            // other report can be read.
            match self
                .counter
                .streams(e)
                .unwrap()
                .resolve(v.clone(), &|v, p| on_shelf(&self.nodes, e, v, p))
            {
                Ok(_) => votes.push(v.clone()),
                Err(why) => assert!(self.s.deny_loss, "{why:?}"),
            }
        }
        let weigh = |v: &[Arc<TrueVote>]| list.weigh(v.iter().map(|v| &v.vote().member));
        if !list.is_quorum(weigh(&votes)) {
            return;
        }
        // The smallest quorum the maker of the block likes.
        for _ in 0..votes.len() {
            let mut fewer = votes.clone();
            fewer.remove(self.dice.roll(fewer.len()));
            if list.is_quorum(weigh(&fewer)) && !self.dice.one_in(4) {
                votes = fewer;
            }
        }
        let streams = self.counter.streams(e).unwrap();
        let mut reports: Vec<Report> = Vec::new();
        for v in votes {
            reports.push(
                streams
                    .resolve(v, &|v, p| on_shelf(&self.nodes, e, v, p))
                    .unwrap(),
            );
        }
        // P4: whoever was paid shows it, within four days.
        let mut counts: Vec<Opened> = Vec::new();
        for (at, o) in self.accepted.values() {
            if !self.s.keep_quiet && (self.now > at + 2 * 24 * 60 * MIN || self.dice.one_in(3)) {
                counts.push(o.clone());
            }
        }
        for (id, e) in &self.finals {
            if !self.s.keep_quiet && self.dice.one_in(8) {
                counts.push(self.full_count(id, *e));
            }
        }
        // A day or so between two records, so that weeks pass.
        self.now += [10 * MIN, 24 * 60 * MIN, 24 * 60 * MIN][self.dice.roll(3)];
        let mut orders = Orders::default();
        if self.s.change && self.dice.one_in(2) {
            let next = self.head.list(e + 1).unwrap().clone();
            let old: Vec<usize> = self
                .nodes
                .keys()
                .copied()
                .filter(|i| next.has(&key(*i)))
                .collect();
            if let Some(old) = self.pick(old) {
                let new = self.next_key;
                self.next_key += 1;
                orders.changes = vec![
                    Change::Leave { bond: bond(old) },
                    Change::Join(Seat {
                        bond: bond(new),
                        vote_key: key(new),
                        weight: 1,
                    }),
                ];
                self.join(new);
            }
        }
        for (old, new) in core::mem::take(&mut self.rekey) {
            orders.changes.push(Change::Leave { bond: bond(old) });
            orders.changes.push(Change::Join(Seat {
                bond: bond(new),
                vote_key: key(new),
                weight: 1,
            }));
            self.join(new);
        }
        let closing = loop {
            let judged = |id: &PaymentId| {
                Some(
                    self.slips
                        .get(id)
                        .filter(|s| self.claims_hold(s))
                        .cloned()
                        .map_or(Judged::Bad, Judged::Good),
                )
            };
            match self.head.plan(&reports, &counts, judged, &orders) {
                Ok(c) => break c,
                Err(CloseError::ParentOpen { parent, .. })
                | Err(CloseError::Count(_, crate::records::BookError::ParentOpen(parent))) => {
                    // An honest reporter has it (M5), so it exists.
                    let e = *self.finals.get(&parent).expect("built on nothing");
                    counts.insert(0, self.full_count(&parent, e));
                }
                Err(CloseError::Count(id, _)) => counts.retain(|c| c.slip().id() != id),
                Err(why) => panic!("no record: {why:?}"),
            }
        };
        let bytes = bhram_core::Encode::to_bytes(&closing);
        let copy: Closing = bhram_core::Decode::from_bytes(&bytes).unwrap();
        assert_eq!((copy.id(), &copy), (closing.id(), &closing));
        let r = self.head.apply(copy).unwrap();
        assert!(
            self.s.crooks * 3 >= list.members().len() || r.broken.is_empty() || self.s.deny_loss
        );
        self.freed += r.freed.len();
        if r.closed.is_some() {
            let era = self.archive.len() as u64;
            self.archive
                .push(self.head.closed_era(era).unwrap().clone());
        }
        // A snapshot is the same thing again.
        let bytes = bhram_core::Encode::to_bytes(&self.head);
        let back: Records = bhram_core::Decode::from_bytes(&bytes).unwrap();
        assert_eq!(back, self.head);
        self.history.push(back);
        self.counter.forget(&self.head);
    }
    fn join(&mut self, i: usize) {
        self.nodes.insert(
            i,
            Node {
                m: Member::new(key(i)),
                view: self.history.len() - 1,
                log: Vec::new(),
            },
        );
    }
    /// What the crooks could show: every echo, their own included.
    fn full_count(&self, id: &PaymentId, epoch: Epoch) -> Opened {
        Opened {
            slip: self.slips[id].clone(),
            epoch,
            votes: self
                .all_voters(id, epoch)
                .into_iter()
                .map(|m| (m, self.now))
                .collect(),
        }
    }
    fn all_voters(&self, id: &PaymentId, epoch: Epoch) -> BTreeSet<OwnerCommit> {
        let mut v = self.echoes.get(&(epoch, *id)).cloned().unwrap_or_default();
        v.extend(self.crooks.iter().map(|i| key(*i)));
        v
    }
    fn crash(&mut self) {
        let Some(i) = self.pick(self.nodes.keys().copied().collect()) else {
            return;
        };
        let lose = self.s.lose && self.dice.one_in(3) && self.next_key < 90;
        let node = self.nodes.get_mut(&i).unwrap();
        if node.m.is_retired() {
            return;
        }
        let records = &self.history[node.view];
        if !lose {
            // Stop and start: the same book as before.
            let m = Member::restore(key(i), node.log.clone(), Disk::Newest, records);
            assert_eq!(m.epoch(), node.m.epoch());
            node.m = m;
            return self.flush(i);
        }
        let keep = self.dice.roll(node.log.len() + 1);
        node.log.truncate(keep);
        let disk = if self.s.deny_loss {
            Disk::Newest
        } else {
            Disk::Restored
        };
        node.m = Member::restore(key(i), node.log.clone(), disk, records);
        self.flush(i);
        if !self.s.deny_loss
            && self
                .head
                .list(self.newest() + 2)
                .is_some_and(|l| l.has(&key(i)))
        {
            // The new key, two epochs later.
            // The signature of a new key is tested in `signed`; here the
            // member leaves and comes back, which gives the same list.
            self.rekey.push((i, self.next_key));
            self.next_key += 1;
        }
    }

    /// The judge.
    fn fault(&mut self) -> Option<String> {
        let newest = self.newest();
        for epoch in newest.saturating_sub(1).max(1)..=newest + 2 {
            for (id, slip) in &self.slips {
                if self.finals.contains_key(id) {
                    continue;
                }
                let voters = self.all_voters(id, epoch);
                // The records as they stood closest to that epoch.
                let at = self.history.len().min(epoch as usize + 1) - 1;
                let valid = self.history[at].judge(slip, epoch, &voters).is_ok();
                if valid {
                    self.finals.insert(*id, epoch);
                }
            }
        }
        for (a, e) in &self.finals {
            let x = &self.slips[a];
            for b in self.finals.keys().filter(|b| *b > a) {
                if x.is_rival_of(&self.slips[b]) {
                    return Some(format!("double payment: {a:?} {b:?}"));
                }
            }
            for r in &self.history[(*e as usize).min(self.history.len())..] {
                for s in &x.payment().spends {
                    // Two eras later it may be forgotten.
                    let Some(m) = r.current(&s.note) else {
                        if r.newest() / self.s.era > e / self.s.era + 1 {
                            continue;
                        }
                        return Some(format!("record {} lost {a:?}", r.newest()));
                    };
                    if m.version == s.version && !m.names(a) {
                        return Some(format!("record {} forgot {a:?}", r.newest()));
                    }
                }
            }
        }
        for id in self.accepted.keys() {
            for s in &self.slips[id].payment().spends {
                if self.head.current(&s.note).unwrap_or(NEW).version > s.version {
                    return Some(format!("paid with {id:?}, and the note is free"));
                }
            }
        }
        for slip in self.head.waiting() {
            for s in &slip.payment().spends {
                let m = self.head.current(&s.note).unwrap_or(NEW);
                if m.version != s.version || !m.names(&slip.id()) {
                    return Some(format!("{:?} waits for ever", slip.id()));
                }
            }
        }
        None
    }
    fn look(&mut self) {
        if self.found.is_none() {
            self.found = self.fault();
        }
    }
    /// Theorem 2: the honest members alone finish the payment of an
    /// honest owner, without a new record.
    fn honest_owner(&mut self) {
        let mut p = payment(&[77], 0, self.newest() + 20, &[]);
        p.until = vec![self.era()];
        let x = Arc::new(Slip::checked(pid(99), p, &[key(0)], false).unwrap());
        let top = self
            .nodes
            .values()
            .filter_map(|n| n.m.epoch())
            .max()
            .unwrap();
        let newest = self.history.len() - 1;
        for i in self.nodes.keys().copied().collect::<Vec<_>>() {
            for _ in 0..3 {
                self.now += 10 * MIN;
                let node = self.nodes.get_mut(&i).unwrap();
                node.view = newest;
                if node.m.epoch().is_none_or(|e| e < top) {
                    let now = self.now;
                    node.m.turn(&self.history[newest], now, top);
                }
                self.flush(i);
            }
            let node = self.nodes.get_mut(&i).unwrap();
            let _ = node.m.slip(&self.history[newest], x.clone(), true, true);
            self.flush(i);
            // More than once: the power may go.
            for _ in 0..5 {
                let now = self.now;
                let node = self.nodes.get_mut(&i).unwrap();
                node.m.vote(&self.history[newest], now);
                self.flush(i);
            }
        }
        let honest = self.echoes.get(&(top, x.id())).cloned().unwrap_or_default();
        if let Err(why) = self.history[newest].judge(&x, top, &honest) {
            panic!("an honest owner is stuck in epoch {top}: {why:?}, {honest:?}");
        }
    }
}

/// Runs `seeds` networks; returns the first fault, and how often the
/// good ends came: final, freed, and final again in the new version.
fn run(s: Setup, seeds: u64, steps: usize) -> (Option<String>, [usize; 3]) {
    let mut ends = [0; 3];
    for seed in 0..seeds {
        let mut w = World::new(s, seed);
        for _ in 0..steps {
            w.step();
            if let Some(f) = w.found.take() {
                return (Some(format!("seed {seed}: {f}")), ends);
            }
        }
        ends[0] += w.finals.len();
        ends[1] += w.freed;
        ends[2] += w
            .finals
            .keys()
            .filter(|id| w.slips[id].payment().spends[0].version > 0)
            .count();
        if !s.lose && !s.deny_loss && s.crooks * 3 < s.honest + s.crooks {
            w.honest_owner();
        }
    }
    (None, ends)
}
fn clean(s: Setup, seeds: u64) {
    let (fault, ends) = run(s, seeds, 1_500);
    assert_eq!(fault, None);
    assert!(
        ends.iter().all(|n| *n > 0),
        "good ends never came: {ends:?}"
    );
}

#[test]
fn four_members_one_crook() {
    clean(NORMAL, 60);
}
#[test]
fn seven_members_two_crooks() {
    clean(
        Setup {
            honest: 5,
            crooks: 2,
            ..NORMAL
        },
        30,
    );
}
#[test]
fn members_come_and_go() {
    clean(
        Setup {
            honest: 5,
            crooks: 2,
            change: true,
            ..NORMAL
        },
        30,
    );
}
#[test]
fn many_eras() {
    let mut all = [0; 3];
    for (honest, crooks, change, seeds) in [(3, 1, false, 40), (5, 2, true, 15)] {
        let s = Setup {
            honest,
            crooks,
            change,
            era: 5,
            ..NORMAL
        };
        let (fault, ends) = run(s, seeds, 1_500);
        assert_eq!(fault, None);
        assert!(ends[0] > 0 && ends[1] > 0, "{ends:?}");
        for (a, n) in all.iter_mut().zip(ends) {
            *a += n;
        }
    }
    // Also in a version that the week made, over the borders of eras.
    assert!(all[2] > 0, "{all:?}");
}
#[test]
fn teeth_claims_nobody_checks() {
    let s = Setup {
        era: 5,
        believe: true,
        ..NORMAL
    };
    // The note of a final payment pays again.
    let fault = run(s, 100, 1_500).0.unwrap();
    assert!(
        fault.contains("double payment") || fault.contains("forgot"),
        "{fault}"
    );
}
#[test]
fn disks_are_lost() {
    let (fault, ends) = run(
        Setup {
            honest: 5,
            crooks: 2,
            lose: true,
            ..NORMAL
        },
        60,
        400,
    );
    assert_eq!(fault, None);
    assert!(ends[0] > 0);
}

#[test]
fn teeth_crooks_above_a_third() {
    let (fault, _) = run(
        Setup {
            honest: 2,
            crooks: 2,
            ..NORMAL
        },
        100,
        400,
    );
    assert!(fault.unwrap().contains("double payment"));
}
#[test]
fn teeth_an_old_disk_that_votes_on() {
    let s = Setup {
        lose: true,
        deny_loss: true,
        ..NORMAL
    };
    let (fault, _) = run(s, 300, 400);
    assert!(fault.is_some());
}
#[test]
fn teeth_paid_and_silent_for_the_week() {
    let (fault, _) = run(
        Setup {
            keep_quiet: true,
            ..NORMAL
        },
        100,
        1_500,
    );
    assert!(fault.unwrap().contains("free"));
}
