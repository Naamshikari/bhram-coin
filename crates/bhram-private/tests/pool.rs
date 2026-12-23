//! The whole pool, from 24 words to the turnstile.
#![cfg(not(debug_assertions))] // Real proofs: run with --release.
use bhram_core::{
    Amount, Decode, Encode, GenesisHash, KeyPair, KeyRole, Lock, Mnemonic, ModuleProof, NoteId,
    Payload, Tx, TxIn, TxOut, Unlock,
};
use bhram_private::body::{self, Body, Compact};
use bhram_private::sealed::{Scanner, Sealed};
use bhram_private::state::{self, MemoryStore};
use bhram_private::{
    shield, PoolAddress, PoolError, PoolWallet, SpendingKey, Terms, ViewingKey, SHIELD, TRANSFER,
    UNSHIELD,
};
use std::collections::BTreeSet;
use std::sync::OnceLock;

const CHAIN: GenesisHash = GenesisHash([5; 32]);
fn amount(v: u64) -> Amount {
    Amount::from_micro(v).unwrap()
}
/// Time of the newest block in these tests; its hour ends 22 h later.
const NOW: u64 = 7 * state::END_MS;
fn terms() -> Terms {
    Terms::at(CHAIN, amount(10_000), NOW)
}
fn person(n: u8) -> (SpendingKey, KeyPair) {
    let words = Mnemonic::from_entropy(&[n; 32]).unwrap();
    let ordinary = KeyPair::from_mnemonic(&words, "", KeyRole::Wallet, 0).unwrap();
    (SpendingKey::from_mnemonic(&words, "", 0), ordinary)
}

/// The notes to pay `need` with.
fn pick(w: &PoolWallet, need: u64) -> Vec<[u8; 32]> {
    let notes = w.choose(amount(need), &BTreeSet::new()).unwrap();
    notes.iter().map(|n| n.nullifier).collect()
}

