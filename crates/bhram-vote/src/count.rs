//! A count: votes of one epoch, opened for one or many payments. The
//! payee keeps it (P4), a block books it (S2), a member builds on it
//! (M5).

use crate::records::{Records, Refusal, Rule};
use crate::streams::difference;
use crate::types::{Epoch, PaymentId, Slip, MAX_MEMBERS};
use crate::vote::{
    leaves_out, stands, Cover, Fork, Opening, Packet, SignedVote, StreamProof, VoteMsg,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use bhram_core::encoding::{put_length, put_list, put_option};
use bhram_core::{CoreError, Decode, Encode, OwnerCommit, PublicKeys, Reader};

/// Payments in one count.
pub const MAX_COUNTED: usize = 4_096;

/// As it travels. Nothing in it is checked yet. The votes stand in it
/// once, whatever the number of payments.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Count {
    pub epoch: Epoch,
    pub votes: Vec<SignedVote>,
    pub payments: Vec<Counted>,
}
/// One payment, and where some of the votes have it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Counted {
    pub payment: PaymentId,
    /// By number of the vote, ascending.
    pub openings: Vec<(u32, Opening)>,
}
impl Encode for Count {
    fn encode(&self, out: &mut Vec<u8>) {
        self.epoch.encode(out);
        put_list(out, &self.votes);
        put_length(out, self.payments.len());
        for p in &self.payments {
            p.payment.encode(out);
            put_length(out, p.openings.len());
            for (at, o) in &p.openings {
                at.encode(out);
                o.encode(out);
            }
        }
    }
}
impl Decode for Count {
    /// The reader of the message sets the real limit; in memory it is
    /// never more than what is there.
    const MAX_BYTES: usize = 64 * 1024 * 1024;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        let (epoch, votes) = (r.u64()?, r.list(2 * MAX_MEMBERS, "votes")?);
        let mut payments = Vec::new();
        for _ in 0..r.length(MAX_COUNTED, "counted payments")? {
            let payment = Decode::decode(r)?;
            let mut openings = Vec::new();
            for _ in 0..r.length(2 * MAX_MEMBERS, "openings")? {
                openings.push((r.u32()?, Decode::decode(r)?));
            }
            payments.push(Counted { payment, openings });
        }
        Ok(Self {
            epoch,
            votes,
            payments,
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
    /// Checks every path and every signature. `slip` finds a payment,
    /// checked by the rules; `keys` the public keys of a vote key. What
    /// is unknown is an error, not skipped. Votes that could never be
    /// enough are refused before the first signature.
    pub fn open<'k>(
        &self,
        slip: impl Fn(&PaymentId) -> Option<Arc<Slip>>,
        records: &Records,
        keys: impl Fn(&OwnerCommit) -> Option<&'k PublicKeys>,
    ) -> bhram_core::Result<Vec<Opened>> {
        self.open_with(slip, records, |v| {
            let keys = keys(&v.vote.member).ok_or(CoreError::BadPublicKey)?;
            v.check(records.network(), keys)
        })
    }
    pub(crate) fn open_with(
        &self,
        slip: impl Fn(&PaymentId) -> Option<Arc<Slip>>,
        records: &Records,
        check: impl Fn(&SignedVote) -> bhram_core::Result<()>,
    ) -> bhram_core::Result<Vec<Opened>> {
        let list = records
            .list(self.epoch)
            .ok_or(CoreError::Rule("no such epoch"))?;
        let mut seen = BTreeSet::new();
        for v in &self.votes {
            let v = &v.vote;
            if v.epoch != self.epoch {
                return Err(CoreError::Rule("votes of different epochs"));
            }
            if !records.may_vote(v.epoch, &v.member) || !seen.insert(v.member) {
                return Err(CoreError::Rule("a vote without a seat, or twice"));
            }
        }
        let votes: BTreeMap<u32, &SignedVote> = (0u32..).zip(&self.votes).collect();
        let mut opened = Vec::new();
        let mut used = BTreeSet::new();
        for p in &self.payments {
            let slip = slip(&p.payment)
                .filter(|s| s.id() == p.payment)
                .ok_or(CoreError::Rule("unknown payment"))?;
            let mut last = None;
            let mut voters = Vec::new();
            for (at, o) in &p.openings {
                if last.is_some_and(|l| l >= *at) {
                    return Err(CoreError::Rule("one member counted twice"));
                }
                last = Some(*at);
                let v = votes.get(at).ok_or(CoreError::Rule("no such vote"))?;
                o.check(&v.vote, &p.payment)?;
                used.insert(*at);
                voters.push((v.vote.member, v.vote.time));
            }
            if !list.is_quorum(list.weigh(voters.iter().map(|(m, _)| m))) {
                return Err(CoreError::Rule("not enough votes"));
            }
            opened.push(Opened {
                slip,
                epoch: self.epoch,
                votes: voters,
            });
        }
        if used.len() != self.votes.len() {
            return Err(CoreError::Rule("a vote for nothing"));
        }
        for v in &self.votes {
            check(v)?;
        }
        Ok(opened)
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
        /// Whole, not as changes.
        report: VoteMsg,
        fork: Option<Fork>,
    },
    /// G4: a packer signed two streams of one epoch that differ in the
    /// packet of this number.
    TwoStreams {
        first: StreamProof,
        second: StreamProof,
        number: u32,
        /// What stands there in each.
        packets: (Fork, Fork),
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
            Self::TwoStreams {
                first,
                second,
                number,
                packets,
            } => {
                out.push(2);
                first.encode(out);
                second.encode(out);
                number.encode(out);
                packets.0.encode(out);
                packets.1.encode(out);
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
            2 => Self::TwoStreams {
                first: Decode::decode(r)?,
                second: Decode::decode(r)?,
                number: r.u32()?,
                packets: (Decode::decode(r)?, Decode::decode(r)?),
            },
            _ => return Err(CoreError::Invalid("evidence")),
        })
    }
}
impl Evidence {
    /// G4 from two signatures of one packer and the packets of each.
    pub fn two_streams(
        first: (&StreamProof, &[Arc<Packet>]),
        second: (&StreamProof, &[Arc<Packet>]),
    ) -> Option<Self> {
        let same = first.0.packer() == second.0.packer() && first.0.epoch() == second.0.epoch();
        let (number, a, b) = difference(first, second).filter(|_| same)?;
        Some(Self::TwoStreams {
            first: first.0.clone(),
            second: second.0.clone(),
            number,
            packets: (a, b),
        })
    }
    /// The vote key that voted.
    pub fn member(&self) -> OwnerCommit {
        match self {
            Self::Rivals { first, .. } => first.1.signed.vote.member,
            Self::LeftOut { echo, .. } => echo.signed.vote.member,
            Self::TwoStreams { first, .. } => *first.packer(),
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
                    c.opening.check(&c.signed.vote, id)?;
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
                echo.opening.check(a, payment)?;
                check(&echo.signed)?;
                let report = report.clone().verify_with(None, &check)?;
                if !leaves_out(&report, payment, &echo.opening, fork) {
                    return Err(NO);
                }
                Ok((a.member, a.epoch))
            }
            Self::TwoStreams {
                first,
                second,
                number,
                packets: (a, b),
            } => {
                let same = first.packer() == second.packer() && first.epoch() == second.epoch();
                let there = stands(a, &first.head, *number) && stands(b, &second.head, *number);
                if !same || !there || a.leaf == b.leaf {
                    return Err(NO);
                }
                first.verify_with(&check)?;
                second.verify_with(&check)?;
                Ok((*first.packer(), first.epoch()))
            }
        }
    }
}
