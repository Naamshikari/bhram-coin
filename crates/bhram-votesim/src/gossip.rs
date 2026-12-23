//! How packets reach everybody without anybody sending much.
//!
//! Every member has about ten neighbours, near and far. For each stream
//! the first neighbour who brings something new stays a feeder; whoever
//! brings a copy is told to send only names from then on. What was named
//! but does not come is asked for, one neighbour after the other. Every
//! two seconds neighbours compare how far they are, so a gap closes also
//! after a cut. (The idea of Plumtree, Leitao and others 2007, with one
//! tree for each stream.)

use crate::net::{far, Line, Us, MS};
use crate::rng::Rng;
use crate::sched::Cx;
use bhram_vote::vote::Packet;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Most streams an epoch may have here: one bit each.
pub const MAX_STREAMS: usize = 64;
const ASK_AFTER: Us = 120 * MS;
const ASK_AGAIN: Us = 600 * MS;
/// Asked for in one go after a gap.
const AT_ONCE: usize = 64;

/// Number `number` of stream `slot` in epoch `epoch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub epoch: u32,
    pub slot: u8,
    pub number: u32,
}

pub struct Bundle<T> {
    pub key: Key,
    pub bytes: usize,
    pub load: T,
}

pub enum Talk<T> {
    Bundle(Arc<Bundle<T>>),
    Have(Key),
    /// Only names from now on, for this stream.
    Names(u8),
    Want(Key),
    /// For each stream: everything below this number is here.
    Heads(Arc<Vec<Key>>),
}
impl<T> Talk<T> {
    pub fn bytes(&self) -> usize {
        match self {
            Self::Bundle(b) => b.bytes,
            Self::Have(_) | Self::Want(_) => 10,
            Self::Names(_) => 2,
            Self::Heads(h) => 4 + 9 * h.len(),
        }
    }
}

struct Missing {
    /// Who named it.
    from: Vec<u32>,
    next: usize,
    ask_at: Us,
}

pub struct Gossip<T> {
    neighbours: Vec<u32>,
    /// Bit `slot`: this neighbour gets only names.
    names_only: Vec<u64>,
    have: BTreeMap<Key, Arc<Bundle<T>>>,
    /// First number not here yet, for each epoch and stream.
    heads: BTreeMap<(u32, u8), u32>,
    missing: BTreeMap<Key, Missing>,
    timer: bool,
}

impl<T> Gossip<T> {
    pub fn new(neighbours: Vec<u32>) -> Self {
        Self {
            names_only: vec![0; neighbours.len()],
            neighbours,
            have: BTreeMap::new(),
            heads: BTreeMap::new(),
            missing: BTreeMap::new(),
            timer: false,
        }
    }

    pub fn get(&self, key: &Key) -> Option<&Arc<Bundle<T>>> {
        self.have.get(key)
    }
}

impl Gossip<crate::world::Load> {
    /// What is here of a stream, from packet number `from` on.
    pub fn packets(&self, epoch: u64, slot: usize, from: u32) -> Vec<Arc<Packet>> {
        let key = |number| Key {
            epoch: epoch as u32,
            slot: slot as u8,
            number,
        };
        (self.have.range(key(0)..=key(u32::MAX)))
            .flat_map(|(_, b)| &b.load.packets)
            .filter(|p| p.number >= from)
            .cloned()
            .collect()
    }
}

impl<T> Gossip<T> {
    /// One of our own, or a new one from outside: pass it on.
    pub fn publish<M: From<Talk<T>>>(&mut self, cx: &mut Cx<'_, M>, b: &Arc<Bundle<T>>) {
        self.take(b);
        self.pass(cx, b, None);
    }

    /// `Some` when it is new here.
    pub fn hear<M: From<Talk<T>>>(
        &mut self,
        cx: &mut Cx<'_, M>,
        from: u32,
        talk: Talk<T>,
        wake: u64,
    ) -> Option<Arc<Bundle<T>>> {
        match talk {
            Talk::Bundle(b) => {
                let bit = 1u64 << (usize::from(b.key.slot) % MAX_STREAMS);
                if self.have.contains_key(&b.key) {
                    self.mark(from, bit, true);
                    say(cx, from, Talk::Names(b.key.slot));
                    return None;
                }
                self.mark(from, bit, false);
                self.take(&b);
                self.pass(cx, &b, Some(from));
                Some(b)
            }
            Talk::Have(key) => {
                self.named(cx, from, key, wake);
                None
            }
            Talk::Names(slot) => {
                self.mark(from, 1 << (usize::from(slot) % MAX_STREAMS), true);
                None
            }
            Talk::Want(key) => {
                if let Some(b) = self.have.get(&key) {
                    // He was not fed: feed him again from now on.
                    let b = Arc::clone(b);
                    self.mark(from, 1 << (usize::from(key.slot) % MAX_STREAMS), false);
                    say(cx, from, Talk::Bundle(b));
                }
                None
            }
            Talk::Heads(heads) => {
                for h in heads.iter() {
                    let mine = self.heads.get(&(h.epoch, h.slot)).copied().unwrap_or(0);
                    for number in (mine..h.number).take(AT_ONCE) {
                        self.named(cx, from, Key { number, ..*h }, wake);
                    }
                }
                None
            }
        }
    }

