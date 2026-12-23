//! Every law against a block that breaks it. The blocks here are lies a
//! faulty ledger could tell: no ledger is involved.
use bhram_core::*;
use bhram_law::exit::{Meter, DAY_MS};
use bhram_law::*;
use std::collections::{BTreeMap, BTreeSet};
use std::result::Result;

const T: u64 = 1_800_000_000_000;
const B: u64 = 1_000_000;
const TIP: BlockHash = BlockHash([7; 32]);

fn key(n: u8) -> KeyPair {
    KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap()
}
fn amt(n: u64) -> Amount {
    Amount::from_micro(n).unwrap()
}
fn note(n: u8, owner: &KeyPair, value: u64, lock: Option<Lock>) -> Note {
    Note {
        id: NoteId([n; 32]),
        value: amt(value),
        owner: owner.commit(),
        lock,
    }
}

#[derive(Default)]
struct Old {
    notes: BTreeMap<NoteId, Note>,
    recoveries: BTreeMap<OwnerCommit, (OwnerCommit, u64)>,
    releases: BTreeMap<Hash32, Release>,
    validators: BTreeMap<OwnerCommit, OwnerCommit>,
}
impl Records for Old {
    fn note(&self, id: &NoteId) -> Option<Note> {
        self.notes.get(id).cloned()
    }
    fn recovery(&self, owner: &OwnerCommit) -> Option<(OwnerCommit, u64)> {
        self.recoveries.get(owner).copied()
    }
    fn release(&self, id: &Hash32) -> Option<Release> {
        self.releases.get(id).copied()
    }
    fn validator(&self, key: &OwnerCommit) -> Option<OwnerCommit> {
        self.validators.get(key).copied()
    }
}

/// A block as a ledger tells it, honest until a test changes something.
struct Tale {
    old: Old,
    before: Books,
    after: Books,
    txs: Vec<Tx>,
    gone: Vec<Note>,
    come: Vec<Note>,
    made: Vec<Note>,
    later: BTreeSet<TxHash>,
    flows: Flows,
    held_before: Vec<Holding>,
    held_after: Vec<Holding>,
    parent: BlockHash,
    locks_at_ms: Option<u64>,
}
impl Tale {
    /// `notes` exist; `txs` spend some of them.
    fn new(notes: Vec<Note>, txs: Vec<Tx>) -> Self {
        let sum: u64 = notes.iter().map(|n| n.value.micro()).sum();
        let before = Books {
            height: 9,
            time_ms: T,
            epoch: 3,
            issued: sum,
            minted: sum,
            notes: sum,
            ..Books::default()
        };
        let old = Old {
            notes: notes.iter().map(|n| (n.id, n.clone())).collect(),
            ..Old::default()
        };
        let mut live = old.notes.clone();
        let mut fees = 0;
        for tx in &txs {
            for i in &tx.inputs {
                live.remove(&i.note);
            }
            live.extend(tx.output_notes().into_iter().map(|n| (n.id, n)));
            fees += tx.fee.micro();
        }
        let gone = notes.iter().filter(|n| !live.contains_key(&n.id));
        let come = live.values().filter(|n| !old.notes.contains_key(&n.id));
        let after = Books {
            height: 10,
            time_ms: T + 1_000,
            fees,
            notes: live.values().map(|n| n.value.micro()).sum(),
            ..before.clone()
        };
        Self {
            gone: gone.cloned().collect(),
            come: come.cloned().collect(),
            old,
            before,
            after,
            txs,
            made: vec![],
            later: BTreeSet::new(),
            flows: Flows::default(),
            held_before: vec![],
            held_after: vec![],
            parent: TIP,
            locks_at_ms: None,
        }
    }
    fn check(&self) -> Result<(), Breach> {
        check_block(&Change {
            before: &self.before,
            after: &self.after,
            records: &self.old,
            tip: TIP,
            parent: self.parent,
            gone: &self.gone,
            come: &self.come,
            txs: &self.txs,
            made: &self.made,
            later: &self.later,
            flows: &self.flows,
            held_before: &self.held_before,
            held_after: &self.held_after,
            locks_at_ms: self.locks_at_ms,
            epoch_ms: DAY_MS,
            zone: false,
        })
    }
}
fn spend(notes: &[(&Note, Unlock)], to: &[(OwnerCommit, u64)], fee: u64, by: &[&KeyPair]) -> Tx {
    let inputs = notes
        .iter()
        .map(|(n, u)| TxIn {
            note: n.id,
            unlock: u.clone(),
        })
        .collect();
    let outputs = to
        .iter()
        .map(|(owner, v)| TxOut {
            value: amt(*v),
            owner: *owner,
            lock: None,
        })
        .collect();
    let net = GenesisHash([1; 32]);
    let mut tx = Tx::new(net, Payload::Transfer, inputs, outputs, amt(fee), 0);
    for k in by {
        tx.sign(k).unwrap();
    }
    tx
}
fn pay(n: &Note, to: &KeyPair, by: &KeyPair) -> Tx {
    let left = n.value.micro() - 1_000;
    spend(&[(n, Unlock::Key)], &[(to.commit(), left)], 1_000, &[by])
}

