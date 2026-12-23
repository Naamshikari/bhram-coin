//! Random histories: money is conserved, replay is exact, and no byte
//! of a transaction or block can be changed unnoticed.
mod common;
use bhram_core::*;
use bhram_ledger::params::*;
use bhram_ledger::*;
use common::*;
use std::sync::Arc;

const EPOCH: u64 = 5 * HEARTBEAT_MS;

/// A random but mostly sensible history. Refused candidates are simply
/// left out by the block builder.
fn history(seed: u64, blocks: usize) -> Chain {
    let mut r = Rng(seed);
    let mut c = Chain::new(1 + r.below(7) as u8, EPOCH);
    let wallets: Vec<Arc<KeyPair>> = (0..6).map(|i| key(3, i)).collect();
    let validators: Vec<Arc<KeyPair>> = (0..4).map(|i| key(5, i)).collect();
    c.signers.extend(validators.iter().cloned());
    // Two wallets start rich enough to bond.
    for round in 0..10 {
        let txs: Vec<Tx> = (0..4)
            .map(|i| c.faucet_n(&key(9, i), bhram(100), round))
            .collect();
        c.block(MIN_BLOCK_MS, &txs);
    }
    for i in 0..4 {
        let from = key(9, i);
        let tx = c.pay(&from, &wallets[i as usize / 2], 999 * MICRO_PER_BHRAM);
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    for _ in 0..blocks {
        let mut txs = Vec::new();
        for _ in 0..r.below(5) {
            let w = &wallets[r.below(6) as usize];
            let v = &validators[r.below(4) as usize];
            let stakes = c.ledger.stake_info();
            let releases: Vec<(OwnerCommit, Hash32, u64)> = c
                .ledger
                .validator_info()
                .iter()
                .flat_map(|v| v.unbonding.iter().map(|u| (v.owner, u.id, u.amount)))
                .chain(stakes.iter().map(|s| (s.owner, s.id, s.amount)))
                .collect();
            let owner = |o: OwnerCommit| wallets.iter().find(|w| w.commit() == o);
            let tx = match r.below(12) {
                0..=2 => c.faucet(w, bhram(100)),
                3..=5 => c.pay(w, &wallets[r.below(6) as usize], 1 + r.below(150_000_000)),
                6 => c.bond(
                    &wallets[r.below(2) as usize],
                    v,
                    amt(r.below(1_500 * MICRO_PER_BHRAM) + 600 * MICRO_PER_BHRAM),
                ),
                7 => c.act(
                    w,
                    Payload::Stake {
                        owner: w.commit(),
                        amount: amt(1 + r.below(200 * MICRO_PER_BHRAM)),
                    },
                    &[],
                    &[],
                ),
                8 if !stakes.is_empty() => {
                    let s = &stakes[r.below(stakes.len() as u64) as usize];
                    let Some(o) = owner(s.owner) else { continue };
                    let d = key(7, 0);
                    if s.duty.is_none() {
                        let p = Payload::DutyKey {
                            stake: s.id,
                            key: d.commit(),
                        };
                        txs.push(c.act(o, p, &[], &[]));
                        continue;
                    }
                    match c.duty(&d, s.id) {
                        Some(t) if r.below(4) > 0 => t,
                        _ => c.act(o, Payload::Unstake { id: s.id }, &[], &[]),
                    }
                }
                9 => {
                    let infos = c.ledger.validator_info();
                    let bonded: Vec<_> = infos.iter().filter(|v| v.bond > 0).collect();
                    if bonded.is_empty() {
                        continue;
                    }
                    let b = bonded[r.below(bonded.len() as u64) as usize];
                    let Some(o) = owner(b.owner) else { continue };
                    if r.below(3) == 0 {
                        let new = key(8, r.below(20) as u8);
                        if !c.signers.iter().any(|k| k.commit() == new.commit()) {
                            c.signers.push(new.clone());
                        }
                        c.act(
                            o,
                            Payload::RotateKey {
                                validator: b.key,
                                new_validator: new.commit(),
                                chain: c.chain_for(&new),
                            },
                            &[],
                            &[&new],
                        )
                    } else {
                        c.act(
                            o,
                            Payload::Unbond {
                                validator: b.key,
                                amount: amt(b.bond),
                            },
                            &[],
                            &[],
                        )
                    }
                }
                10 if !releases.is_empty() => {
                    let (o, id, a) = releases[r.below(releases.len() as u64) as usize];
                    let Some(o) = owner(o) else { continue };
                    c.signed(
                        Payload::Withdraw { id },
                        vec![],
                        vec![(o.commit(), a.saturating_sub(1000).max(1))],
                        1000,
                        &[o],
                    )
                }
                11 if r.below(4) == 0 && c.ledger.height() > 0 => c.double(v, c.ledger.height()),
                _ => c.faucet(w, amt(1 + r.below(100 * MICRO_PER_BHRAM))),
            };
            txs.push(tx);
        }
        // Now and then a week passes, or no release would ever be due.
        let gap = if r.below(15) == 0 {
            unbonding_ms(c.genesis.epoch_ms)
        } else if txs.is_empty() || r.below(2) == 0 {
            HEARTBEAT_MS + r.below(5_000)
        } else {
            MIN_BLOCK_MS + r.below(3_000)
        };
        if let (Some(b), _) = c.build(gap, &txs) {
            c.push(b); // audits every bucket
        }
    }
    c
}

#[test]
fn random_histories_conserve_money_and_replay_to_the_same_root() {
    let (mut kinds, mut epochs) = ([0usize; 23], 0);
    for seed in 0..40 {
        let c = history(seed, 90);
        let mut again = Ledger::genesis(&c.genesis).unwrap();
        for (b, _) in &c.blocks {
            // Through bytes, as another node would get it.
            let b = Block::from_bytes(&b.to_bytes()).unwrap();
            let r = again.apply_block(&b, Parent::Proven).unwrap();
            assert_eq!(r.state_root, b.header.state_root, "seed {seed}");
            b.txs
                .iter()
                .for_each(|t| kinds[t.kind().number() as usize] += 1);
        }
        assert_eq!(again.state_root(), c.ledger.state_root());
        assert_eq!(again.snapshot(), c.ledger.snapshot());
        let s = c.ledger.supply();
        assert_eq!(s.issued + s.remaining, s.cap);
        assert_eq!(
            s.issued,
            s.in_notes + s.bonded + s.staked + s.insurance + s.fees_this_epoch + s.burned
        );
        epochs += c.ledger.epoch();
    }
    println!("transactions by kind {kinds:?}, epochs {epochs}");
    // Every kind the ledger has must have really happened.
    for (k, n) in kinds.iter().enumerate().filter(|(k, _)| *k < 10 || *k == 22) {
        assert!(*n > 0, "kind {k} never ran");
    }
}

/// The law kernel refuses no honest block, or the network would stand
/// still: `push` fails if it does. Long: `cargo test -- --ignored`.
#[test]
#[ignore = "about ten minutes on eight threads"]
fn many_random_histories_break_no_law() {
    let next = std::sync::atomic::AtomicU64::new(1_000);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= 2_600 {
                    break;
                }
                let c = std::panic::catch_unwind(|| history(seed, 90));
                assert!(c.is_ok(), "seed {seed}");
            });
        }
    });
}

