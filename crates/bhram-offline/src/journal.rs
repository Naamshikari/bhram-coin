//! The phone's own memory of what it signed and holds.
//!
//! This is what keeps an honest person honest: the phone refuses to sign
//! for a note at a place where it already signed to someone else, and it
//! writes the new entry to storage before the signature leaves the
//! function. The key and the journal live and die together: neither goes
//! into a backup. A restored phone makes a new key.

use crate::chain::{verify_held, Chain, ReceiverClock};
use crate::error::{ensure, Error, Result};
use crate::number::{slot_at, Ladder};
use crate::params::*;
use crate::proof::{CopyProof, FlagStore};
use crate::types::*;
use bhram_core::encoding::{put_length, Encode};
use bhram_core::keys::KeyPair;
use bhram_core::{Decode, GenesisHash, Hash32, OwnerCommit, Reader};
use std::collections::BTreeMap;

/// Writes the journal to storage and returns only when it is safe there.
pub trait Persist {
    fn save(&mut self, bytes: &[u8]) -> Result<()>;
}

/// The receiver's side of a payment, as the giver needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invitation {
    pub receiver: OwnerCommit,
    pub nonce: [u8; 32],
    pub from_ms: u64,
    pub until_ms: u64,
    pub session: Hash32,
}

/// Notes whose life is over are dropped after this long.
const KEEP_MS: u64 = 60 * 24 * 3_600_000;
/// Entries a journal holds; beyond it the phone stops dealing offline
/// until old ones expire.
pub const MAX_JOURNAL: usize = 512;

pub struct Journal {
    device: OwnerCommit,
    /// What this phone signed, by note and index.
    signed: BTreeMap<(Hash32, u8), SignedHop>,
    /// Notes this phone received: index at which it holds them, tip, and
    /// issue time.
    held: BTreeMap<(Hash32, u8), (Hash32, u64)>,
}

/// What `accept` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accepted {
    New(Chain),
    /// The same payment again after a broken connection. Not new money.
    Again(Chain),
}

impl Journal {
    pub fn new(device: OwnerCommit) -> Self {
        Self {
            device,
            signed: BTreeMap::new(),
            held: BTreeMap::new(),
        }
    }
    pub fn signed(&self, note: &Hash32, index: u8) -> Option<&SignedHop> {
        self.signed.get(&(*note, index))
    }

    fn sign(
        &mut self,
        genesis: &GenesisHash,
        hop: Hop,
        key: &KeyPair,
        chip: Option<&dyn ChipSigner>,
        store: &mut dyn Persist,
    ) -> Result<SignedHop> {
        ensure(key.commit() == self.device, "not this phone's key")?;
        let at = (hop.note, hop.index);
        let before = self.signed.get(&at);
        if let Some(old) = before {
            ensure(
                old.hop.to.receiver() == hop.to.receiver(),
                "this note was already given to someone else",
            )?;
            if old.hop == hop {
                return Ok(old.clone());
            }
        } else {
            ensure(self.signed.len() < MAX_JOURNAL, "the journal is full")?;
        }
        let before = before.cloned();
        let signed = SignedHop::sign_unchecked(genesis, hop, key, chip)?;
        self.signed.insert(at, signed.clone());
        if let Err(e) = store.save(&self.to_bytes()) {
            // Not certainly on disk, so the signature does not leave.
            match before {
                Some(old) => self.signed.insert(at, old),
                None => self.signed.remove(&at),
            };
            return Err(e);
        }
        Ok(signed)
    }

    /// Pay with a note this phone holds. A retry to the same receiver,
    /// with whatever new nonce or window it offers, is fine; any other
    /// receiver is refused for good.
    #[allow(clippy::too_many_arguments)]
    pub fn pay(
        &mut self,
        genesis: &GenesisHash,
        chain: &Chain,
        note: &Hash32,
        lot: &Lot,
        ladder: &Ladder,
        to: &Invitation,
        now_ms: u64,
        key: &KeyPair,
        chip: Option<&dyn ChipSigner>,
        store: &mut dyn Persist,
    ) -> Result<SignedHop> {
        self.pay_instead(
            genesis, chain, note, lot, ladder, to, None, now_ms, key, chip, store,
        )
    }