fn held(n: u8, owner: OwnerCommit, amount: u64) -> Holding {
    Holding {
        id: Hash32([n; 32]),
        owner,
        amount,
    }
}

#[test]
fn an_honest_block_passes_and_a_note_may_live_for_one_block_only() {
    let (a, b) = (key(1), key(2));
    let n = note(1, &a, 5 * B, None);
    let first = pay(&n, &b, &a);
    let second = pay(&first.output_notes()[0], &a, &b);
    assert_eq!(Tale::new(vec![n], vec![first, second]).check(), Ok(()));
    assert_eq!(Tale::new(vec![], vec![]).check(), Ok(()));
}

#[test]
fn nothing_from_nothing() {
    let (a, b) = (key(1), key(2));
    let n = note(1, &a, 5 * B, None);
    let honest = || Tale::new(vec![n.clone()], vec![pay(&n, &b, &a)]);
    let nothing = |t: Tale, what: &str| {
        assert!(
            matches!(t.check(), Err(Breach::FromNothing(_))),
            "{what}: {:?}",
            t.check()
        );
    };
    // One micro-BHRAM more, in every single place a coin can be.
    let places: [fn(&mut Books) -> &mut u64; 7] = [
        |x| &mut x.notes,
        |x| &mut x.bonded,
        |x| &mut x.staked,
        |x| &mut x.fees,
        |x| &mut x.insurance,
        |x| &mut x.burned,
        |x| &mut x.issued,
    ];
    for (i, place) in places.iter().enumerate() {
        let mut t = honest();
        *place(&mut t.after) += 1;
        nothing(t, &format!("place {i}"));
    }
    // The same with the books made to agree.
    let mut t = honest();
    t.after.issued += 1;
    t.after.insurance += 1;
    nothing(t, "issued by no rule");
    let mut t = honest();
    t.after.issued += 1;
    t.after.minted += 1;
    t.after.insurance += 1;
    nothing(t, "minted inside an epoch");
    // At the end of an epoch the emission may issue, and no unit more.
    let left = u128::from(CAP - 5 * B);
    let most = (left * 369 * u128::from(DAY_MS) / (10_000 * 365 * u128::from(DAY_MS))) as u64 + 1;
    for (more, ok) in [(0, true), (1, false)] {
        let mut t = honest();
        t.after.epoch += 1;
        let pay = note(8, &b, most + more, None);
        t.made.push(pay.clone());
        t.come.push(pay);
        for x in [&mut t.after.issued, &mut t.after.minted, &mut t.after.notes] {
            *x += most + more;
        }
        assert_eq!(t.check().is_ok(), ok, "{more}");
    }
    // A note nobody made, with the money taken from the fees.
    let mut t = honest();
    let extra = note(9, &b, 1_000, None);
    t.come.push(extra);
    t.after.notes += 1_000;
    t.after.fees -= 1_000;
    nothing(t, "a note no transaction made");
    // A transaction that pays out more than it takes, all books agreeing.
    let more = spend(&[(&n, Unlock::Key)], &[(b.commit(), 6 * B)], 1_000, &[&a]);
    let mut t = Tale::new(vec![n.clone()], vec![more]);
    t.before.insurance = 5 * B;
    t.before.issued += 5 * B;
    t.after.issued += 5 * B;
    t.after.insurance = 5 * B - B - 1_000;
    nothing(t, "out of the insurance pool");
    // The same note twice.
    let twice = vec![pay(&n, &b, &a), pay(&n, &a, &a)];
    nothing(Tale::new(vec![n.clone()], twice), "twice");
    // Coming back from the ashes.
    let mut t = honest();
    t.before.burned = 10;
    t.before.issued += 10;
    t.after.issued += 10;
    t.after.insurance = 10;
    nothing(t, "burned coins");
}

