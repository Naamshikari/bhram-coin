//! The gate, lock by lock, with really signed transactions.
use bhram_core::hash::sha3_256;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::*;
use bhram_script::GateError::*;
use bhram_script::*;
use std::result::Result;

const NET: GenesisHash = GenesisHash([7; 32]);
const T: u64 = 1_800_000_000_000;
const FEE: u64 = MIN_FEE_MICRO;

fn key(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap()
}
fn amt(m: u64) -> Amount {
    Amount::from_micro(m).unwrap()
}
fn note(n: u8, owner: OwnerCommit, value: u64, lock: Option<Lock>) -> Note {
    if let Some(l) = &lock {
        l.check(&owner).unwrap();
    }
    Note {
        id: NoteId([n; 32]),
        value: amt(value),
        owner,
        lock,
    }
}
fn out(owner: OwnerCommit, m: u64) -> TxOut {
    TxOut {
        value: amt(m),
        owner,
        lock: None,
    }
}
fn at(time_ms: u64) -> BlockContext {
    BlockContext { height: 1, time_ms }
}
/// Spend `notes`; the fee comes out of them. Passes the stateless rules.
fn spend(notes: &[(&Note, Unlock)], outputs: Vec<TxOut>, signers: &[&KeyPair]) -> Tx {
    let inputs = notes
        .iter()
        .map(|(n, u)| TxIn {
            note: n.id,
            unlock: u.clone(),
        })
        .collect();
    let mut tx = Tx::new(NET, Payload::Transfer, inputs, outputs, amt(FEE), 0);
    for k in signers {
        tx.sign(k).unwrap();
    }
    tx.check(&NET).unwrap();
    let ins = Amount::sum(notes.iter().map(|(n, _)| n.value)).unwrap();
    assert_eq!(
        tx.total_out().unwrap(),
        ins,
        "test transaction must balance"
    );
    tx
}
fn gate(n: &Note, u: Unlock, to: &KeyPair, by: &[&KeyPair], time: u64) -> Result<(), GateError> {
    let tx = spend(&[(n, u)], vec![out(to.commit(), n.value.micro() - FEE)], by);
    check_spends(&tx, std::slice::from_ref(n), &at(time), |c| *c)
}
/// Shorter secrets are filled up: 32 bytes is the only length there is.
fn claim(s: &[u8]) -> Unlock {
    let mut preimage = s.to_vec();
    preimage.resize(32, 0);
    Unlock::Claim { preimage }
}

#[test]
fn plain_notes_need_their_owner() {
    let (a, b) = (key(1), key(2));
    let n = note(1, a.commit(), 10_000, None);
    assert_eq!(gate(&n, Unlock::Key, &b, &[&a], T), Ok(()));
    assert_eq!(gate(&n, Unlock::Key, &b, &[&b], T), Err(NotSigned));
    for u in [Unlock::Refund, Unlock::Draw, claim(b"x")] {
        assert_eq!(gate(&n, u, &b, &[&a], T), Err(WrongUnlock));
    }
}

#[test]
fn a_locked_note_cannot_ride_along_as_a_plain_one() {
    let a = key(1);
    let plain = note(1, a.commit(), 10_000, None);
    let locked = note(
        2,
        a.commit(),
        10_000,
        Some(Lock::Timelock { unlock_at_ms: T }),
    );
    let tx = spend(
        &[(&plain, Unlock::Key), (&locked, Unlock::Key)],
        vec![out(a.commit(), 20_000 - FEE)],
        &[&a],
    );
    let notes = [plain.clone(), locked.clone()];
    assert_eq!(check_spends(&tx, &notes, &at(T - 1), |c| *c), Err(TooEarly));
    assert_eq!(check_spends(&tx, &notes, &at(T), |c| *c), Ok(()));
    // Records that are not exactly the inputs are refused.
    assert_eq!(
        check_spends(&tx, &notes[..1], &at(T), |c| *c),
        Err(NotesDoNotMatch)
    );
    let swapped = [locked, plain];
    assert_eq!(
        check_spends(&tx, &swapped, &at(T), |c| *c),
        Err(NotesDoNotMatch)
    );
}

#[test]
fn timelock() {
    let (a, b) = (key(1), key(2));
    let n = note(
        1,
        a.commit(),
        10_000,
        Some(Lock::Timelock { unlock_at_ms: T }),
    );
    assert_eq!(gate(&n, Unlock::Key, &b, &[&a], T - 1), Err(TooEarly));
    assert_eq!(gate(&n, Unlock::Key, &b, &[&a], T), Ok(()));
    assert_eq!(gate(&n, Unlock::Key, &b, &[&b], T), Err(NotSigned));
}

