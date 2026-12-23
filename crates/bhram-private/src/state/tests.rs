//! The state on its own, with the proof check left out: even if every
//! proof lied, the pool could not pay out more than was paid in, spend a
//! nullifier twice, or accept a root that never was.
use super::*;
use crate::hash::node;
use crate::sealed::Sealed;
use crate::tree::{Path, CAPACITY};
use crate::{SHIELD, TRANSFER, UNSHIELD};
use bhram_core::{
    Amount, Decode, Encode, GenesisHash, Hash32, NoteId, OwnerCommit, Payload, Tx, TxIn, TxOut,
    Unlock,
};
use proptest::prelude::*;
use std::collections::HashSet;

const NONE: Moves = Moves {
    into_pool: Amount::ZERO,
    out_of_pool: Amount::ZERO,
};

/// What no other code can do: take the proof for granted.
fn unproven(c: Checked<'_>) -> Verified {
    Verified {
        payment: Compact::of(&c.body),
        moves: c.moves,
    }
}
fn free(body: &Body) -> Verified {
    Verified {
        payment: Compact::of(body),
        moves: NONE,
    }
}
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
        let mut leaves = WalletTree::new();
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
            let got = check(&store, &tx).map(unproven).and_then(|v| apply(&mut store, &v));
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
            &Verified {
                payment: Compact::of(&plain(n)),
                moves: Moves {
                    into_pool: amount(i),
                    out_of_pool: amount(o),
                },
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
        apply(&mut store, &free(&plain(n))).unwrap();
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
    apply(&mut store, &free(&plain(1))).unwrap();
    let full = meta(&store).unwrap();
    assert!(full.frontier.is_full() && full.tree == 0);
    assert!(!full.frontier.clone().append([1; 32]));
    on_block(&mut store).unwrap();
    apply(&mut store, &free(&plain(2))).unwrap();
    let next = meta(&store).unwrap();
    assert_eq!((next.tree, next.frontier.count), (1, 2));
    // The full tree's root outlives any window.
    for n in 3..u64::from(ROOT_WINDOW) + 9 {
        on_block(&mut store).unwrap();
        apply(&mut store, &free(&plain(n))).unwrap();
    }
    assert!(knows_root(&store, 0, &full.frontier.root));
    assert!(!knows_root(&store, 1, &full.frontier.root));
    assert!(!knows_root(&store, 1, &next.frontier.root));
}

