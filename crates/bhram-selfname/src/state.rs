//! The rules: bonds and their tree, armed notes, claims, and the cut of a
//! revealed bond.
//!
//! The first claim on a note gets its value after the settlement time. A
//! second one for another request names the payer: the bond is cut at
//! once, its penalty part goes to insurance (within its cap) and burn,
//! and the rest waits until no more claims can come. Then the claim that
//! proved the copy is paid first, in full; claims made after `s` became
//! public are paid in full too as long as the bond stands for them, and in
//! equal parts beyond that ([`rules::later_share`]); the remainder goes the
//! way of the penalty.
//!
//! Under the emergency lock signatures may be forged; a claim then rests on
//! the opening alone, which only the payer could give, and on the request,
//! which names the address that is paid. It is paid when nobody can claim
//! the note any more. A second one names the payer as ever, and his bond is
//! cut, because that rests on hashes too. But once `s` is public, anybody who
//! forges tap signatures can make more claims, also faster than the real
//! payee. So nobody in doubt is paid: the value and what is left of the bond
//! stay (`Flag::late`) for the release that ends the lock to decide. Who
//! claimed before the lock is paid as usual. Nothing goes back to the payer.
//!
//! All due work sits in one list, a bounded number of steps per block.
//! The bond tree changes only there, so a block has one bond root, however
//! many bonds come and go in it. (Under the emergency lock a withdrawal
//! changes it too; the next block records that root.)

use crate::circuit::{Shape, Statement};
use crate::error::{Error, Result};
use crate::hash::{self, Digest};
use crate::note::{extract, Opening, Request, Tap};
use crate::proof::{self, Proof};
use crate::records::*;
use crate::rules::{self, Params};
use crate::tree::{BondTree, EMPTY};
use crate::wallet::Arming;
use bhram_core::hash::tagged_hash;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{Hash32, OwnerCommit};

/// What the ledger offers. Money goes out of this module's bucket; what
/// comes in, and what a transaction takes out for its outputs and fee, the
/// module in [`crate::module`] states to the ledger.
pub trait Host: RecordsMut {
    fn genesis(&self) -> [u8; 32];
    /// Whether whoever holds the rights of `who` signed the transaction
    /// being applied.
    fn signed_by(&self, who: &OwnerCommit) -> bool;
    /// When the emergency lock came into force, if it did.
    fn locked_since(&self) -> Option<u64>;
    /// Into the private pool, which makes the note itself from its owner,
    /// its public value and a public blinding (`state::deposit_public` of
    /// bhram-private). None is ever handed to it: nobody could see what a
    /// finished one is worth.
    fn to_pool(&mut self, owner: &Digest, amount: u64, blinding: &[u8; 24]) -> Result<()>;
    fn burn(&mut self, amount: u64) -> Result<()>;
    fn to_insurance(&mut self, amount: u64) -> Result<()>;
    fn insurance(&self) -> u64;
}

/// Checks arming proofs. [`RealProofs`] is the only one a node uses; tests
/// of storage and money bring their own.
pub trait ProofCheck: Send + Sync {
    fn check(&self, statement: &Statement, proof: &Proof) -> Result<()>;
}
pub struct RealProofs;
impl ProofCheck for RealProofs {
    fn check(&self, statement: &Statement, proof: &Proof) -> Result<()> {
        proof::verify(Shape::V1, statement, proof)
    }
}

/// The rules with their numbers.
pub struct Rules<P: ProofCheck> {
    pub params: Params,
    pub proofs: P,
    tree: BondTree,
}

/// Minutes without work looked through in one block.
const MAX_EMPTY_MINUTES: u32 = 16_384;
/// Mark of a slot tag that a cut bond would have; nobody used it.
const BANNED: Digest = [1; 32];
const TAKEN: Digest = [0; 32];

fn meta(r: &impl Records) -> Result<Meta> {
    Ok(read(r, &meta_key())?.unwrap_or_default())
}
/// Reading for wallets, nodes and tests.
pub fn bond(r: &impl Records, id: &Digest) -> Result<Option<Bond>> {
    read(r, &bond_key(id))
}
pub fn note(r: &impl Records, id: &Digest) -> Result<Option<Issued>> {
    read(r, &note_key(id))
}
/// Cut bonds from the `n`-th on, for phones that carry their secrets.
pub fn cuts_from(r: &impl Records, n: u64, most: usize) -> Result<Vec<Cut>> {
    let end = meta(r)?.cuts.min(n.saturating_add(most as u64));
    (n..end)
        .map(|n| read(r, &cut_key(n))?.ok_or(Error::Storage))
        .collect()
}
/// Bond roots still on record.
pub fn roots_kept(r: &impl Records) -> Result<u64> {
    let m = meta(r)?;
    Ok(m.roots - m.oldest_root)
}