#[test]
fn hashlock_pays_the_named_recipient_then_refunds() {
    let (to, from, other) = (key(1), key(2), key(3));
    let n = note(
        1,
        to.commit(),
        10_000,
        Some(Lock::Hashlock {
            hash: sha3_256(b"open sesame, 32 bytes, no less.."),
            refund_to: from.commit(),
            refund_at_ms: T,
        }),
    );
    let s = || claim(b"open sesame, 32 bytes, no less..");
    assert_eq!(gate(&n, s(), &to, &[&to], T - 1), Ok(()));
    assert_eq!(
        gate(&n, claim(b"open"), &to, &[&to], T - 1),
        Err(WrongSecret)
    );
    // Knowing the secret is not enough: it is public once broadcast.
    assert_eq!(gate(&n, s(), &other, &[&other], T - 1), Err(NotSigned));
    assert_eq!(gate(&n, s(), &from, &[&from], T - 1), Err(NotSigned));
    assert_eq!(
        gate(&n, Unlock::Refund, &from, &[&from], T - 1),
        Err(TooEarly)
    );
    // At the deadline exactly one side can spend.
    assert_eq!(gate(&n, s(), &to, &[&to], T), Err(TooLate));
    assert_eq!(gate(&n, Unlock::Refund, &from, &[&from], T), Ok(()));
    assert_eq!(gate(&n, Unlock::Refund, &to, &[&to], T), Err(NotSigned));
    assert_eq!(
        gate(&n, Unlock::Key, &to, &[&to, &from], T),
        Err(WrongUnlock)
    );
}

#[test]
fn multi_key() {
    let ks: Vec<KeyPair> = (1..=3).map(key).collect();
    let mut members: Vec<OwnerCommit> = ks.iter().map(KeyPair::commit).collect();
    members.sort();
    let owner = Lock::multi_key_owner(2, &members);
    let lock = Lock::MultiKey {
        threshold: 2,
        members,
    };
    let n = note(1, owner, 10_000, Some(lock));
    let out = key(9);
    let go = |by: &[&KeyPair]| gate(&n, Unlock::Key, &out, by, T);
    assert_eq!(go(&[&ks[0]]), Err(TooFewSigners));
    assert_eq!(go(&[&ks[0], &out]), Err(TooFewSigners));
    assert_eq!(go(&[&ks[0], &ks[2]]), Ok(()));
    assert_eq!(go(&[&ks[0], &ks[1], &ks[2]]), Ok(()));
}

const DAY: u64 = 86_400_000;
fn allowance(owner: &KeyPair, spender: &KeyPair, value: u64, revocable: bool) -> Note {
    note(
        1,
        owner.commit(),
        value,
        Some(Lock::Allowance(Allowance {
            spender: spender.commit(),
            limit: amt(10_000),
            period_ms: DAY,
            start_ms: T,
            expires_at_ms: None,
            payees: vec![],
            revocable,
            period: 0,
            spent: Amount::ZERO,
        })),
    )
}
/// Draw `take` in all, fee included, and give the next note.
fn take(n: &Note, spender: &KeyPair, take: u64, time: u64) -> Result<Option<Note>, GateError> {
    let rest = draw(n, amt(take), time)?;
    let mut outs: Vec<TxOut> = rest.iter().cloned().collect();
    outs.push(out(spender.commit(), take - FEE));
    let tx = spend(&[(n, Unlock::Draw)], outs, &[spender]);
    check_spends(&tx, std::slice::from_ref(n), &at(time), |c| *c)?;
    Ok(rest.map(|_| tx.output_notes().remove(0)))
}

#[test]
fn allowance_over_several_periods() {
    let (owner, child) = (key(1), key(2));
    let n = allowance(&owner, &child, 25_000, false);
    assert_eq!(take(&n, &child, 5_000, T - 1), Err(TooEarly));
    assert_eq!(take(&n, &child, 10_001, T), Err(OverLimit));
    // Two draws in one period share its limit.
    let n = take(&n, &child, 6_000, T).unwrap().unwrap();
    assert_eq!(drawable(&n, T + DAY - 1), amt(4_000));
    assert_eq!(take(&n, &child, 4_001, T + DAY - 1), Err(OverLimit));
    let n = take(&n, &child, 4_000, T + DAY - 1).unwrap().unwrap();
    assert_eq!(drawable(&n, T + DAY - 1), Amount::ZERO);
    // Time, not the number of payments or blocks, opens the next one,
    // and unused periods do not add up.
    assert_eq!(drawable(&n, T + 40 * DAY), amt(10_000));
    assert_eq!(take(&n, &child, 10_001, T + 40 * DAY), Err(OverLimit));
    let n = take(&n, &child, 10_000, T + 40 * DAY).unwrap().unwrap();
    assert_eq!(n.value, amt(5_000));
    assert_eq!(n.owner, owner.commit());
    // The last draw takes everything and leaves no lock behind.
    assert_eq!(drawable(&n, T + 41 * DAY), amt(5_000));
    assert_eq!(take(&n, &child, 5_000, T + 41 * DAY), Ok(None));
}

