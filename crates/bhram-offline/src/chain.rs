//! Checking a note and all its hops, offline or on the ledger, with the
//! same code and the same answer.

use crate::error::{ensure, Error, Result};
use crate::number::{check_rung, slot_time};
use crate::params::*;
use crate::types::*;
use bhram_core::{GenesisHash, Hash32, OwnerCommit};

/// Result of a valid chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    /// Who holds the note now.
    pub holder: OwnerCommit,
    /// Digest the next hop must name.
    pub tip: Hash32,
    /// Number of the next hop.
    pub next: u8,
    /// Time of the last hop, by its slot; issue time if there is none.
    pub last_ms: u64,
}

/// Every hop follows the one before, was signed by whoever held the
/// note, within that person's bond, the note's age limit and the
/// receiver's window. No clock of the verifier is involved.
pub fn verify_chain<'a>(
    p: &Params,
    genesis: &GenesisHash,
    note: &'a Lot,
    hops: &[SignedHop],
    lot_of: impl Fn(&Hash32) -> Option<&'a Lot>,
) -> Result<Chain> {
    ensure(note.kind == LotKind::Note, "this lot carries no value")?;
    ensure(hops.len() <= p.max_hops, "the note changed hands too often")?;
    let mut at = Chain {
        holder: note.device,
        tip: note.id,
        next: 0,
        last_ms: note.issued_ms,
    };
    for s in hops {
        let Target::Pay {
            receiver,
            from_ms,
            until_ms,
            lot,
            slot,
            rung,
            instead,
            ..
        } = &s.hop.to
        else {
            return Err(Error::Rule("the note was already claimed"));
        };
        ensure(
            s.hop.note == note.id && s.hop.index == at.next && s.hop.prev == at.tip,
            "the hops do not follow each other",
        )?;
        ensure(s.signer() == at.holder, "signed by someone else")?;
        ensure(*receiver != at.holder, "paid to itself")?;
        if let Some(p) = instead {
            p.check()?;
            ensure(
                usize::from(at.next).saturating_add(1) == hops.len(),
                "a note that waits for a payment cannot be passed on",
            )?;
        }
        let mine = if at.next == 0 {
            ensure(*lot == note.id, "wrong lot")?;
            note
        } else {
            let l = lot_of(lot).ok_or(Error::Rule("the relay lot is missing"))?;
            ensure(l.id == *lot && l.kind == LotKind::Relay, "wrong lot")?;
            ensure(l.device == at.holder, "someone else's lot")?;
            ensure(l.value >= note.value, "the relay bond is too small")?;
            l
        };
        let t = slot_time(mine.issued_ms, *slot);
        let own_age = t.saturating_sub(mine.issued_ms);
        ensure(
            own_age < p.tier(mine.tier).zero_ms,
            "the bond lock is too old",
        )?;
        let age = t.saturating_sub(note.issued_ms);
        ensure(
            note.value.micro()
                <= p.age_limit(note.tier, age)
                    .min(p.age_limit(mine.tier, own_age)),
            "the note is too old for its value",
        )?;
        ensure(
            t.saturating_add(CLOCK_TOLERANCE_MS) >= at.last_ms,
            "a hop is older than the one before",
        )?;
        ensure(
            from_ms <= until_ms && until_ms - from_ms <= MAX_WINDOW_MS,
            "the receiver's window is not valid",
        )?;
        ensure(
            t.saturating_add(SLOT_MS + CLOCK_TOLERANCE_MS) >= *from_ms
                && t <= until_ms.saturating_add(CLOCK_TOLERANCE_MS),
            "outside the receiver's window",
        )?;
        check_rung(&mine.ladder, *slot, rung)?;
        at.tip = s.verify(genesis, mine.chip.as_ref())?;
        at.holder = *receiver;
        at.next = at.next.saturating_add(1);
        at.last_ms = at.last_ms.max(t);
    }
    Ok(at)
}

/// The same for what a holder carries, with the proof of every lot.
pub fn verify_held(
    p: &Params,
    genesis: &GenesisHash,
    held: &HeldNote,
    anchor: &dyn Anchor,
) -> Result<Chain> {
    check_relay_count(held)?;
    anchor.check(&held.note)?;
    for r in &held.relays {
        anchor.check(r)?;
    }
    let chain = verify_chain(p, genesis, &held.note.lot, &held.hops, |id| held.lot(id))?;
    // Nothing unused may ride along.
    let used = held.hops.iter().skip(1).zip(&held.relays);
    for (hop, relay) in used {
        ensure(
            matches!(&hop.hop.to, Target::Pay { lot, .. } if *lot == relay.lot.id),
            "relay lots are not in order",
        )?;
    }
    Ok(chain)
}

/// What the receiving phone knows about itself.
#[derive(Debug, Clone, Copy)]
pub struct ReceiverClock {
    pub now_ms: u64,
    pub last_sync_ms: u64,
}
impl ReceiverClock {
    /// Owner's point 3. A clock that stands before the last sync is
    /// wrong, so it counts as stale.
    pub fn check_fresh(&self, p: &Params) -> Result<()> {
        ensure(
            self.now_ms >= self.last_sync_ms && self.now_ms - self.last_sync_ms <= p.fresh_ms,
            "go online first: last sync is over 24 hours ago",
        )
    }
}
