//! The pocket: small payments accepted on less than two thirds of the
//! weight, always covered by money locked before.
//!
//! A cover `D` is locked for a member list of weight `W`, in which less
//! than a third is crooked. Payees accept with signatures of weight `N`.
//! Every member signs payments of at most `c` together. A payment that
//! was accepted has honest signatures of weight at least `N - B`, and all
//! honest members together sign at most `c (W - B)`. So what was ever
//! accepted is at most `c (W - B) / (N - B)`, and with
//! `c = D (N - B) / (W - B)`, rounded down, at most `D`.

use crate::hash::{hash, keys};
use crate::note::{digest_type, NoteTag};
use crate::onetime::{KeyTree, Sig};
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::error::{CoreError, Result};
use std::collections::{BTreeMap, BTreeSet};

/// 64 payments from one pocket.
pub const HEIGHT: usize = 6;
pub type PocketKeys = KeyTree<HEIGHT>;

/// Fixed when the cover is locked, the same for everybody afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    cover: u64,
    total: u64,
    needed: u64,
}

impl Bound {
    pub fn new(cover: u64, total: u64, needed: u64) -> Result<Self> {
        let b = Self {
            cover,
            total,
            needed,
        };
        if total == 0 || needed > total {
            return Err(CoreError::Invalid("weight"));
        }
        // The crooks alone could sign: no cover is enough.
        if needed <= b.crooked() {
            return Err(CoreError::Rule("a third or less cannot vouch for money"));
        }
        Ok(b)
    }
    /// The smallest weight that is at least `num/den` of `total`.
    pub fn share(total: u64, num: u64, den: u64) -> Option<u64> {
        let n =
            (u128::from(total) * u128::from(num)).checked_add(u128::from(den).checked_sub(1)?)?;
        u64::try_from(n / u128::from(den)).ok()
    }
    /// The largest weight below one third.
    pub fn crooked(&self) -> u64 {
        self.total.saturating_sub(1) / 3
    }
    pub fn cover(&self) -> u64 {
        self.cover
    }
    pub fn needed(&self) -> u64 {
        self.needed
    }
    /// `c`: what one member signs in all. Rounded down, so never more
    /// than covered. A product of two `u64` fits in `u128`.
    pub fn cap(&self) -> u64 {
        let b = self.crooked();
        let c = u128::from(self.cover) * u128::from(self.needed - b) / u128::from(self.total - b);
        // needed <= total, so c <= cover.
        u64::try_from(c).unwrap_or(0)
    }
    /// The most that honest payees can have accepted together.
    pub fn worst(&self) -> u64 {
        let b = self.crooked();
        let w = u128::from(self.cap()) * u128::from(self.total - b) / u128::from(self.needed - b);
        u64::try_from(w).unwrap_or(u64::MAX)
    }
}

digest_type!(
    /// Hash of [`Terms`]; the pocket stands under it in a record.
    PocketId
);
digest_type!(PocketPaymentId);

/// What is locked, while the network is whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    /// Root of the owner's one-time keys.
    pub owner: [u8; 32],
    /// Epoch of the one member list whose signatures count.
    pub list: u64,
    pub bound: Bound,
    /// Unix milliseconds. After it no member signs, by his own clock,
    /// and no payee accepts, by his. An epoch would not do: honest
    /// members may lag in an old one for weeks.
    pub last_hour_ms: u64,
}

/// The longest time from opening to the last hour.
pub const MAX_OPEN_MS: u64 = 3 * 24 * 60 * 60 * 1000;

