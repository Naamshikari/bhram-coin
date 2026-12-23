//! Reading votes that name streams this machine does not have. A crooked
//! packer may have sent every member another stream, so what is missing
//! comes from the voter himself.

use crate::net::{Us, SEC};
use bhram_core::OwnerCommit;
use bhram_vote::counter::{AddError, Counter};
use bhram_vote::records::Records;
use bhram_vote::streams::StreamError;
use bhram_vote::types::PaymentId;
use bhram_vote::vote::{Packet, TrueVote};
use std::collections::BTreeMap;
use std::sync::Arc;

type Of = (u64, OwnerCommit);

#[derive(Default)]
pub struct Reader {
    pub counter: Counter,
    /// Packets that a voter sent for his own vote.
    given: BTreeMap<Of, Vec<Arc<Packet>>>,
    asked: BTreeMap<Of, Us>,
    /// Payments read in from second streams, by epoch.
    second: BTreeMap<u64, u64>,
    pub second_most: u64,
}

pub enum Got {
    Read,
    /// Ask the voter for this stream, from this packet on.
    Ask {
        packer: OwnerCommit,
        from: u32,
    },
    /// Something is on its way.
    Later,
    Refused,
}

impl Reader {
    /// `here`: packets of a packer from a number on, as they came to this
    /// machine by themselves.
    pub fn read(
        &mut self,
        records: &Records,
        vote: &Arc<TrueVote>,
        now: Us,
        here: impl Fn(&OwnerCommit, u32) -> Vec<Arc<Packet>>,
        has_slip: impl Fn(&PaymentId) -> bool,
    ) -> Got {
        let v = vote.vote();
        let of = (v.epoch, v.member);
        let given = self.given.get(&of).cloned().unwrap_or_default();
        let mut packets = given.clone();
        // Each try learns at least one more stream.
        for _ in 0..=2 * vote.heads().len() {
            let e = match self
                .counter
                .add(records, Arc::clone(vote), &packets, &has_slip)
            {
                Ok(_) => {
                    self.given.remove(&of);
                    self.asked.remove(&of);
                    let n: usize = given.iter().map(|p| p.ids.len()).sum();
                    let all = self.second.entry(v.epoch).or_default();
                    *all += n as u64;
                    self.second_most = self.second_most.max(*all);
                    return Got::Read;
                }
                Err(AddError::Stream(e)) => e,
                Err(AddError::Epoch) => return Got::Later,
                Err(_) => return Got::Refused,
            };
            let (packer, from) = match e {
                StreamError::Missing { packer, have } => (packer, have),
                StreamError::Fork { packer } if packer != v.member => (packer, 0),
                StreamError::NoRoom { .. } | StreamError::Epoch => return Got::Later,
                _ => return Got::Refused,
            };
            let mine = |p: &Arc<Packet>| p.packer == packer;
            if !given.iter().any(mine) && !packets.iter().any(mine) {
                let new = here(&packer, from);
                if !new.is_empty() {
                    packets.extend(new);
                    continue;
                }
            }
            // The voter's own copy, from the start: ours is another one.
            let from = if packets.iter().any(mine) { 0 } else { from };
            if self.asked.get(&of).is_some_and(|t| t + SEC > now) {
                return Got::Later;
            }
            self.asked.insert(of, now);
            return Got::Ask { packer, from };
        }
        Got::Later
    }
    /// The voter has answered.
    pub fn given(&mut self, epoch: u64, member: OwnerCommit, packets: Vec<Arc<Packet>>) {
        let all = self.given.entry((epoch, member)).or_default();
        for p in packets {
            all.retain(|q| (q.packer, q.number) != (p.packer, p.number));
            all.push(p);
        }
        self.asked.remove(&(epoch, member));
    }
    pub fn forget(&mut self, records: &Records) {
        self.counter.forget(records);
        let newest = records.newest();
        self.given.retain(|(e, _), _| *e >= newest);
        self.asked.retain(|(e, _), _| *e >= newest);
        self.second.retain(|e, _| *e >= newest);
    }
}