    /// The same for a note that is good only if an online payment does not
    /// come true. Once a slip is signed, no other note may be given for it.
    /// Another condition for the same receiver is refused like another
    /// receiver.
    #[allow(clippy::too_many_arguments)]
    pub fn pay_instead(
        &mut self,
        genesis: &GenesisHash,
        chain: &Chain,
        note: &Hash32,
        lot: &Lot,
        ladder: &Ladder,
        to: &Invitation,
        instead: Option<&Promise>,
        now_ms: u64,
        key: &KeyPair,
        chip: Option<&dyn ChipSigner>,
        store: &mut dyn Persist,
    ) -> Result<SignedHop> {
        ensure(chain.holder == self.device, "this phone does not hold it")?;
        ensure(to.receiver != self.device, "paid to itself")?;
        if let Some(p) = instead {
            p.check()?;
        }
        ensure(ladder.top() == lot.ladder, "wrong ladder secret")?;
        let used = self.signed.iter().any(|(at, s)| {
            matches!(&s.hop.to, Target::Pay { lot: l, .. } if *l == lot.id)
                && *at != (*note, chain.next)
        });
        ensure(!used, "this bond already answers for another note")?;
        let slot = slot_at(lot.issued_ms, now_ms)?;
        let hop = Hop {
            note: *note,
            index: chain.next,
            prev: chain.tip,
            to: Target::Pay {
                receiver: to.receiver,
                nonce: to.nonce,
                from_ms: to.from_ms,
                until_ms: to.until_ms,
                session: to.session,
                lot: lot.id,
                slot,
                rung: ladder.rung(slot)?,
                instead: instead.cloned(),
            },
        };
        self.sign(genesis, hop, key, chip, store)
    }

    /// Claim on chain. Refused if the note was given to anybody.
    #[allow(clippy::too_many_arguments)]
    pub fn redeem(
        &mut self,
        genesis: &GenesisHash,
        chain: &Chain,
        note: &Hash32,
        payout: OwnerCommit,
        key: &KeyPair,
        chip: Option<&dyn ChipSigner>,
        store: &mut dyn Persist,
    ) -> Result<SignedHop> {
        ensure(chain.holder == self.device, "this phone does not hold it")?;
        let hop = Hop {
            note: *note,
            index: chain.next,
            prev: chain.tip,
            to: Target::Redeem { payout },
        };
        self.sign(genesis, hop, key, chip, store)
    }

    /// Everything the receiving phone checks before it says yes to an
    /// offer. The last hop is not signed yet at this point.
    #[allow(clippy::too_many_arguments)]
    pub fn check_offer(
        &self,
        p: &Params,
        genesis: &GenesisHash,
        clock: &ReceiverClock,
        held: &HeldNote,
        giver: &OwnerCommit,
        anchor: &dyn Anchor,
        flags: &FlagStore,
    ) -> Result<Chain> {
        clock.check_fresh(p)?;
        ensure(
            held.hops.len() < p.max_hops,
            "the note changed hands too often",
        )?;
        let chain = verify_held(p, genesis, held, anchor)?;
        ensure(chain.holder == *giver, "the giver does not hold this note")?;
        self.check_known(p, clock, held, &chain, flags)?;
        // This phone would be the holder at the next index.
        self.check_replay(held, chain.next.saturating_add(1))?;
        Ok(chain)
    }
    fn check_known(
        &self,
        p: &Params,
        clock: &ReceiverClock,
        held: &HeldNote,
        chain: &Chain,
        flags: &FlagStore,
    ) -> Result<()> {
        for l in std::iter::once(&held.note).chain(&held.relays) {
            ensure(
                !flags.is_flagged(&l.lot.owner) && !flags.is_flagged(&l.lot.device),
                "this note comes from a proven copier",
            )?;
        }
        let note = &held.note.lot;
        ensure(
            clock.now_ms.saturating_add(CLOCK_TOLERANCE_MS) >= note.issued_ms.max(chain.last_ms),
            "the note is from the future; check the clock",
        )?;
        let age = clock.now_ms.saturating_sub(note.issued_ms);
        ensure(
            note.value.micro() <= p.age_limit(note.tier, age),
            "the note is too old for its value",
        )
    }
    /// A note this phone had before must come with this phone's own hop
    /// in its history. Otherwise somebody offers it the same note twice,
    /// and passing it on again would look like a copy by this phone.
    fn check_replay(&self, held: &HeldNote, at: u8) -> Result<()> {
        let note = held.note.lot.id;
        let from = (note, 0);
        for ((_, index), old) in self.signed.range(from..=(note, u8::MAX)) {
            let here = held.hops.get(usize::from(*index));
            ensure(
                here.is_some_and(|h| {
                    h.signer() == self.device && h.hop.to.receiver() == old.hop.to.receiver()
                }),
                "this phone already had this note",
            )?;
        }
        for (_, index) in self.held.range(from..=(note, u8::MAX)).map(|(k, _)| k) {
            ensure(
                *index == at || self.signed.contains_key(&(note, *index)),
                "this phone already holds this note",
            )?;
        }
        Ok(())
    }

