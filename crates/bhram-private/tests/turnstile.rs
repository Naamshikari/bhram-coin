//! The state on its own, with the proof check left out: even if every
//! proof lied, the pool could not pay out more than was paid in, spend a
//! nullifier twice, or accept a root that never was.
use bhram_core::params::SUPPLY_CAP_MICRO;
use bhram_core::{
    Amount, Decode, Encode, GenesisHash, Hash32, NoteId, OwnerCommit, Payload, Tx, TxIn, TxOut,
    Unlock,
};
use bhram_private::body::{Body, Moves};
use bhram_private::circuit::DEPTH;
use bhram_private::hash::node;
use bhram_private::proof::Proof;
use bhram_private::sealed::Sealed;
use bhram_private::state::*;
use bhram_private::tree::{empty, Frontier, WalletTree, CAPACITY};
use bhram_private::{PoolError, SHIELD, TRANSFER, UNSHIELD};
use proptest::prelude::*;
use std::collections::HashSet;

const NONE: Moves = Moves {
    into_pool: Amount::ZERO,
    out_of_pool: Amount::ZERO,
};

fn digest(n: u64) -> [u8; 32] {
    bhram_core::hash::tagged_hash("test", &[&n.to_le_bytes()])
}
fn amount(v: u64) -> Amount {
    Amount::from_micro(v).unwrap()
}
fn a_body(n: u64, nullifiers: [u64; 2], tree: u32, root: [u8; 32], deposit: u64) -> Body {
    let sealed = || Sealed::from_bytes(&vec![1; Sealed::BYTES]).unwrap();
    Body {
        root,
        tree,
        nullifiers: nullifiers.map(|x| digest(x + (1 << 40))),
        commitments: [digest(2 * n), digest(2 * n + 1)],
        sealed: [sealed(), sealed()],
        deposit: amount(deposit),
        proof: Proof(vec![0; 10]),
    }
}
/// Fresh nullifiers, for `apply` alone.
fn plain(n: u64) -> Body {
    a_body(n, [2 * n, 2 * n + 1], 0, [0; 32], 0)
}
fn a_tx(kind: u8, body: &Body, out: u64, fee: u64) -> Tx {
    let inputs = if kind == SHIELD {
        vec![TxIn {
            note: NoteId([1; 32]),
            unlock: Unlock::Key,
        }]
    } else {
        vec![]
    };
    let outputs = if kind == UNSHIELD {
        vec![TxOut {
            value: amount(out),
            owner: OwnerCommit([2; 32]),
            lock: None,
        }]
    } else {
        vec![]
    };
    let payload = Payload::Module {
        kind,
        body: body.to_bytes(),
    };
    Tx::new(
        GenesisHash([1; 32]),
        payload,
        inputs,
        outputs,
        amount(fee),
        0,
    )
}