/// A node's side of one transaction.
fn node(store: &mut MemoryStore, tx: &Tx) -> Result<Body, PoolError> {
    // As it arrives from the network.
    let tx = Tx::from_bytes(&tx.to_bytes())?;
    tx.check(&CHAIN)?;
    let before = store.clone();
    let result = (|| {
        let proven = state::check(store, &tx)?.verify()?;
        state::apply(store, &proven)?;
        Ok(body::parse(&tx)?.0)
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
        let mut wa = PoolWallet::for_new_keys(alice.viewing_key().clone());
        let mut wb = PoolWallet::for_new_keys(bob.viewing_key().clone());
        let mut steps = Vec::new();
        let mut run = |tx: Tx, wa: &mut PoolWallet, wb: &mut PoolWallet| {
            steps.push((store.clone(), tx.clone()));
            let body = node(&mut store, &tx).unwrap();
            println!("{:?}: {} bytes", tx.kind(), tx.to_bytes().len());
            wa.apply(&body);
            wb.apply(&body);
            // Wallet and node agree on the tree, but what just came in is
            // not spent from before the next minute.
            let m = state::meta(&store).unwrap();
            assert_eq!(wa.root().1, m.frontier.root);
            assert!(wa.settle(&m) && wb.settle(&m));
            assert!([&*wa, &*wb]
                .iter()
                .any(|w| w.ready().count() < w.notes().count()));
            for w in [&*wa, &*wb] {
                let ready: Vec<_> = w.ready().map(|n| n.nullifier).collect();
                for n in w.notes().filter(|n| !ready.contains(&n.nullifier)) {
                    let (key, _) = [person(1), person(2)]
                        .into_iter()
                        .find(|(k, _)| k.viewing_key().to_bytes() == w.viewing_key().to_bytes())
                        .unwrap();
                    let early = w.transfer(
                        &key,
                        &terms(),
                        &key.address(),
                        amount(1),
                        &[n.nullifier],
                        &[9; 32],
                    );
                    assert_eq!(early.err(), Some(PoolError::NotYet));
                }
            }
            state::on_block(&mut store, 9, (m.minute + 1) * state::ANCHOR_MS).unwrap();
            let m = state::meta(&store).unwrap();
            assert!(wa.settle(&m) && wb.settle(&m));
            assert_eq!(wa.ready().count(), wa.notes().count());
            m.balance
        };

        let mut tx = shield(
            &alice,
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
                &pick(&wa, 2_010_000),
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
        let tx = wb
            .unshield(&bob, &terms(), vec![out], &pick(&wb, 1_010_000), &[3; 32])
            .unwrap();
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
        let mut w = PoolWallet::for_new_keys(person(n).0.viewing_key().clone());
        for (_, tx) in &s.steps {
            w.apply(&body::parse(tx).unwrap().0);
        }
        assert_eq!(w.balance().unwrap(), amount(expect));
    }
}

/// Restored from the words, the wallet makes no new payment that a block could take while one sent before
/// the restore may still be mined: link or wait, and it waits.
#[test]
fn a_restored_wallet_waits_out_what_it_may_have_sent() {
    const L: u64 = bhram_core::params::MAX_TX_LIFE_MS;
    let s = story();
    let (alice, _) = person(1);
    let mut w = PoolWallet::new(alice.viewing_key().clone());
    for (_, tx) in &s.steps {
        w.apply(&body::parse(tx).unwrap().0);
    }
    assert!(w.settle(&state::meta(&s.end).unwrap()));
    let day = bhram_core::params::MAX_TX_LIFE_MS;
    let pay = |w: &PoolWallet, chain_ms| {
        let t = Terms::at(CHAIN, amount(10_000), chain_ms);
        w.transfer(
            &alice,
            &t,
            &alice.address(),
            amount(1),
            &pick(w, 10_001),
            &[9; 32],
        )
    };
    let refused = Err(PoolError::Rule(
        "restored wallet: no new private payment until every payment sent before the restore has expired",
    ));
    // Time of the chain not told yet.
    assert_eq!(w.waits_until(100), Some(u64::MAX));
    assert_eq!(pay(&w, 500).map(|_| ()), refused);
    w.restored_at(100);
    // A loaded copy keeps the wait.
    w = PoolWallet::from_bytes(&w.to_bytes(), alice.viewing_key().clone()).unwrap();
    assert_eq!(w.waits_until(100), Some(day + 101));
    assert_eq!(w.waits_until(day + 101), None);
    assert_eq!(pay(&w, day + 100).map(|_| ()), refused);
    // Telling an earlier time does not shorten it.
    w.restored_at(10);
    assert_eq!(pay(&w, day + 100).map(|_| ()), refused);
    // It waits a day and no longer, and then looks like any other.
    let tx = pay(&w, day + 101).unwrap();
    assert_eq!(
        tx.valid_until_ms,
        Terms::at(CHAIN, amount(10_000), day + 101).valid_until_ms()
    );
    node(&mut s.end.clone(), &tx).unwrap();
}

/// One end for everybody, always on a full hour and within a day.
#[test]
fn the_end_of_a_payment_tells_nothing_but_the_hour() {
    use bhram_core::params::MAX_TX_LIFE_MS;
    let end = |t| Terms::at(CHAIN, amount(10_000), t).valid_until_ms();
    let hour = state::END_MS;
    for t in [1, 2, 17 * 60_000, hour - 1, hour] {
        assert_eq!(end(1_000 * hour + t), 1_023 * hour, "{t}");
    }
    assert_eq!(end(1_001 * hour + 1), 1_024 * hour);
    assert!(end(1) - 1 < MAX_TX_LIFE_MS);
    let mut tx = story().steps[1].1.clone();
    for bad in [0, 1, tx.valid_until_ms - 1, tx.valid_until_ms + 60_000] {
        tx.valid_until_ms = bad;
        assert!(matches!(body::parse(&tx), Err(PoolError::Rule(_))), "{bad}");
    }
}

/// A saved wallet goes on where it stopped, whatever the moment.
#[test]
fn saved_and_loaded_at_every_step() {
    let s = story();
    let (alice, _) = person(1);
    let mut w = PoolWallet::for_new_keys(alice.viewing_key().clone());
    let mut feed = vec![];
    for (_, tx) in &s.steps {
        let c = Compact::of(&body::parse(tx).unwrap().0);
        assert_eq!(c.to_bytes().len(), Compact::BYTES);
        assert_eq!(Compact::from_bytes(&c.to_bytes()).unwrap(), c);
        w.apply_compact(&c);
        feed.push(c);
        let saved = w.to_bytes();
        w = PoolWallet::from_bytes(&saved, alice.viewing_key().clone()).unwrap();
        assert_eq!(*w.to_bytes(), *saved);
        assert!(saved.len() < 3100, "{}", saved.len());
        // Someone else's key, and damage at every place.
        assert!(PoolWallet::from_bytes(&saved, person(2).0.viewing_key().clone()).is_err());
        for at in 0..saved.len() {
            let mut bad = saved.to_vec();
            bad[at] ^= 0x41;
            let _ = PoolWallet::from_bytes(&bad, alice.viewing_key().clone());
            assert!(PoolWallet::from_bytes(&saved[..at], alice.viewing_key().clone()).is_err());
        }
    }
    let end = state::meta(&s.end).unwrap();
    assert!(w.settle(&end));
    assert_eq!(w.balance().unwrap(), amount(2_990_000));
    // It still pays: the path survived.
    let tx = w
        .transfer(
            &alice,
            &terms(),
            &alice.address(),
            amount(1),
            &pick(&w, 10_001),
            &[7; 32],
        )
        .unwrap();
    node(&mut s.end.clone(), &tx).unwrap();

    // A node that leaves out, repeats, reorders or garbles is noticed.
    let follow = |feed: &[Compact]| {
        let mut w = PoolWallet::for_new_keys(alice.viewing_key().clone());
        feed.iter().for_each(|c| w.apply_compact(c));
        w.settle(&end)
    };
    assert!(follow(&feed));
    assert!(!follow(&feed[..2]));
    assert!(!follow(&[feed.clone(), vec![feed[0].clone()]].concat()));
    let mut moved = feed.clone();
    moved.swap(1, 2);
    assert!(!follow(&moved));
    let mut garbled = feed.clone();
    let mut raw = garbled[1].sealed[0].as_bytes().to_vec();
    raw[5] ^= 1;
    garbled[1].sealed[0] = Sealed::from_bytes(&raw).unwrap();
    assert!(!follow(&garbled));
}

/// The last note of a tree and the first of the next, in a wallet.
#[test]
fn a_wallet_crosses_into_the_next_tree() {
    use bhram_private::tree::CAPACITY;
    let s = story();
    let (alice, _) = person(1);
    let compact = |i: usize| Compact::of(&body::parse(&s.steps[i].1).unwrap().0);
    // As if 2^28 - 2 notes were there: the count in the saved bytes.
    let mut saved = PoolWallet::for_new_keys(alice.viewing_key().clone())
        .to_bytes()
        .to_vec();
    saved[37..41].copy_from_slice(&(CAPACITY - 2).to_le_bytes());
    let mut w = PoolWallet::from_bytes(&saved, alice.viewing_key().clone()).unwrap();
    w.apply_compact(&compact(0));
    let full = w.root();
    assert_eq!(full.0, 0);
    let note = w.notes().next().unwrap().clone();
    assert!(note.tree == 0 && note.path.position >= CAPACITY - 2);
    assert_eq!(note.path.root(&note.commitment), full.1);
    // Unrelated payments fill the next tree; the note's path stands still.
    let mut other = compact(2);
    other.nullifiers = [[1; 32], [2; 32]];
    w.apply_compact(&other);
    assert_eq!((w.root().0, w.payments()), (1, 2));
    let still = w.notes().find(|n| n.tree == 0).unwrap();
    assert!(still.path == note.path);
}

/// What is previewed is what is paid with, and notes under way stay out.
#[test]
fn the_wallet_spends_the_notes_it_was_told() {
    let s = story();
    let (alice, _) = person(1);
    let mut w = PoolWallet::for_new_keys(alice.viewing_key().clone());
    let first = Compact::of(&body::parse(&s.steps[0].1).unwrap().0);
    w.apply_compact(&first);
    assert!(w.settle(&state::meta(&s.steps[1].0).unwrap()));
    let note = pick(&w, 5_000_000)[0];
    assert!(w.choose(amount(1), &BTreeSet::from([note])).is_none());
    assert!(w.choose(amount(5_000_001), &BTreeSet::new()).is_none());
    let pay = |notes: &[[u8; 32]], v| {
        w.transfer(
            &alice,
            &terms(),
            &alice.address(),
            amount(v),
            notes,
            &[1; 32],
        )
        .err()
    };
    assert_eq!(pay(&[[9; 32]], 1), Some(PoolError::Spent));
    assert!(matches!(pay(&[], 1), Some(PoolError::Rule(_))));
    assert!(matches!(pay(&[note, note], 1), Some(PoolError::Rule(_))));
    assert!(matches!(pay(&[note; 3], 1), Some(PoolError::Rule(_))));
    assert_eq!(pay(&[note], 4_990_001), Some(PoolError::NotEnough));
    let tx = w
        .transfer(
            &alice,
            &terms(),
            &alice.address(),
            amount(4_990_000),
            &[note],
            &[1; 32],
        )
        .unwrap();
    assert!(body::parse(&tx).unwrap().0.nullifiers.contains(&note));

    // A new wallet may begin at the record of the day; it sees what comes.
    let day = state::meta(&s.steps[1].0).unwrap();
    let (bob, _) = person(2);
    let mut late = PoolWallet::starting_at(bob.viewing_key().clone(), &day);
    assert!(late.settle(&day));
    let mut copy = late.clone();
    for (_, tx) in &s.steps[1..] {
        late.apply(&body::parse(tx).unwrap().0);
    }
    assert!(late.settle(&state::meta(&s.end).unwrap()) && copy.settle(&day));
    assert_eq!(late.balance().unwrap(), amount(990_000));
}

/// With the same 32 bytes for everything: what is published says nothing
/// to someone who knows them, and different payments share nothing.
#[test]
fn weak_entropy_is_hedged() {
    let (alice, bob, carol) = (person(1).0, person(2).0, person(3).0);
    let make = |payer: &SpendingKey, to: &SpendingKey, v| {
        let input = TxIn {
            note: NoteId([1; 32]),
            unlock: Unlock::Key,
        };
        let tx = shield(
            payer,
            &terms(),
            vec![input],
            vec![],
            &to.address(),
            amount(v),
            &[0; 32],
        );
        body::parse(&tx.unwrap()).unwrap().0
    };
    let first = make(&alice, &bob, 5);
    // An outsider who knows the entropy and guesses address and amount.
    let guess = make(&carol, &bob, 5);
    assert!(guess
        .commitments
        .iter()
        .all(|c| !first.commitments.contains(c)));
    // The payer's own next payment.
    for other in [make(&alice, &bob, 6), make(&alice, &carol, 5)] {
        assert!(other
            .commitments
            .iter()
            .all(|c| !first.commitments.contains(c)));
        assert!(other
            .nullifiers
            .iter()
            .all(|c| !first.nullifiers.contains(c)));
        let start = |s: &Sealed| s.as_bytes()[..1120].to_vec();
        for s in &other.sealed {
            assert!(first.sealed.iter().all(|f| start(f) != start(s)));
        }
    }
    assert_eq!(make(&alice, &bob, 5), first);
}

#[test]
fn a_viewing_key_sees_but_cannot_spend() {
    let s = story();
    let (alice, _) = person(1);
    let bytes = alice.viewing_key().to_bytes();
    let view = ViewingKey::from_bytes(&bytes).unwrap();
    assert!(view.address() == alice.address());
    let mut w = PoolWallet::for_new_keys(view);
    for (_, tx) in &s.steps {
        w.apply(&body::parse(tx).unwrap().0);
    }
    assert_eq!(w.balance().unwrap(), amount(2_990_000));
    assert!(w.settle(&state::meta(&s.end).unwrap()));
    // With any other spending key the wallet cannot make a transaction.
    let (bob, _) = person(2);
    let made = w.transfer(
        &bob,
        &terms(),
        &bob.address(),
        amount(1),
        &pick(&w, 10_001),
        &[9; 32],
    );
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
            fee: amount(40_000),
            ..pay.clone()
        },
        bad,
    );
    refused(
        "end",
        before,
        &Tx {
            valid_until_ms: pay.valid_until_ms + state::END_MS,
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
    // The proof is beside the signers, outside the id: it can be swapped
    // or dropped in transit, and then the payment is refused.
    let mut other = pay.clone();
    other.proof = s.steps[2].1.proof.clone();
    assert_eq!(other.hash(), pay.hash());
    refused("proof of another", before, &other, bad);
    let none = PoolError::Rule("a private payment carries its proof");
    // A pruned proof is refused by the chain's own check already.
    let pruned = PoolError::Encoding(bhram_core::CoreError::Rule(
        "a pruned proof cannot be checked",
    ));
    for (proof, why) in [(ModuleProof::None, none), (pay.proof.pruned(), pruned)] {
        let mut t = pay.clone();
        t.proof = proof;
        refused("no proof", before, &t, why);
    }
    // The chain lets other modules have longer proofs; the pool keeps to
    // its own limit.
    const { assert!(bhram_core::params::MAX_MODULE_PROOF_BYTES > bhram_private::proof::MAX_PROOF_BYTES) };
    let mut long = pay.clone();
    long.proof = ModuleProof::Raw(vec![0; bhram_private::proof::MAX_PROOF_BYTES + 1]);
    refused("too long a proof", before, &long, bad);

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
            t.fee = amount(40_000);
            t.outputs[0].value = amount(970_000);
        }),
        bad,
    );
    refused(
        "split",
        before,
        &with(&|t| t.outputs = vec![one(500_000), one(500_000)]),
        bad,
    );
    // As a private transfer, with its output as a fee.
    let as_fee = as_kind(
        &with(&|t| {
            t.outputs.clear();
            t.fee = amount(640_000);
        }),
        TRANSFER,
    );
    refused("kind", before, &as_fee, bad);

    // A signature covers a deposit, but the proof alone does too.
    let (before, deposit) = &s.steps[0];
    assert!(state::check(before, deposit).unwrap().verify().is_ok());
    let t = edit(deposit, |b| b.deposit = amount(6_000_000));
    assert_eq!(state::check(before, &t).unwrap().verify().err(), Some(bad));
}

