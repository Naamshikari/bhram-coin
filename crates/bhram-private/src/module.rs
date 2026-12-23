//! The pool as a ledger module. The ledger keeps the pool's money in a
//! bucket of its own and checks every move against it; this side keeps
//! the same balance from its own records, and the two are compared at
//! every epoch. Either count alone stops an overdraft.

use crate::body::{SHIELD, TRANSFER, UNSHIELD};
use crate::error::{PoolError, DISAGREEMENT};
use crate::second::{Dispute, DISPUTE};
use crate::state;
use crate::trap::Trap;
use bhram_core::{Decode, GenesisHash, Hash32, OwnerCommit, Tx};
use bhram_ledger::module::{Cx, Module, ModuleId, Quote, Store, View};
use bhram_ledger::{Error, Result};

// `second::verify` turns a panic of either verifier into a refusal. That
// needs unwinding; without it a hostile proof could stop a node.
#[cfg(not(panic = "unwind"))]
compile_error!("a node with the private pool must be built with panic = \"unwind\"");

/// What one proof costs against the block's budget: milliseconds on one
/// core of an ordinary computer, measured and rounded up.
pub const VERIFY_UNITS: u32 = 20;

#[derive(Debug, Clone, Copy, Default)]
pub struct PrivatePool;

/// Did the ledger refuse this payment because the verifiers disagree? A
/// node then reports it loudly and sends [`Dispute::about`] the payment.
pub fn is_disagreement(e: &Error) -> bool {
    matches!(e, Error::Module(why) if why == DISAGREEMENT)
}

impl state::Store for Store {
    fn get(&self, key: &Hash32) -> Option<&[u8]> {
        self.get(key)
    }
    fn put(&mut self, key: Hash32, value: Vec<u8>) -> core::result::Result<(), PoolError> {
        self.put(key, value).map_err(|_| PoolError::State)
    }
    fn delete(&mut self, key: &Hash32) {
        self.delete(key);
    }
}

impl From<PoolError> for Error {
    fn from(e: PoolError) -> Self {
        match e {
            PoolError::Encoding(e) => Error::Core(e),
            other => Error::Module(other.to_string()),
        }
    }
}

impl Module for PrivatePool {
    fn id(&self) -> ModuleId {
        ModuleId::PrivatePool
    }
    fn version(&self) -> u16 {
        state::VERSION
    }
    fn kinds(&self) -> &[u8] {
        &[SHIELD, TRANSFER, UNSHIELD, DISPUTE]
    }
    fn takes_proof(&self, kind: u8) -> bool {
        self.kinds().contains(&kind)
    }
    fn exits(&self) -> &[u8] {
        &[UNSHIELD]
    }
    fn trap_units(&self) -> Option<u32> {
        Some(VERIFY_UNITS)
    }
    fn trap(&self, net: &GenesisHash, claimant: &OwnerCommit, proof: &[u8]) -> Result<()> {
        let trap = Trap::from_bytes(proof)?;
        Ok(trap.open(net, claimant)?)
    }
    fn quote(&self, view: &View<'_>, tx: &Tx, kind: u8, _body: &[u8]) -> Result<Quote> {
        if kind == DISPUTE {
            state::running(view.store())?;
            Dispute::parse(tx)?;
            return Ok(Quote {
                verify_units: VERIFY_UNITS,
                evidence: true,
                ..Quote::default()
            });
        }
        let moves = state::check(view.store(), tx)?.moves();
        Ok(Quote {
            verify_units: VERIFY_UNITS,
            deposit: moves.into_pool,
            release: moves.out_of_pool,
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, _body: &[u8]) -> Result<()> {
        if kind == DISPUTE {
            state::running(cx.store())?;
            let accepted = Dispute::parse(tx)?.settle(tx)?;
            let (height, tx) = (cx.height(), tx.hash());
            state::stop(cx.store_mut(), height, tx, accepted)?;
            // The ledger knows it too: that opens the short way to a repair.
            cx.stop();
            return Ok(());
        }
        let proven = state::check(cx.store(), tx)?.verify()?;
        state::apply(cx.store_mut(), &proven)?;
        Ok(())
    }
    fn on_block(&self, cx: &mut Cx<'_>) -> Result<()> {
        state::on_block(cx.store_mut())?;
        Ok(())
    }
    fn held(&self, store: &Store) -> Result<u128> {
        Ok(state::meta(store)?.balance.into())
    }
}

#[cfg(all(test, not(debug_assertions)))]
mod tests;
