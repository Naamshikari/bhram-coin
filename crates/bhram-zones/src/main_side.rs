//! On the main network: reserves, certificates, payouts, and what
//! happens when a zone stops or cheats.
use crate::zone_side::check_exit;
use crate::*;
use bhram_core::{Amount, Decode, GenesisHash, Hash32, OwnerCommit, Tx, Vote};
use bhram_ledger::module::*;
use bhram_ledger::params::{MIN_EPOCH_MS, START_BOND, ZONE_CHAIN_NUMBERS};
use bhram_ledger::{Error, Genesis, GenesisValidator, Member, Result, ValidatorSet, ZoneOrigin};

pub struct MainSide;

/// Where records are in the table, for `Ledger::prove_module`.
pub mod keys {
    use bhram_core::hash::tagged_hash;
    use bhram_core::{Hash32, NoteId, OwnerCommit};
    pub fn zone(id: &Hash32) -> Hash32 {
        Hash32(tagged_hash("zone", &[&id.0]))
    }
    pub fn entry(zone: &Hash32, n: u64) -> Hash32 {
        Hash32(tagged_hash("zone-entry", &[&zone.0, &n.to_le_bytes()]))
    }
    pub fn claim(zone: &Hash32, n: u64) -> Hash32 {
        Hash32(tagged_hash("zone-claim", &[&zone.0, &n.to_le_bytes()]))
    }
    pub fn seat(validator: &OwnerCommit) -> Hash32 {
        Hash32(tagged_hash("zone-seat", &[&validator.0]))
    }
    pub fn note(zone: &Hash32, id: &NoteId) -> Hash32 {
        Hash32(tagged_hash("zone-note", &[&zone.0, &id.0]))
    }
}

/// One hybrid signature check, in milliseconds, rounded up.
const SIG_UNITS: u32 = 1;