#[test]
fn never_above_the_cap() {
    let mut t = Tale::new(vec![], vec![]);
    for b in [&mut t.before, &mut t.after] {
        b.issued = CAP;
        b.minted = CAP;
        b.notes = 0;
        b.insurance = CAP;
    }
    assert_eq!(t.check(), Ok(()));
    t.after.issued += 1;
    t.after.minted += 1;
    t.after.insurance += 1;
    t.after.epoch += 1;
    assert_eq!(t.check(), Err(Breach::AboveTheCap));
}

#[test]
fn no_coin_leaves_its_owner_without_his_rule() {
    let (a, thief, heir) = (key(1), key(2), key(3));
    let own = |t: &Tale| matches!(t.check(), Err(Breach::WithoutItsOwner(_)));
    let n = note(1, &a, 5 * B, None);
    assert!(own(&Tale::new(
        vec![n.clone()],
        vec![pay(&n, &thief, &thief)]
    )));
    // It just disappears, or changes hands in place.
    let mut t = Tale::new(vec![n.clone()], vec![]);
    t.gone.push(n.clone());
    t.after.notes = 0;
    t.after.insurance = 5 * B;
    assert!(t.check().is_err());
    let mut t = Tale::new(vec![n.clone()], vec![]);
    t.gone.push(n.clone());
    t.come.push(Note {
        owner: thief.commit(),
        ..n.clone()
    });
    assert!(own(&t));
    // Spent, and yet still there.
    let mut t = Tale::new(vec![n.clone()], vec![pay(&n, &thief, &a)]);
    t.gone.clear();
    t.after.notes += 5 * B;
    t.before.issued += 5 * B;
    t.before.insurance = 5 * B;
    t.after.issued += 5 * B;
    assert!(t.check().is_err());
    // After a recovery only the new owner; before its time only the old.
    for (from, by, ok) in [
        (T, &heir, true),
        (T, &a, false),
        (T + DAY_MS, &a, true),
        (T + DAY_MS, &heir, false),
    ] {
        let mut t = Tale::new(vec![n.clone()], vec![pay(&n, &thief, by)]);
        t.old.recoveries.insert(a.commit(), (heir.commit(), from));
        assert_eq!(t.check().is_ok(), ok, "{from} {ok}");
    }
    // A bond or stake on its way back belongs to its owner alone.
    let id = Hash32([5; 32]);
    for (by, amount, ok) in [
        (&a, 7 * B, true),
        (&thief, 7 * B, false),
        (&a, 8 * B, false),
    ] {
        let mut tx = Tx::new(
            GenesisHash([1; 32]),
            Payload::Withdraw { id },
            vec![],
            vec![TxOut {
                value: amt(amount - 1_000),
                owner: by.commit(),
                lock: None,
            }],
            amt(1_000),
            0,
        );
        tx.sign(by).unwrap();
        let mut t = Tale::new(vec![], vec![tx]);
        let owner = a.commit();
        t.old.releases.insert(
            id,
            Release {
                owner,
                amount: 7 * B,
            },
        );
        t.before.bonded = 8 * B;
        t.before.issued = 8 * B;
        t.after.issued = 8 * B;
        t.after.bonded = 8 * B - amount;
        t.held_before = vec![held(5, owner, 8 * B)];
        t.held_after = vec![held(5, owner, 8 * B - amount)];
        assert_eq!(t.check().is_ok(), ok);
    }
}

