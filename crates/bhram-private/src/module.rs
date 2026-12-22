//! The pool as a ledger module. The ledger keeps the pool's money in a
//! bucket of its own and checks every move against it; this side keeps
//! the same balance from its own records, and the two are compared at
//! every epoch. Either count alone stops an overdraft.

use crate::body::KINDS;
use crate::error::PoolError;
use crate::state;
use bhram_core::{Amount, Hash32, Tx};
use bhram_ledger::module::{Cx, Module, ModuleId, Quote, Store, View};
use bhram_ledger::{Error, Result};

// `proof::verify` turns a panic of the proof library into a refusal. That
// needs unwinding; without it a hostile proof could stop a node.
#[cfg(not(panic = "unwind"))]
compile_error!("a node with the private pool must be built with panic = \"unwind\"");

/// What one proof costs against the block's budget: milliseconds on one
/// core of an ordinary computer, measured and rounded up.
pub const VERIFY_UNITS: u32 = 20;

#[derive(Debug, Clone, Copy, Default)]
pub struct PrivatePool;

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
        1
    }
    fn kinds(&self) -> &[u8] {
        &KINDS
    }
    fn takes_proof(&self, kind: u8) -> bool {
        KINDS.contains(&kind)
    }
    fn quote(&self, view: &View<'_>, tx: &Tx, _kind: u8, _body: &[u8]) -> Result<Quote> {
        let moves = state::check(view.store(), tx)?.moves();
        Ok(Quote {
            verify_units: VERIFY_UNITS,
            deposit: moves.into_pool,
            release: moves.out_of_pool,
            import: Amount::ZERO,
            export: Amount::ZERO,
            evidence: false,
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, _kind: u8, _body: &[u8]) -> Result<()> {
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