#[test]
fn allowance_remainder_must_be_exact() {
    let (owner, child) = (key(1), key(2));
    let n = allowance(&owner, &child, 25_000, false);
    let good = draw(&n, amt(5_000), T).unwrap().unwrap();
    let run = |outs: Vec<TxOut>, time| {
        let tx = spend(&[(&n, Unlock::Draw)], outs, &[&child]);
        check_spends(&tx, std::slice::from_ref(&n), &at(time), |c| *c)
    };
    let mine = out(child.commit(), 5_000 - FEE);
    assert_eq!(run(vec![good.clone(), mine.clone()], T), Ok(()));
    // Remainder in the wrong place, unlocked, or keeping it all.
    assert_eq!(run(vec![mine.clone(), good.clone()], T), Err(OverLimit));
    let mut open = good.clone();
    open.lock = None;
    assert_eq!(run(vec![open, mine.clone()], T), Err(OverLimit));
    assert_eq!(
        run(vec![out(child.commit(), 25_000 - FEE)], T),
        Err(OverLimit)
    );
    // Every field of the returned lock matters.
    let edits: Vec<fn(&mut Allowance)> = vec![
        |a| a.limit = amt(20_000),
        |a| a.spent = Amount::ZERO,
        |a| a.period_ms = 60_000,
        |a| a.start_ms -= 1,
        |a| a.period = 1,
        |a| a.revocable = true,
        |a| a.spender = OwnerCommit([3; 32]),
        |a| a.expires_at_ms = Some(T + 1),
        |a| a.payees = vec![OwnerCommit([3; 32])],
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut bad = good.clone();
        if let Some(Lock::Allowance(a)) = &mut bad.lock {
            edit(a);
        }
        let r = run(vec![bad, mine.clone()], T);
        assert_eq!(r, Err(WrongRemainder), "edit {i}");
    }
    // Planned for period 0, landed in period 1.
    assert_eq!(run(vec![good, mine], T + DAY), Err(WrongRemainder));
}

#[test]
fn allowance_roles() {
    let (owner, child) = (key(1), key(2));
    let fixed = allowance(&owner, &child, 5_000, false);
    let open = allowance(&owner, &child, 5_000, true);
    assert_eq!(
        gate(&fixed, Unlock::Key, &owner, &[&owner], T),
        Err(TooEarly)
    );
    assert_eq!(gate(&open, Unlock::Key, &owner, &[&owner], 1), Ok(()));
    assert_eq!(
        gate(&open, Unlock::Key, &child, &[&child], T),
        Err(NotSigned)
    );
    assert_eq!(
        gate(&open, Unlock::Draw, &owner, &[&owner], T),
        Err(NotSigned)
    );
}

#[test]
fn one_returned_output_cannot_cover_two_allowances() {
    let (owner, child) = (key(1), key(2));
    let a = allowance(&owner, &child, 25_000, false);
    let mut b = a.clone();
    b.id = NoteId([2; 32]);
    let rest = draw(&a, amt(5_000), T).unwrap().unwrap();
    let tx = spend(
        &[(&a, Unlock::Draw), (&b, Unlock::Draw)],
        vec![rest, out(child.commit(), 30_000 - FEE)],
        &[&child],
    );
    assert_eq!(check_spends(&tx, &[a, b], &at(T), |c| *c), Err(TwoDraws));
}

/// The shape an AI agent's budget has: a limit per day, an end, and a
/// list of who may be paid.
fn agent_budget(owner: &KeyPair, agent: &KeyPair, payees: &[&KeyPair]) -> Note {
    let mut n = allowance(owner, agent, 25_000, false);
    if let Some(Lock::Allowance(a)) = &mut n.lock {
        a.expires_at_ms = Some(T + 10 * DAY);
        a.payees = payees.iter().map(|k| k.commit()).collect();
        a.payees.sort();
    }
    n.lock.as_ref().unwrap().check(&n.owner).unwrap();
    n
}

