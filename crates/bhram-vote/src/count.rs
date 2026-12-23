//! A count: opened votes of one epoch for one payment. The payee keeps
//! it (P4), a block books it (S2), a member builds on it (M5).

use crate::records::{Records, Refusal, Rule};
use crate::types::{Epoch, PaymentId, Slip, MAX_MEMBERS};
use crate::vote::{leaves_out, Cover, Fork, SignedVote, VoteMsg};
use alloc::{collections::BTreeSet, sync::Arc, vec::Vec};
use bhram_core::encoding::{put_list, put_option};
use bhram_core::{CoreError, Decode, Encode, OwnerCommit, PublicKeys, Reader};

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
    /// of an unknown key is an error, not skipped. Votes that could
    /// never be enough are refused before the first signature.
    pub fn open<'k>(
        &self,
        slip: &Arc<Slip>,
        records: &Records,
        keys: impl Fn(&OwnerCommit) -> Option<&'k PublicKeys>,
    ) -> bhram_core::Result<Opened> {
        let list = records
            .list(self.epoch)
            .ok_or(CoreError::Rule("no such epoch"))?;
        let mut voters = BTreeSet::new();
        for c in &self.covers {
            let member = c.signed.vote.member;
            if !records.may_vote(self.epoch, &member) || !voters.insert(member) {
                return Err(CoreError::Rule("a vote without a seat, or twice"));
            }
        }
        if !list.is_quorum(list.weigh(&voters)) {
            return Err(CoreError::Rule("not enough votes"));
        }
        self.open_with(slip, |c| {
            let member = &c.signed.vote.member;
            let keys = keys(member).ok_or(CoreError::BadPublicKey)?;
            c.signed.check(records.network(), keys)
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
    let slip = &count.slip;
    let before = count.epoch.saturating_sub(1);
    if records.newest() >= before && !records.permits(before, slip) {
        return Err(NotPaid::Forbidden);
    }
    records
        .judge(slip, count.epoch, &fresh)
        .map_err(NotPaid::Count)
}

/// S6: what costs a member his bond. Whoever keeps M1 to M3 can never be
/// caught by it.
#[derive(Clone, PartialEq, Eq, Debug)]
// Rare and short-lived: a box would only add a step.
#[allow(clippy::large_enum_variant)]
pub enum Evidence {
    /// G1: votes of one epoch that echo rivals. One vote can do it alone.
    /// G2: a vote of epoch `e` for the first and one of `e+1` for the
    /// second, while record `e` does not permit the second.
    Rivals {
        first: (PaymentId, Cover),
        second: (PaymentId, Cover),
    },
    /// G3: a report that leaves out what the same member echoed in the
    /// same epoch.
    LeftOut {
        payment: PaymentId,
        echo: Cover,
        report: VoteMsg,
        fork: Option<Fork>,
    },
}
impl Encode for Evidence {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Rivals { first, second } => {
                out.push(0);
                for (p, c) in [first, second] {
                    p.encode(out);
                    c.encode(out);
                }
            }
            Self::LeftOut {
                payment,
                echo,
                report,
                fork,
            } => {
                out.push(1);
                payment.encode(out);
                echo.encode(out);
                report.encode(out);
                put_option(out, fork);
            }
        }
    }
}
impl Decode for Evidence {
    const MAX_BYTES: usize = 2_048 + 2 * Cover::MAX_BYTES + VoteMsg::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Rivals {
                first: (Decode::decode(r)?, Decode::decode(r)?),
                second: (Decode::decode(r)?, Decode::decode(r)?),
            },
            1 => Self::LeftOut {
                payment: Decode::decode(r)?,
                echo: Decode::decode(r)?,
                report: Decode::decode(r)?,
                fork: r.option()?,
            },
            _ => return Err(CoreError::Invalid("evidence")),
        })
    }
}
impl Evidence {
    /// The vote key that voted.
    pub fn member(&self) -> OwnerCommit {
        match self {
            Self::Rivals { first, .. } => first.1.signed.vote.member,
            Self::LeftOut { echo, .. } => echo.signed.vote.member,
        }
    }
    /// The member who loses his bond, and the epoch of the offence.
    /// `slip` finds a payment that the rules have checked; `keys` are the
    /// keys of [`Evidence::member`].
    pub fn verify(
        &self,
        records: &Records,
        slip: impl Fn(&PaymentId) -> Option<Arc<Slip>>,
        keys: &PublicKeys,
    ) -> bhram_core::Result<(OwnerCommit, Epoch)> {
        self.verify_with(records, slip, |v| v.check(records.network(), keys))
    }
    pub(crate) fn verify_with(
        &self,
        records: &Records,
        slip: impl Fn(&PaymentId) -> Option<Arc<Slip>>,
        check: impl Fn(&SignedVote) -> bhram_core::Result<()>,
    ) -> bhram_core::Result<(OwnerCommit, Epoch)> {
        const NO: CoreError = CoreError::Rule("these votes are no offence");
        const UNKNOWN: CoreError = CoreError::Rule("unknown payment");
        match self {
            Self::Rivals { first, second } => {
                let (a, b) = (&first.1.signed.vote, &second.1.signed.vote);
                let x = slip(&first.0).ok_or(UNKNOWN)?;
                let y = slip(&second.0).ok_or(UNKNOWN)?;
                let named = x.id() == first.0 && y.id() == second.0;
                let same = a.epoch == b.epoch;
                let next = a.epoch.checked_add(1) == Some(b.epoch)
                    && records.knows(a.epoch)
                    && !records.permits(a.epoch, &y);
                if a.member != b.member || !named || !x.is_rival_of(&y) || !(same || next) {
                    return Err(NO);
                }
                for (id, c) in [first, second] {
                    c.check_paths(id)?;
                    check(&c.signed)?;
                }
                Ok((a.member, b.epoch))
            }
            Self::LeftOut {
                payment,
                echo,
                report,
                fork,
            } => {
                let (a, b) = (&echo.signed.vote, &report.signed.vote);
                if a.member != b.member || a.epoch != b.epoch || !b.report {
                    return Err(NO);
                }
                echo.check_paths(payment)?;
                check(&echo.signed)?;
                let report = report.clone().verify_with(&check)?;
                if !leaves_out(&report, payment, echo, fork) {
                    return Err(NO);
                }
                Ok((a.member, a.epoch))
            }
        }
    }
}
