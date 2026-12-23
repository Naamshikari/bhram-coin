//! The pool inside the real ledger: real blocks, real fees, supply audit
//! after every block. Run with
//! `--release --features ledger,bhram-ledger/testnet`.
#![cfg(all(feature = "ledger", not(debug_assertions)))]
#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod common;
use bhram_core::{Mnemonic, Payload, Tx, TxIn, TxOut, Unlock};
use bhram_ledger::module::{ModuleId, ModuleVersion};
use bhram_ledger::params::*;
use bhram_ledger::{Error, Ledger, Parent};
use bhram_private::body::{self, MIN_POOL_FEE_MICRO};
use bhram_private::module::PrivatePool;
use bhram_private::{shield, state, PoolWallet, SpendingKey, Terms};
use common::*;
use std::sync::Arc;

fn pick(w: &PoolWallet, need: u64) -> Vec<[u8; 32]> {
    let notes = w.choose(amt(need), &Default::default()).unwrap();
    notes.iter().map(|n| n.nullifier).collect()
}
/// An empty block, a minute later: what came in can be spent.
fn settle(c: &mut Chain, wallets: &mut [PoolWallet]) {
    c.block(HEARTBEAT_MS, &[]);
    let meta = state::meta(c.ledger.module_store(ModuleId::PrivatePool).unwrap()).unwrap();
    assert!(wallets.iter_mut().all(|w| w.settle(&meta)));
    assert!(wallets
        .iter()
        .all(|w| w.ready().count() == w.notes().count()));
}
fn pool(c: &Chain) -> u64 {
    c.ledger.module(ModuleId::PrivatePool).unwrap().0
}

#[test]
fn shield_pay_unshield_in_blocks() {
    let mut c = Chain::new(4, 3 * HEARTBEAT_MS);
    c.genesis.modules = vec![ModuleVersion::of(&PrivatePool)];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![Arc::new(PrivatePool)]).unwrap();
    let person =
        |n: u8| SpendingKey::from_mnemonic(&Mnemonic::from_entropy(&[n; 32]).unwrap(), "", 0);
    let (alice, bob, carol) = (person(1), person(2), key(3, 9));
    let public = key(3, 0);
    c.fund(&public, 1);
    let terms = |c: &Chain| Terms::at(c.net(), amt(MIN_POOL_FEE_MICRO), c.ledger.time_ms());
    let mut wallets = [
        PoolWallet::for_new_keys(alice.viewing_key().clone()),
        PoolWallet::for_new_keys(bob.viewing_key().clone()),
    ];
    let follow = |tx: &Tx, wallets: &mut [PoolWallet; 2]| {
        let (b, _) = body::parse(tx).unwrap();
        wallets.iter_mut().for_each(|w| w.apply(&b));
    };

    // 60 of 100 BHRAM go in.
    let note = c.ledger.notes_of(&public.commit())[0].clone();
    let change = note.value.micro() - 60_000_000 - MIN_POOL_FEE_MICRO;
    let mut tx = shield(
        &alice,
        &terms(&c),
        vec![TxIn {
            note: note.id,
            unlock: Unlock::Key,
        }],
        vec![TxOut {
            value: amt(change),
            owner: public.commit(),
            lock: None,
        }],
        &alice.address(),
        amt(60_000_000),
        &[1; 32],
    )
    .unwrap();
    assert!(c.ledger.check_tx(&tx).is_err(), "unsigned");
    tx.sign(&public).unwrap();
    c.block(MIN_BLOCK_MS, &[tx.clone()]);
    follow(&tx, &mut wallets);
    assert_eq!((pool(&c), c.balance(&public)), (60_000_000, change));

    // Private payment: no public trace but the fee, which the pool pays.
    settle(&mut c, &mut wallets);
    let pay = wallets[0]
        .transfer(
            &alice,
            &terms(&c),
            &bob.address(),
            amt(25_000_000),
            &pick(&wallets[0], 25_010_000),
            &[2; 32],
        )
        .unwrap();
    let mut cheaper = pay.clone();
    cheaper.fee = amt(body::FEE_STEPS[1]);
    assert_eq!(
        c.why(&cheaper),
        Error::Proof("the private proof does not verify".into())
    );
    // A pool transaction must end, within 24 hours of block time: the
    // ledger's rule, before the module looks at it.
    let mut never = pay.clone();
    never.valid_until_ms = 0;
    assert_eq!(
        c.why(&never),
        Error::Core(bhram_core::CoreError::Rule(
            "a signed transaction must name its end"
        ))
    );
    never.valid_until_ms = c.ledger.time_ms() + 2 * bhram_core::params::MAX_TX_LIFE_MS;
    assert_eq!(
        c.why(&never),
        Error::Core(bhram_core::CoreError::Rule(
            "the end is more than 24 hours ahead"
        ))
    );
    let mut half = pay.clone();
    half.valid_until_ms -= 60_000;
    assert_eq!(
        c.why(&half),
        Error::Module("a private payment ends at a full hour".into())
    );
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&pay));
    follow(&pay, &mut wallets);
    assert_eq!(pool(&c), 60_000_000 - MIN_POOL_FEE_MICRO);
    assert_eq!(wallets[1].balance().unwrap(), amt(25_000_000));
    assert_eq!(
        c.why(&pay),
        Error::Module("a private note is spent already".into())
    );

    // Out again, after an epoch with its audits, to someone else.
    let epoch = c.ledger.epoch();
    c.until_epoch(epoch + 2);
    settle(&mut c, &mut wallets);
    let out = TxOut {
        value: amt(24_000_000),
        owner: carol.commit(),
        lock: None,
    };
    let take = wallets[1]
        .unshield(
            &bob,
            &terms(&c),
            vec![out],
            &pick(&wallets[1], 24_010_000),
            &[3; 32],
        )
        .unwrap();
    let mut stolen = take.clone();
    stolen.outputs[0].owner = public.commit();
    assert_eq!(
        c.why(&stolen),
        Error::Proof("the private proof does not verify".into())
    );
    // Pool and ordinary payments share a block.
    let plain = c.pay(&public, &carol, 1_000_000);
    c.block(MIN_BLOCK_MS, &[take.clone(), plain]);
    follow(&take, &mut wallets);
    assert_eq!(c.balance(&carol), 25_000_000);
    assert_eq!(pool(&c), 36_000_000 - 2 * MIN_POOL_FEE_MICRO);
    let held: u64 = wallets.iter().map(|w| w.balance().unwrap().micro()).sum();
    assert_eq!(pool(&c), held);

    // A block that spends one note twice is refused whole.
    settle(&mut c, &mut wallets);
    let root = c.ledger.state_root();
    let a = wallets[0]
        .transfer(
            &alice,
            &terms(&c),
            &bob.address(),
            amt(1),
            &pick(&wallets[0], 10_001),
            &[4; 32],
        )
        .unwrap();
    let b = wallets[0]
        .transfer(
            &alice,
            &terms(&c),
            &bob.address(),
            amt(2),
            &pick(&wallets[0], 10_002),
            &[5; 32],
        )
        .unwrap();
    let (block, refused) = c.build(MIN_BLOCK_MS, &[a, b.clone()]);
    assert_eq!(refused.len(), 1);
    let mut block = block.unwrap();
    block.txs.push(b);
    assert!(c
        .ledger
        .apply_block(&block, Parent::Signed(c.sigs().as_ref()))
        .is_err());
    assert_eq!(c.ledger.state_root(), root);
    assert!(matches!(pay.payload, Payload::Module { .. }));
}