#[test]
fn a_bond_is_its_owners_until_he_is_proved_a_cheat() {
    let own = |t: &Tale| matches!(t.check(), Err(Breach::WithoutItsOwner(_)));
    let (a, b) = (key(1).commit(), key(2).commit());
    let cheat = KeyPair::from_seed(&[4; 32], KeyRole::Validator).unwrap();
    let name = Hash32(cheat.commit().0);
    let of = |id, owner, amount| Holding { id, owner, amount };
    let mut t = Tale::new(vec![], vec![]);
    for x in [&mut t.before, &mut t.after] {
        x.bonded = 9 * B;
        x.issued = 9 * B;
    }
    // Found by the Lean proof's author: the sum stays, the owner changes.
    t.held_before = vec![of(name, a, 5 * B), held(6, b, 4 * B)];
    t.held_after = vec![of(name, a, B), held(6, b, 8 * B)];
    assert!(own(&t));
    t.held_after = vec![of(name, b, 5 * B), held(6, b, 4 * B)];
    assert!(own(&t));
    // Not told to the kernel at all: the books and the list differ.
    t.held_after = vec![of(name, a, 5 * B)];
    assert!(t.check().is_err());

    // Burned for cheating.
    t.held_after = vec![of(name, a, 0), held(6, b, 4 * B)];
    t.after.bonded = 4 * B;
    t.after.burned = 5 * B;
    assert!(t.check().is_err(), "no cause");
    let net = GenesisHash([3; 32]);
    let vote = |k: &KeyPair, n: u8| {
        let block = Some(BlockHash([n; 32]));
        Vote::sign(k, &net, VoteKind::Prevote, 5, 0, block, None).unwrap()
    };
    let charge = Punished {
        name: cheat.commit(),
        lost: 5 * B,
        network: net,
        keys: cheat.public().clone(),
        votes: Box::new((vote(&cheat, 1), vote(&cheat, 2))),
    };
    t.flows.punished = vec![charge.clone()];
    assert!(own(&t), "nobody knows this key");
    t.old.validators.insert(cheat.commit(), cheat.commit());
    assert_eq!(t.check(), Ok(()));
    // Two votes that agree; on another network; by somebody else.
    let other = KeyPair::from_seed(&[5; 32], KeyRole::Validator).unwrap();
    for change in [
        &(|p: &mut Punished| p.votes = Box::new((vote(&cheat, 1), vote(&cheat, 1))))
            as &dyn Fn(&mut Punished),
        &|p| p.network = GenesisHash([4; 32]),
        &|p| p.votes = Box::new((vote(&other, 1), vote(&other, 2))),
        &|p| p.name = OwnerCommit([6; 32]),
    ] {
        let mut p = charge.clone();
        change(&mut p);
        t.flows.punished = vec![p];
        assert!(own(&t));
    }
    // Bonded and caught in the same block: the key is new to the state.
    let payer = key(1);
    let n = note(1, &payer, 6 * B, None);
    let bond = |by: &KeyPair| {
        let p = Payload::Bond {
            validator: cheat.commit(),
            owner: a,
            amount: amt(6 * B),
            chain: LeaderChain {
                number: 1,
                first_height: 50,
                end: Hash32([1; 32]),
            },
        };
        let input = TxIn {
            note: n.id,
            unlock: Unlock::Key,
        };
        let mut tx = Tx::new(GenesisHash([1; 32]), p, vec![input], vec![], amt(0), 0);
        tx.sign(by).unwrap();
        tx
    };
    for (tx, ok) in [(Some(bond(&payer)), true), (None, false)] {
        let mut same = Tale::new(vec![n.clone()], tx.into_iter().collect());
        same.after.burned = 6 * B;
        same.held_after = vec![of(name, a, 0)];
        same.flows.punished = vec![Punished {
            lost: 6 * B,
            ..charge.clone()
        }];
        assert_eq!(same.check().is_ok(), ok, "{:?}", same.check());
        same.held_after = vec![of(name, b, 0)];
        assert!(same.check().is_err(), "another owner");
    }
    // The proof is against one; the other's bond goes with it.
    t.flows.punished = vec![Punished {
        lost: 9 * B,
        ..charge.clone()
    }];
    t.held_after = vec![of(name, a, 0), held(6, b, 0)];
    t.after.bonded = 0;
    t.after.burned = 9 * B;
    assert!(own(&t));
    t.flows.punished = vec![charge.clone(), charge];
    assert!(own(&t), "twice");
}

