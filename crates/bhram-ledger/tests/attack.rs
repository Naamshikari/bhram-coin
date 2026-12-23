//! Attacks that once worked, see docs/reviews/ATTACK-LEDGER.md.
mod common;
use bhram_core::*;
use bhram_ledger::params::*;
use bhram_ledger::*;
use common::*;

const EPOCH: u64 = 10 * HEARTBEAT_MS;

fn budget(by: &KeyPair) -> Lock {
    let mut payees: Vec<_> = (0..16u8).map(|i| OwnerCommit([i + 1; 32])).collect();
    payees.sort();
    Lock::Allowance(Allowance {
        spender: by.commit(),
        limit: amt(1),
        period_ms: Lock::MIN_PERIOD_MS,
        start_ms: 1,
        expires_at_ms: Some(2),
        payees,
        revocable: true,
        period: 0,
        spent: Amount::ZERO,
    })
}
fn end(c: &Chain) -> u64 {
    c.ledger.time_ms() + 600_000
}
/// One note of `a` into `n` notes under `lock`, and the change.
fn scatter(c: &Chain, a: &KeyPair, n: usize, lock: Option<Lock>, fee: u64) -> Tx {
    let note = c.ledger.notes_of(&a.commit())[0].clone();
    let owner = a.commit();
    let small = TxOut { value: amt(1), owner, lock };
    let mut outputs = vec![small; n];
    let value = amt(note.value.micro() - n as u64 - fee);
    outputs.push(TxOut { value, owner, lock: None });
    let inputs = vec![TxIn { note: note.id, unlock: Unlock::Key }];
    let mut tx = Tx::new(c.net(), Payload::Transfer, inputs, outputs, amt(fee), end(c));
    tx.sign(a).unwrap();
    tx
}

/// L1: what stays in every node's memory is paid for by its size.
#[test]
fn state_that_stays_is_paid_by_its_size() {
    let mut c = Chain::new(1, EPOCH);
    let a = key(3, 0);
    c.fund(&a, 1);
    // An ordinary payment, also to two people at once: the smallest fee.
    for n in [1, 2] {
        c.ledger.check_tx(&scatter(&c, &a, n, None, MIN_FEE_MICRO)).unwrap();
    }
    for (n, lock) in [(3, None), (63, None), (63, Some(budget(&a)))] {
        let tx = scatter(&c, &a, n, lock.clone(), MIN_FEE_MICRO);
        let kept: usize = tx.output_notes().iter().map(|n| n.to_bytes().len()).sum();
        // One plain note goes, two are free.
        let least = MIN_FEE_MICRO + (kept as u64 - 3 * 73) * STATE_BYTE_MICRO;
        assert_eq!(c.why(&tx), Error::FeeTooSmall { least });
        assert!(c.ledger.check_tx(&scatter(&c, &a, n, lock.clone(), least - 1)).is_err());
        c.ledger.check_tx(&scatter(&c, &a, n, lock, least)).unwrap();
    }
    // Cleaning up costs nothing extra.
    let tx = scatter(&c, &a, 40, None, 100_000);
    c.block(MIN_BLOCK_MS, &[tx]);
    let all = c.pay(&a, &a, 1);
    assert!(all.inputs.len() > 40 && all.fee.micro() == MIN_FEE_MICRO);
    c.block(MIN_BLOCK_MS, &[all]);
}

/// L4: free claims take little room, and the faucet ends (the end itself
/// is tested beside the rule, in `transactions.rs`).
#[test]
fn free_claims_do_not_fill_a_block() {
    let c = Chain::new(1, EPOCH);
    let who: Vec<_> = (0..64u8)
        .map(|i| KeyPair::device(&[i + 1; 32], KeyRole::Wallet).unwrap())
        .collect();
    let claims: Vec<Tx> = who.iter().map(|k| c.faucet_n(k, amt(1), 0)).collect();
    let (b, refused) = c.build(MIN_BLOCK_MS, &claims);
    assert_eq!((b.unwrap().txs.len(), refused.len()), (10, 0));
}