    /// Take the note after the giver signed. `mine` is the invitation
    /// this phone made for this very transfer.
    #[allow(clippy::too_many_arguments)]
    pub fn accept(
        &mut self,
        p: &Params,
        genesis: &GenesisHash,
        clock: &ReceiverClock,
        held: &HeldNote,
        mine: &Invitation,
        anchor: &dyn Anchor,
        flags: &FlagStore,
        store: &mut dyn Persist,
    ) -> Result<Accepted> {
        self.accept_instead(p, genesis, clock, held, mine, None, anchor, flags, store)
    }

    /// The same for a note that stands in for a payment. `slip` is made by
    /// the caller from the slip this phone holds itself, never from what the
    /// giver says: a note that names any other payment may be void already.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_instead(
        &mut self,
        p: &Params,
        genesis: &GenesisHash,
        clock: &ReceiverClock,
        held: &HeldNote,
        mine: &Invitation,
        slip: Option<&Promise>,
        anchor: &dyn Anchor,
        flags: &FlagStore,
        store: &mut dyn Persist,
    ) -> Result<Accepted> {
        clock.check_fresh(p)?;
        let last = held.hops.last().ok_or(Error::Rule("nothing was signed"))?;
        let Target::Pay {
            receiver,
            nonce,
            from_ms,
            until_ms,
            session,
            lot,
            slot,
            instead,
            ..
        } = &last.hop.to
        else {
            return Err(Error::Rule("not a payment"));
        };
        let got = Invitation {
            receiver: *receiver,
            nonce: *nonce,
            from_ms: *from_ms,
            until_ms: *until_ms,
            session: *session,
        };
        ensure(
            got == *mine && *receiver == self.device,
            "signed for another transfer",
        )?;
        ensure(
            instead.as_ref() == slip,
            "the note names another payment, or one where none was agreed",
        )?;
        let chain = verify_held(p, genesis, held, anchor)?;
        self.check_known(p, clock, held, &chain, flags)?;
        // The moving number must be the one for now, by this clock.
        let lot = held.lot(lot).ok_or(Error::Rule("wrong lot"))?;
        let t = crate::number::slot_time(lot.issued_ms, *slot);
        ensure(
            clock.now_ms.saturating_add(CLOCK_TOLERANCE_MS) >= t
                && clock.now_ms <= t.saturating_add(SLOT_MS + CLOCK_TOLERANCE_MS),
            "the moving number is for another time",
        )?;
        self.check_replay(held, chain.next)?;
        let at = (held.note.lot.id, chain.next);
        if self.held.contains_key(&at) {
            // Same giver, same place: only the nonce can be new.
            return Ok(Accepted::Again(chain));
        }
        ensure(self.held.len() < MAX_JOURNAL, "the journal is full")?;
        self.held.insert(at, (chain.tip, held.note.lot.issued_ms));
        if let Err(e) = store.save(&self.to_bytes()) {
            self.held.remove(&at);
            return Err(e);
        }
        Ok(Accepted::New(chain))
    }

    /// Note issue times are not in the signed list, so it is pruned by
    /// the caller's knowledge: pass every note issued before the cutoff.
    pub fn prune(&mut self, now_ms: u64, issued_ms_of: impl Fn(&Hash32) -> Option<u64>) {
        let old =
            |note: &Hash32| issued_ms_of(note).is_some_and(|t| now_ms.saturating_sub(t) > KEEP_MS);
        self.signed.retain(|(n, _), _| !old(n));
        self.held
            .retain(|_, (_, t)| now_ms.saturating_sub(*t) <= KEEP_MS);
    }

    // --- owner's point 5: the thief's own phones ---

    /// What this phone tells another phone of the same wallet. No
    /// signatures, so it can warn but never convict.
    pub fn diary(&self) -> Diary {
        Diary {
            device: self.device,
            lines: self
                .signed
                .iter()
                .map(|((note, index), s)| (*note, *index, s.hop.to.receiver()))
                .take(MAX_JOURNAL)
                .collect(),
            holding: self
                .held
                .keys()
                .filter(|k| !self.signed.contains_key(k))
                .take(MAX_JOURNAL)
                .copied()
                .collect(),
        }
    }
    /// Compare with another phone of the same wallet.
    pub fn compare(&self, other: &Diary) -> Vec<OwnWarning> {
        let mut out = Vec::new();
        for (note, index, receiver) in &other.lines {
            if other.device == self.device {
                match self.signed.get(&(*note, *index)) {
                    Some(s) if s.hop.to.receiver() != *receiver => {
                        out.push(OwnWarning::SignedTwice(*note));
                    }
                    None if self.held.contains_key(&(*note, *index)) => {
                        out.push(OwnWarning::SpentElsewhere(*note));
                    }
                    _ => {}
                }
            }
        }
        if other.device == self.device {
            for at in &other.holding {
                if self.held.contains_key(at) {
                    out.push(OwnWarning::HeldTwice(at.0));
                }
            }
        }
        out
    }
}