fn refuse<T>(why: &str) -> Result<T> {
    Err(Error::Module(why.into()))
}
fn units(sigs: usize) -> u32 {
    u32::try_from(sigs)
        .unwrap_or(u32::MAX)
        .saturating_mul(SIG_UNITS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Open,
    Closing,
    Closed,
}
impl Zone {
    pub fn phase(&self, epoch: u64) -> Phase {
        match &self.closing {
            None => Phase::Open,
            Some(c) if epoch < c.epoch => Phase::Closing,
            Some(_) => Phase::Closed,
        }
    }
    fn set(&self) -> Result<ValidatorSet> {
        let member = |v: &GenesisValidator| Member {
            id: v.keys.commit(),
            keys: v.keys.clone(),
            weight: START_BOND,
        };
        // The seed only decides who leads, which does not matter here.
        let members = self.genesis.validators.iter().map(member).collect();
        ValidatorSet::new(members, Hash32::default())
    }
    fn limit(&self) -> Option<u64> {
        self.closing.and_then(|c| c.limit)
    }
    fn void(&self, p: &Pending) -> bool {
        self.limit().is_some_and(|l| p.height >= l)
    }
    /// The cheap half of a certificate check.
    fn fits(&self, c: &Certificate, genesis: &GenesisHash) -> Result<()> {
        if c.header.genesis != *genesis
            || c.header.height == 0
            || c.commit.height != c.header.height
            || c.commit.block != c.header.hash()
        {
            return refuse("certificate of something else");
        }
        Ok(())
    }
}

impl MainSide {
    pub fn zone(s: &Store, id: &Hash32) -> Result<Zone> {
        match s.read(&keys::zone(id))? {
            Some(Record::Zone(z)) => Ok(*z),
            _ => Err(Error::UnknownRecord),
        }
    }
    pub fn entry(s: &Store, id: &Hash32, n: u64) -> Result<Option<Entry>> {
        Ok(match s.read(&keys::entry(id, n))? {
            Some(Record::Entry(e)) => Some(e),
            _ => None,
        })
    }
    pub fn pending(s: &Store, id: &Hash32, n: u64) -> Result<Option<Pending>> {
        Ok(match s.read(&keys::claim(id, n))? {
            Some(Record::Pending(p)) => Some(p),
            _ => None,
        })
    }
    /// May this much more be locked in the zone now?
    pub fn room(v: &View<'_>, z: &Zone, amount: u64) -> Result<()> {
        if z.phase(v.epoch()) != Phase::Open {
            return refuse("the zone is closing");
        }
        let (mut live, mut bonds) = (0, 0u64);
        for w in &z.genesis.validators {
            if let Some(b) = v.bonded(&w.keys.commit()) {
                if !b.banned && b.bond >= v.min_bond() {
                    live += 1;
                    bonds = bonds.checked_add(b.bond).ok_or(Error::Overflow)?;
                }
            }
        }
        if live < MIN_WITNESSES {
            return refuse("fewer than 7 witnesses still have a bond");
        }
        let after = z.reserve.checked_add(amount).ok_or(Error::Overflow)?;
        if after > bonds / BOND_COVER {
            return refuse("more than the witnesses' bonds cover");
        }
        Ok(())
    }

    /// Where a ready claim goes. A target zone that cannot take it now
    /// does not hold it up: the receiver is then paid here.
    pub fn target(v: &View<'_>, p: &Pending) -> Result<Option<Hash32>> {
        let Some(to) = p.exit.zone else {
            return Ok(None);
        };
        let amount = net(&p.exit)?;
        Ok(match Self::zone(v.store(), &to) {
            Ok(z) if Self::room(v, &z, amount.micro()).is_ok() => Some(to),
            _ => None,
        })
    }

    fn quote_claim(v: &View<'_>, tx: &Tx, body: &[u8]) -> Result<Quote> {
        let c = Claim::from_bytes(body)?;
        let z = Self::zone(v.store(), &c.zone)?;
        z.fits(&c.cert, &z.genesis.hash())?;
        if v.store().contains(&keys::claim(&c.zone, c.n)) {
            return refuse("already claimed");
        }
        if c.proof.key != exit_key(c.n) || c.proof.module != ModuleId::Zones {
            return refuse("proof of something else");
        }
        let e = Exit::from_bytes(&c.proof.value)?;
        check_exit(&e)?;
        match (z.phase(v.epoch()), z.closing) {
            (Phase::Open, _) => {}
            // Said to stand still, but here is something newer.
            (
                Phase::Closing,
                Some(Closing {
                    limit: None, last, ..
                }),
            ) if last.is_none_or(|l| c.cert.header.height > l.0) => {}
            (Phase::Closing, _) => return refuse("wait until the zone is closed"),
            (Phase::Closed, k) => {
                if k.and_then(|k| k.last).map(|l| l.1) != Some(c.cert.header.state_root) {
                    return refuse("only the last good state counts");
                }
            }
        }
        if e.amount.micro() > z.reserve {
            return refuse("more than the zone's reserve");
        }
        only(tx, &[], e.fee)?;
        Ok(Quote {
            verify_units: units(c.cert.commit.sigs.len()),
            release: e.fee,
            ..Quote::default()
        })
    }
}

/// An unsigned transaction does exactly this and nothing else.
fn only(tx: &Tx, outputs: &[(OwnerCommit, Amount)], fee: Amount) -> Result<()> {
    let same = tx.outputs.len() == outputs.len()
        && tx
            .outputs
            .iter()
            .zip(outputs)
            .all(|(a, b)| a.owner == b.0 && a.value == b.1 && a.lock.is_none());
    if !same || tx.fee != fee || !tx.inputs.is_empty() || !tx.signers.is_empty() {
        return refuse("not what the exit says");
    }
    Ok(())
}
fn net(e: &Exit) -> Result<Amount> {
    let n = e
        .fee
        .micro()
        .checked_mul(2)
        .and_then(|f| e.amount.micro().checked_sub(f))
        .ok_or(Error::Overflow)?;
    Ok(Amount::from_micro(n)?)
}
fn less(from: u64, n: u64) -> Result<u64> {
    from.checked_sub(n)
        .ok_or_else(|| Error::Module("more than the zone's reserve".into()))
}
fn more(to: u64, n: u64) -> Result<u64> {
    to.checked_add(n).ok_or(Error::Overflow)
}
fn save(cx: &mut Cx<'_>, id: &Hash32, z: Zone) -> Result<()> {
    cx.store_mut()
        .write(keys::zone(id), &Record::Zone(Box::new(z)))
}
/// Lock `e` in the reserve and announce it to the zone.
fn enter(cx: &mut Cx<'_>, id: &Hash32, e: Entry) -> Result<()> {
    let mut z = MainSide::zone(cx.store(), id)?;
    MainSide::room(&cx.view(), &z, e.amount.micro())?;
    z.reserve = more(z.reserve, e.amount.micro())?;
    let n = z.entries;
    z.entries = more(n, 1)?;
    cx.store_mut()
        .write(keys::entry(id, n), &Record::Entry(e))?;
    save(cx, id, z)
}

impl Module for MainSide {
    fn id(&self) -> ModuleId {
        ModuleId::Zones
    }
    fn version(&self) -> u16 {
        1
    }
    fn kinds(&self) -> &[u8] {
        &[
            OPEN,
            ENTER,
            CLAIM,
            COLLECT,
            CANCEL,
            HEADER,
            CONFLICT,
            DOUBLE_VOTE,
            CLAIM_NOTE,
        ]
    }

    fn exits(&self) -> &[u8] {
        &[
            CLAIM,
            COLLECT,
            CANCEL,
            HEADER,
            CONFLICT,
            DOUBLE_VOTE,
            CLAIM_NOTE,
        ]
    }

    fn quote(&self, v: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<Quote> {
        if v.origin().is_some() {
            return refuse("zones hang on the main network only");
        }
        let s = v.store();
        let evidence = |sigs| Quote {
            verify_units: units(sigs),
            evidence: true,
            ..Quote::default()
        };
        match kind {
            OPEN => {
                let o = Open::from_bytes(body)?;
                if o.witnesses.len() < MIN_WITNESSES
                    || !o.witnesses.windows(2).all(|w| matches!(w, [a, b] if a < b))
                {
                    return refuse("7 to 15 witnesses, each once");
                }
                if o.reserve.micro() < MIN_CROSSING || o.owner.is_zero() {
                    return refuse("reserve or its owner");
                }
                if !(MIN_EPOCH_MS..=bhram_ledger::params::MAX_EPOCH_MS).contains(&o.epoch_ms) {
                    return refuse("epoch length");
                }
                if o.chains.len() != o.witnesses.len() {
                    return refuse("one leader chain for every witness");
                }
                let mut names = Vec::new();
                for (w, chain) in o.witnesses.iter().zip(&o.chains) {
                    if tx.signer_keys(w).is_none() {
                        return refuse("every witness must sign");
                    }
                    let b = v.bonded(w).ok_or(Error::UnknownValidator)?;
                    if b.keys.commit() != *w || b.banned || b.bond < v.min_bond() {
                        return refuse("a witness has no bond or another key");
                    }
                    if chain.first_height != 1 || chain.number < ZONE_CHAIN_NUMBERS {
                        return refuse("a leader chain of the zone starts at 1");
                    }
                    if let Some(Record::Seat(at, number)) = s.read(&keys::seat(&b.name))? {
                        // Room for every renewal it can have made there.
                        if chain.number < number.saturating_add(1_000) {
                            return refuse("this leader chain was used before");
                        }
                        if Self::zone(s, &at)?.phase(v.epoch()) != Phase::Closed {
                            return refuse("a witness already serves another zone");
                        }
                    }
                    names.push(b.name);
                }
                names.sort();
                names.dedup();
                if names.len() != o.witnesses.len() {
                    return refuse("7 to 15 witnesses, each once");
                }
                Ok(Quote {
                    verify_units: units(tx.signers.len()),
                    deposit: o.reserve,
                    ..Quote::default()
                })
            }
            ENTER => {
                let e = Enter::from_bytes(body)?;
                if e.amount.micro() < MIN_CROSSING || e.to.is_zero() {
                    return refuse("amount or receiver");
                }
                Self::room(v, &Self::zone(s, &e.zone)?, e.amount.micro())?;
                Ok(Quote {
                    deposit: e.amount,
                    ..Quote::default()
                })
            }
            CLAIM => Self::quote_claim(v, tx, body),
            COLLECT | CANCEL => {
                let c = ClaimId::from_bytes(body)?;
                let z = Self::zone(s, &c.zone)?;
                let p = Self::pending(s, &c.zone, c.n)?.ok_or(Error::UnknownRecord)?;
                if p.done {
                    return refuse("already paid");
                }
                if kind == CANCEL {
                    if !z.void(&p) || z.phase(v.epoch()) != Phase::Closed {
                        return refuse("this claim is not void");
                    }
                    return Ok(Quote::default());
                }
                if z.void(&p) {
                    return refuse("from a history the witnesses contradicted");
                }
                if z.limit().is_some() && z.phase(v.epoch()) == Phase::Closing {
                    return refuse("wait until the zone is closed");
                }
                if v.epoch() < p.ready_epoch {
                    return Err(Error::NotYet {
                        epoch: p.ready_epoch,
                    });
                }
                let amount = net(&p.exit)?;
                let release = if Self::target(v, &p)?.is_some() {
                    only(tx, &[], p.exit.fee)?;
                    p.exit.fee
                } else {
                    only(tx, &[(p.exit.to, amount)], p.exit.fee)?;
                    Amount::sum([amount, p.exit.fee])?
                };
                Ok(Quote {
                    release,
                    ..Quote::default()
                })
            }
            HEADER => {
                let h = ShowHeader::from_bytes(body)?;
                let z = Self::zone(s, &h.zone)?;
                z.fits(&h.cert, &z.genesis.hash())?;
                let at = h.cert.header.height;
                if z.limit().is_some_and(|l| at >= l) {
                    return refuse("the witnesses contradicted themselves there");
                }
                let last = z.closing.and_then(|c| c.last);
                if last.is_some_and(|l| at <= l.0) {
                    return refuse("not newer");
                }
                if z.phase(v.epoch()) == Phase::Closed && last.is_some() {
                    return refuse("the zone is closed");
                }
                Ok(Quote {
                    verify_units: units(h.cert.commit.sigs.len()),
                    ..Quote::default()
                })
            }
            CONFLICT => {
                let c = Conflict::from_bytes(body)?;
                let z = Self::zone(s, &c.zone)?;
                let g = z.genesis.hash();
                z.fits(&c.a, &g)?;
                z.fits(&c.b, &g)?;
                let at = c.a.header.height;
                if at != c.b.header.height || c.a.commit.block == c.b.commit.block {
                    return refuse("no contradiction");
                }
                if z.phase(v.epoch()) == Phase::Closed || z.limit().is_some_and(|l| at >= l) {
                    return refuse("known already");
                }
                Ok(evidence(c.a.commit.sigs.len() + c.b.commit.sigs.len()))
            }
            DOUBLE_VOTE => {
                let d = DoubleVote::from_bytes(body)?;
                Vote::check_conflict(&d.a, &d.b)?;
                let z = Self::zone(s, &d.zone)?;
                if z.set()?.get(&d.a.validator).is_none() {
                    return Err(Error::UnknownValidator);
                }
                let b = v.bonded(&d.a.validator).ok_or(Error::UnknownValidator)?;
                if b.banned {
                    return refuse("punished already");
                }
                Ok(evidence(2))
            }
            CLAIM_NOTE => {
                let c = ClaimNote::from_bytes(body)?;
                let z = Self::zone(s, &c.zone)?;
                if z.phase(v.epoch()) != Phase::Closed {
                    return refuse("the zone is not closed: leave it normally");
                }
                let n = &c.proof.note;
                if n.lock.is_some() {
                    return refuse("only notes without a script");
                }
                if tx.signer_keys(&v.heir(&n.owner)).is_none() {
                    return Err(Error::NotOwner);
                }
                if s.contains(&keys::note(&c.zone, &n.id)) {
                    return refuse("already claimed");
                }
                if n.value.micro() > z.reserve {
                    return refuse("more than the zone's reserve");
                }
                let root = z.closing.and_then(|k| k.last).map(|l| l.1);
                c.proof.verify(&root.ok_or(Error::UnknownRecord)?)?;
                Ok(Quote {
                    release: n.value,
                    ..Quote::default()
                })
            }
            _ => refuse("unknown kind"),
        }
    }

    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
        let epoch = cx.epoch();
        match kind {
            OPEN => {
                let o = Open::from_bytes(body)?;
                let id = Hash32(tx.hash().0);
                let mut validators = Vec::new();
                for (w, chain) in o.witnesses.iter().zip(&o.chains) {
                    if !cx.signed(w) {
                        return refuse("every witness must sign");
                    }
                    let b = cx.view().bonded(w).ok_or(Error::UnknownValidator)?;
                    cx.store_mut()
                        .write(keys::seat(&b.name), &Record::Seat(id, chain.number))?;
                    validators.push(GenesisValidator {
                        keys: b.keys,
                        chain: *chain,
                        owner: b.owner,
                    });
                }
                let genesis = Genesis {
                    time_ms: cx.time_ms(),
                    epoch_ms: o.epoch_ms,
                    validators,
                    modules: vec![ModuleVersion::of(&ZoneSide)],
                    zone: Some(ZoneOrigin {
                        main: cx.genesis_hash(),
                        zone: id,
                    }),
                    outside: 0,
                };
                genesis.validate()?;
                let z = Zone {
                    genesis,
                    reserve: 0,
                    entries: 0,
                    closing: None,
                };
                save(cx, &id, z)?;
                let first = Entry {
                    to: o.owner,
                    amount: o.reserve,
                };
                enter(cx, &id, first)
            }
            ENTER => {
                let e = Enter::from_bytes(body)?;
                let entry = Entry {
                    to: e.to,
                    amount: e.amount,
                };
                enter(cx, &e.zone, entry)
            }
            CLAIM => {
                let c = Claim::from_bytes(body)?;
                let mut z = Self::zone(cx.store(), &c.zone)?;
                let e = Exit::from_bytes(c.proof.verify(&c.cert.header.state_root)?)?;
                z.set()?.verify_commit(&z.genesis.hash(), &c.cert.commit)?;
                let closed = z.phase(epoch) == Phase::Closed;
                if !closed {
                    z.closing = None;
                }
                z.reserve = less(z.reserve, e.amount.micro())?;
                let p = Pending {
                    exit: e,
                    height: c.cert.header.height,
                    ready_epoch: if closed {
                        epoch
                    } else {
                        more(epoch, EXIT_EPOCHS)?
                    },
                    done: false,
                };
                save(cx, &c.zone, z)?;
                cx.store_mut()
                    .write(keys::claim(&c.zone, c.n), &Record::Pending(p))
            }
            COLLECT | CANCEL => {
                let c = ClaimId::from_bytes(body)?;
                let mut p = Self::pending(cx.store(), &c.zone, c.n)?.ok_or(Error::UnknownRecord)?;
                let key = keys::claim(&c.zone, c.n);
                if kind == CANCEL {
                    // Back to the reserve, for those who can prove
                    // something from the good part of the history. The
                    // real exit of this number may be claimed again.
                    let mut z = Self::zone(cx.store(), &c.zone)?;
                    z.reserve = more(z.reserve, p.held())?;
                    cx.store_mut().delete(&key);
                    return save(cx, &c.zone, z);
                }
                let to = Self::target(&cx.view(), &p)?;
                p.done = true;
                cx.store_mut().write(key, &Record::Pending(p))?;
                if let Some(zone) = to {
                    let e = Entry {
                        to: p.exit.to,
                        amount: net(&p.exit)?,
                    };
                    enter(cx, &zone, e)?;
                }
                Ok(())
            }
            HEADER => {
                let h = ShowHeader::from_bytes(body)?;
                let mut z = Self::zone(cx.store(), &h.zone)?;
                z.set()?.verify_commit(&z.genesis.hash(), &h.cert.commit)?;
                let last = Some((h.cert.header.height, h.cert.header.state_root));
                z.closing = match z.closing {
                    None => Some(Closing {
                        epoch: more(epoch, CLOSE_EPOCHS)?,
                        limit: None,
                        last,
                    }),
                    // It moves after all.
                    Some(c) if c.limit.is_none() => None,
                    // The first good header after the time was up: others
                    // get time to show a newer one.
                    Some(c) if epoch >= c.epoch => Some(Closing {
                        epoch: more(epoch, CLOSE_EPOCHS)?,
                        last,
                        ..c
                    }),
                    Some(c) => Some(Closing { last, ..c }),
                };
                save(cx, &h.zone, z)
            }
            CONFLICT => {
                let c = Conflict::from_bytes(body)?;
                let mut z = Self::zone(cx.store(), &c.zone)?;
                let (set, g) = (z.set()?, z.genesis.hash());
                set.verify_commit(&g, &c.a.commit)?;
                set.verify_commit(&g, &c.b.commit)?;
                let at = c.a.header.height;
                z.closing = Some(Closing {
                    epoch: more(epoch, CLOSE_EPOCHS)?,
                    limit: Some(at),
                    last: z.closing.and_then(|k| k.last).filter(|l| l.0 < at),
                });
                save(cx, &c.zone, z)
            }
            DOUBLE_VOTE => {
                let d = DoubleVote::from_bytes(body)?;
                let z = Self::zone(cx.store(), &d.zone)?;
                let set = z.set()?;
                let m = set.get(&d.a.validator).ok_or(Error::UnknownValidator)?;
                cx.slash(z.genesis.hash(), &m.keys, &d.a, &d.b)
            }
            CLAIM_NOTE => {
                let c = ClaimNote::from_bytes(body)?;
                if !cx.signed_by(&c.proof.note.owner) {
                    return Err(Error::NotOwner);
                }
                let mut z = Self::zone(cx.store(), &c.zone)?;
                z.reserve = less(z.reserve, c.proof.note.value.micro())?;
                cx.store_mut()
                    .write(keys::note(&c.zone, &c.proof.note.id), &Record::Note)?;
                save(cx, &c.zone, z)
            }
            _ => refuse("unknown kind"),
        }
    }

    fn held(&self, s: &Store) -> Result<u128> {
        let mut sum = 0u128;
        for (_, bytes) in s.iter() {
            sum += u128::from(match Record::from_bytes(bytes)? {
                Record::Zone(z) => z.reserve,
                Record::Pending(p) => p.held(),
                _ => 0,
            });
        }
        Ok(sum)
    }
}