impl<P: ProofCheck> Rules<P> {
    pub fn new(params: Params, proofs: P) -> Self {
        Self::with_depth(params, proofs, rules::BOND_DEPTH)
    }
    /// A smaller tree, for testing a full one.
    #[doc(hidden)]
    pub fn with_depth(params: Params, proofs: P, depth: usize) -> Self {
        Self {
            params,
            proofs,
            tree: BondTree::new(depth),
        }
    }

    /// Put the fixed bond, [`rules::bond_amount`], under the public id
    /// `B = H_bond(s)`. The caller has checked the hardware.
    pub fn deposit(
        &self,
        h: &mut impl Host,
        id: Digest,
        owner: OwnerCommit,
        now: u64,
    ) -> Result<()> {
        if !h.signed_by(&owner) {
            return Err(Error::Rule("owner must sign"));
        }
        if id == EMPTY || bond(h, &id)?.is_some() {
            return Err(Error::Rule("bond id taken"));
        }
        let mut m = meta(h)?;
        if m.seats >= self.tree.capacity() {
            return Err(Error::Rule("no place for more bonds"));
        }
        m.seats += 1;
        write(h, meta_key(), &m)?;
        let at = now.saturating_add(self.params.wallet_age_ms);
        let b = Bond {
            owner,
            amount: rules::bond_amount(&self.params),
            mature_ms: at,
            position: None,
            leaving_ms: None,
            seated: true,
            flag: None,
        };
        write(h, bond_key(&id), &b)?;
        schedule(h, at, Due::Mature, &id)
    }

    /// The root this block's transactions see; the one before starts to
    /// expire. Nobody can push out the root another one's proof is made
    /// for: at most one is added per block and none goes before its time.
    fn record_root(&self, h: &mut impl Host, now: u64) -> Result<()> {
        let root = self.tree.root(h)?;
        let before = meta(h)?;
        let mut m = before.clone();
        let last = match m.roots.checked_sub(1) {
            Some(n) => read::<Hash32>(h, &root_number(n))?.map(|r| r.0),
            None => None,
        };
        if last.unwrap_or(self.tree.empty_root()) != root {
            if let Some(last) = last {
                if let Some(mut r) = read::<RootRecord>(h, &root_key(&last))? {
                    r.replaced_ms = now;
                    write(h, root_key(&last), &r)?;
                }
            }
            write(h, root_number(m.roots), &Hash32(root))?;
            let r = RootRecord {
                number: m.roots,
                replaced_ms: NEWEST,
            };
            write(h, root_key(&root), &r)?;
            m.roots += 1;
        }
        // More than one can come of age in a block only after a pause.
        for _ in 0..4 {
            if m.oldest_root + 1 >= m.roots {
                break;
            }
            let k = root_number(m.oldest_root);
            let old = read::<Hash32>(h, &k)?.ok_or(Error::Storage)?.0;
            match read::<RootRecord>(h, &root_key(&old))? {
                // The same root may have come back later.
                Some(r) if r.number == m.oldest_root => {
                    if good(&r, now) {
                        break;
                    }
                    h.delete(&root_key(&old));
                }
                _ => {}
            }
            h.delete(&k);
            m.oldest_root += 1;
        }
        if m != before {
            write(h, meta_key(), &m)?;
        }
        Ok(())
    }

    /// Take a bond that leaves or was cut out of the tree. Roots with it
    /// stay good for [`rules::ROOT_LIFE_MS`] from now: so long a cut one's
    /// tags are refused, and the money of one that leaves waits for the
    /// last note that may be armed in that time.
    fn leave(&self, h: &mut impl Host, id: &Digest, now: u64) -> Result<()> {
        let Some(mut b) = bond(h, id)? else {
            return Ok(());
        };
        let mut m = meta(h)?;
        if let Some(pos) = b.position.take() {
            self.tree.set(h, pos, EMPTY)?;
            write(h, free_key(m.free), &pos)?;
            m.free += 1;
        }
        if std::mem::take(&mut b.seated) {
            m.seats = m.seats.saturating_sub(1);
        }
        write(h, meta_key(), &m)?;
        if b.leaving_ms.is_some() {
            let expired = now.saturating_add(rules::ROOT_LIFE_MS);
            b.leaving_ms = Some(expired.saturating_add(rules::drain_ms(&self.params)));
        }
        write(h, bond_key(id), &b)
    }