impl Terms {
    pub fn id(&self) -> PocketId {
        PocketId(hash(
            &keys().pocket,
            &[
                b"terms  ",
                &self.owner,
                &self.list.to_le_bytes(),
                &self.bound.cover.to_le_bytes(),
                &self.bound.total.to_le_bytes(),
                &self.bound.needed.to_le_bytes(),
                &self.last_hour_ms.to_le_bytes(),
            ],
        ))
    }
    /// For the block that opens the pocket.
    pub fn may_open(&self, block_ms: u64) -> bool {
        self.last_hour_ms > block_ms && self.last_hour_ms - block_ms <= MAX_OPEN_MS
    }
    /// Quick closing: reports of this weight or more cannot all have
    /// missed a payment, because `honest signers + honest reporters` is
    /// more than all honest members together. `None` if there is no such
    /// weight, and then only the slow way is left.
    pub fn quick_close(&self) -> Option<u64> {
        let b = &self.bound;
        // (needed - B) + (reports - B) > total - B
        let least = u128::from(b.total) + u128::from(b.crooked()) - u128::from(b.needed) + 1;
        u64::try_from(least).ok().filter(|w| *w <= b.total)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PocketPayment {
    pub pocket: PocketId,
    /// Which one-time key signs.
    pub number: u8,
    /// Where the payee wants the money when the pocket is settled.
    pub payee: NoteTag,
    pub value: u64,
    pub sig: Sig<HEIGHT>,
}

impl PocketPayment {
    pub const BYTES: usize = 32 + 1 + 32 + 8 + Sig::<HEIGHT>::BYTES;

    /// A number is used once. Using it twice cannot make uncovered money,
    /// since members count every payment; it lets others sign in the
    /// owner's name under that number.
    pub fn sign(
        keys: &PocketKeys,
        pocket: PocketId,
        number: u8,
        payee: NoteTag,
        value: u64,
    ) -> Result<Self> {
        let id = payment_id(&pocket, number, &payee, value);
        Ok(Self {
            pocket,
            number,
            payee,
            value,
            sig: keys.sign(number.into(), &id.0)?,
        })
    }
    pub fn id(&self) -> PocketPaymentId {
        payment_id(&self.pocket, self.number, &self.payee, self.value)
    }
    /// `now_ms`: the own clock of whoever checks, member or payee.
    pub fn check(&self, terms: &Terms, now_ms: u64) -> Result<PocketPaymentId> {
        if now_ms > terms.last_hour_ms {
            return Err(CoreError::Rule("the pocket's last hour is over"));
        }
        if self.pocket != terms.id() {
            return Err(CoreError::Rule("another pocket"));
        }
        if self.value == 0 {
            return Err(CoreError::AmountRange);
        }
        let id = self.id();
        self.sig.verify(&terms.owner, self.number.into(), &id.0)?;
        Ok(id)
    }
}

fn payment_id(pocket: &PocketId, number: u8, payee: &NoteTag, value: u64) -> PocketPaymentId {
    PocketPaymentId(hash(
        &keys().pocket,
        &[
            b"payment",
            &pocket.0,
            &[number],
            &payee.0,
            &value.to_le_bytes(),
        ],
    ))
}

impl Encode for PocketPayment {
    fn encode(&self, out: &mut Vec<u8>) {
        self.pocket.encode(out);
        out.push(self.number);
        self.payee.encode(out);
        out.extend_from_slice(&self.value.to_le_bytes());
        self.sig.encode(out);
    }
}
impl Decode for PocketPayment {
    const MAX_BYTES: usize = Self::BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            pocket: PocketId::decode(r)?,
            number: r.u8()?,
            payee: NoteTag::decode(r)?,
            value: r.u64()?,
            sig: Sig::decode(r)?,
        })
    }
}

/// One member's memory of one pocket. It is on disk before he signs, as
/// everything a member signs; after a lost disk his key is gone too.
#[derive(Debug, Clone)]
pub struct Signed {
    left: u64,
    seen: BTreeSet<PocketPaymentId>,
    /// He has reported: he signs nothing more, not even again.
    frozen: bool,
}

impl Signed {
    pub fn new(bound: &Bound) -> Self {
        Self {
            left: bound.cap(),
            seen: BTreeSet::new(),
            frozen: false,
        }
    }
    /// The owner wants to close: everything signed so far, and the end of
    /// signing. A payment signed and left out of it costs the bond.
    pub fn report(&mut self) -> impl Iterator<Item = &PocketPaymentId> {
        self.frozen = true;
        self.seen.iter()
    }
    /// May the member sign? The same payment again costs nothing.
    pub fn ask(&mut self, id: PocketPaymentId, value: u64) -> bool {
        if self.frozen {
            return false;
        }
        if self.seen.contains(&id) {
            return true;
        }
        let Some(left) = self.left.checked_sub(value) else {
            return false;
        };
        self.left = left;
        self.seen.insert(id);
        true
    }
}

/// The payee's side: signatures of different members of the pocket's own
/// list. The caller has checked each signature.
pub fn enough(bound: &Bound, signers: &BTreeMap<u32, u64>) -> bool {
    signers
        .values()
        .try_fold(0u64, |a, w| a.checked_add(*w))
        .is_some_and(|w| w >= bound.needed && w <= bound.total)
}

/// Closing the pocket in a block: accepted payments are booked against
/// the cover, the rest goes back to the owner.
#[derive(Debug, Clone)]
pub struct Settlement {
    left: u64,
    booked: BTreeSet<PocketPaymentId>,
}

impl Settlement {
    pub fn new(bound: &Bound) -> Self {
        Self {
            left: bound.cover,
            booked: BTreeSet::new(),
        }
    }
    /// `false` for one booked before. An error means that a third or more
    /// of the list was crooked: the members who signed too much are named
    /// by their own signatures.
    pub fn book(&mut self, id: PocketPaymentId, value: u64) -> Result<bool> {
        if self.booked.contains(&id) {
            return Ok(false);
        }
        self.left = self
            .left
            .checked_sub(value)
            .ok_or(CoreError::Rule("signed for more than the cover"))?;
        self.booked.insert(id);
        Ok(true)
    }
    pub fn rest(&self) -> u64 {
        self.left
    }
}
