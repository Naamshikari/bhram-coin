//! What happens when the two verifiers disagree, in the real ledger. No
//! proof is known on which they do, so here the second one lies. Needs
//! `--release --features ledger,bhram-ledger/testnet`.
#[path = "../../../bhram-ledger/tests/common/mod.rs"]
mod common;
use super::*;
use crate::body::MIN_POOL_FEE_MICRO;
use crate::second::{lie, Accepted};
use crate::{shield, PoolWallet, SpendingKey, Terms};
use bhram_core::{Mnemonic, ModuleProof, TxIn, TxOut, Unlock};
use bhram_ledger::module::ModuleVersion;
use bhram_ledger::params::*;
use bhram_ledger::{Ledger, Parent};
use common::*;
use std::sync::Arc;

#[test]
fn a_disagreement_stops_the_pool_and_nothing_else() {
    let mut c = Chain::new(4, 3 * HEARTBEAT_MS);
    c.genesis.modules = vec![ModuleVersion::of(&PrivatePool)];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![Arc::new(PrivatePool)]).unwrap();
    let person =
        |n: u8| SpendingKey::from_mnemonic(&Mnemonic::from_entropy(&[n; 32]).unwrap(), "", 0);
    let (alice, bob, carol, public) = (person(1), person(2), key(3, 9), key(3, 0));
    c.fund(&public, 1);
    let terms = |c: &Chain| Terms::at(c.net(), amt(MIN_POOL_FEE_MICRO), c.ledger.time_ms());
    let deposit = |c: &Chain, value: u64, random: u8| {
        let note = c.ledger.notes_of(&public.commit())[0].clone();
        let change = TxOut {
            value: amt(note.value.micro() - value - MIN_POOL_FEE_MICRO),
            owner: public.commit(),
            lock: None,
        };
        let input = TxIn {
            note: note.id,
            unlock: Unlock::Key,
        };
        let (inputs, to) = (vec![input], alice.address());
        let mut tx = shield(
            &alice,
            &terms(c),
            inputs,
            vec![change],
            &to,
            amt(value),
            &[random; 32],
        )
        .unwrap();
        tx.sign(&public).unwrap();
        tx
    };
    let pool = |c: &Chain| c.ledger.module(ModuleId::PrivatePool).unwrap().0;
    let stop =
        |c: &Chain| state::stopped(c.ledger.module_store(ModuleId::PrivatePool).unwrap()).unwrap();

    let first = deposit(&c, 60_000_000, 1);
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&first));
    let mut wallet = PoolWallet::for_new_keys(alice.viewing_key().clone());
    wallet.apply(&crate::body::parse(&first).unwrap().0);
    c.block(HEARTBEAT_MS, &[]);
    let record =
        |c: &Chain| state::meta(c.ledger.module_store(ModuleId::PrivatePool).unwrap()).unwrap();
    assert!(wallet.settle(&record(&c)));
    let notes: Vec<_> = wallet
        .choose(amt(1_010_000), &Default::default())
        .unwrap()
        .iter()
        .map(|n| n.nullifier)
        .collect();
    let pay = wallet
        .transfer(
            &alice,
            &terms(&c),
            &bob.address(),
            amt(1_000_000),
            &notes,
            &[2; 32],
        )
        .unwrap();

    // While they agree there is nothing to show, and nobody can stop the
    // pool with a good proof or with a bad one.
    assert_eq!(c.ledger.check_tx(&pay), Ok(()));
    assert_eq!(Dispute::about(&pay), None);
    let mut broken = pay.clone();
    let ModuleProof::Raw(bytes) = &mut broken.proof else {
        panic!("no proof")
    };
    bytes[100_000] ^= 1;
    assert_eq!(Dispute::about(&broken), None);
    // False at every height, so a node may hold it against its sender.
    assert!(matches!(c.why(&broken), Error::Proof(_)));

    // One of them errs, in either direction: the payment is refused with
    // the alarm, and anyone can show the proof to everybody.
    let (alarm, good, bad) = lie::during(|| {
        let alarm = [c.why(&pay), c.why(&broken)];
        (alarm, Dispute::about(&pay), Dispute::about(&broken))
    });
    assert!(alarm.iter().all(is_disagreement), "{alarm:?}");
    let (good, bad) = (good.unwrap(), bad.unwrap());
    for (d, which) in [(&good, Accepted::First), (&bad, Accepted::Second)] {
        let same = "both verifiers give the same answer about this proof";
        assert_eq!(c.why(d), Error::Module(same.into()));
        lie::during(|| {
            assert_eq!(c.ledger.check_tx(d), Ok(()));
            assert_eq!(Dispute::parse(d).unwrap().settle(d), Ok(which));
        });
    }
    // It carries nothing else, and must have its proof.
    let mut paid = good.clone();
    paid.fee = amt(MIN_POOL_FEE_MICRO);
    paid.valid_until_ms = pay.valid_until_ms;
    let mut empty = good.clone();
    empty.proof = ModuleProof::None;
    lie::during(|| {
        assert_eq!(
            c.why(&paid),
            Error::Module("a dispute carries only its proof".into())
        );
        assert!(c.ledger.check_tx(&empty).is_err());
    });

    // In a block it stops the pool, for the payments after it in the same
    // block too. Public payments go on.
    let plain = c.pay(&public, &carol, 1_000_000);
    let txs = [good.clone(), plain, pay.clone()];
    let (block, refused) = lie::during(|| c.build(MIN_BLOCK_MS, &txs));
    let stopped = Error::from(PoolError::Stopped);
    assert_eq!(refused, [(pay.hash(), stopped.clone())]);
    let height = c.ledger.height() + 1;
    let mut with_pay = block.clone().unwrap();
    with_pay.txs.push(pay.clone());
    let parent = c.sigs();
    lie::during(|| {
        assert!(c
            .ledger
            .apply_block(&with_pay, Parent::Signed(parent.as_ref()))
            .is_err());
        c.block(MIN_BLOCK_MS, &txs[..2]);
    });
    let record = stop(&c).unwrap();
    assert_eq!(
        (record.height, record.dispute, record.accepted),
        (height, good.hash(), Accepted::First)
    );
    assert_eq!(c.balance(&carol), 1_000_000);

    // Every node has the same record, so even one whose verifiers agree
    // refuses from here on, in both directions and before any proof work.
    let shield_more = deposit(&c, 1_000_000, 3);
    for tx in [&pay, &shield_more, &good, &bad] {
        assert_eq!(c.why(tx), stopped);
    }
    // Epochs close and the supply audit holds; no private money is lost.
    let epoch = c.ledger.epoch();
    c.until_epoch(epoch + 2);
    let plain = c.pay(&public, &carol, 2_000_000);
    c.block(MIN_BLOCK_MS, &[plain]);
    assert_eq!((c.balance(&carol), pool(&c)), (3_000_000, 60_000_000));
    c.ledger.audit().unwrap();
}