    /// Once per block, before its transactions.
    pub fn tick(&self, h: &mut impl Host, now: u64) -> Result<()> {
        let today = now / MINUTE_MS;
        let mut minute = match read::<u64>(h, &minute_key())? {
            Some(m) => m,
            None => {
                write(h, minute_key(), &today)?;
                today
            }
        };
        let (mut steps, mut empty) = (rules::MAX_STEPS, MAX_EMPTY_MINUTES);
        while steps > 0 && empty > 0 && minute <= today {
            let Some((k, at, due, id)) = first_due(h, minute)? else {
                if minute == today {
                    break;
                }
                minute += 1;
                empty -= 1;
                // New work must not go where nobody looks any more.
                write(h, minute_key(), &minute)?;
                continue;
            };
            if at > now {
                break;
            }
            steps -= 1;
            h.delete(&k);
            let again = match due {
                Due::Leave => {
                    self.leave(h, &id, now)?;
                    None
                }
                Due::Mature => {
                    self.mature(h, &id, now)?;
                    None
                }
                Due::Pay => {
                    self.pay_first(h, &id)?;
                    None
                }
                Due::Close => self.close(h, &id, now)?,
                Due::Harmed => self.pay_harmed(h, &id)?.then_some(at),
            };
            if let Some(t) = again {
                schedule(h, t, due, &id)?;
            }
        }
        self.record_root(h, now)?;
        sweep_tags(h, rules::epoch_of(now))
    }

    fn mature(&self, h: &mut impl Host, id: &Digest, now: u64) -> Result<()> {
        let Some(mut b) = bond(h, id)?
            // The entry may be left from an earlier bond of the same id.
            .filter(|b| now >= b.mature_ms)
            .filter(|b| b.flag.is_none() && b.leaving_ms.is_none() && b.position.is_none())
        else {
            return Ok(());
        };
        let mut m = meta(h)?;
        let pos = match m.free.checked_sub(1) {
            Some(n) => {
                let pos = read::<u64>(h, &free_key(n))?.ok_or(Error::Storage)?;
                h.delete(&free_key(n));
                m.free = n;
                pos
            }
            // `seats` keeps this below the capacity.
            None => {
                m.places += 1;
                m.places - 1
            }
        };
        self.tree.set(h, pos, *id)?;
        b.position = Some(pos);
        write(h, meta_key(), &m)?;
        write(h, bond_key(id), &b)
    }

    fn pay_first(&self, h: &mut impl Host, id: &Digest) -> Result<()> {
        let Some(mut n) = read::<Open>(h, &open_key(id))?.filter(|n| n.value > 0) else {
            return Ok(());
        };
        let Some(first) = read::<FirstClaim>(h, &first_claim(id))? else {
            return Ok(());
        };
        pay(h, &first.payout, n.value)?;
        n.value = 0;
        write(h, open_key(id), &n)
    }

    /// Returns when to look again if the note is not done yet.
    fn close(&self, h: &mut impl Host, id: &Digest, now: u64) -> Result<Option<u64>> {
        let (Some(i), Some(mut n)) = (note(h, id)?, read::<Open>(h, &open_key(id))?) else {
            return Ok(None);
        };
        if n.claims > 0 && n.value > 0 {
            // Claimed near the end: wait for its settlement.
            let settled = rules::deadline(&self.params, i.issued_ms)
                .saturating_add(self.params.settle_ms + 1);
            return Ok(Some(settled));
        }
        if n.claims == 0 {
            let r = &i.record;
            h.to_pool(&r.refund_owner, n.value, &r.refund_blinding())?;
        }
        // The claims' records, some in each step.
        let end = n.claims.min(n.cleaned.saturating_add(64));
        for k in n.cleaned..end {
            let k = claim_number(id, k);
            if let Some(mark) = read::<Hash32>(h, &k)? {
                h.delete(&mark);
                h.delete(&k);
            }
        }
        if end < n.claims {
            n.cleaned = end;
            write(h, open_key(id), &n)?;
            return Ok(Some(now));
        }
        for k in [
            first_claim(id),
            used_key(&i.record.r),
            used_key(&i.record.refund_owner),
            open_key(id),
            note_key(id),
        ] {
            h.delete(&k);
        }
        Ok(None)
    }