#[test]
fn frontier_and_paths_equal_the_whole_tree() {
    let (mut f, mut w) = (Frontier::default(), WalletTree::new());
    assert_eq!(f.root, w.root());
    let mut paths: Vec<Path> = vec![];
    for n in 0..70u32 {
        let next = Path::of_next(&f);
        let nodes = f.append_nodes(digest(n.into())).unwrap();
        assert!(w.append(digest(n.into())));
        assert_eq!(f.root, w.root());
        paths.iter_mut().for_each(|p| p.grow(n, &nodes));
        paths.push(next);
        for (p, path) in paths.iter().enumerate() {
            assert_eq!(Some(path.siblings), w.path(p as u32));
            assert_eq!(path.root(&digest(p as u64)), f.root);
        }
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

/// Another module's way in: the value is public and the commitment is
/// made here, so what the note holds is what was paid.
#[test]
fn a_public_deposit_is_worth_what_was_paid() {
    use crate::wallet::PoolWallet;
    use crate::SpendingKey;
    let words = |n| bhram_core::Mnemonic::from_entropy(&[n; 32]).unwrap();
    let (mine, other) = (
        SpendingKey::from_mnemonic(&words(1), "", 0),
        SpendingKey::from_mnemonic(&words(2), "", 0),
    );
    let mut store = MemoryStore::default();
    let mut w = PoolWallet::for_new_keys(mine.viewing_key().clone());
    let mut o = PoolWallet::for_new_keys(other.viewing_key().clone());
    let owner = mine.address().owner;
    assert!(deposit_public(&mut store, &owner, Amount::ZERO, &[1; 24]).is_err());
    let mut paid = 0;
    // Twice the same: two notes, at two places.
    for v in [700, 700, 5] {
        let c = deposit_public(&mut store, &owner, amount(v), &[1; 24]).unwrap();
        paid += v;
        assert_eq!(Compact::from_bytes(&c.to_bytes()).unwrap(), c);
        w.apply_compact(&c);
        o.apply_compact(&c);
        let m = meta(&store).unwrap();
        assert_eq!(m.balance, paid);
        assert!(w.agrees(&m) && o.agrees(&m));
        assert_eq!(w.balance().unwrap().micro(), paid);
        assert_eq!(o.balance().unwrap().micro(), 0);
        // Claiming more in the feed than the commitment holds.
        let mut lie = c.clone();
        lie.sealed[0].0[32] ^= 1;
        assert!(lie.as_public().is_none());
        let mut fooled = PoolWallet::for_new_keys(mine.viewing_key().clone());
        fooled.apply_compact(&lie);
        assert_eq!(fooled.balance().unwrap().micro(), 0);
    }
    assert_eq!(w.notes().count(), 3);
    for n in w.notes() {
        assert_eq!(
            n.path.root(&n.commitment),
            meta(&store).unwrap().frontier.root
        );
    }
    // Never above the cap, and no trace of the attempt.
    let before = store.clone();
    let more = amount(SUPPLY_CAP_MICRO - paid + 1);
    assert_eq!(
        deposit_public(&mut store, &owner, more, &[1; 24]),
        Err(PoolError::Turnstile)
    );
    assert_eq!(store, before);
}

/// The slow, obvious tree the real one is compared with: all leaves of
/// one tree and every node above them.
#[derive(Debug, Clone)]
struct WalletTree {
    levels: Vec<Vec<Digest>>,
}

impl WalletTree {
    fn new() -> Self {
        Self {
            levels: vec![Vec::new(); DEPTH + 1],
        }
    }
    fn count(&self) -> u32 {
        self.levels.first().map_or(0, |l| l.len() as u32)
    }
    fn append(&mut self, leaf: Digest) -> bool {
        if self.count() >= CAPACITY {
            return false;
        }
        let mut index = self.count() as usize;
        let mut current = leaf;
        for (blank, level) in empty().iter().zip(self.levels.iter_mut()) {
            if index < level.len() {
                level[index] = current;
            } else {
                level.push(current);
            }
            current = if index % 2 == 1 {
                node(&level[index - 1], &current)
            } else {
                node(&current, blank)
            };
            index /= 2;
        }
        true
    }
    fn root(&self) -> Digest {
        self.levels
            .get(DEPTH)
            .and_then(|l| l.first())
            .copied()
            .unwrap_or(empty()[DEPTH])
    }
    fn leaf(&self, position: u32) -> Option<&Digest> {
        self.levels.first()?.get(position as usize)
    }
    fn path(&self, position: u32) -> Option<[Digest; DEPTH]> {
        self.leaf(position)?;
        let mut path = [[0; 32]; DEPTH];
        for (i, (out, (level, blank))) in path
            .iter_mut()
            .zip(self.levels.iter().zip(empty()))
            .enumerate()
        {
            let sibling = (position as usize >> i) ^ 1;
            *out = level.get(sibling).copied().unwrap_or(*blank);
        }
        Some(path)
    }
}

#[test]
fn a_stop_holds_for_its_version_only() {
    let mut store = MemoryStore::default();
    let tx = a_tx(SHIELD, &a_body(1, [1, 2], 0, empty()[DEPTH], 5), 0, 10_000);
    check(&store, &tx).unwrap();
    stop(&mut store, 7, TxHash([9; 32]), Accepted::Second).unwrap();
    let record = stopped(&store).unwrap().unwrap();
    assert_eq!(Stop::from_bytes(&record.to_bytes()), Ok(record));
    assert_eq!(check(&store, &tx).unwrap_err(), PoolError::Stopped);
    // Other modules may still pay in: no proof is involved.
    on_block(&mut store).unwrap();
    deposit_public(&mut store, &[3; 32], amount(5), &[4; 24]).unwrap();
    // The corrected program.
    let old = Stop {
        version: VERSION - 1,
        ..record
    };
    store.put(stop_key(), old.to_bytes()).unwrap();
    assert_eq!(stopped(&store), Ok(None));
    check(&store, &tx).unwrap();
    store.put(stop_key(), vec![1]).unwrap();
    assert_eq!(check(&store, &tx).unwrap_err(), PoolError::State);
}

#[test]
fn a_pool_transaction_must_expire_within_a_day_of_blocks() {
    let mut tx = Tx::new(GenesisHash([0; 32]), Payload::Transfer, vec![], vec![], Amount::ZERO, 0);
    assert!(check_expiry(10, &tx).is_err());
    tx.valid_until = 10 + MAX_VALIDITY;
    assert!(check_expiry(10, &tx).is_ok());
    tx.valid_until += 1;
    assert!(check_expiry(10, &tx).is_err());
    tx.valid_until = 1;
    assert!(check_expiry(10, &tx).is_ok(), "the ledger refuses what has expired");
}