/// Seed-free form of what the random run found: bonded and caught cheating in
/// one block. The proof is good, so the block is, and the bond is gone.
#[test]
fn a_cheater_can_bond_and_be_caught_in_one_block() {
    let mut c = Chain::new(2, EPOCH);
    let (w, v) = (key(3, 0), key(5, 0));
    c.fund(&w, 10);
    let burned = c.ledger.supply().burned;
    let bond = c.bond(&w, &v, bhram(900));
    let proof = c.double(&v, c.ledger.height());
    let r = c.block(MIN_BLOCK_MS, &[bond, proof]);
    assert_eq!(r.txs.len(), 2);
    assert_eq!(c.ledger.supply().burned, burned + bhram(900).micro());
}

#[test]
fn snapshots_restore_exactly_and_forged_ones_do_not() {
    let c = history(7, 50);
    let (last, _) = c.blocks.last().unwrap();
    let bytes = c.ledger.snapshot();
    let mut l = Ledger::restore(&c.genesis, &bytes, &last.header).unwrap();
    assert_eq!(l.state_root(), c.ledger.state_root());
    assert_eq!(l.tip(), c.ledger.tip());
    let (next, _) = c.build(HEARTBEAT_MS, &[]);
    l.apply_block(&next.unwrap(), Parent::Proven).unwrap();
    let mut r = Rng(1);
    for _ in 0..400 {
        let mut bad = bytes.clone();
        let i = r.below(bad.len() as u64) as usize;
        bad[i] ^= 1 << r.below(8);
        assert!(
            Ledger::restore(&c.genesis, &bad, &last.header).is_err(),
            "byte {i}"
        );
    }
    assert!(Ledger::restore(&c.genesis, &bytes[..bytes.len() - 1], &last.header).is_err());
}