    /// One payment to a harmed claimant. True while there is more to do.
    fn pay_harmed(&self, h: &mut impl Host, id: &Digest) -> Result<bool> {
        let Some(mut b) = bond(h, id)? else {
            return Ok(false);
        };
        let Some(f) = b.flag.as_mut().filter(|f| !f.closed) else {
            return Ok(false);
        };
        let (share, next) = match f.paying {
            Some(p) => p,
            None => (rules::later_share(&self.params, f.asked), 0),
        };
        let k = harmed_key(id, next);
        let more = if let Some(p) = read::<Payout>(h, &k)? {
            let largest = self.params.tier(rules::TIER).limit;
            let part = if next == 0 {
                p.amount
            } else {
                let x = u128::from(p.amount) * u128::from(largest) / u128::from(share.max(1));
                u64::try_from(x).unwrap_or(p.amount)
            };
            let amount = part.min(f.pool);
            if amount > 0 {
                pay(h, &p, amount)?;
            }
            h.delete(&k);
            f.pool -= amount;
            f.paying = Some((share, next + 1));
            true
        } else {
            f.closed = true;
            if f.late == 0 {
                let left = std::mem::take(&mut f.pool);
                self.sink(h, left)?;
            }
            false
        };
        write(h, bond_key(id), &b)?;
        Ok(more)
    }

    /// Arm a note: its value has come from the private pool; the proof is
    /// under a bond root that is current or was until recently.
    pub fn arm(&self, h: &mut impl Host, a: &Arming, now: u64) -> Result<Digest> {
        let record = &a.record;
        if !rules::DENOMINATIONS.contains(&record.value) {
            return Err(Error::Rule("not a denomination"));
        }
        if record.epoch != rules::epoch_of(now) {
            return Err(Error::Rule("not the current epoch"));
        }
        if !read::<RootRecord>(h, &root_key(&a.bond_root))?.is_some_and(|r| good(&r, now)) {
            return Err(Error::Rule("unknown or old bond root"));
        }
        let id = record.id();
        let tag = tag_key(record.epoch, &record.tag);
        match read::<Hash32>(h, &tag)? {
            Some(Hash32(BANNED)) => return Err(Error::Flagged),
            Some(_) => return Err(Error::Rule("slot used already")),
            None => {}
        }
        let used = [used_key(&record.r), used_key(&record.refund_owner)];
        if record.r == record.refund_owner || used.iter().any(|k| h.get(k).is_some()) {
            return Err(Error::Rule("R or refund owner used already"));
        }
        self.proofs.check(&a.statement(&h.genesis()), &a.proof)?;
        for k in [used[0], used[1], tag] {
            write(h, k, &Hash32(TAKEN))?;
        }
        let issued = Issued {
            record: record.clone(),
            issued_ms: now,
        };
        write(h, note_key(&id), &issued)?;
        let open = Open {
            value: record.value,
            claims: 0,
            cleaned: 0,
        };
        write(h, open_key(&id), &open)?;
        let close = rules::deadline(&self.params, now).saturating_add(1);
        schedule(h, close, Due::Close, &id)?;
        Ok(id)
    }