#[test]
fn locks_are_judged_here_a_second_time() {
    let (a, b, c) = (key(1), key(2), key(3));
    let now = T + 1_000;
    let try_it = |lock: Lock, owner: OwnerCommit, unlock: Unlock, by: &[&KeyPair]| {
        let n = Note {
            owner,
            ..note(1, &a, 5 * B, Some(lock))
        };
        let tx = spend(&[(&n, unlock)], &[(c.commit(), 5 * B - 1_000)], 1_000, by);
        Tale::new(vec![n], vec![tx]).check().is_ok()
    };
    let me = a.commit();
    let time = |t| Lock::Timelock { unlock_at_ms: t };
    assert!(try_it(time(now), me, Unlock::Key, &[&a]));
    assert!(!try_it(time(now + 1), me, Unlock::Key, &[&a]));
    assert!(!try_it(time(now), me, Unlock::Key, &[&b]));
    let secret = b"open".to_vec();
    let hash = |at| Lock::Hashlock {
        hash: hash::sha3_256(&secret),
        refund_to: b.commit(),
        refund_at_ms: at,
    };
    let claim = |s: &[u8]| Unlock::Claim {
        preimage: s.to_vec(),
    };
    assert!(try_it(hash(now + 1), me, claim(&secret), &[&a]));
    assert!(!try_it(hash(now), me, claim(&secret), &[&a]), "too late");
    assert!(!try_it(hash(now + 1), me, claim(b"no"), &[&a]));
    assert!(!try_it(hash(now + 1), me, claim(&secret), &[&b]));
    assert!(try_it(hash(now), me, Unlock::Refund, &[&b]));
    assert!(!try_it(hash(now + 1), me, Unlock::Refund, &[&b]));
    let mut members = vec![a.commit(), b.commit(), c.commit()];
    members.sort();
    let multi = Lock::MultiKey {
        threshold: 2,
        members: members.clone(),
    };
    let ours = Lock::multi_key_owner(2, &members);
    assert!(try_it(multi.clone(), ours, Unlock::Key, &[&a, &c]));
    assert!(!try_it(multi, ours, Unlock::Key, &[&a]));
}

#[test]
fn an_allowance_gives_its_limit_and_no_more() {
    let (owner, child, shop) = (key(1), key(2), key(3));
    let terms = Allowance {
        spender: child.commit(),
        limit: amt(2 * B),
        period_ms: DAY_MS,
        start_ms: T,
        expires_at_ms: None,
        payees: vec![],
        revocable: true,
        period: 0,
        spent: amt(B),
    };
    let n = note(1, &owner, 10 * B, Some(Lock::Allowance(terms.clone())));
    let draw = |taken: u64, spent: u64, change: &dyn Fn(&mut Allowance)| {
        let mut left = terms.clone();
        left.spent = amt(spent);
        change(&mut left);
        let mut tx = spend(
            &[(&n, Unlock::Draw)],
            &[
                (owner.commit(), 10 * B - taken),
                (shop.commit(), taken - 1_000),
            ],
            1_000,
            &[],
        );
        tx.outputs[0].lock = Some(Lock::Allowance(left));
        tx.sign(&child).unwrap();
        Tale::new(vec![n.clone()], vec![tx]).check().is_ok()
    };
    assert!(draw(B, 2 * B, &|_| ()));
    assert!(!draw(B + 1, 2 * B, &|_| ()), "over the limit");
    assert!(!draw(B, B, &|_| ()), "forgets what was taken");
    assert!(!draw(B, 2 * B, &|a| a.limit = amt(9 * B)), "raises it");
    assert!(!draw(B, 2 * B, &|a| a.spender = shop.commit()));
}

