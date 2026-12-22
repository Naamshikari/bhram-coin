//! The whole pool, from 24 words to the turnstile.
#![cfg(not(debug_assertions))] // Real proofs: run with --release.
use bhram_core::{
    Amount, Decode, Encode, GenesisHash, KeyPair, KeyRole, Lock, Mnemonic, NoteId, Payload, Tx,
    TxIn, TxOut, Unlock,
};
use bhram_private::body::{self, Body};
use bhram_private::sealed::{Scanner, Sealed};
use bhram_private::state::{self, MemoryStore};
use bhram_private::{
    shield, PoolAddress, PoolError, PoolWallet, SpendingKey, Terms, ViewingKey, SHIELD, TRANSFER,
    UNSHIELD,
};
use std::sync::OnceLock;

const CHAIN: GenesisHash = GenesisHash([5; 32]);
fn amount(v: u64) -> Amount {
    Amount::from_micro(v).unwrap()
}
fn terms() -> Terms {
    Terms {
        network: CHAIN,
        fee: amount(10_000),
        valid_until: 500,
    }
}
fn person(n: u8) -> (SpendingKey, KeyPair) {
    let words = Mnemonic::from_entropy(&[n; 32]).unwrap();
    let ordinary = KeyPair::from_mnemonic(&words, "", KeyRole::Wallet, 0).unwrap();
    (SpendingKey::from_mnemonic(&words, "", 0), ordinary)
}

/// A node's side of one transaction.
fn node(store: &mut MemoryStore, tx: &Tx) -> Result<Body, PoolError> {
    // As it arrives from the network.
    let tx = Tx::from_bytes(&tx.to_bytes())?;
    tx.check(&CHAIN)?;
    let before = store.clone();
    let result = (|| {
        let (body, moves) = state::check(store, &tx)?;
        state::verify(&tx, &body, &moves)?;
        state::apply(store, &body, &moves)?;
        Ok(body)
    })();
    if result.is_err() {
        assert_eq!(*store, before, "a refused transaction left a trace");
    }
    result
}

struct Story {
    /// State before each transaction, and the transaction.
    steps: Vec<(MemoryStore, Tx)>,
    end: MemoryStore,
}

/// Alice shields 5 BHRAM, pays Bob 2 privately, Bob takes 1 out.
fn story() -> &'static Story {
    static S: OnceLock<Story> = OnceLock::new();
    S.get_or_init(|| {
        let ((alice, alice_public), (bob, bob_public)) = (person(1), person(2));
        let mut store = MemoryStore::default();
        let mut wa = PoolWallet::new(alice.viewing_key().clone());
        let mut wb = PoolWallet::new(bob.viewing_key().clone());
        let mut steps = Vec::new();
        let mut run = |tx: Tx, wa: &mut PoolWallet, wb: &mut PoolWallet| {
            state::on_block(&mut store).unwrap();
            steps.push((store.clone(), tx.clone()));
            let body = node(&mut store, &tx).unwrap();
            println!("{:?}: {} bytes", tx.kind(), tx.to_bytes().len());
            wa.apply(&body);
            wb.apply(&body);
            // Wallet and node agree on the tree.
            let m = state::meta(&store).unwrap();
            assert_eq!(wa.root().1, m.frontier.root);
            m.balance
        };

        let mut tx = shield(
            &terms(),
            vec![TxIn {
                note: NoteId([1; 32]),
                unlock: Unlock::Key,
            }],
            vec![TxOut {
                value: amount(123),
                owner: alice_public.commit(),
                lock: None,
            }],
            &alice.address(),
            amount(5_000_000),
            &[1; 32],
        )
        .unwrap();
        tx.sign(&alice_public).unwrap();
        run(tx, &mut wa, &mut wb);
        assert_eq!(wa.balance().unwrap(), amount(5_000_000));
        assert_eq!(wb.balance().unwrap(), Amount::ZERO);

        let tx = wa
            .transfer(
                &alice,
                &terms(),
                &bob.address(),
                amount(2_000_000),
                &[2; 32],
            )
            .unwrap();
        run(tx, &mut wa, &mut wb);
        assert_eq!(wa.balance().unwrap(), amount(2_990_000));
        assert_eq!(wb.balance().unwrap(), amount(2_000_000));

        let out = TxOut {
            value: amount(1_000_000),
            owner: bob_public.commit(),
            lock: None,
        };
        let tx = wb.unshield(&bob, &terms(), vec![out], &[3; 32]).unwrap();
        let pool = run(tx, &mut wa, &mut wb);
        assert_eq!(wb.balance().unwrap(), amount(990_000));
        assert_eq!(pool, 2_990_000 + 990_000);

        Story { steps, end: store }
    })
}