    /// The payee of `req` claims `note`: it signs, and names the owner part
    /// of the pool address that is paid. `fee` is what the transaction
    /// takes out of the claim for its fee.
    #[allow(clippy::too_many_arguments)]
    pub fn claim(
        &self,
        h: &mut impl Host,
        id: &Digest,
        req: &Request,
        tap: &Tap,
        into: &Digest,
        fee: u64,
        now: u64,
    ) -> Result<()> {
        let late = h.locked_since().is_some();
        if late && req.nonce != Request::nonce_for(into) {
            return Err(Error::Rule("the request names another address"));
        }
        if !late && !h.signed_by(&req.payee) {
            return Err(Error::Rule("the payee must sign its claim"));
        }
        // Under the lock anybody could send it on with a higher fee.
        let most = if late {
            MIN_FEE_MICRO
        } else {
            rules::MAX_CLAIM_FEE
        };
        if fee > most {
            return Err(Error::Rule("the fee is too high to be taken from the note"));
        }
        let Issued { record, issued_ms } = note(h, id)?.ok_or(Error::Unknown)?;
        let mut n = read::<Open>(h, &open_key(id))?.ok_or(Error::Unknown)?;
        if now > rules::deadline(&self.params, issued_ms) || n.cleaned > 0 {
            return Err(Error::Rule("claim time is over"));
        }
        if n.claims >= rules::MAX_CLAIMS {
            return Err(Error::Rule("too many claims"));
        }
        let c = tap.check(&record, req)?;
        let mark = claim_mark(id, c);
        if h.get(&mark).is_some() {
            return Err(Error::Rule("this payment was claimed already"));
        }
        let payout = Payout {
            into: *into,
            amount: record.value.saturating_sub(fee),
            blinding: payout_blinding(id, c),
        };
        match read::<FirstClaim>(h, &first_claim(id))? {
            None => {
                n.value = n.value.checked_sub(fee).ok_or(Error::Storage)?;
                let first = FirstClaim {
                    c,
                    payout,
                    revealed: tap.opening.revealed.clone(),
                    late,
                };
                write(h, first_claim(id), &first)?;
                let at = if late {
                    rules::deadline(&self.params, issued_ms).saturating_add(1)
                } else {
                    now.saturating_add(self.params.settle_ms)
                };
                schedule(h, at, Due::Pay, id)?;
            }
            Some(mut first) => {
                let before = Opening {
                    revealed: first.revealed.clone(),
                    hidden: Vec::new(),
                };
                let s = extract(&before, first.c, &tap.opening, c).ok_or(Error::BadOpening)?;
                let named = hash::bond_id(&s);
                // Only a false proof could arm a note without a bond.
                let mut b = bond(h, &named)?.ok_or(Error::Rule("extracted secret has no bond"))?;
                if b.flag.is_none() {
                    self.cut(h, &named, &mut b, &s, now)?;
                }
                let f = b
                    .flag
                    .as_mut()
                    .filter(|f| {
                        let room = f.harmed.max(f.late) < rules::MAX_CLAIMS;
                        !f.closed && f.paying.is_none() && room
                    })
                    .ok_or(Error::Rule("no more claims on this bond"))?;
                f.pool = f
                    .pool
                    .checked_sub(fee)
                    .ok_or(Error::Rule("no more claims on this bond"))?;
                if late {
                    if std::mem::take(&mut first.late) {
                        // The first is in doubt now as well, and the value
                        // waits with the bond.
                        f.pool = f.pool.saturating_add(std::mem::take(&mut n.value));
                        write(h, late_key(&named, f.late), &first.payout)?;
                        f.late += 1;
                        write(h, first_claim(id), &first)?;
                    }
                    write(h, late_key(&named, f.late), &payout)?;
                    f.late += 1;
                } else {
                    if f.harmed > 0 {
                        f.asked = f.asked.saturating_add(payout.amount);
                    }
                    write(h, harmed_key(&named, f.harmed), &payout)?;
                    f.harmed += 1;
                }
                write(h, bond_key(&named), &b)?;
            }
        }
        write(h, claim_number(id, n.claims), &mark)?;
        write(h, mark, &Hash32(TAKEN))?;
        n.claims += 1;
        write(h, open_key(id), &n)
    }

    fn cut(
        &self,
        h: &mut impl Host,
        id: &Digest,
        b: &mut Bond,
        s: &Digest,
        now: u64,
    ) -> Result<()> {
        let amount = std::mem::take(&mut b.amount);
        let penalty = rules::penalty(&self.params).min(amount);
        self.sink(h, penalty)?;
        b.flag = Some(Flag {
            pool: amount - penalty,
            harmed: 0,
            asked: 0,
            paying: None,
            closed: false,
            late: 0,
        });
        let mut m = meta(h)?;
        let cut = Cut {
            at_ms: now,
            bond: Hash32(*id),
            s: Hash32(*s),
        };
        write(h, cut_key(m.cuts), &cut)?;
        m.cuts += 1;
        write(h, meta_key(), &m)?;
        // The bond is under good roots for an hour after it is out of the
        // tree. Its secret is known, so its tags are: take them all. That
        // is before the end of the next epoch.
        let epoch = rules::epoch_of(now);
        for e in [epoch, epoch.saturating_add(1)] {
            for j in 0..rules::SLOTS {
                write(h, tag_key(e, &hash::tag(s, e, j)), &Hash32(BANNED))?;
            }
        }
        schedule(h, now, Due::Leave, id)?;
        let at = now.saturating_add(rules::drain_ms(&self.params));
        schedule(h, at, Due::Harmed, id)
    }

