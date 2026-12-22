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
    KeyPair::from_seed(&[n; 32]).unwrap()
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
    assert_eq!(tx.total_out().unwrap(), ins, "test transaction must balance");
    tx
}
fn gate(n: &Note, u: Unlock, to: &KeyPair, by: &[&KeyPair], time: u64) -> Result<(), GateError> {
    let tx = spend(
        &[(n, u)],
        vec![out(to.commit(), n.value.micro() - FEE)],
        by,
    );
    check_spends(&tx, std::slice::from_ref(n), &at(time))
}
fn claim(s: &[u8]) -> Unlock {
    Unlock::Claim {
        preimage: s.to_vec(),
    }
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
    let locked = note(2, a.commit(), 10_000, Some(Lock::Timelock { unlock_at_ms: T }));
    let tx = spend(
        &[(&plain, Unlock::Key), (&locked, Unlock::Key)],
        vec![out(a.commit(), 20_000 - FEE)],
        &[&a],
    );
    let notes = [plain.clone(), locked.clone()];
    assert_eq!(check_spends(&tx, &notes, &at(T - 1)), Err(TooEarly));
    assert_eq!(check_spends(&tx, &notes, &at(T)), Ok(()));
    // Records that are not exactly the inputs are refused.
    assert_eq!(check_spends(&tx, &notes[..1], &at(T)), Err(NotesDoNotMatch));
    let swapped = [locked, plain];
    assert_eq!(check_spends(&tx, &swapped, &at(T)), Err(NotesDoNotMatch));
}

#[test]
fn timelock() {
    let (a, b) = (key(1), key(2));
    let n = note(1, a.commit(), 10_000, Some(Lock::Timelock { unlock_at_ms: T }));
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
            hash: sha3_256(b"open sesame"),
            refund_to: from.commit(),
            refund_at_ms: T,
        }),
    );
    let s = || claim(b"open sesame");
    assert_eq!(gate(&n, s(), &to, &[&to], T - 1), Ok(()));
    assert_eq!(gate(&n, claim(b"open"), &to, &[&to], T - 1), Err(WrongSecret));
    // Knowing the secret is not enough: it is public once broadcast.
    assert_eq!(gate(&n, s(), &other, &[&other], T - 1), Err(NotSigned));
    assert_eq!(gate(&n, s(), &from, &[&from], T - 1), Err(NotSigned));
    assert_eq!(gate(&n, Unlock::Refund, &from, &[&from], T - 1), Err(TooEarly));
    // At the deadline exactly one side can spend.
    assert_eq!(gate(&n, s(), &to, &[&to], T), Err(TooLate));
    assert_eq!(gate(&n, Unlock::Refund, &from, &[&from], T), Ok(()));
    assert_eq!(gate(&n, Unlock::Refund, &to, &[&to], T), Err(NotSigned));
    assert_eq!(gate(&n, Unlock::Key, &to, &[&to, &from], T), Err(WrongUnlock));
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
        Some(Lock::Allowance {
            spender: spender.commit(),
            limit: amt(10_000),
            period_ms: DAY,
            start_ms: T,
            period: 0,
            spent: Amount::ZERO,
            revocable,
        }),
    )
}
/// Draw `take` in all, fee included, and give the next note.
fn take(n: &Note, spender: &KeyPair, take: u64, time: u64) -> Result<Option<Note>, GateError> {
    let rest = draw(n, amt(take), time)?;
    let mut outs: Vec<TxOut> = rest.iter().cloned().collect();
    outs.push(out(spender.commit(), take - FEE));
    let tx = spend(&[(n, Unlock::Draw)], outs, &[spender]);
    check_spends(&tx, std::slice::from_ref(n), &at(time))?;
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
        check_spends(&tx, std::slice::from_ref(&n), &at(time))
    };
    let mine = out(child.commit(), 5_000 - FEE);
    assert_eq!(run(vec![good.clone(), mine.clone()], T), Ok(()));
    // Remainder in the wrong place, unlocked, or keeping it all.
    assert_eq!(run(vec![mine.clone(), good.clone()], T), Err(OverLimit));
    let mut open = good.clone();
    open.lock = None;
    assert_eq!(run(vec![open, mine.clone()], T), Err(OverLimit));
    assert_eq!(run(vec![out(child.commit(), 25_000 - FEE)], T), Err(OverLimit));
    // Every field of the returned lock matters.
    let edits: Vec<fn(&mut Lock)> = vec![
        |l| if let Lock::Allowance { limit, .. } = l { *limit = amt(20_000) },
        |l| if let Lock::Allowance { spent, .. } = l { *spent = Amount::ZERO },
        |l| if let Lock::Allowance { period_ms, .. } = l { *period_ms = 60_000 },
        |l| if let Lock::Allowance { start_ms, .. } = l { *start_ms -= 1 },
        |l| if let Lock::Allowance { period, .. } = l { *period = 1 },
        |l| if let Lock::Allowance { revocable, .. } = l { *revocable = true },
        |l| if let Lock::Allowance { spender, .. } = l { *spender = OwnerCommit([3; 32]) },
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut bad = good.clone();
        edit(bad.lock.as_mut().unwrap());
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
    assert_eq!(gate(&fixed, Unlock::Key, &owner, &[&owner], T), Err(WrongUnlock));
    assert_eq!(gate(&open, Unlock::Key, &owner, &[&owner], 1), Ok(()));
    assert_eq!(gate(&open, Unlock::Key, &child, &[&child], T), Err(NotSigned));
    assert_eq!(gate(&open, Unlock::Draw, &owner, &[&owner], T), Err(NotSigned));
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
    assert_eq!(check_spends(&tx, &[a, b], &at(T)), Err(TwoDraws));
}
