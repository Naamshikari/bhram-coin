//! For tests and simulators: the members of a ledger as real vote engines
//! with real signatures, all in one place and with a perfect network. The
//! feature `testkit` must never be on in a node.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::paid::{only_pays, Beside};
use crate::state::Ledger;
use bhram_core::{KeyPair, NoteId, Tx};
use bhram_vote::count::{Count, Opened};
use bhram_vote::counter::Counter;
use bhram_vote::member::{Ballot, Member};
use bhram_vote::types::{PaymentId, Slip};
use bhram_vote::vote::TrueVote;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Everybody who votes, asked once.
pub struct Round {
    pub counter: Counter,
    pub slips: BTreeMap<PaymentId, Arc<Slip>>,
    members: Vec<(Arc<KeyPair>, Member)>,
}

fn signed(l: &Ledger, k: &KeyPair, b: &Ballot) -> Arc<TrueVote> {
    let g = l.genesis_hash();
    Arc::new(b.sign(&g, k).unwrap().msg().verify(&g, k.public(), None).unwrap())
}

impl Round {
    /// `keys` are the vote keys of those who answer. All of them echo all
    /// `payments`, parents first, and vote.
    pub fn vote(l: &Ledger, keys: &[Arc<KeyPair>], payments: &[Tx]) -> Self {
        let (r, e, now) = (l.records(), l.vote_epoch(), l.time_ms() + 1);
        let mut made = BTreeMap::new();
        let mut slips = BTreeMap::new();
        let mut order = Vec::new();
        for tx in payments {
            let find = |n: &NoteId| made.get(n).cloned();
            let slip = l.check_payment(tx, &find, false).expect("a good payment");
            if only_pays(tx) {
                for n in tx.output_notes() {
                    made.insert(n.id, (slip.id(), n));
                }
            }
            order.push(slip.clone());
            slips.insert(slip.id(), slip);
        }
        let mut round = Self {
            counter: Counter::new(),
            slips,
            members: Vec::new(),
        };
        let mut first: Option<(Arc<TrueVote>, Ballot)> = None;
        for k in keys.iter().filter(|k| r.may_vote(e, &k.commit())) {
            let mut m = Member::new(k.commit());
            assert!(m.turn(r, now, 0));
            if let Some((v, b)) = &first {
                m.packets(r, v, &b.packets).unwrap();
            }
            for s in &order {
                m.slip(r, s.clone(), true, first.is_none()).unwrap();
            }
            assert!(m.vote(r, now));
            let b = m.take().written().pop().unwrap();
            let v = signed(l, k, &b);
            round.counter.add(r, v.clone(), &b.packets, |_| true).unwrap();
            first.get_or_insert((v, b));
            round.members.push((k.clone(), m));
        }
        round
    }
    /// As it travels.
    pub fn raw_count(&self, l: &Ledger, id: &PaymentId) -> Option<Count> {
        let one = std::slice::from_ref(self.slips.get(id)?);
        self.counter.count(l.records(), one, l.vote_epoch()).ok()
    }
    pub fn count(&self, l: &Ledger, id: &PaymentId) -> Option<Opened> {
        let c = self.raw_count(l, id)?;
        let who = c.votes.iter().map(|v| v.vote.member);
        let keys: BTreeMap<_, _> = who.filter_map(|m| Some((m, l.vote_keys(&m)?))).collect();
        let find = |id: &PaymentId| self.slips.get(id).cloned();
        c.open(find, l.records(), |k| keys.get(k)).unwrap().pop()
    }
    /// The reports of all of them, ready for a block with the record.
    pub fn close(mut self, l: &Ledger, payments: &[Tx]) -> Beside {
        let (r, e) = (l.records(), l.vote_epoch());
        let later = l.time_ms() + 1 + r.times().epoch_ms;
        let mut votes = Vec::new();
        for (k, m) in &mut self.members {
            assert!(m.turn(r, later, 0));
            for b in m.take().written().iter().filter(|b| b.vote.report) {
                let v = signed(l, k, b);
                self.counter.add(r, v.clone(), &b.packets, |_| true).unwrap();
                votes.push(v);
            }
        }
        let streams = self.counter.streams(e);
        Beside {
            reports: votes
                .into_iter()
                .map(|v| streams.unwrap().resolve(v).unwrap())
                .collect(),
            payments: payments
                .iter()
                .map(|t| (t.hash().into(), Arc::new(t.clone())))
                .collect(),
            ..Beside::default()
        }
    }
}

/// Counts for every transaction of these that is voted on. Later ones may
/// spend what earlier ones make.
pub fn counts(l: &Ledger, keys: &[Arc<KeyPair>], txs: &[Tx]) -> Vec<Opened> {
    let mut made: BTreeSet<NoteId> = BTreeSet::new();
    let mut voted = Vec::new();
    // Of rivals only the first is voted on.
    let mut used: BTreeSet<NoteId> = BTreeSet::new();
    for tx in txs {
        let known = |n: &NoteId| made.contains(n) || l.note(n).is_some();
        let good = tx.last_epoch > 0 && !tx.inputs.is_empty() && tx.inputs.iter().all(|i| known(&i.note));
        if good && !tx.inputs.iter().any(|i| used.contains(&i.note)) {
            used.extend(tx.inputs.iter().map(|i| i.note));
            voted.push(tx.clone());
            made.extend(tx.output_notes().iter().map(|n| n.id));
        }
    }
    voted.retain(|tx| {
        // One that breaks a rule gets no vote, and the test wants to see
        // what a block says about it.
        let from = |n: &NoteId| {
            txs.iter().find_map(|t| {
                let note = t.output_notes().into_iter().find(|o| o.id == *n)?;
                Some((t.hash().into(), note))
            })
        };
        l.check_payment(tx, &from, false).is_ok()
    });
    let round = Round::vote(l, keys, &voted);
    voted
        .iter()
        .filter_map(|t| round.count(l, &t.hash().into()))
        .collect()
}
/// Before signing: a transaction that will be voted on gets its last epoch.
pub fn date(l: &Ledger, tx: &mut Tx) {
    let keep = std::mem::replace(&mut tx.last_epoch, l.vote_epoch() + 100);
    if tx.inputs.is_empty() || matches!(l.voted(tx, |n| l.note(n)), Ok(None)) {
        tx.last_epoch = keep;
    }
}
/// A record in which `payments` were voted on in this epoch.
pub fn close(l: &Ledger, keys: &[Arc<KeyPair>], payments: &[Tx]) -> Beside {
    Round::vote(l, keys, payments).close(l, payments)
}