    /// Leave. Roots that contain the bond stay good for a while, so notes
    /// can still be armed under it; the money waits for those roots to
    /// expire and then for the last note armed under them.
    pub fn unbond(&self, h: &mut impl Host, id: &Digest, now: u64) -> Result<()> {
        let mut b = bond(h, id)?.ok_or(Error::Unknown)?;
        if !h.signed_by(&b.owner) || b.flag.is_some() || b.leaving_ms.is_some() {
            return Err(Error::Rule("cannot unbond"));
        }
        b.leaving_ms = Some(u64::MAX);
        write(h, bond_key(id), &b)?;
        schedule(h, now, Due::Leave, id)
    }

    /// Take the bond off the records; returns its owner and its amount,
    /// which the caller pays.
    ///
    /// Under the emergency lock no signature of the owner counts, and none
    /// is asked for: from the lock on no note is armed, so once the last one
    /// can no longer be claimed the bond is free, and the caller pays it to
    /// its owner whoever asks.
    pub fn withdraw(&self, h: &mut impl Host, id: &Digest, now: u64) -> Result<(OwnerCommit, u64)> {
        let b = bond(h, id)?.ok_or(Error::Unknown)?;
        let left = b.leaving_ms.is_some_and(|t| now > t);
        let free = match h.locked_since() {
            None => left && h.signed_by(&b.owner),
            Some(t) => left || now > t.saturating_add(rules::drain_ms(&self.params)),
        };
        if b.flag.is_some() || !free {
            return Err(Error::Rule("cannot withdraw yet"));
        }
        self.leave(h, id, now)?;
        h.delete(&bond_key(id));
        Ok((b.owner, b.amount))
    }

    /// Insurance up to its cap, the rest is burned.
    fn sink(&self, h: &mut impl Host, amount: u64) -> Result<()> {
        let room = self.params.insurance_cap.saturating_sub(h.insurance());
        let safe = room.min(amount);
        if safe > 0 {
            h.to_insurance(safe)?;
        }
        if amount > safe {
            h.burn(amount - safe)?;
        }
        Ok(())
    }

    /// The bond root the next arming proof is made for.
    pub fn root(&self, r: &impl Records) -> Result<Digest> {
        self.tree.root(r)
    }
    /// A bond's place and path, for its owner's next arming.
    pub fn place(&self, r: &impl Records, id: &Digest) -> Result<Option<(u64, Vec<Digest>)>> {
        match bond(r, id)?.and_then(|b| b.position) {
            Some(pos) => Ok(Some((pos, self.tree.path(r, pos)?))),
            None => Ok(None),
        }
    }
}

/// May a note still be armed under this root?
fn good(r: &RootRecord, now: u64) -> bool {
    now <= r.replaced_ms.saturating_add(rules::ROOT_LIFE_MS)
}

/// No two payouts, and no refund, share one: the claimed challenge is in it.
/// Public, so the payee finds its money from what it knows.
pub fn payout_blinding(note: &Digest, c: u128) -> [u8; 24] {
    let h = tagged_hash("selfname payout", &[note, &c.to_le_bytes()]);
    let mut b = [0; 24];
    b.copy_from_slice(&h[..24]);
    b
}
fn pay(h: &mut impl Host, p: &Payout, amount: u64) -> Result<()> {
    h.to_pool(&p.into, amount, &p.blinding)
}

fn schedule(h: &mut impl Host, at_ms: u64, due: Due, id: &Digest) -> Result<()> {
    // There since the first block, which begins with `tick`.
    let minute = read::<u64>(h, &minute_key())?.ok_or(Error::Storage)?;
    let at = at_ms.max(minute.saturating_mul(MINUTE_MS));
    write(h, due_key(at, due, id), &Hash32(*id))
}

/// Tags of past epochs are harmless, only the current one is ever armed.
fn sweep_tags(h: &mut impl Host, epoch: u32) -> Result<()> {
    let start = read::<u64>(h, &sweep_key())?.unwrap_or(u64::from(epoch) << 8);
    let mut at = start;
    for _ in 0..rules::MAX_OLD_TAGS {
        if at >> 8 >= u64::from(epoch) {
            break;
        }
        let from = tags_from((at >> 8) as u32, at as u8);
        match h.next(&from).filter(|(k, _)| same_list(k, &from)) {
            Some((k, _)) => h.delete(&k),
            None => at += 1,
        }
    }
    if at != start || h.get(&sweep_key()).is_none() {
        write(h, sweep_key(), &at)?;
    }
    Ok(())
}