/// Flip a bit in every byte of one transaction of each kind.
#[test]
fn no_byte_of_a_transaction_can_change() {
    let mut c = Chain::new(2, EPOCH);
    let (a, v) = (key(3, 0), key(5, 0));
    c.fund(&a, 10);
    c.fund(&key(3, 1), 1);
    let tx = c.pay(&key(3, 1), &a, 50 * MICRO_PER_BHRAM);
    c.block(MIN_BLOCK_MS, &[tx]);
    let stake = c.act(
        &a,
        Payload::Stake {
            owner: a.commit(),
            amount: bhram(20),
        },
        &[],
        &[],
    );
    let id = Hash32(stake.hash().0);
    let mut txs = vec![
        c.faucet(&key(3, 9), bhram(3)),
        c.pay(&a, &key(3, 5), 77),
        c.bond(&a, &v, bhram(1000)),
        stake.clone(),
        c.double(&key(1, 0), 1),
    ];
    let ledger = c.ledger.clone();
    c.block(MIN_BLOCK_MS, &[stake]);
    c.bind(&a, id, &key(7, 0));
    c.until_epoch(1);
    let later = c.ledger.clone();
    let p = Payload::DutyKey {
        stake: id,
        key: key(7, 0).commit(),
    };
    txs.push(c.act(&a, p, &[], &[]));
    txs.push(c.duty(&key(7, 0), id).unwrap());
    txs.push(c.act(&a, Payload::Unstake { id }, &[], &[]));
    let mut flips = 0;
    for tx in &txs {
        let l = if ledger.check_tx(tx).is_ok() {
            &ledger
        } else {
            &later
        };
        l.check_tx(tx).unwrap();
        let bytes = tx.to_bytes();
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 1 << (i % 8);
            flips += 1;
            if let Ok(t) = Tx::from_bytes(&bad) {
                assert!(l.check_tx(&t).is_err(), "{:?} byte {i}", tx.kind());
            }
        }
    }
    println!("{flips} altered transactions refused");
}

#[test]
fn no_byte_of_a_block_can_change() {
    let mut c = Chain::new(4, EPOCH);
    let a = key(3, 0);
    c.fund(&a, 1);
    let tx = c.pay(&a, &key(3, 1), 9);
    let (b, _) = c.build(MIN_BLOCK_MS, &[tx]);
    let b = b.unwrap();
    let id = b.hash();
    let bytes = b.to_bytes();
    for i in 0..bytes.len() {
        let mut bad = bytes.clone();
        bad[i] ^= 1 << (i % 8);
        if let Ok(x) = Block::from_bytes(&bad) {
            assert!(x.hash() != id, "byte {i}: same id, other content");
            // Only the proposer's name and the time are free choices;
            // the seats check those, and the id covers them.
            if let Ok((l, _)) = c.ledger.after_block(&x, Parent::Signed(c.sigs().as_ref())) {
                assert_ne!(l.tip(), id);
            }
        }
    }
}