#[test]
fn no_replay_and_no_double_spend() {
    let s = story();
    for (_, tx) in &s.steps {
        assert_eq!(node(&mut s.end.clone(), tx).err(), Some(PoolError::Spent));
    }
    // Two different payments of the same note: the second is refused.
    let (alice, _) = person(1);
    let mut w = PoolWallet::for_new_keys(alice.viewing_key().clone());
    w.apply(&body::parse(&s.steps[0].1).unwrap().0);
    assert!(w.settle(&state::meta(&s.steps[1].0).unwrap()));
    let second = w
        .transfer(
            &alice,
            &terms(),
            &alice.address(),
            amount(4_000_000),
            &pick(&w, 4_010_000),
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
    assert_eq!(
        state::check(before, &t).unwrap().verify().err(),
        Some(PoolError::BadProof)
    );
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
            fee: amount(10_001),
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
    // What two people compare is what the text begins with, and it covers
    // each of the three keys: nobody can put others in unseen.
    let number = a.check_number();
    assert_eq!(number.len(), 8 * 4 + 7);
    assert!(text.starts_with(&format!("bhrp2{}", number.replace(' ', ""))));
    let (own, other) = (a.to_bytes(), person(2).0.address().to_bytes());
    for part in [0..32, 32..own.len() - 32, own.len() - 32..own.len()] {
        let mut mixed = own.clone();
        mixed[part.clone()].copy_from_slice(&other[part]);
        let mixed = PoolAddress::from_bytes(&mixed).unwrap();
        assert_ne!(mixed.check_number(), number);
        let patched = mixed.to_string().replacen(
            &mixed.check_number().replace(' ', ""),
            &number.replace(' ', ""),
            1,
        );
        assert!(patched.parse::<PoolAddress>().is_err());
    }
    let mut wrong = text.clone().into_bytes();
    wrong[700] = if wrong[700] == b'0' { b'1' } else { b'0' };
    assert!(String::from_utf8(wrong)
        .unwrap()
        .parse::<PoolAddress>()
        .is_err());
    assert!(text[..text.len() - 2].parse::<PoolAddress>().is_err());
    assert!("bhrp2".parse::<PoolAddress>().is_err());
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
    let got = shield(
        &person(1).0,
        &terms(),
        vec![input],
        vec![],
        &weak,
        amount(5),
        &[1; 32],
    );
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