/// L6: signatures are outside the id, so nobody may add his own.
#[test]
fn a_stranger_cannot_add_its_signature() {
    let mut c = Chain::new(1, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 1);
    let v = key(5, 0);
    let stranger = KeyPair::device(&[9; 32], KeyRole::Wallet).unwrap();
    for mut tx in [c.pay(&a, &b, 5), c.bond(&a, &v, bhram(99)), c.faucet(&a, bhram(1))] {
        let id = tx.hash();
        tx.sign(&stranger).unwrap();
        assert_eq!(tx.hash(), id);
        assert!(tx.check(&c.net()).is_ok(), "each signature is good");
        let why = c.why(&tx);
        assert!(matches!(why, Error::Core(CoreError::Rule(_)) | Error::TooSmall), "{why:?}");
    }
    // Every member of a shared note may sign, also more than it needs.
    let mut members = vec![a.commit(), b.commit(), stranger.commit()];
    members.sort();
    let owner = Lock::multi_key_owner(2, &members);
    let lock = Some(Lock::MultiKey { threshold: 2, members });
    let from = c.ledger.notes_of(&a.commit())[0].clone();
    let (net, end) = (c.net(), end(&c));
    let one = |note, owner, lock, value| {
        let inputs = vec![TxIn { note, unlock: Unlock::Key }];
        let outputs = vec![TxOut { value: amt(value), owner, lock }];
        Tx::new(net, Payload::Transfer, inputs, outputs, amt(MIN_FEE_MICRO), end)
    };
    let value = from.value.micro() - MIN_FEE_MICRO;
    let mut put = one(from.id, owner, lock, value);
    put.sign(&a).unwrap();
    let mut take = one(put.output_notes()[0].id, b.commit(), None, value - MIN_FEE_MICRO);
    for k in [a.as_ref(), b.as_ref(), &stranger] {
        take.sign(k).unwrap();
    }
    c.block(MIN_BLOCK_MS, &[put]);
    c.ledger.check_tx(&take).unwrap();
}

/// L9: every value the old chain showed is public.
#[test]
fn a_restarted_network_does_not_repeat_its_randomness() {
    let old = Chain::new(1, EPOCH);
    let mut again = old.genesis.clone();
    again.time_ms += 60_000;
    assert!(matches!(again.validate(), Err(Error::Genesis(_))));
    // New cards: another number and other values.
    let k = key(1, 0);
    let made = |number| secret(&k, number, 1).reveal(1).unwrap();
    again.validators[0].chain = *secret(&k, chain_number(again.time_ms), 1).public();
    again.validate().unwrap();
    assert_ne!(made(chain_number(again.time_ms)), made(FIRST));
    // Nor can a chain from before the start be registered later.
    let mut c = Chain::new(1, EPOCH);
    let (w, v) = (key(4, 0), key(5, 0));
    c.fund(&w, 2);
    let chain = LeaderChain { number: FIRST - 1, ..c.chain_for(&v) };
    let p = Payload::Bond { validator: v.commit(), owner: w.commit(), amount: bhram(100), chain };
    assert!(matches!(c.why(&c.act(&w, p, &[], &[&v])), Error::LeaderChain(_)));
}

/// L12.
#[test]
fn a_genesis_file_names_at_most_seven_starters_who_can_vote() {
    let mut g = Chain::new(1, EPOCH).genesis;
    let first = g.validators[0].clone();
    let one = |i| GenesisValidator { keys: key(1, i).public().clone(), ..first.clone() };
    g.validators = (0..8u8).map(one).collect();
    assert!(g.validate().is_err());
    g.validators.pop();
    g.validate().unwrap();
    g.validators[0].keys = key(3, 0).public().clone();
    assert!(g.validate().is_err(), "a wallet key cannot vote");
}