/// See [`Journal::diary`]. Sent only inside an authenticated session
/// between two phones of one owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diary {
    pub device: OwnerCommit,
    pub lines: Vec<(Hash32, u8, OwnerCommit)>,
    pub holding: Vec<(Hash32, u8)>,
}
impl Encode for Diary {
    fn encode(&self, o: &mut Vec<u8>) {
        self.device.encode(o);
        put_length(o, self.lines.len());
        for (n, i, r) in &self.lines {
            n.encode(o);
            i.encode(o);
            r.encode(o);
        }
        put_length(o, self.holding.len());
        for (n, i) in &self.holding {
            n.encode(o);
            i.encode(o);
        }
    }
}
impl Decode for Diary {
    const MAX_BYTES: usize = 40 + MAX_JOURNAL * (65 + 33);
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, bhram_core::CoreError> {
        let device = Decode::decode(r)?;
        let n = r.length(MAX_JOURNAL, "diary")?;
        let mut lines = Vec::new();
        for _ in 0..n {
            lines.push((Decode::decode(r)?, r.u8()?, Decode::decode(r)?));
        }
        let n = r.length(MAX_JOURNAL, "diary")?;
        let mut holding = Vec::new();
        for _ in 0..n {
            holding.push((Decode::decode(r)?, r.u8()?));
        }
        Ok(Self {
            device,
            lines,
            holding,
        })
    }
}

/// The key of this phone also works somewhere else. The app shows it and
/// marks the next offer of the note with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnWarning {
    SignedTwice(Hash32),
    SpentElsewhere(Hash32),
    HeldTwice(Hash32),
}

impl Encode for Journal {
    fn encode(&self, o: &mut Vec<u8>) {
        self.device.encode(o);
        put_length(o, self.signed.len());
        for s in self.signed.values() {
            s.encode(o);
        }
        put_length(o, self.held.len());
        for ((note, index), (tip, issued)) in &self.held {
            note.encode(o);
            index.encode(o);
            tip.encode(o);
            issued.encode(o);
        }
    }
}
impl Decode for Journal {
    const MAX_BYTES: usize = 40 + MAX_JOURNAL * (SignedHop::MAX_BYTES + 73);
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, bhram_core::CoreError> {
        let mut j = Self::new(Decode::decode(r)?);
        for s in r.list::<SignedHop>(MAX_JOURNAL, "journal")? {
            j.signed.insert((s.hop.note, s.hop.index), s);
        }
        let n = r.length(MAX_JOURNAL, "journal")?;
        for _ in 0..n {
            j.held.insert(
                (Decode::decode(r)?, r.u8()?),
                (Decode::decode(r)?, r.u64()?),
            );
        }
        Ok(j)
    }
}

/// Two histories of one note, for example one's own and one offered by
/// somebody else: finds the proof if there is one.
pub fn find_copy(a: &[SignedHop], b: &[SignedHop]) -> Option<CopyProof> {
    a.iter()
        .zip(b)
        .find_map(|(x, y)| CopyProof::new(x.clone(), y.clone()).ok())
}