#[test]
fn an_agent_can_only_pay_its_payees() {
    let (owner, agent, shop, rail) = (key(1), key(2), key(3), key(4));
    let n = agent_budget(&owner, &agent, &[&shop, &rail]);
    let rest = draw(&n, amt(5_000), T).unwrap().unwrap();
    let run = |outs: Vec<TxOut>| {
        let mut all = vec![rest.clone()];
        all.extend(outs);
        let tx = spend(&[(&n, Unlock::Draw)], all, &[&agent]);
        check_spends(&tx, std::slice::from_ref(&n), &at(T), |c| *c)
    };
    let (a, b) = (out(shop.commit(), 3_000), out(rail.commit(), 2_000 - FEE));
    assert_eq!(run(vec![a.clone(), b.clone()]), Ok(()));
    for other in [&agent, &owner] {
        let r = run(vec![a.clone(), out(other.commit(), 2_000 - FEE)]);
        assert_eq!(r, Err(WrongPayee));
    }
    // A lock could hand the money back to the agent later.
    let mut trick = b.clone();
    trick.lock = Some(Lock::Hashlock {
        hash: [0; 32],
        refund_to: agent.commit(),
        refund_at_ms: 1,
    });
    assert_eq!(run(vec![a.clone(), trick]), Err(WrongPayee));

    // When the whole note is taken nothing returns, so the first output
    // is a payment too.
    let mut last = n.clone();
    last.value = amt(4_000);
    assert_eq!(draw(&last, last.value, T), Ok(None));
    let drain = |first: &KeyPair| {
        let outs = vec![out(first.commit(), 2_000), out(shop.commit(), 2_000 - FEE)];
        let tx = spend(&[(&last, Unlock::Draw)], outs, &[&agent]);
        check_spends(&tx, std::slice::from_ref(&last), &at(T), |c| *c)
    };
    assert_eq!(drain(&rail), Ok(()));
    assert_eq!(drain(&agent), Err(WrongPayee));

    // The agent's own note cannot be mixed in, whatever it pays for.
    let own = note(2, agent.commit(), 9_000, None);
    let tx = spend(
        &[(&n, Unlock::Draw), (&own, Unlock::Key)],
        vec![rest.clone(), a, b, out(shop.commit(), 9_000)],
        &[&agent],
    );
    assert_eq!(
        check_spends(&tx, &[n.clone(), own], &at(T), |c| *c),
        Err(WrongPayee)
    );

    // Nor can the money become the agent's stake.
    let payload = Payload::Stake {
        owner: agent.commit(),
        amount: amt(5_000 - FEE),
    };
    let input = TxIn {
        note: n.id,
        unlock: Unlock::Draw,
    };
    let mut tx = Tx::new(NET, payload, vec![input], vec![rest], amt(FEE), 0);
    tx.sign(&agent).unwrap();
    tx.check(&NET).unwrap();
    assert_eq!(check_spends(&tx, &[n], &at(T), |c| *c), Err(WrongPayee));
}

#[test]
fn a_budget_cannot_be_burned_through_the_fee() {
    use bhram_core::params::MAX_BUDGET_FEE_MICRO as MOST;
    let (owner, agent, shop) = (key(1), key(2), key(3));
    let mut n = agent_budget(&owner, &agent, &[&shop]);
    n.value = amt(3 * MOST);
    if let Some(Lock::Allowance(a)) = &mut n.lock {
        a.limit = amt(2 * MOST);
    }
    let run = |fee: u64| {
        let rest = draw(&n, amt(fee + 1), T).unwrap().unwrap();
        let outs = vec![rest, out(shop.commit(), 1)];
        let input = TxIn {
            note: n.id,
            unlock: Unlock::Draw,
        };
        let mut tx = Tx::new(NET, Payload::Transfer, vec![input], outs, amt(fee), 0);
        tx.sign(&agent).unwrap();
        tx.check(&NET).unwrap();
        check_spends(&tx, std::slice::from_ref(&n), &at(T), |c| *c)
    };
    assert_eq!(run(MOST), Ok(()));
    assert_eq!(run(MOST + 1), Err(WrongPayee));
}

#[test]
fn an_expired_budget_goes_back_to_its_owner() {
    let (owner, agent, shop) = (key(1), key(2), key(3));
    let n = agent_budget(&owner, &agent, &[&shop]);
    let end = T + 10 * DAY;
    assert_eq!(drawable(&n, end - 1), amt(10_000));
    assert_eq!(drawable(&n, end), Amount::ZERO);
    assert_eq!(draw(&n, amt(1), end), Err(TooLate));
    let back = |by: &KeyPair, time| gate(&n, Unlock::Key, by, &[by], time);
    assert_eq!(back(&owner, end - 1), Err(TooEarly));
    assert_eq!(back(&owner, end), Ok(()));
    assert_eq!(back(&agent, end), Err(NotSigned));
}