#[test]
fn shield_pay_and_take_out() {
    let s = story();
    // Restored from the words alone, by replaying the chain.
    for (n, expect) in [(1, 2_990_000), (2, 990_000), (3, 0)] {
        let mut w = PoolWallet::new(person(n).0.viewing_key().clone());
        for (_, tx) in &s.steps {
            w.apply(&body::parse(tx).unwrap().0);
        }
        assert_eq!(w.balance().unwrap(), amount(expect));
    }
}

#[test]
fn a_viewing_key_sees_but_cannot_spend() {
    let s = story();
    let (alice, _) = person(1);
    let bytes = alice.viewing_key().to_bytes();
    let view = ViewingKey::from_bytes(&bytes).unwrap();
    assert!(view.address() == alice.address());
    let mut w = PoolWallet::new(view);
    for (_, tx) in &s.steps {
        w.apply(&body::parse(tx).unwrap().0);
    }
    assert_eq!(w.balance().unwrap(), amount(2_990_000));
    // With any other spending key the wallet cannot make a transaction.
    let (bob, _) = person(2);
    let made = w.transfer(&bob, &terms(), &bob.address(), amount(1), &[9; 32]);
    assert_eq!(made.err(), Some(PoolError::BadProof));
}

/// What an observer gets: no amount and no address.
#[test]
fn a_transfer_shows_only_the_fee() {
    let (_, tx) = &story().steps[1];
    assert!(tx.inputs.is_empty() && tx.outputs.is_empty() && tx.signers.is_empty());
    let bytes = tx.to_bytes();
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    for n in [1, 2] {
        let a = person(n).0.address().to_bytes();
        assert!(!has(&a[..32]) && !has(&a[40..72]) && !has(&a[a.len() - 32..]));
        assert!(!has(&person(n).1.commit().0));
    }
    for v in [2_000_000u64, 2_990_000, 5_000_000] {
        assert!(!has(&v.to_le_bytes()));
    }
}

fn edit(tx: &Tx, f: impl FnOnce(&mut Body)) -> Tx {
    let mut tx = tx.clone();
    let Payload::Module { body, .. } = &mut tx.payload else {
        panic!()
    };
    let mut b = Body::from_bytes(body).unwrap();
    f(&mut b);
    *body = b.to_bytes();
    tx
}
fn as_kind(tx: &Tx, k: u8) -> Tx {
    let mut t = tx.clone();
    let Payload::Module { kind, .. } = &mut t.payload else {
        panic!()
    };
    *kind = k;
    t
}