/// Stands for another module that pays someone privately.
struct Payer;
impl Module for Payer {
    fn id(&self) -> ModuleId {
        ModuleId::Offline
    }
    fn version(&self) -> u16 {
        1
    }
    fn kinds(&self) -> &[u8] {
        &[40]
    }
    fn quote(&self, _: &View<'_>, _: &Tx, _: u8, body: &[u8]) -> Result<Quote> {
        let value = u64::from_le_bytes(body[..8].try_into().unwrap());
        Ok(Quote {
            deposit: amt(value),
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, _: &Tx, _: u8, body: &[u8]) -> Result<()> {
        let value = u64::from_le_bytes(body[..8].try_into().unwrap());
        cx.send_to(ModuleId::PrivatePool, amt(value), &body[8..])
    }
    fn held(&self, _: &Store) -> Result<u128> {
        Ok(0)
    }
}

/// Money from another module becomes a private note, in both counts of the
/// pool, and its number is on record for the nodes' list.
#[test]
fn another_module_pays_into_a_private_note() {
    let mut c = Chain::new(4, 3 * HEARTBEAT_MS);
    let modules: Vec<Arc<dyn Module>> = vec![Arc::new(PrivatePool), Arc::new(Payer)];
    c.genesis.modules = modules
        .iter()
        .map(|m| ModuleVersion::of(m.as_ref()))
        .collect();
    c.ledger = Ledger::genesis_with(&c.genesis, modules).unwrap();
    let public = key(3, 0);
    c.fund(&public, 1);
    let words = Mnemonic::from_entropy(&[1; 32]).unwrap();
    let alice = SpendingKey::from_mnemonic(&words, "", 0);
    let pay = |c: &Chain, value: u64, data: &[u8]| {
        let note = c.ledger.notes_of(&public.commit())[0].clone();
        let change = TxOut {
            value: amt(note.value.micro() - value - 10_000),
            owner: public.commit(),
            lock: None,
        };
        let body = [&value.to_le_bytes(), data].concat();
        let payload = bhram_core::Payload::Module { kind: 40, body };
        let input = TxIn {
            note: note.id,
            unlock: Unlock::Key,
        };
        let end = c.ledger.time_ms() + 60_000;
        let mut tx = Tx::new(
            c.net(),
            payload,
            vec![input],
            vec![change],
            amt(10_000),
            end,
        );
        tx.sign(&public).unwrap();
        tx
    };
    let owner = &alice.address().to_bytes()[..32];
    let good = [owner, &[7; 24]].concat();
    for bad in [&good[..55], &[good.as_slice(), &[0]].concat(), &[]] {
        assert!(c.ledger.check_tx(&pay(&c, 5_000_000, bad)).is_err());
    }
    let tx = pay(&c, 5_000_000, &good);
    c.block(MIN_BLOCK_MS, &[tx]);
    let (bucket, store) = c.ledger.module(ModuleId::PrivatePool).unwrap();
    let meta = state::meta(store).unwrap();
    assert_eq!(
        (bucket, meta.balance, meta.payments),
        (5_000_000, 5_000_000, 1)
    );
    let mut w = PoolWallet::for_new_keys(alice.viewing_key().clone());
    w.apply_compact(&state::public_deposit(store, 0).unwrap());
    assert!(w.settle(&meta));
    assert_eq!(w.balance().unwrap(), amt(5_000_000));
    c.ledger.audit().unwrap();
}
