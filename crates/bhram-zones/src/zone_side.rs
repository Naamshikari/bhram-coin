//! Inside a zone: coins appear when a quorum of witnesses states that
//! they were locked on the main network, and disappear on leaving.
use crate::*;
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, Decode, Hash32, Tx};
use bhram_ledger::module::*;
use bhram_ledger::{Error, Result};

pub struct ZoneSide;

/// Key of exit number `n` in the zone's table, for `prove_module`.
pub fn exit_key(n: u64) -> Hash32 {
    Hash32(tagged_hash("zone-exit", &[&n.to_le_bytes()]))
}
fn counter(name: &str) -> Hash32 {
    Hash32(tagged_hash("zone-counter", &[name.as_bytes()]))
}
fn count(s: &Store, name: &str) -> Result<u64> {
    Ok(s.read(&counter(name))?.unwrap_or(0))
}
impl ZoneSide {
    /// Entries already in the zone; the next import starts here.
    pub fn imported(s: &Store) -> Result<u64> {
        count(s, "in")
    }
    pub fn exits(s: &Store) -> Result<u64> {
        count(s, "out")
    }
}
fn refuse<T>(why: &str) -> Result<T> {
    Err(Error::Module(why.into()))
}

impl Module for ZoneSide {
    fn id(&self) -> ModuleId {
        ModuleId::Zones
    }
    fn version(&self) -> u16 {
        2
    }
    fn kinds(&self) -> &[u8] {
        &[IMPORT, LEAVE]
    }

    fn exits(&self) -> &[u8] {
        &[LEAVE]
    }

    fn quote(&self, v: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<Quote> {
        if v.origin().is_none() {
            return refuse("this chain is not a zone");
        }
        if kind == LEAVE {
            let e = Exit::from_bytes(body)?;
            check_exit(&e)?;
            if e.zone == v.origin().map(|o| o.zone) {
                return refuse("that is this zone");
            }
            return Ok(Quote {
                deposit: e.amount,
                export: e.amount,
                ..Quote::default()
            });
        }
        let i = Import::from_bytes(body)?;
        if i.first != Self::imported(v.store())? {
            return refuse("not the next entries");
        }
        if !tx.inputs.is_empty() || !tx.outputs.is_empty() {
            return refuse("an import carries nothing else");
        }
        let set = v.validators();
        let mut weight = 0u64;
        for s in tx.signer_commits() {
            let m = set.get(&s).ok_or(Error::UnknownValidator)?;
            weight = weight.checked_add(m.weight).ok_or(Error::Overflow)?;
        }
        if weight < set.quorum() {
            return refuse("less than a quorum of witnesses");
        }
        // The first one pays the fee for all.
        match i.entries.first() {
            Some(e) if e.amount > tx.fee => {}
            _ => return refuse("nothing to import"),
        }
        Ok(Quote {
            import: Amount::sum(i.entries.iter().map(|e| e.amount))?,
            release: tx.fee,
            ..Quote::default()
        })
    }

    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
        if kind == LEAVE {
            let n = Self::exits(cx.store())?;
            let e = Exit::from_bytes(body)?;
            cx.store_mut().write(exit_key(n), &e)?;
            let next = n.checked_add(1).ok_or(Error::Overflow)?;
            return cx.store_mut().write(counter("out"), &next);
        }
        // The quote has counted their weight.
        if !tx.signer_commits().iter().all(|s| cx.signed(s)) {
            return Err(Error::NotOwner);
        }
        let i = Import::from_bytes(body)?;
        let mut fee = tx.fee.micro();
        for e in &i.entries {
            let left = e.amount.micro().checked_sub(fee).ok_or(Error::Overflow)?;
            fee = 0;
            cx.pay(e.to, Amount::from_micro(left)?)?;
        }
        let next = i
            .first
            .checked_add(i.entries.len() as u64)
            .ok_or(Error::Overflow)?;
        cx.store_mut().write(counter("in"), &next)
    }

    /// Coins only pass through.
    fn held(&self, _: &Store) -> Result<u128> {
        Ok(0)
    }
}

/// Both fees on the main network fit, and the receiver gets something.
pub(crate) fn check_exit(e: &Exit) -> Result<()> {
    let twice = e.fee.micro().checked_mul(2).ok_or(Error::Overflow)?;
    if e.fee.micro() < bhram_core::params::MIN_FEE_MICRO
        || e.amount.micro() < MIN_CROSSING
        || e.amount.micro() <= twice
        || e.to.is_zero()
    {
        return refuse("amount, fee or receiver of the exit");
    }
    Ok(())
}
