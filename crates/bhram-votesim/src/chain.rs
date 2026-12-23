//! One machine in place of all makers of blocks: it takes the reports,
//! lets the engine make the record, and gives it to everybody.

use crate::gossip::Gossip;
use crate::net::{MS, SEC};
use crate::sched::Cx;
use crate::world::{vote_key, Load, Msg, Setup, BOND};
use bhram_core::{Encode, OwnerCommit};
use bhram_vote::list::{Change, Member as Seat};
use bhram_vote::records::{CloseError, Judged, Orders, Records, Report};
use bhram_vote::sim::verify_unsigned;
use bhram_vote::streams::Streams;
use bhram_vote::types::{NoteKey, PaymentId, Slip};
use bhram_vote::vote::TrueVote;
use std::collections::BTreeMap;
use std::sync::Arc;

const WANT: u64 = 1;
const COMPARE: u64 = 2;
const CLOSE: u64 = 3;
const AGAIN: u64 = 4;

pub struct Chain {
    setup: Arc<Setup>,
    records: Arc<Records>,
    gossip: Gossip<Load>,
    slips: BTreeMap<PaymentId, Arc<Slip>>,
    /// For each epoch, the reports by member.
    reports: BTreeMap<u64, BTreeMap<OwnerCommit, Arc<TrueVote>>>,
    closing: bool,
    /// Tries to make this record that lacked something.
    tries: u32,
    /// Bond and key number of each member.
    bonds: Vec<OwnerCommit>,
    keys: Vec<u32>,
    /// Members that come and go.
    free: Vec<u32>,
    away: Vec<u32>,
    new_keys: Vec<(u32, Change)>,
    pub made: u64,
    /// Pairs of rivals that both had a quorum. Must stay zero.
    pub broken: u64,
    /// Reports that no block could take.
    pub left_out: u64,
}

impl Chain {
    pub fn new(
        setup: Arc<Setup>,
        records: Arc<Records>,
        neighbours: Vec<u32>,
        bonds: Vec<OwnerCommit>,
        free: Vec<u32>,
    ) -> Self {
        Self {
            keys: vec![0; bonds.len()],
            bonds,
            setup,
            records,
            gossip: Gossip::new(neighbours),
            slips: BTreeMap::new(),
            reports: BTreeMap::new(),
            closing: false,
            tries: 0,
            free,
            away: Vec::new(),
            new_keys: Vec::new(),
            made: 0,
            broken: 0,
            left_out: 0,
        }
    }
    pub fn timer(&mut self, cx: &mut Cx<'_, Msg>, tag: u64) {
        match tag {
            WANT => self.gossip.ask(cx, WANT),
            CLOSE => self.close(cx),
            AGAIN => {
                self.publish(cx, 100, 100);
                cx.after(20 * SEC, AGAIN);
            }
            _ => {
                if tag == 0 {
                    cx.after(20 * SEC, AGAIN);
                }
                self.gossip.compare(cx);
                cx.after(2 * SEC, COMPARE);
            }
        }
    }
    pub fn message(&mut self, cx: &mut Cx<'_, Msg>, from: u32, msg: Msg) {
        match msg {
            Msg::Gossip(t) => {
                if let Some(b) = self.gossip.hear(cx, from, t, WANT) {
                    for p in &b.load.slips {
                        self.slips.insert(p.slip.id(), Arc::clone(&p.slip));
                    }
                }
            }
            Msg::Report(v) => {
                let Ok(v) = verify_unsigned(v, None).map(Arc::new) else {
                    return;
                };
                let e = v.vote().epoch;
                self.reports
                    .entry(e)
                    .or_default()
                    .insert(v.vote().member, v);
                self.close_soon(cx);
            }
            Msg::NewKey(machine, c) => self.new_keys.push((machine, *c)),
            _ => {}
        }
    }
    fn close_soon(&mut self, cx: &mut Cx<'_, Msg>) {
        let e = self.records.newest() + 1;
        let (Some(reports), Some(list)) = (self.reports.get(&e), self.records.list(e)) else {
            return;
        };
        if !self.closing && list.is_quorum(list.weigh(reports.keys())) {
            self.closing = true;
            cx.after(self.setup.plan.block_ms * MS, CLOSE);
        }
    }
    fn close(&mut self, cx: &mut Cx<'_, Msg>) {
        self.closing = false;
        let e = self.records.newest() + 1;
        let Some(list) = self.records.list(e) else {
            return;
        };
        let streams = self.streams(e);
        let mut reports: Vec<Report> = (self.reports.get(&e).into_iter().flatten())
            .filter(|(m, _)| list.has(m))
            .filter_map(|(_, v)| streams.resolve(Arc::clone(v)).ok())
            .collect();
        let orders = Orders {
            changes: self.changes(cx),
            ..Orders::default()
        };
        let slips = &self.slips;
        let judged = |id: &PaymentId| slips.get(id).cloned().map(Judged::Good);
        let closing = loop {
            match self.records.plan(&reports, &[], judged, &orders) {
                Ok(c) => break c,
                Err(CloseError::Report(member) | CloseError::Rivals { member, .. }) => {
                    self.left_out += 1;
                    reports.retain(|r| r.member() != member);
                }
                // Named by a report, and nobody can get it: after a while
                // the block goes without these reports.
                Err(CloseError::Missing(id)) if self.tries >= 5 => {
                    let before = reports.len();
                    reports.retain(|r| !r.echoed().contains(&id));
                    self.left_out += (before - reports.len()) as u64;
                }
                Err(CloseError::NoQuorum | CloseError::Missing(_)) => {
                    self.tries += 1;
                    // Something is still on its way.
                    self.undo(&orders.changes);
                    self.closing = true;
                    cx.after(SEC, CLOSE);
                    return;
                }
                Err(e) => panic!("the record cannot be made: {e:?}"),
            }
        };
        let bytes = closing.to_bytes().len();
        let mut next = Records::clone(&self.records);
        let record = next.apply(closing).expect("planned on these records");
        self.made += 1;
        self.tries = 0;
        self.broken += record.broken.len() as u64;
        self.new_keys.clear();
        self.records = Arc::new(next);
        self.reports.retain(|s, _| *s > e);
        self.gossip.forget(e as u32 + 1);
        let records = &self.records;
        self.slips.retain(|id, _| !records.is_spent_by(id));
        // A phone gets the proof for its own note, and the signatures under
        // the block, which are assumed.
        let proof = self.records.prove(e, &NoteKey::default());
        let phone = 2_000 + proof.map_or(0, |p| p.to_bytes().len());
        self.publish(cx, bytes, phone);
        self.close_soon(cx);
    }
    fn publish(&self, cx: &mut Cx<'_, Msg>, member: usize, phone: usize) {
        for i in 0..cx.machines() {
            if i != cx.me {
                let bytes = if i < self.setup.members() {
                    member
                } else {
                    phone
                };
                cx.send(i, bytes, Msg::Records(Arc::clone(&self.records)));
            }
        }
    }
    /// All packets of the epoch, in order.
    fn streams(&self, epoch: u64) -> Streams {
        let mut streams = Streams::new(epoch);
        for slot in 0..self.setup.packers.len() {
            let mut number = 0;
            let mut before = None;
            while let Some(b) = self.gossip.get(&crate::gossip::Key {
                epoch: epoch as u32,
                slot: slot as u8,
                number,
            }) {
                number += 1;
                let vote = b.load.vote.clone();
                let Some(v) = vote.and_then(|v| verify_unsigned(v, before.as_ref()).ok()) else {
                    continue;
                };
                if let Some(h) = v.head(&v.vote().member) {
                    let _ = streams.learn(&v, h, &b.load.packets);
                }
                before = Some(v);
            }
        }
        streams
    }

