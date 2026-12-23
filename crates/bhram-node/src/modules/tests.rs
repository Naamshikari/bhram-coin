//! What the ledger itself pays into the pool is in no transaction. A
//! wallet that reads this node's list must still get all of it.
use super::*;
use crate::app::record;
use bhram_core::{Amount, Tx};
use bhram_ledger::module::{Cx, Quote, Store as Table, View};
use bhram_private::{PoolWallet, SpendingKey};
#[path = "../../../bhram-ledger/tests/common/mod.rs"]
mod chain;
use chain::{amt, key, Chain};

/// Passes every deposit on into the pool: half at once, half in the next
/// block.
struct Payer;
const KIND: u8 = 64;
const LATER: Hash32 = Hash32([1; 32]);
impl Payer {
    fn pay(cx: &mut Cx<'_>, amount: u64, blinding: u8) -> bhram_ledger::Result<()> {
        let to = wallet().address().owner();
        let data = [&to[..], &[blinding; 24]].concat();
        cx.send_to(ModuleId::PrivatePool, amt(amount), &data)
    }
}
fn wallet() -> SpendingKey {
    let words = bhram_core::Mnemonic::from_entropy(&[5; 32]).unwrap();
    SpendingKey::from_mnemonic(&words, "", 0)
}
impl Module for Payer {
    fn id(&self) -> ModuleId {
        ModuleId::Island
    }
    fn version(&self) -> u16 {
        1
    }
    fn kinds(&self) -> &[u8] {
        &[KIND]
    }
    fn quote(&self, _: &View<'_>, _: &Tx, _: u8, b: &[u8]) -> bhram_ledger::Result<Quote> {
        Ok(Quote {
            deposit: Amount::from_bytes(b)?,
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, _: &Tx, _: u8, b: &[u8]) -> bhram_ledger::Result<()> {
        let half = Amount::from_bytes(b)?.micro() / 2;
        cx.store_mut().write(LATER, &half)?;
        Self::pay(cx, half, 1)
    }
    fn on_block(&self, cx: &mut Cx<'_>) -> bhram_ledger::Result<()> {
        if let Some(half) = cx.store().read::<u64>(&LATER)? {
            cx.store_mut().delete(&LATER);
            Self::pay(cx, half, 2)?;
        }
        Ok(())
    }
    fn held(&self, s: &Table) -> bhram_ledger::Result<u128> {
        Ok(s.read::<u64>(&LATER)?.unwrap_or(0).into())
    }
}

#[test]
fn wallets_find_what_the_ledger_pays_into_the_pool() {
    let mods = || -> Vec<Arc<dyn Module>> { vec![Arc::new(PrivatePool), Arc::new(Payer)] };
    let mut c = Chain::new(4, 3_600_000);
    c.genesis.modules = mods().iter().map(|m| ModuleVersion::of(m.as_ref())).collect();
    c.ledger = Ledger::genesis_with(&c.genesis, mods()).unwrap();
    let from = key(3, 0);
    let dir = tempfile::tempdir().unwrap();
    let options = bhram_store::Options {
        reserve_bytes: 0,
        ..Default::default()
    };
    let store = Store::open(dir.path(), "test", c.net().0, options).unwrap();
    // As the node does with every final block.
    let block = |c: &mut Chain, txs: &[Tx]| {
        let before = c.ledger.clone();
        let receipt = c.block(bhram_core::params::HEARTBEAT_MS, txs);
        let (b, commit) = c.blocks.last().unwrap();
        let mut f = record(b, Some(commit), &receipt, &before, &c.ledger);
        f.index = index(&store, b, &c.ledger).unwrap();
        store.append(&f).unwrap();
    };
    let draw = c.faucet(&from, chain::bhram(100));
    block(&mut c, &[draw]);

    let note = c.ledger.notes_of(&from.commit())[0].clone();
    let (put, fee) = (50_000_000, bhram_core::params::MIN_FEE_MICRO);
    let body = amt(put).to_bytes();
    let back = vec![(from.commit(), note.value.micro() - put - fee)];
    let tx = c.signed(
        Payload::Module { kind: KIND, body },
        vec![note.id],
        back,
        fee,
        &[&from],
    );
    for txs in [vec![tx], vec![], vec![]] {
        block(&mut c, &txs);
    }

    assert_eq!(feed_count(&store).unwrap(), 2);
    let mut w = PoolWallet::new(wallet().viewing_key().clone());
    let list = store.index_after(FEED_PREFIX, None, 10).unwrap();
    let heights: Vec<u64> = list
        .iter()
        .map(|(_, v)| {
            let e = FeedEntry::read(v).unwrap();
            assert_eq!(e.tx, [0; 32]);
            w.apply_compact(&Compact::from_bytes(&e.raw).unwrap());
            e.height
        })
        .collect();
    assert_eq!(heights, [2, 3]);
    let pool = record_of(&c.ledger, ModuleId::PrivatePool, &meta_key()).unwrap();
    assert!(w.agrees(&Meta::from_bytes(&pool).unwrap()));
    assert_eq!(w.balance().unwrap(), amt(put));
}
