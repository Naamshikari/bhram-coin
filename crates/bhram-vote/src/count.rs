//! A count: opened votes of one epoch for one payment. The payee keeps
//! it (P4), a block books it (S2), a member builds on it (M5).

use crate::records::{Records, Refusal, Rule};
use crate::types::{Epoch, PaymentId, Slip, MAX_MEMBERS};
use crate::vote::Cover;
use alloc::{collections::BTreeSet, sync::Arc, vec::Vec};
use bhram_core::encoding::put_list;
use bhram_core::{CoreError, Decode, Encode, GenesisHash, OwnerCommit, PublicKeys, Reader};

/// As it travels. Nothing in it is checked yet.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Count {
    pub payment: PaymentId,
    pub epoch: Epoch,
    pub covers: Vec<Cover>,
}
impl Encode for Count {
    fn encode(&self, out: &mut Vec<u8>) {
        self.payment.encode(out);
        self.epoch.encode(out);
        put_list(out, &self.covers);
    }
}
impl Decode for Count {
    const MAX_BYTES: usize = 44 + 2 * MAX_MEMBERS * Cover::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            payment: Decode::decode(r)?,
            epoch: r.u64()?,
            covers: r.list(2 * MAX_MEMBERS, "opened votes")?,
        })
    }
}

/// Votes for one payment whose signatures and paths hold. Whether they
/// are enough is for [`Records::judge`] and [`payee_accepts`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Opened {
    pub(crate) slip: Arc<Slip>,
    pub(crate) epoch: Epoch,
    /// Vote key and time, one entry per member.
    pub(crate) votes: Vec<(OwnerCommit, u64)>,
}
impl Opened {
    pub fn slip(&self) -> &Arc<Slip> {
        &self.slip
    }
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }
    pub(crate) fn voters(&self) -> BTreeSet<OwnerCommit> {
        self.votes.iter().map(|(m, _)| *m).collect()
    }
}

impl Count {
    /// Checks every signature and path. `slip` is the payment, checked
    /// by the rules. `keys` finds the public keys of a vote key; a vote
    /// of an unknown key is an error, not skipped.
    pub fn open<'k>(
        &self,
        slip: &Arc<Slip>,
        genesis: &GenesisHash,
        keys: impl Fn(&OwnerCommit) -> Option<&'k PublicKeys>,
    ) -> bhram_core::Result<Opened> {
        self.open_with(slip, |c| {
            let member = &c.signed.vote.member;
            c.signed
                .check(genesis, keys(member).ok_or(CoreError::BadPublicKey)?)
        })
    }
    /// Everything but the signatures, which `check` looks at.
    pub(crate) fn open_with(
        &self,
        slip: &Arc<Slip>,
        check: impl Fn(&Cover) -> bhram_core::Result<()>,
    ) -> bhram_core::Result<Opened> {
        if self.payment != slip.id() {
            return Err(CoreError::Rule("count of another payment"));
        }
        let mut seen = BTreeSet::new();
        let mut votes = Vec::new();
        for c in &self.covers {
            let v = &c.signed.vote;
            if v.epoch != self.epoch {
                return Err(CoreError::Rule("votes of different epochs"));
            }
            if !seen.insert(v.member) {
                return Err(CoreError::Rule("one member counted twice"));
            }
            // The cheap half first.
            c.check_paths(&self.payment)?;
            check(c)?;
            votes.push((v.member, v.time));
        }
        Ok(Opened {
            slip: slip.clone(),
            epoch: self.epoch,
            votes,
        })
    }
}

/// Why a payee does not take the money as paid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotPaid {
    /// He has record `e-1` and it does not permit the payment (P1).
    Forbidden,
    Count(Refusal),
}

/// P1, P2, P3. `now` is the payee's clock. Votes more than a day off are
/// not counted; the rest has to be enough.
pub fn payee_accepts(records: &Records, count: &Opened, now: u64) -> Result<Rule, NotPaid> {
    let fresh: BTreeSet<OwnerCommit> = count
        .votes
        .iter()
        .filter(|(_, t)| t.abs_diff(now) <= records.times().day_ms)
        .map(|(m, _)| *m)
        .collect();
    let (id, p) = (count.slip.id(), count.slip.payment());
    let before = count.epoch.saturating_sub(1);
    if records.newest() >= before && !records.permits(before, &id, p) {
        return Err(NotPaid::Forbidden);
    }
    records
        .judge(&id, p, count.epoch, &fresh)
        .map_err(NotPaid::Count)
}

/// S6: two votes of one member for one epoch that echo rivals.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Evidence {
    pub first: (PaymentId, Cover),
    pub second: (PaymentId, Cover),
}
impl Encode for Evidence {
    fn encode(&self, out: &mut Vec<u8>) {
        for (p, c) in [&self.first, &self.second] {
            p.encode(out);
            c.encode(out);
        }
    }
}
impl Decode for Evidence {
    const MAX_BYTES: usize = 2 * (32 + Cover::MAX_BYTES);
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            first: (Decode::decode(r)?, Decode::decode(r)?),
            second: (Decode::decode(r)?, Decode::decode(r)?),
        })
    }
}
impl Evidence {
    /// The vote key that loses its bond, and the epoch of the offence.
    /// The two votes may be one and the same: one vote can cover both.
    /// `first` and `second` are the two payments, checked by the rules.
    pub fn verify(
        &self,
        first: &Slip,
        second: &Slip,
        genesis: &GenesisHash,
        keys: &PublicKeys,
    ) -> bhram_core::Result<(OwnerCommit, Epoch)> {
        let (a, b) = (&self.first.1.signed.vote, &self.second.1.signed.vote);
        let conflict = a.member == b.member
            && a.epoch == b.epoch
            && self.first.0 == first.id()
            && self.second.0 == second.id()
            && first.is_rival_of(second);
        if !conflict {
            return Err(CoreError::Rule("these votes do not conflict"));
        }
        for (id, c) in [&self.first, &self.second] {
            c.check_paths(id)?;
            c.signed.check(genesis, keys)?;
        }
        Ok((a.member, a.epoch))
    }
}
