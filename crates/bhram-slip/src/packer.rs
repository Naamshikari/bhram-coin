//! What the packers owe. A slip costs nothing to make, so a packer may
//! only pack what his bond allows, he must have checked the proof, and
//! he answers for its arrival.

use crate::slip::SlipId;
use std::collections::BTreeMap;

pub type Member = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packed {
    Yes,
    /// Another packer brought it first; it costs this one nothing.
    Already,
    /// Over his share: members drop it and echo nothing.
    OverShare,
}

#[derive(Debug, Clone, Copy)]
struct Debt {
    packer: Member,
    due: u64,
}

/// The same for every member that saw the same packets; a record fixes
/// which slips count. Members never wait for a proof before they echo.
#[derive(Debug)]
pub struct Proofs {
    /// Slips all packers together may have without a proof.
    room: u64,
    /// Epochs until the proof must be folded or shown.
    grace: u64,
    open: BTreeMap<SlipId, Debt>,
    owing: BTreeMap<Member, u64>,
}

impl Proofs {
    pub fn new(room: u64, grace: u64) -> Self {
        Self {
            room,
            grace,
            open: BTreeMap::new(),
            owing: BTreeMap::new(),
        }
    }

    /// `bond` of `bonds` is the packer's share. It is rounded down, so
    /// all shares together never exceed the room.
    pub fn pack(
        &mut self,
        packer: Member,
        (bond, bonds): (u64, u64),
        slip: SlipId,
        epoch: u64,
    ) -> Packed {
        if self.open.contains_key(&slip) {
            return Packed::Already;
        }
        let share = (u128::from(self.room) * u128::from(bond))
            .checked_div(u128::from(bonds))
            .unwrap_or(0);
        let owing = self.owing.entry(packer).or_default();
        if u128::from(*owing) >= share {
            return Packed::OverShare;
        }
        *owing += 1;
        let due = epoch.saturating_add(self.grace);
        self.open.insert(slip, Debt { packer, due });
        Packed::Yes
    }

    /// A proof that somebody checked and folded, whoever brought it: the
    /// packer, payer, payee or a stranger. If the packer is silent, any
    /// holder does his work; he is only free of the debt, not paid.
    pub fn proven(&mut self, slip: &SlipId) -> bool {
        let Some(d) = self.open.remove(slip) else {
            return false;
        };
        self.release(d.packer);
        true
    }

    /// Slips whose proof did not come, with the packer who pays the fee.
    /// The slip stays open: a proof that comes late still brings the
    /// payment into an anchor, and until then it fills the packer's
    /// share.
    pub fn overdue(&self, epoch: u64) -> impl Iterator<Item = (SlipId, Member)> + '_ {
        self.open
            .iter()
            .filter(move |(_, d)| epoch > d.due)
            .map(|(s, d)| (*s, d.packer))
    }

    /// The record struck this slip: it lost a note to another one, or ran
    /// out without a count. No proof is owed for it.
    pub fn struck(&mut self, slip: &SlipId) -> bool {
        self.proven(slip)
    }

    fn release(&mut self, packer: Member) {
        if let Some(n) = self.owing.get_mut(&packer) {
            *n -= 1;
            if *n == 0 {
                self.owing.remove(&packer);
            }
        }
    }
}
