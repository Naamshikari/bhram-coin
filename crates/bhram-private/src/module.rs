//! The pool as a ledger module. The ledger keeps the pool's money in a
//! bucket of its own and checks every move against it; this side keeps
//! the same balance from its own records, and the two are compared at
//! every epoch. Either count alone stops an overdraft.

use crate::body::{self, Forward, FORWARD, SHIELD, TRANSFER, UNSHIELD};
use crate::error::{PoolError, DISAGREEMENT};
use crate::second::{Dispute, DISPUTE};
use crate::state;
use crate::trap::Trap;
use bhram_core::{Amount, CoreError, Decode, GenesisHash, Hash32, OwnerCommit, Tx};
use bhram_ledger::module::{Cx, Module, ModuleId, Quote, Store, View, MAX_VERIFY_UNITS};
use bhram_ledger::{Error, Result};

// `second::verify` turns a panic of either verifier into a refusal. That
// needs unwinding; without it a hostile proof could stop a node.
#[cfg(not(panic = "unwind"))]
compile_error!("a node with the private pool must be built with panic = \"unwind\"");

/// What one proof costs against the block's budget: milliseconds on one
/// core of an ordinary computer, measured and rounded up.
pub const VERIFY_UNITS: u32 = 20;
/// The same for the proof a [`FORWARD`] carries for the module it pays. A
/// module that takes money from the pool may not need more.
pub const FORWARD_UNITS: u32 = 20;
const _: () = assert!(MAX_VERIFY_UNITS as u64 / VERIFY_UNITS as u64 == state::PAYMENTS_PER_BLOCK);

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
            // It depends on nothing but the transaction.
            PoolError::BadProof => Error::Proof(e.to_string()),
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
    /// Without [`crate::pay::PAY`] until all of docs/SLIPS.md 3b is there.
    fn kinds(&self) -> &[u8] {
        &[SHIELD, TRANSFER, UNSHIELD, DISPUTE, FORWARD]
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
    /// Payments inside the pool and out of it rest on the proof alone, and
    /// that on hashes. [`FORWARD`] stops: what it pays for may rest on
    /// signatures.
    fn survives_lock(&self, kind: u8) -> bool {
        matches!(kind, TRANSFER | UNSHIELD | DISPUTE)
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
        let (more, release) = match kind {
            // The amount leaves by `send_to`.
            FORWARD => (FORWARD_UNITS, tx.total_out()?),
            _ => (0, moves.out_of_pool),
        };
        Ok(Quote {
            verify_units: VERIFY_UNITS + more,
            deposit: moves.into_pool,
            release,
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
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
        if kind == FORWARD {
            let f = Forward::from_bytes(body)?;
            let to = ModuleId::from_u8(f.to).ok_or(CoreError::Invalid("module"))?;
            let (_, theirs) = body::proofs(tx)?;
            cx.send_to(to, f.amount, &[&f.data, theirs].concat())?;
        }
        Ok(())
    }
    /// Another module pays into the pool: `data` is the owner part of an
    /// address and the blinding, see [`state::deposit_public`].
    fn receive(&self, cx: &mut Cx<'_>, _: ModuleId, amount: Amount, data: &[u8]) -> Result<()> {
        let bad = || CoreError::Invalid("payment into the pool");
        let (owner, blinding) = data.split_first_chunk::<32>().ok_or_else(bad)?;
        let blinding = blinding.try_into().map_err(|_| bad())?;
        state::deposit_public(cx.store_mut(), owner, amount, blinding)?;
        Ok(())
    }
    fn on_block(&self, cx: &mut Cx<'_>) -> Result<()> {
        let (height, time_ms) = (cx.height(), cx.time_ms());
        state::on_block(cx.store_mut(), height, time_ms)?;
        Ok(())
    }
    fn held(&self, store: &Store) -> Result<u128> {
        Ok(state::meta(store)?.balance.into())
    }
}

#[cfg(all(test, not(debug_assertions)))]
mod tests;
