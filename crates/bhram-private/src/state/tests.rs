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
/// The first block of the next minute.
fn next_minute(store: &mut MemoryStore) {
    let m = meta(store).unwrap();
    on_block(store, m.since_height + 1, (m.minute + 1) * ANCHOR_MS).unwrap();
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
        END_MS,
    )
}

#[derive(Debug, Clone)]
enum Op {
    In(u64),
    Private(u64),
    Out(u64, u64),
    Block,
    Minute,
}
fn op() -> impl Strategy<Value = Op> {
    // Mostly small, sometimes the extremes.
    let v = || prop_oneof![4 => 1u64..5_000_000, 1 => Just(SUPPLY_CAP_MICRO), 1 => 1u64..=SUPPLY_CAP_MICRO];
    let fee = || proptest::sample::select(FEE_STEPS.to_vec());
    prop_oneof![
        v().prop_map(Op::In),
        fee().prop_map(Op::Private),
        (v(), fee()).prop_map(|(v, f)| Op::Out(v.min(SUPPLY_CAP_MICRO - f), f)),
        Just(Op::Block),
        Just(Op::Minute)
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
                Op::Block => { on_block(&mut store, m.since_height + 1, m.minute * ANCHOR_MS + 1).unwrap(); prop_assert_eq!(meta(&store).unwrap(), m); continue; }
                Op::Minute => { next_minute(&mut store); continue; }
                Op::In(v) => (SHIELD, v, 10_000),
                Op::Private(fee) => (TRANSFER, 0, fee),
                Op::Out(v, fee) => (UNSHIELD, v, fee),
            };
            let deposit = if kind == SHIELD { v } else { 0 };
            let body = a_body(n as u64, [a, b], m.anchor_tree, m.anchor.root, deposit);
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
fn only_the_roots_of_each_minute_are_accepted_for_the_window_and_then_forgotten() {
    let mut store = MemoryStore::default();
    let mut roots = vec![];
    assert!(knows_root(&store, 0, &empty()[DEPTH]));
    assert!(!knows_root(&store, 1, &empty()[DEPTH]));
    for n in 0..u64::from(ROOT_WINDOW) + 50 {
        apply(&mut store, &free(&plain(2 * n))).unwrap();
        let between = meta(&store).unwrap();
        // More blocks in the same minute make no root usable.
        on_block(
            &mut store,
            between.since_height + 1,
            between.minute * ANCHOR_MS + 59_999,
        )
        .unwrap();
        assert!(!knows_root(&store, 0, &between.frontier.root));
        apply(&mut store, &free(&plain(2 * n + 1))).unwrap();
        next_minute(&mut store);
        // A minute without payments adds no root.
        next_minute(&mut store);
        let m = meta(&store).unwrap();
        assert_eq!((m.anchor_tree, &m.anchor, m.roots), (0, &m.frontier, n + 1));
        assert!(!knows_root(&store, 0, &between.frontier.root));
        roots.push(m.anchor.root);
        assert!(knows_root(&store, 0, roots.last().unwrap()));
    }
    for (i, r) in roots.iter().enumerate() {
        assert_eq!(knows_root(&store, 0, r), i >= 50, "root {i}");
    }
    // The state is the nullifiers, one record, and the window twice.
    assert_eq!(
        store.0.len(),
        4 * roots.len() + 1 + 2 * ROOT_WINDOW as usize
    );
    assert!(!knows_root(&store, 1, &roots[100]));
}

/// The fee goes up while the places are taken and comes down after.
#[test]
fn the_fee_follows_how_full_the_blocks_are() {
    let mut store = MemoryStore::default();
    let mut n = 0;
    let mut minute = |store: &mut MemoryStore, blocks: u64, payments: u64| {
        for _ in 0..payments {
            n += 1;
            apply(store, &free(&plain(n))).unwrap();
        }
        let m = meta(store).unwrap();
        on_block(store, m.since_height + blocks, (m.minute + 1) * ANCHOR_MS).unwrap();
        meta(store).unwrap().fee().micro()
    };
    assert_eq!(meta(&store).unwrap().fee().micro(), 10_000);
    // Of 30 places in two blocks: 22 are too few to go up, 23 enough.
    assert_eq!(minute(&mut store, 2, 22), 10_000);
    assert_eq!(minute(&mut store, 2, 23), 40_000);
    assert_eq!(minute(&mut store, 1, 15), 160_000);
    assert_eq!(minute(&mut store, 1, 8), 160_000);
    assert_eq!(minute(&mut store, 1, 15), 640_000);
    assert_eq!(minute(&mut store, 1, 15), 640_000);
    assert_eq!(minute(&mut store, 1, 4), 640_000);
    assert_eq!(minute(&mut store, 1, 3), 160_000);
    assert_eq!(minute(&mut store, 40, 0), 40_000);
    assert_eq!(minute(&mut store, 40, 0), 10_000);
    assert_eq!(minute(&mut store, 40, 0), 10_000);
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
    assert!(knows_root(&store, 0, &meta(&store).unwrap().frontier.root));
    let full = meta(&store).unwrap();
    assert!(full.frontier.is_full() && full.tree == 0);
    assert!(!full.frontier.clone().append([1; 32]));
    next_minute(&mut store);
    apply(&mut store, &free(&plain(2))).unwrap();
    let next = meta(&store).unwrap();
    assert_eq!((next.tree, next.frontier.count), (1, 2));
    // The full tree's root outlives any window.
    for n in 3..u64::from(ROOT_WINDOW) + 9 {
        next_minute(&mut store);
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
    let mut then: Vec<(Frontier, Vec<Path>)> = vec![];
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
        // Taken back to any earlier moment, each path is what it was then.
        for (f, old) in &then {
            for (p, path) in paths.iter().enumerate() {
                assert_eq!(path.back_to(f).as_ref(), old.get(p));
            }
        }
        then.push((f.clone(), paths.clone()));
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
        assert!(w.settle(&m) && o.settle(&m));
        // Nodes find it again for their list.
        assert_eq!(public_deposit(&store, m.payments - 1), Some(c.clone()));
        assert_eq!(public_deposit(&store, m.payments), None);
        assert_eq!(w.ready().count() as u64, m.payments - 1);
        next_minute(&mut store);
        assert!(w.settle(&meta(&store).unwrap()));
        assert_eq!(w.ready().count() as u64, m.payments);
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
    next_minute(&mut store);
    deposit_public(&mut store, &[3; 32], amount(5), &[4; 24]).unwrap();
    // The corrected program.
    let old = Stop {
        version: VERSION - 1,
        ..record
    };
    store.put(stop_key(), old.to_bytes()).unwrap();
    assert_eq!(stopped(&store), Ok(None));
    // An older program after a newer one was stopped: it is stopped too.
    let new = Stop {
        version: VERSION + 1,
        ..record
    };
    store.put(stop_key(), new.to_bytes()).unwrap();
    assert_eq!(stopped(&store), Ok(Some(new)));
    store.put(stop_key(), old.to_bytes()).unwrap();
    check(&store, &tx).unwrap();
    store.put(stop_key(), vec![1]).unwrap();
    assert_eq!(check(&store, &tx).unwrap_err(), PoolError::State);
}

/// Someone who sends a great many tiny notes slows nothing down.
#[test]
fn a_wallet_full_of_dust_still_chooses_and_loads() {
    use crate::wallet::PoolWallet;
    let words = bhram_core::Mnemonic::from_entropy(&[1; 32]).unwrap();
    let key = crate::SpendingKey::from_mnemonic(&words, "", 0);
    let mut one = PoolWallet::for_new_keys(key.viewing_key().clone());
    let mut store = MemoryStore::default();
    for v in 1..=60 {
        let c = deposit_public(&mut store, &key.address().owner, amount(v), &[1; 24]).unwrap();
        one.apply_compact(&c);
    }
    next_minute(&mut store);
    assert!(one.settle(&meta(&store).unwrap()));
    // Against trying every pair.
    for need in [1, 59, 60, 61, 62, 90, 118, 119, 120, 1_000] {
        let mut skip = std::collections::BTreeSet::new();
        for _ in 0..8 {
            let values: Vec<u64> = one
                .ready()
                .filter(|n| !skip.contains(&n.nullifier))
                .map(|n| n.secret.value)
                .collect();
            let single = values.iter().copied().filter(|v| *v >= need).min();
            let pair = (0..values.len())
                .flat_map(|i| (0..i).map(move |j| (i, j)))
                .map(|(i, j)| values[i] + values[j])
                .filter(|v| *v >= need)
                .min();
            let got = one.choose(amount(need), &skip);
            let sum = got
                .as_ref()
                .map(|n| n.iter().map(|n| n.secret.value).sum::<u64>());
            assert_eq!(sum, single.or(pair), "{need}");
            skip.extend(got.iter().flatten().map(|n| n.nullifier));
        }
    }
    let many = one.with_dust(200_000);
    let start = std::time::Instant::now();
    assert!(many.choose(amount(1_000), &Default::default()).is_none());
    assert_eq!(
        many.choose(amount(119), &Default::default()).unwrap().len(),
        2
    );
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}