#[test]
fn final_stays_final() {
    let not = |t: Tale| matches!(t.check(), Err(Breach::NotFinal(_)));
    let mut t = Tale::new(vec![], vec![]);
    t.parent = BlockHash([8; 32]);
    assert!(not(t));
    for change in [
        (|b| b.height += 1) as fn(&mut Books),
        |b| b.height -= 1,
        |b| b.time_ms = T,
        |b| b.epoch -= 1,
        |b| b.epoch += 2,
    ] {
        let mut t = Tale::new(vec![], vec![]);
        change(&mut t.after);
        assert!(not(t));
    }
    // A note made by the rules in the place of one that exists.
    let a = key(1);
    let n = note(1, &a, B, None);
    let mut t = Tale::new(vec![n.clone()], vec![]);
    t.made.push(n);
    assert!(not(t));
}

#[test]
fn a_module_pays_what_it_has_at_its_rate() {
    let a = key(1);
    let day = T / DAY_MS;
    let start = 100_000 * B;
    // It paid `left` today, and the books agree.
    let tale = |bucket: u64, left: u64| {
        let mut t = Tale::new(vec![], vec![]);
        let meter = |left| Meter {
            day,
            had: start,
            left,
            sunk: 0,
        };
        let book = |bucket, left| BucketBook {
            id: 1,
            bucket,
            waiting: 0,
            meter: meter(left),
            exits: vec![1, 2],
        };
        t.before.issued = start;
        t.after.issued = start;
        t.before.modules = vec![book(start, 0)];
        t.after.modules = vec![book(bucket, left)];
        let paid = start - bucket;
        if paid > 0 {
            let n = note(5, &a, paid, None);
            t.after.notes = paid;
            t.come.push(n.clone());
            t.made.push(n);
        }
        t
    };
    let exit = |t: Tale| matches!(t.check(), Err(Breach::Exit(_)));
    assert_eq!(tale(start, 0).check(), Ok(()));
    assert_eq!(tale(start - 10_000 * B, 10_000 * B).check(), Ok(()));
    assert!(exit(tale(start - 10_001 * B, 10_001 * B)), "above a tenth");
    assert!(exit(tale(start - 10_001 * B, 0)), "and hidden");
    let mut t = tale(start, 0);
    t.after.modules[0].waiting = start + 1;
    assert!(exit(t));
    let mut t = tale(start, 0);
    t.after.modules.clear();
    t.after.insurance = start;
    t.flows.modules_insured = start;
    assert!(exit(t), "a module and its money are gone");
    // Yesterday's use wiped off the meter.
    let mut t = tale(start, 0);
    t.before.modules[0].meter.left = 5;
    t.before.modules[0].bucket -= 5;
    t.before.insurance = 5;
    t.after.insurance = 5;
    t.after.modules[0].bucket -= 5;
    t.after.modules[0].meter.had -= 5;
    assert!(exit(t));
    // More room by claiming that more came in.
    let mut t = tale(start - 10_001 * B, 10_001 * B);
    t.after.modules[0].meter.had += 10 * B;
    assert!(exit(t));
}

/// Under the lock a backup key pays, before it only returns.
#[test]
fn backup_keys_have_their_time() {
    let a = key(1);
    let thief = key(2);
    let backup = BackupKeyPair::from_seed(&[1; 32], KeyRole::Wallet).unwrap();
    let n = note(1, &a, 5 * B, None);
    let tx = Tx::backup_transfer(
        GenesisHash([1; 32]),
        a.public().normal_hash(),
        &backup,
        vec![TxIn {
            note: n.id,
            unlock: Unlock::Key,
        }],
        vec![TxOut {
            value: amt(5 * B - 1_000),
            owner: thief.commit(),
            lock: None,
        }],
        amt(1_000),
        0,
    )
    .unwrap();
    let mut t = Tale::new(vec![n], vec![tx]);
    assert!(matches!(t.check(), Err(Breach::WithoutItsOwner(_))));
    t.locks_at_ms = Some(T);
    assert_eq!(t.check(), Ok(()));
}

