//! A wallet recovered by its backup key keeps its rights in contracts.
mod common;
use bhram_core::params::*;
use bhram_core::*;
use bhram_programs::*;
use bhram_vm::Value;
use common::*;
use std::sync::Arc;

const DAY: u64 = 24 * 3600 * 1000;

#[test]
fn a_recovered_wallet_keeps_its_contracts_and_assets() {
    let mut w = World::new(DAY);
    let seed = [61; 32];
    let old = Arc::new(KeyPair::from_seed(&seed, KeyRole::Wallet).unwrap());
    let backup = BackupKeyPair::from_seed(&seed, KeyRole::Wallet).unwrap();
    let (new, ben) = (key(3, 0), key(3, 1));
    w.c.fund(&old, 1);
    w.c.fund(&new, 1);
    w.c.fund(&ben, 1);
    let p = w.publish(&old, &example("loyalty"));
    let id = w.start(&[&old], M, create(&p, vec![], &[], vec![k(&old)]));
    let points = asset_id(&id, 0);
    // The contract knows only the old address, before and after.
    let issue = |to: &KeyPair| {
        let args = vec![Value::Amount(100), k(to)];
        plan(0, vec![call(&p, id, "issue", &[&old], args)])
    };
    w.run(&[&old], issue(&old));
    w.refused(&[&new], issue(&ben), "NotOwner");

    let note = w.c.ledger.notes_of(&old.commit())[0].clone();
    let mut tx = Tx::recover(
        w.c.net(),
        old.public().normal_hash(),
        &backup,
        new.commit(),
        vec![TxIn {
            note: note.id,
            unlock: Unlock::Key,
        }],
        amt(note.value.micro() - MIN_FEE_MICRO),
        amt(MIN_FEE_MICRO),
        w.c.ledger.time_ms() + MAX_TX_LIFE_MS,
    )
    .unwrap();
    tx.sign(&new).unwrap();
    w.go(tx);
    // Still waiting: the old key works, the new one does not.
    w.wait(DAY);
    w.refused(&[&new], issue(&ben), "NotOwner");
    let until = w.c.ledger.time_ms() + RECOVERY_WAIT_MS;
    while w.c.ledger.time_ms() < until {
        w.wait(DAY);
    }

    // Now the other way round. A thief with the old key cannot spend the
    // old notes, and with money of their own cannot use the old rights.
    let mut stolen = issue(&ben);
    stolen.fee = Some(100_000);
    w.refused(&[&old], stolen.clone(), "NotSigned");
    w.refused(&[&ben, &old], stolen, "NotOwner");
    // A payment to the old address is the new owner's: it lands in the
    // purse and a guarantee counts it.
    let mut own = issue(&old);
    own.fee = Some(100_000);
    own.guarantees = Some(vec![guarantee(
        &new,
        vec![limit(NATIVE, 100_000)],
        vec![limit(points, 100)],
    )]);
    w.run(&[&new], own);
    assert_eq!((w.units(&old, points), w.units(&new, points)), (100, 100));

    // The old address's asset notes, with the limits that protect them.
    let mut send = plan(
        0,
        vec![Step::Send {
            asset: points,
            units: 150,
            to: ben.commit(),
        }],
    );
    send.notes = vec![w.note(&old, points), w.note(&new, points)];
    send.fee = Some(100_000);
    let fee = limit(NATIVE, 100_000);
    let mut said = |who: &KeyPair, n| {
        let mut l = vec![fee, limit(points, n)];
        l.sort_by_key(|l| l.asset);
        send.guarantees = Some(vec![guarantee(who, l, vec![])]);
        send.clone()
    };
    w.refused(&[&new], said(&new, 149), "more than the 149");
    w.refused(&[&ben, &old], said(&old, 150), "NotOwner");
    // Old and new name are one person: two promises for it are one too many.
    let mut both = said(&new, 150);
    let again = guarantee(&old, vec![], vec![]);
    both.guarantees.as_mut().unwrap().push(again);
    w.refused(&[&new], both, "two guarantees");
    w.run(&[&new], said(&new, 150));
    assert_eq!((w.units(&ben, points), w.units(&new, points)), (150, 50));
}
