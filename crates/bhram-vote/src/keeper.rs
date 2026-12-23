//! P4, the keeper: a member who stores a stranger's count, so that the
//! payee may be offline for the whole week. He sends it to nobody. When a
//! record shows a quarrel with the payment, he puts it into a block.

use crate::count::{Count, Opened};
use crate::records::{Records, Refusal};
use crate::types::{Epoch, PaymentId, Slip};
use crate::wallet::{is_over, must_show};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::encoding::{put_bytes, put_list};
use bhram_core::{Decode, Encode, Hash32, Reader};

/// Bytes one sender may have at one keeper.
pub const MAX_PER_SENDER: usize = 8 * 1024 * 1024;
/// Bytes a keeper stores for all of them.
pub const MAX_KEPT_FOR_ALL: usize = 512 * 1024 * 1024;

/// What a keeper has to remember.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KeeperEntry {
    pub sender: Hash32,
    pub epoch: Epoch,
    pub slips: Vec<Slip>,
    pub count: Vec<u8>,
}
impl Encode for KeeperEntry {
    fn encode(&self, out: &mut Vec<u8>) {
        self.sender.encode(out);
        self.epoch.encode(out);
        put_list(out, &self.slips);
        put_bytes(out, &self.count);
    }
}
impl Decode for KeeperEntry {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            sender: Decode::decode(r)?,
            epoch: r.u64()?,
            slips: r.list(usize::MAX, "slips")?,
            count: r.bytes(MAX_PER_SENDER, "count")?,
        })
    }
}
/// Write this before you say "kept".
#[derive(Clone, PartialEq, Eq, Debug)]
#[must_use]
pub struct KeepStep(KeeperEntry);
impl KeepStep {
    pub fn write(&self) -> &KeeperEntry {
        &self.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeepError {
    /// Not a valid count, so nobody can lose anything by it.
    Count(Refusal),
    /// Every payment in it is booked, or over, or on the disk here
    /// already. The payee may take the last as "kept".
    NothingNew,
    /// It came a moment ago and is not on the disk yet: answer when
    /// [`Keeper::written`] was called for it.
    OnItsWay,
    /// This sender, or all together, have used up their room. The payee
    /// asks another member.
    Full,
}

#[derive(Clone, Debug)]
struct Kept {
    sender: Hash32,
    epoch: Epoch,
    slips: BTreeMap<PaymentId, Arc<Slip>>,
    count: Arc<Vec<u8>>,
}
#[derive(Clone, Debug, Default)]
pub struct Keeper {
    kept: Vec<Kept>,
    ids: BTreeSet<PaymentId>,
    /// Those of them that are not on the disk yet.
    unwritten: BTreeSet<PaymentId>,
    used: BTreeMap<Hash32, usize>,
}
impl Keeper {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn restore(log: impl IntoIterator<Item = KeeperEntry>) -> Self {
        let mut k = Self::new();
        for e in log {
            k.enter(&e);
        }
        k
    }
    fn enter(&mut self, e: &KeeperEntry) {
        let slips: BTreeMap<_, _> = e
            .slips
            .iter()
            .map(|s| (s.id(), Arc::new(s.clone())))
            .collect();
        self.ids.extend(slips.keys());
        let used = self.used.entry(e.sender).or_default();
        *used = used.saturating_add(e.count.len());
        self.kept.push(Kept {
            sender: e.sender,
            epoch: e.epoch,
            slips,
            count: Arc::new(e.count.clone()),
        });
    }
    pub fn bytes(&self) -> usize {
        self.used.values().fold(0, |a, n| a.saturating_add(*n))
    }
    /// `sender`: who hands it in, as the network layer knows him. `count`
    /// and `opened`: what he sent, or what the keeper made from his own
    /// votes when the payee sent only the id. Only a valid count is kept,
    /// so it takes final payments, and their fees, to fill the room.
    pub fn keep(
        &mut self,
        records: &Records,
        sender: Hash32,
        count: &Count,
        opened: &[Opened],
    ) -> Result<KeepStep, KeepError> {
        let mut slips = Vec::new();
        let mut soon = false;
        for o in opened {
            soon |= self.unwritten.contains(&o.slip().id());
            if self.ids.contains(&o.slip().id()) || is_over(records, o.slip()) {
                continue;
            }
            records
                .judge(o.slip(), o.epoch(), &o.voters())
                .map_err(KeepError::Count)?;
            slips.push(Slip::clone(o.slip()));
        }
        if slips.is_empty() {
            return Err(if soon {
                KeepError::OnItsWay
            } else {
                KeepError::NothingNew
            });
        }
        let bytes = count.to_bytes();
        let used = self.used.get(&sender).copied().unwrap_or(0);
        let fits = |used: usize, most: usize| used.saturating_add(bytes.len()) <= most;
        if !fits(used, MAX_PER_SENDER) || !fits(self.bytes(), MAX_KEPT_FOR_ALL) {
            return Err(KeepError::Full);
        }
        let e = KeeperEntry {
            sender,
            epoch: count.epoch,
            slips,
            count: bytes,
        };
        self.enter(&e);
        self.unwritten.extend(e.slips.iter().map(Slip::id));
        Ok(KeepStep(e))
    }
    /// Call it when [`KeepStep::write`] is on the disk. Returns the
    /// payments to answer "kept" for.
    pub fn written(&mut self, step: KeepStep) -> Vec<PaymentId> {
        let ids: Vec<PaymentId> = step.0.slips.iter().map(Slip::id).collect();
        for id in &ids {
            self.unwritten.remove(id);
        }
        ids
    }
    /// With every record: forgets payments that are booked as spent, freed
    /// or struck, and returns their ids for the log.
    pub fn settle(&mut self, records: &Records) -> Vec<PaymentId> {
        let mut gone = Vec::new();
        for k in &mut self.kept {
            k.slips.retain(|id, slip| {
                let over = is_over(records, slip);
                if over {
                    gone.push(*id);
                }
                !over
            });
            if k.slips.is_empty() {
                if let Some(n) = self.used.get_mut(&k.sender) {
                    *n = n.saturating_sub(k.count.len());
                }
            }
        }
        self.kept.retain(|k| !k.slips.is_empty());
        self.used.retain(|_, n| *n > 0);
        for id in &gone {
            self.ids.remove(id);
            self.unwritten.remove(id);
        }
        gone
    }
    /// The counts to put into a block now, after [`Keeper::settle`]: the
    /// same rule as for the payee himself.
    pub fn to_show<'a>(&'a self, records: &'a Records) -> impl Iterator<Item = &'a [u8]> {
        self.kept
            .iter()
            .filter(|k| {
                k.slips
                    .values()
                    .any(|slip| must_show(records, slip, k.epoch))
            })
            .map(|k| k.count.as_slice())
    }
}