/// Found by the Lean proof of these laws: the fees' burned part also excused
/// the loss of a bond.
#[test]
fn a_burned_coin_has_one_cause() {
    let mut t = Tale::new(vec![], vec![]);
    t.after.epoch += 1;
    let fees = 10 * B;
    for b in [&mut t.before, &mut t.after] {
        b.issued = 20 * B;
        b.minted = 20 * B;
    }
    t.before.fees = fees;
    t.before.bonded = 10 * B;
    // Honest: a tenth insured, the rest burned, since nobody voted.
    t.after.bonded = 10 * B;
    t.after.insurance = B;
    t.after.burned = 9 * B;
    t.flows.fees_insured = B;
    t.flows.fees_burned = 9 * B;
    assert_eq!(t.check(), Ok(()));
    // The bond shrinks by five, a note of five appears, burned stays.
    let taken = note(6, &key(1), 5 * B, None);
    t.held_before = vec![held(5, key(3).commit(), 10 * B)];
    t.held_after = vec![held(5, key(3).commit(), 5 * B)];
    t.after.bonded -= 5 * B;
    t.after.notes = 5 * B;
    t.come.push(taken.clone());
    t.made.push(taken);
    assert!(matches!(t.check(), Err(Breach::WithoutItsOwner(_))));
}

/// Found by the Lean proof too: a bucket emptied in one block, called sunk.
#[test]
fn what_sank_was_burned_or_insured() {
    let day = T / DAY_MS;
    let start = 100_000 * B;
    let mut t = Tale::new(vec![], vec![]);
    let book = |bucket, sunk| BucketBook {
        id: 1,
        bucket,
        waiting: 0,
        meter: Meter {
            day,
            had: start,
            left: 0,
            sunk,
        },
        exits: vec![1, 2],
    };
    t.before.issued = start;
    t.after.issued = start;
    t.before.modules = vec![book(start, 0)];
    t.after.modules = vec![book(0, start)];
    let loot = note(6, &key(2), start, None);
    t.after.notes = start;
    t.come.push(loot.clone());
    t.made.push(loot);
    assert!(matches!(t.check(), Err(Breach::Exit(_))));
    // Saying it was insured, and paid out again as a reward, helps nobody.
    t.flows.modules_insured = start;
    t.flows.rewards = start;
    assert!(t.check().is_err());
    // Or that the insurance pool gave it to a module, where nothing came.
    t.flows.rewards = 0;
    t.flows.to_modules = start;
    assert!(matches!(t.check(), Err(Breach::Exit(_))));
    // Really burned: allowed.
    let mut t = Tale {
        come: vec![],
        made: vec![],
        flows: Flows::default(),
        ..t
    };
    t.after.notes = 0;
    t.after.burned = start;
    t.flows.modules_burned = start;
    assert_eq!(t.check(), Ok(()));
    // And an exit stays open.
    t.after.modules[0].exits = vec![2, 3];
    assert_eq!(t.check(), Err(Breach::Exit("an exit was closed")));
}

/// Found by the Lean proof: a deposit that never reaches the bucket.
#[test]
fn a_deposit_arrives() {
    let (a, thief) = (key(1), key(2));
    let day = T / DAY_MS;
    let n = note(1, &a, 50 * B, None);
    let net = GenesisHash([1; 32]);
    let input = TxIn {
        note: n.id,
        unlock: Unlock::Key,
    };
    let p = Payload::Module {
        kind: 40,
        body: vec![],
    };
    let mut tx = Tx::new(net, p, vec![input], vec![], amt(0), 0);
    tx.sign(&a).unwrap();
    let book = |bucket| BucketBook {
        id: 1,
        bucket,
        waiting: 0,
        meter: Meter {
            day,
            had: bucket,
            left: 0,
            sunk: 0,
        },
        exits: vec![],
    };
    let mut t = Tale::new(vec![n], vec![tx]);
    t.before.modules = vec![book(0)];
    t.after.modules = vec![book(50 * B)];
    assert_eq!(t.check(), Ok(()));
    let loot = note(6, &thief, 50 * B, None);
    t.after.modules = vec![book(0)];
    t.after.notes = 50 * B;
    t.come.push(loot.clone());
    t.made.push(loot);
    assert!(matches!(t.check(), Err(Breach::Exit(_))));
}