    // --- the member list --------------------------------------------------

    fn changes(&mut self, cx: &mut Cx<'_, Msg>) -> Vec<Change> {
        let mut out = Vec::new();
        for (machine, c) in &self.new_keys {
            self.keys[*machine as usize] += 1;
            out.push(*c);
        }
        let n = self.setup.plan.changes;
        if n == 0 {
            return out;
        }
        // Whoever left comes back with a new key.
        for m in std::mem::take(&mut self.away) {
            let i = m as usize;
            self.keys[i] += 1;
            out.push(Change::Join(Seat {
                bond: self.bonds[i],
                vote_key: vote_key(m, self.keys[i]),
                weight: BOND,
            }));
            self.free.push(m);
        }
        // A third of the changes leave, the rest change their bond.
        let gone = self.free.len().min(n.div_ceil(3));
        self.away = self.free.drain(..gone).collect();
        out.extend(self.away.iter().map(|m| Change::Leave {
            bond: self.bonds[*m as usize],
        }));
        for m in self.free.iter().take(n - gone) {
            out.push(Change::Weight {
                bond: self.bonds[*m as usize],
                weight: BOND / 2 + cx.rng.below(BOND),
            });
        }
        out
    }
    /// The block was not made: everything as before.
    fn undo(&mut self, changes: &[Change]) {
        for (m, _) in &self.new_keys {
            self.keys[*m as usize] -= 1;
        }
        let back = std::mem::take(&mut self.away);
        for c in changes {
            if let Change::Join(s) = c {
                if let Some(i) = self.bonds.iter().position(|b| *b == s.bond) {
                    self.keys[i] -= 1;
                    self.away.push(i as u32);
                    self.free.retain(|f| *f as usize != i);
                }
            }
        }
        for (at, m) in back.into_iter().enumerate() {
            self.free.insert(at, m);
        }
    }
}