#[test]
fn nothing_can_be_changed_in_transit() {
    let s = story();
    let (before, pay) = &s.steps[1];
    let refused = |what: &str, store: &MemoryStore, tx: &Tx, why: PoolError| {
        assert_eq!(node(&mut store.clone(), tx).err(), Some(why), "{what}");
    };
    let bad = PoolError::BadProof;
    refused(
        "fee",
        before,
        &Tx {
            fee: amount(10_001),
            ..pay.clone()
        },
        bad,
    );
    refused(
        "height limit",
        before,
        &Tx {
            valid_until: 501,
            ..pay.clone()
        },
        bad,
    );
    refused(
        "commitment",
        before,
        &edit(pay, |b| b.commitments[0][0] ^= 1),
        bad,
    );
    refused(
        "order",
        before,
        &edit(pay, |b| b.commitments.swap(0, 1)),
        bad,
    );
    let other_note = |b: &mut Body| {
        let mut raw = b.sealed[1].as_bytes().to_vec();
        raw[1100] ^= 1;
        b.sealed[1] = Sealed::from_bytes(&raw).unwrap();
    };
    refused("note for the receiver", before, &edit(pay, other_note), bad);
    refused(
        "nullifier",
        before,
        &edit(pay, |b| b.nullifiers[1][31] ^= 1),
        bad,
    );
    refused(
        "root",
        before,
        &edit(pay, |b| b.root[0] ^= 1),
        PoolError::UnknownRoot,
    );
    refused(
        "tree",
        before,
        &edit(pay, |b| b.tree += 1),
        PoolError::UnknownRoot,
    );
    let foreign = body::parse(&s.steps[2].1).unwrap().0.proof;
    refused(
        "proof of another",
        before,
        &edit(pay, |b| b.proof = foreign),
        bad,
    );

    let (before, out) = &s.steps[2];
    let with = |f: &dyn Fn(&mut Tx)| {
        let mut t = out.clone();
        f(&mut t);
        t
    };
    let one = |v| TxOut {
        value: amount(v),
        owner: person(2).1.commit(),
        lock: None,
    };
    refused(
        "receiver",
        before,
        &with(&|t| t.outputs[0].owner = person(1).1.commit()),
        bad,
    );
    refused(
        "amount",
        before,
        &with(&|t| t.outputs[0].value = amount(1_000_001)),
        bad,
    );
    refused(
        "lock",
        before,
        &with(&|t| t.outputs[0].lock = Some(Lock::Timelock { unlock_at_ms: 7 })),
        bad,
    );
    refused(
        "fee for output",
        before,
        &with(&|t| {
            t.fee = amount(1_000_000);
            t.outputs[0].value = amount(10_000);
        }),
        bad,
    );
    refused(
        "split",
        before,
        &with(&|t| t.outputs = vec![one(500_000), one(500_000)]),
        bad,
    );
    // The same money as a fee of a private transfer.
    let as_fee = as_kind(
        &with(&|t| {
            t.outputs.clear();
            t.fee = amount(1_010_000);
        }),
        TRANSFER,
    );
    refused("kind", before, &as_fee, bad);

    // A signature covers a deposit, but the proof alone does too.
    let (before, deposit) = &s.steps[0];
    let (body, moves) = body::parse(deposit).unwrap();
    assert_eq!(state::verify(deposit, &body, &moves), Ok(()));
    let t = edit(deposit, |b| b.deposit = amount(6_000_000));
    let (b, m) = state::check(before, &t).unwrap();
    assert_eq!(state::verify(&t, &b, &m), Err(bad));
}

#[test]
fn no_replay_and_no_double_spend() {
    let s = story();
    for (_, tx) in &s.steps {
        assert_eq!(node(&mut s.end.clone(), tx).err(), Some(PoolError::Spent));
    }
    // Two different payments of the same note: the second is refused.
    let (alice, _) = person(1);
    let mut w = PoolWallet::new(alice.viewing_key().clone());
    w.apply(&body::parse(&s.steps[0].1).unwrap().0);
    let second = w
        .transfer(
            &alice,
            &terms(),
            &alice.address(),
            amount(4_000_000),
            &[8; 32],
        )
        .unwrap();
    let mut store = s.steps[1].0.clone();
    node(&mut store, &s.steps[1].1).unwrap();
    assert_eq!(node(&mut store, &second).err(), Some(PoolError::Spent));
    // The other way round it is the good one.
    node(&mut s.steps[1].0.clone(), &second).unwrap();

    // On another chain with the same pool state, the proof means nothing.
    let (before, pay) = &s.steps[1];
    let t = Tx {
        network: GenesisHash([6; 32]),
        ..pay.clone()
    };
    let (b, m) = state::check(before, &t).unwrap();
    assert_eq!(state::verify(&t, &b, &m), Err(PoolError::BadProof));
}