#[derive(Debug, Clone)]
enum Op {
    In(u64),
    Private(u64),
    Out(u64, u64),
    Block,
}
fn op() -> impl Strategy<Value = Op> {
    // Mostly small, sometimes the extremes.
    let v = || prop_oneof![4 => 1u64..5_000_000, 1 => Just(SUPPLY_CAP_MICRO), 1 => 1u64..=SUPPLY_CAP_MICRO];
    let fee = || 10_000u64..200_000;
    prop_oneof![
        v().prop_map(Op::In),
        fee().prop_map(Op::Private),
        (v(), fee()).prop_map(|(v, f)| Op::Out(v.min(SUPPLY_CAP_MICRO - f), f)),
        Just(Op::Block)
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]
    #[test]
    fn no_sequence_overdraws(ops in proptest::collection::vec((op(), 0u64..40, 0u64..40), 1..60)) {
        let mut store = MemoryStore::default();
        let (mut paid_in, mut paid_out) = (0u128, 0u128);
        let mut spent = HashSet::new();
        let mut leaves = WalletTree::new(0);
        for (n, (op, a, b)) in ops.into_iter().enumerate() {
            let m = meta(&store).unwrap();
            let (kind, v, fee) = match op {
                Op::Block => { on_block(&mut store).unwrap(); continue; }
                Op::In(v) => (SHIELD, v, 10_000),
                Op::Private(fee) => (TRANSFER, 0, fee),
                Op::Out(v, fee) => (UNSHIELD, v, fee),
            };
            let deposit = if kind == SHIELD { v } else { 0 };
            let body = a_body(n as u64, [a, b], m.tree, m.frontier.root, deposit);
            let tx = a_tx(kind, &body, v, fee);
            let before = store.clone();
            let got = check(&store, &tx).and_then(|(body, moves)| apply(&mut store, &body, &moves));
            let (plus, minus) = if kind == SHIELD { (v, 0) } else { (0, v + fee) };
            let fresh = a != b && !spent.contains(&a) && !spent.contains(&b);
            let fits = paid_in + plus as u128 - paid_out <= SUPPLY_CAP_MICRO as u128
                && paid_in + plus as u128 >= paid_out + minus as u128;
            prop_assert_eq!(got.is_ok(), fresh && fits, "{:?}", got);
            if got.is_ok() {
                paid_in += plus as u128;
                paid_out += minus as u128;
                spent.extend([a, b]);
                for c in &body.commitments { leaves.append(*c); }
            } else {
                prop_assert_eq!(&store, &before);
            }
            prop_assert!(paid_out <= paid_in);
            let m = meta(&store).unwrap();
            prop_assert_eq!(m.balance as u128, paid_in - paid_out);
            prop_assert_eq!(m.frontier.root, leaves.root());
        }
    }

    /// Bodies have one encoding, and rubbish does not panic.
    #[test]
    fn bodies_have_one_encoding(junk in proptest::collection::vec(any::<u8>(), 0..3000), at in 0usize..2560, v: u8) {
        let _ = Body::from_bytes(&junk);
        let _ = Meta::from_bytes(&junk);
        let body = a_body(1, [1, 2], 3, [4; 32], 5);
        let mut bytes = body.to_bytes();
        prop_assert_eq!(&Body::from_bytes(&bytes).unwrap(), &body);
        prop_assert!(Body::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        if let Some(b) = bytes.get_mut(at) { *b = v; }
        if let Ok(other) = Body::from_bytes(&bytes) {
            prop_assert_eq!(other.to_bytes(), bytes);
        }
    }
}

#[test]
fn turnstile_edges() {
    let mut store = MemoryStore::default();
    let go = |store: &mut MemoryStore, n: u64, i: u64, o: u64| {
        apply(
            store,
            &plain(n),
            &Moves {
                into_pool: amount(i),
                out_of_pool: amount(o),
            },
        )
    };
    assert_eq!(go(&mut store, 1, 0, 1), Err(PoolError::Turnstile));
    go(&mut store, 2, SUPPLY_CAP_MICRO, 0).unwrap();
    assert_eq!(go(&mut store, 3, 1, 0), Err(PoolError::Turnstile));
    assert_eq!(go(&mut store, 4, 1, 1), Err(PoolError::Turnstile));
    go(&mut store, 5, 0, SUPPLY_CAP_MICRO).unwrap();
    assert_eq!(go(&mut store, 6, 0, 1), Err(PoolError::Turnstile));
    assert_eq!(meta(&store).unwrap().balance, 0);
}

#[test]
fn roots_are_accepted_for_the_window_and_then_forgotten() {
    let mut store = MemoryStore::default();
    let mut roots = vec![];
    assert!(knows_root(&store, 0, &empty()[DEPTH]));
    assert!(!knows_root(&store, 1, &empty()[DEPTH]));
    for n in 0..u64::from(ROOT_WINDOW) + 50 {
        on_block(&mut store).unwrap();
        // An empty block adds no root.
        on_block(&mut store).unwrap();
        apply(&mut store, &plain(n), &NONE).unwrap();
        roots.push(meta(&store).unwrap().frontier.root);
        assert!(knows_root(&store, 0, roots.last().unwrap()));
    }
    on_block(&mut store).unwrap();
    for (i, r) in roots.iter().enumerate() {
        assert_eq!(knows_root(&store, 0, r), i >= 50, "root {i}");
    }
    // The state is the nullifiers, one record, and the window twice.
    assert_eq!(
        store.0.len(),
        2 * roots.len() + 1 + 2 * ROOT_WINDOW as usize
    );
    assert!(!knows_root(&store, 1, &roots[100]));
}

/// The last notes of a tree, and the first of the next.
#[test]
fn a_full_tree_starts_another() {
    let mut store = MemoryStore::default();
    // As if 2^28 - 2 notes were there.
    let mut m = Meta {
        roots: 9,
        ..Meta::default()
    };
    m.frontier.count = CAPACITY - 2;
    for (i, d) in m.frontier.left.iter_mut().enumerate() {
        *d = digest(i as u64);
    }
    let key = Hash32(bhram_core::hash::tagged_hash("pool-meta", &[]));
    store.put(key, m.to_bytes()).unwrap();
    apply(&mut store, &plain(1), &NONE).unwrap();
    let full = meta(&store).unwrap();
    assert!(full.frontier.is_full() && full.tree == 0);
    assert!(!full.frontier.clone().append([1; 32]));
    on_block(&mut store).unwrap();
    apply(&mut store, &plain(2), &NONE).unwrap();
    let next = meta(&store).unwrap();
    assert_eq!((next.tree, next.frontier.count), (1, 2));
    // The full tree's root outlives any window.
    for n in 3..u64::from(ROOT_WINDOW) + 9 {
        on_block(&mut store).unwrap();
        apply(&mut store, &plain(n), &NONE).unwrap();
    }
    assert!(knows_root(&store, 0, &full.frontier.root));
    assert!(!knows_root(&store, 1, &full.frontier.root));
    assert!(!knows_root(&store, 1, &next.frontier.root));
}

#[test]
fn frontier_and_wallet_tree_agree_and_paths_climb() {
    let (mut f, mut w) = (Frontier::default(), WalletTree::new(0));
    assert_eq!(f.root, w.root());
    for n in 0..70u32 {
        assert!(f.append(digest(n.into())) && w.append(digest(n.into())));
        assert_eq!(f.root, w.root());
        for p in 0..=n {
            let path = w.path(p).unwrap();
            let top = path.iter().enumerate().fold(digest(p.into()), |x, (i, s)| {
                if p >> i & 1 == 0 {
                    node(&x, s)
                } else {
                    node(s, &x)
                }
            });
            assert_eq!(top, w.root());
        }
    }
    assert!(w.path(70).is_none());
}