    /// Tell every neighbour how far we are.
    pub fn compare<M: From<Talk<T>>>(&self, cx: &mut Cx<'_, M>) {
        let heads: Arc<Vec<Key>> = Arc::new(
            self.heads
                .iter()
                .map(|(&(epoch, slot), &number)| Key {
                    epoch,
                    slot,
                    number,
                })
                .collect(),
        );
        if !heads.is_empty() {
            for &n in &self.neighbours {
                say(cx, n, Talk::Heads(Arc::clone(&heads)));
            }
        }
    }

    /// The timer `wake`: ask for what was named and did not come.
    pub fn ask<M: From<Talk<T>>>(&mut self, cx: &mut Cx<'_, M>, wake: u64) {
        self.timer = false;
        let mut soonest = None;
        for (key, m) in &mut self.missing {
            if m.ask_at <= cx.now {
                let to = m.from[m.next % m.from.len()];
                m.next += 1;
                m.ask_at = cx.now + ASK_AGAIN;
                say(cx, to, Talk::Want(*key));
            }
            soonest = Some(soonest.map_or(m.ask_at, |s: Us| s.min(m.ask_at)));
        }
        if let Some(at) = soonest {
            self.timer = true;
            cx.after(at.saturating_sub(cx.now).max(MS), wake);
        }
    }

    /// After a restart: nothing is known but the neighbours.
    pub fn clear(&mut self) {
        *self = Self::new(std::mem::take(&mut self.neighbours));
    }

    /// Everything before this epoch may go.
    pub fn forget(&mut self, before: u32) {
        let first = Key {
            epoch: before,
            slot: 0,
            number: 0,
        };
        self.have = self.have.split_off(&first);
        self.missing = self.missing.split_off(&first);
        self.heads = self.heads.split_off(&(before, 0));
    }

    fn named<M>(&mut self, cx: &mut Cx<'_, M>, from: u32, key: Key, wake: u64) {
        if self.have.contains_key(&key) {
            return;
        }
        let m = self.missing.entry(key).or_insert(Missing {
            from: Vec::new(),
            next: 0,
            ask_at: cx.now + ASK_AFTER,
        });
        if !m.from.contains(&from) {
            m.from.push(from);
        }
        if !self.timer {
            self.timer = true;
            cx.after(ASK_AFTER, wake);
        }
    }

    fn take(&mut self, b: &Arc<Bundle<T>>) {
        self.missing.remove(&b.key);
        self.have.insert(b.key, Arc::clone(b));
        let head = self.heads.entry((b.key.epoch, b.key.slot)).or_insert(0);
        while self.have.contains_key(&Key {
            number: *head,
            ..b.key
        }) {
            *head += 1;
        }
    }

    fn pass<M: From<Talk<T>>>(&self, cx: &mut Cx<'_, M>, b: &Arc<Bundle<T>>, from: Option<u32>) {
        let bit = 1u64 << (usize::from(b.key.slot) % MAX_STREAMS);
        for (&n, names) in self.neighbours.iter().zip(&self.names_only) {
            if Some(n) == from {
                continue;
            }
            if names & bit == 0 {
                say(cx, n, Talk::Bundle(Arc::clone(b)));
            } else {
                say(cx, n, Talk::Have(b.key));
            }
        }
    }

    fn mark(&mut self, neighbour: u32, bit: u64, names: bool) {
        if let Some(i) = self.neighbours.iter().position(|n| *n == neighbour) {
            if names {
                self.names_only[i] |= bit;
            } else {
                self.names_only[i] &= !bit;
            }
        }
    }
}

fn say<T, M: From<Talk<T>>>(cx: &mut Cx<'_, M>, to: u32, talk: Talk<T>) {
    let bytes = talk.bytes();
    cx.send(to, bytes, talk.into());
}

/// Who talks to whom: each member chooses `near` close ones and `wide`
/// from the whole world, and both sides keep the link.
pub fn neighbours(lines: &[Line], near: usize, wide: usize, rng: &mut Rng) -> Vec<Vec<u32>> {
    let mut by_place: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
    for (i, l) in lines.iter().enumerate() {
        by_place.entry(l.place).or_default().push(i as u32);
    }
    let mut links = vec![Vec::new(); lines.len()];
    for i in 0..lines.len() {
        // Close ones: the best of a few drawn from the same place.
        let home = &by_place[&lines[i].place];
        for k in 0..near + wide {
            let mut best: Option<(Us, usize)> = None;
            for _ in 0..if k < near { 3 } else { 1 } {
                let j = if k < near && home.len() > near {
                    home[rng.pick(home.len())] as usize
                } else {
                    rng.pick(lines.len())
                };
                let d = far(lines[i].place, lines[j].place) + lines[j].last_mile;
                if j != i && best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, j));
                }
            }
            if let Some((_, j)) = best {
                if !links[i].contains(&(j as u32)) {
                    links[i].push(j as u32);
                    links[j].push(i as u32);
                }
            }
        }
    }
    links
}