#[test]
fn shapes() {
    let s = story();
    let (deposit, pay, out) = (&s.steps[0].1, &s.steps[1].1, &s.steps[2].1);
    for (i, t) in [
        as_kind(pay, SHIELD),
        as_kind(pay, UNSHIELD),
        as_kind(out, TRANSFER),
        as_kind(pay, 35),
        Tx {
            fee: amount(9_999),
            ..pay.clone()
        },
        Tx {
            inputs: deposit.inputs.clone(),
            ..pay.clone()
        },
        Tx {
            signers: deposit.signers.clone(),
            ..pay.clone()
        },
        edit(pay, |b| b.deposit = amount(1)),
        edit(pay, |b| b.nullifiers[1] = b.nullifiers[0]),
        edit(deposit, |b| b.deposit = Amount::ZERO),
    ]
    .iter()
    .enumerate()
    {
        assert!(matches!(body::parse(t), Err(PoolError::Rule(_))), "{i}");
    }
}

/// Opening a note checks what the chain committed to.
#[test]
fn a_false_note_is_not_money() {
    let (_, tx) = &story().steps[1];
    let (b, _) = body::parse(tx).unwrap();
    let scan = Scanner::new(person(2).0.viewing_key());
    let found = (0..2)
        .filter(|i| scan.open(&b.commitments[*i], &b.sealed[*i]).is_some())
        .count();
    assert_eq!(found, 1);
    for i in 0..2 {
        assert!(scan.open(&b.commitments[1 - i], &b.sealed[i]).is_none());
        for at in [0, 1087, 1088, 1118, 1120, 1121, 1168] {
            let mut raw = b.sealed[i].as_bytes().to_vec();
            raw[at] ^= 1;
            assert!(scan
                .open(&b.commitments[i], &Sealed::from_bytes(&raw).unwrap())
                .is_none());
        }
    }
}

#[test]
fn addresses() {
    let a = person(1).0.address();
    let text = a.to_string();
    println!("address: {} characters", text.len());
    assert!(text.parse::<PoolAddress>().unwrap() == a);
    let mut wrong = text.clone().into_bytes();
    wrong[700] = if wrong[700] == b'0' { b'1' } else { b'0' };
    assert!(String::from_utf8(wrong)
        .unwrap()
        .parse::<PoolAddress>()
        .is_err());
    assert!(text[..text.len() - 2].parse::<PoolAddress>().is_err());
    assert!("bhrp1".parse::<PoolAddress>().is_err());
    // Accounts and passphrases give unrelated keys.
    let words = Mnemonic::from_entropy(&[1; 32]).unwrap();
    assert!(SpendingKey::from_mnemonic(&words, "", 1).address() != a);
    assert!(SpendingKey::from_mnemonic(&words, "x", 0).address() != a);
    // A key of small order would make X25519 empty; sending is refused.
    let mut raw = a.to_bytes();
    let at = raw.len() - 32;
    raw[at..].fill(0);
    let weak = PoolAddress::from_bytes(&raw).unwrap();
    let input = TxIn {
        note: NoteId([1; 32]),
        unlock: Unlock::Key,
    };
    let got = shield(&terms(), vec![input], vec![], &weak, amount(5), &[1; 32]);
    assert_eq!(got.err(), Some(PoolError::BadKey));
}

/// How fast a wallet looks through other people's notes.
#[test]
fn scanning_speed() {
    let (_, tx) = &story().steps[1];
    let (b, _) = body::parse(tx).unwrap();
    let scan = Scanner::new(person(3).0.viewing_key());
    let t = std::time::Instant::now();
    let mine = (0..2000)
        .filter(|i| scan.open(&b.commitments[i % 2], &b.sealed[i % 2]).is_some())
        .count();
    assert_eq!(mine, 0);
    println!("scan: {:?} per note", t.elapsed() / 2000);
}