#[test]
fn after_a_recovery_only_the_heir_can_spend() {
    let (old, new, other) = (key(1), key(2), key(3));
    let (from, to) = (old.commit(), new.commit());
    let heir = |c: &OwnerCommit| if *c == from { to } else { *c };
    let run = |n: &Note, u: Unlock, by: &[&KeyPair]| {
        let tx = spend(
            &[(n, u)],
            vec![out(other.commit(), n.value.micro() - FEE)],
            by,
        );
        check_spends(&tx, std::slice::from_ref(n), &at(T), heir)
    };
    let mut members = vec![from, other.commit()];
    members.sort();
    let shared = Lock::MultiKey {
        threshold: 2,
        members: members.clone(),
    };
    let cases = [
        (note(1, from, 5_000, None), Unlock::Key),
        (
            note(
                1,
                other.commit(),
                5_000,
                Some(Lock::Hashlock {
                    hash: [0; 32],
                    refund_to: from,
                    refund_at_ms: T,
                }),
            ),
            Unlock::Refund,
        ),
        (
            note(1, Lock::multi_key_owner(2, &members), 5_000, Some(shared)),
            Unlock::Key,
        ),
    ];
    for (n, u) in cases {
        assert!(run(&n, u.clone(), &[&old, &other]).is_err());
        assert_eq!(run(&n, u, &[&new, &other]), Ok(()));
    }
}

#[test]
fn a_recovery_spends_only_plain_notes_of_its_wallet() {
    use bhram_core::BackupKeyPair;
    let (old, new) = (key(1), key(2));
    let backup = BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let plain = note(1, old.commit(), 5_000, None);
    let input = TxIn {
        note: plain.id,
        unlock: Unlock::Key,
    };
    let normal = old.public().normal_hash();
    let mut tx = Tx::recover(
        NET,
        normal,
        &backup,
        new.commit(),
        vec![input],
        amt(5_000 - FEE),
        amt(FEE),
        0,
    )
    .unwrap();
    tx.sign(&new).unwrap();
    tx.check(&NET).unwrap();
    let run = |n: Note| check_spends(&tx, &[n], &at(T), |c| *c);
    assert_eq!(run(plain.clone()), Ok(()));
    let mut foreign = plain.clone();
    foreign.owner = new.commit();
    assert_eq!(run(foreign), Err(WrongUnlock));
    let mut locked = plain.clone();
    locked.lock = Some(Lock::Timelock { unlock_at_ms: 1 });
    assert_eq!(run(locked), Err(WrongUnlock));
    // A wallet that was already recovered has no say any more.
    let gone = check_spends(&tx, &[plain], &at(T), |_| new.commit());
    assert_eq!(gone, Err(NotSigned));
}

#[test]
fn a_backup_payment_spends_only_plain_notes_of_its_wallet() {
    use bhram_core::BackupKeyPair;
    let (old, new) = (key(1), key(2));
    let backup = BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let plain = note(1, old.commit(), 5_000, None);
    let input = TxIn {
        note: plain.id,
        unlock: Unlock::Key,
    };
    let tx = Tx::backup_transfer(
        NET,
        old.public().normal_hash(),
        &backup,
        vec![input],
        vec![out(new.commit(), 5_000 - FEE)],
        amt(FEE),
        0,
    )
    .unwrap();
    tx.check(&NET).unwrap();
    let run = |n: Note| check_spends(&tx, &[n], &at(T), |c| *c);
    assert_eq!(run(plain.clone()), Ok(()));
    let mut foreign = plain.clone();
    foreign.owner = new.commit();
    assert_eq!(run(foreign.clone()), Err(WrongUnlock));
    // Unless that wallet was recovered to this one.
    let to_us = |_: &OwnerCommit| old.commit();
    let inherited = check_spends(&tx, &[foreign.clone()], &at(T), to_us);
    assert_eq!(inherited, Ok(()));
    foreign.lock = Some(Lock::Timelock { unlock_at_ms: 1 });
    let locked = check_spends(&tx, &[foreign], &at(T), to_us);
    assert_eq!(locked, Err(WrongUnlock));
    let mut locked = plain.clone();
    locked.lock = Some(Lock::Timelock { unlock_at_ms: 1 });
    assert_eq!(run(locked), Err(WrongUnlock));
    let gone = check_spends(&tx, &[plain], &at(T), |_| new.commit());
    assert_eq!(gone, Err(NotSigned));
}
