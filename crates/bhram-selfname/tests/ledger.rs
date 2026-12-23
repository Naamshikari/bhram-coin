//! The note inside the real ledger, funded from the real private pool and
//! paid into it: real blocks, proofs, keys and certificates. Only the
//! hardware statement is waived (tests/hardware.rs has that). Making the
//! proofs needs a release build.
#![cfg(not(debug_assertions))]
#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod chain;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{
    Encode, KeyPair, KeyRole, Mnemonic, ModuleProof, OwnerCommit, Payload, Tx, TxIn, TxOut,
    Unlock,
};
use bhram_ledger::module::{ModuleId, ModuleVersion, Store};
use bhram_ledger::{Ledger, Module};
use bhram_offline::ledger::{Certificate, KnownValidators};
use bhram_offline::Params;
use bhram_private::body::{self, Forward, MIN_FORWARD_FEE_MICRO, MIN_POOL_FEE_MICRO};
use bhram_private::module::PrivatePool;
use bhram_private::state::{meta, public_deposit};
use bhram_private::second::Accepted;
use bhram_private::{shield, PoolWallet, SpendingKey, Terms, FORWARD};
use bhram_selfname::hardware::{Evidence, Locks, Subject};
use bhram_selfname::module::{is_disagreement, Call, SelfName};
use bhram_selfname::note::{NoteRecord, Request, Tap};
use bhram_selfname::records::note_key;
use bhram_selfname::circuit::Statement;
use bhram_selfname::proof::Proof;
use bhram_selfname::second::Dispute;
use bhram_selfname::state::{bond, cuts_from, stopped, ProofCheck, RealProofs, Rules};
use bhram_selfname::wallet::*;
use bhram_selfname::{hash, rules, Error};
use chain::{amt, bhram, key, Chain};
use std::sync::Arc;

const HOUR: u64 = 3_600_000;
const COIN: u64 = bhram_core::params::MICRO_PER_BHRAM;

/// 1,300 BHRAM. The faucet gives one address little, so friends help.
fn fund(c: &mut Chain, to: &KeyPair, friends: u8) {
    for i in 0..13 {
        let friend = key(4, friends + i);
        c.fund(&friend, 1);
        let note = c.ledger.notes_of(&friend.commit())[0].clone();
        let all = vec![(to.commit(), note.value.micro() - MIN_FEE_MICRO)];
        let tx = c.signed(Payload::Transfer, vec![note.id], all, MIN_FEE_MICRO, &[&friend]);
        c.block(2_000, &[tx]);
    }
}

/// Every device has a lock.
struct AnyHardware;
impl Locks for AnyHardware {
    fn check(&self, _: &Subject, _: &Evidence) -> bhram_selfname::Result<()> {
        Ok(())
    }
}
fn waived() -> Evidence {
    Evidence::Apple {
        attestation: vec![],
    }
}

/// Both real verifiers; while [`lying`] runs, as if the second one said the
/// opposite. No proof is known on which they differ.
struct SometimesFalse;
thread_local!(static LIE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
impl ProofCheck for SometimesFalse {
    fn check(&self, s: &Statement, p: &Proof) -> bhram_selfname::Result<()> {
        let honest = RealProofs.check(s, p);
        if !LIE.get() {
            return honest;
        }
        Err(Error::Disagreement(match honest {
            Ok(()) => Accepted::First,
            Err(_) => Accepted::Second,
        }))
    }
}
fn lying<R>(f: impl FnOnce() -> R) -> R {
    LIE.set(true);
    let r = f();
    LIE.set(false);
    r
}

/// Bytes nobody has seen, for a test.
struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> [u8; 32] {
        self.0 += 1;
        hash::bond_id(&bhram_core::hash::tagged_hash("dice", &[&self.0.to_le_bytes()]))
    }
}

struct Chip([u8; 32]);
impl Guard for Chip {
    fn head(&self) -> [u8; 32] {
        self.0
    }
    fn advance(&mut self, from: &[u8; 32], to: [u8; 32]) -> bhram_selfname::Result<()> {
        assert_eq!(self.0, *from);
        self.0 = to;
        Ok(())
    }
}
type Wallet = Payer<MemStore, Chip>;

/// Someone with a pool wallet of its own.
struct Person {
    key: SpendingKey,
    pool: PoolWallet,
}
impl Person {
    fn new(n: u8, account: u32) -> Self {
        let words = Mnemonic::from_entropy(&[n; 32]).unwrap();
        let key = SpendingKey::from_mnemonic(&words, "", account);
        let pool = PoolWallet::for_new_keys(key.viewing_key().clone());
        Self { key, pool }
    }
    fn balance(&self) -> u64 {
        self.pool.balance().unwrap().micro()
    }
    fn pick(&self, need: u64) -> Vec<[u8; 32]> {
        let n = self.pool.choose(amt(need), &Default::default()).unwrap();
        n.iter().map(|n| n.nullifier).collect()
    }
}

struct World {
    c: Chain,
    dice: Dice,
    rules: Rules<RealProofs>,
    /// The first is the payer; the others get one note each.
    people: Vec<Person>,
}
fn modules() -> Vec<Arc<dyn Module>> {
    let rules = Rules::new(Params::V1, SometimesFalse);
    vec![
        Arc::new(PrivatePool),
        Arc::new(SelfName::with(rules, Box::new(AnyHardware))),
    ]
}
impl World {
    /// Blocks, and every wallet reads what the pool did in them, as a node
    /// serves it.
    fn block(&mut self, gap_ms: u64, txs: &[Tx]) {
        self.c.block(gap_ms, txs);
        self.follow(txs);
        if !txs.is_empty() {
            // A minute later what came into the pool can be spent.
            self.c.block(60_000, &[]);
            self.follow(&[]);
        }
    }
    fn follow(&mut self, txs: &[Tx]) {
        let pool = self.c.ledger.module_store(ModuleId::PrivatePool).unwrap();
        let people = &mut self.people;
        let deposits = |people: &mut Vec<Person>| {
            while let Some(paid) = public_deposit(pool, people[0].pool.payments()) {
                people.iter_mut().for_each(|p| p.pool.apply_compact(&paid));
            }
        };
        for tx in txs {
            if let Ok((b, _)) = body::parse(tx) {
                deposits(people);
                people.iter_mut().for_each(|p| p.pool.apply(&b));
            }
        }
        deposits(people);
        let now = meta(pool).unwrap();
        assert!(people.iter_mut().all(|p| p.pool.settle(&now)));
    }
    fn pass(&mut self, hours: u64) {
        for _ in 0..hours {
            self.block(HOUR, &[]);
        }
    }
    fn now(&self) -> u64 {
        self.c.ledger.time_ms()
    }
    fn store(&self) -> &Store {
        self.c.ledger.module_store(ModuleId::SelfName).unwrap()
    }
    fn held(&self, m: ModuleId) -> u64 {
        self.c.ledger.module(m).unwrap().0
    }
    fn terms(&self, fee: u64) -> Terms {
        Terms::at(self.c.net(), amt(fee), self.now())
    }
    /// A signed call; money from and to ordinary notes of `by`.
    fn call(&self, by: &KeyPair, call: &Call, put: u64, take: u64) -> Tx {
        let notes = self.c.ledger.notes_of(&by.commit());
        let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
        let (ids, back) = (
            notes.iter().map(|n| n.id).collect(),
            total + take - put - MIN_FEE_MICRO,
        );
        let outs = vec![(by.commit(), back)];
        self.c
            .signed(call.payload(), ids, outs, MIN_FEE_MICRO, &[by])
    }
    fn arming(&mut self, w: &mut Wallet, value: u64, slot: u32, refund: &Person) -> Arming {
        let fresh = Fresh {
            x0: (0..bhram_selfname::note::PAIRS)
                .map(|_| self.dice.roll())
                .collect(),
            tap_key: Arc::new(KeyPair::from_seed(&self.dice.roll(), KeyRole::Wallet).unwrap()),
            refund_owner: refund.key.address().owner(),
        };
        let place = self.rules.place(self.store(), &hash::bond_id(&w.s));
        let when = (rules::epoch_of(self.now()), slot);
        let entropy = self.dice.roll();
        let net = self.c.net().0;
        w.arm(&net, value, when, place.unwrap().unwrap(), fresh, &entropy)
            .unwrap()
    }
    /// Pays for an arming out of the first person's pool money.
    fn fund(&mut self, a: Arming) -> Tx {
        let fee = MIN_FORWARD_FEE_MICRO;
        let what = a.from_pool().unwrap();
        let p = &self.people[0];
        let notes = p.pick(what.amount.micro() + fee);
        let entropy = self.dice.roll();
        p.pool
            .forward(&p.key, &self.terms(fee), what, &notes, &entropy)
            .unwrap()
    }
    /// What a payer hands over with the note: block, signatures, place.
    fn certificate(&self, note: &NoteRecord) -> (Vec<u8>, KnownValidators) {
        let (block, commit) = self.c.blocks.last().unwrap();
        let l = &self.c.ledger;
        let record = l.prove_module(ModuleId::SelfName, &note_key(&note.id()));
        let cert = Certificate {
            header: block.header.clone(),
            commit: commit.clone(),
            record: record.unwrap(),
        };
        let phone = KnownValidators {
            genesis: self.c.net(),
            sets: vec![(*l.validators_at(block.header.height).unwrap()).clone()],
        };
        (cert.to_bytes(), phone)
    }
    /// The whole tap: request, payment, the payee's checks without
    /// internet, and its claim, unsent.
    fn tap(&mut self, w: &mut Wallet, note: &NoteRecord, to: usize) -> (KeyPair, Tx, Call) {
        let me = KeyPair::from_seed(&self.dice.roll(), KeyRole::Wallet).unwrap();
        let mut payee = Payee {
            key: me.commit(),
            into: self.people[to].key.address().owner(),
            store: MemStore::default(),
            synced_ms: self.now(),
            flags: vec![],
            params: Params::V1,
        };
        let (cert, phone) = self.certificate(note);
        let nonce = self.dice.roll();
        let req = payee.request(note, self.now(), nonce).unwrap();
        let tap = w.pay(&note.id(), &req).unwrap();
        payee
            .accept(note, &cert, &tap, &phone, self.now())
            .unwrap();
        let (tx, call) = self.claim(&me, note, req, tap);
        (me, tx, call)
    }
    /// The payee has no money but the note: no inputs, the fee comes out.
    fn claim(&self, me: &KeyPair, note: &NoteRecord, req: Request, tap: Tap) -> (Tx, Call) {
        let call = Call::Claim {
            note: note.id(),
            req,
            tap: Box::new(tap),
        };
        let tx = self
            .c
            .signed(call.payload(), vec![], vec![], MIN_FEE_MICRO, &[me]);
        (tx, call)
    }
}

/// A payer with a bond a week old and 90 BHRAM in the pool.
fn start(people: usize) -> (World, Wallet, Arc<KeyPair>) {
    let mut c = Chain::new(4, 24 * HOUR);
    let mods = modules();
    c.genesis.modules = mods.iter().map(|m| ModuleVersion::of(m.as_ref())).collect();
    c.ledger = Ledger::genesis_with(&c.genesis, mods).unwrap();
    let owner = key(3, 1);
    fund(&mut c, &owner, 100);
    let mut w = World {
        c,
        dice: Dice(0),
        rules: Rules::new(Params::V1, RealProofs),
        people: (0..people).map(|n| Person::new(1 + n as u8, 0)).collect(),
    };
    let notes = w.c.ledger.notes_of(&owner.commit());
    let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let inputs = notes
        .iter()
        .map(|n| TxIn {
            note: n.id,
            unlock: Unlock::Key,
        })
        .collect();
    let change = TxOut {
        value: amt(total - 90 * COIN - MIN_POOL_FEE_MICRO),
        owner: owner.commit(),
        lock: None,
    };
    let me = &w.people[0].key;
    let terms = w.terms(MIN_POOL_FEE_MICRO);
    let to = me.address();
    let mut tx = shield(me, &terms, inputs, vec![change], &to, bhram(90), &[1; 32]).unwrap();
    tx.sign(&owner).unwrap();
    w.block(2_000, &[tx]);
    assert_eq!(w.people[0].balance(), 90 * COIN);

    let payer = Payer {
        s: w.dice.roll(),
        journal: MemStore::default(),
        guard: Chip([0; 32]),
        vault: Vault::default(),
    };
    let open = Call::Bond {
        id: hash::bond_id(&payer.s),
        owner: owner.commit(),
        evidence: waived(),
    };
    let amount = rules::bond_amount(&Params::V1);
    // Not for a bond of somebody else's money, and not for less.
    let less = w.call(&owner, &open, amount - 1, 0);
    assert!(w.c.ledger.check_tx(&less).is_err());
    let tx = w.call(&owner, &open, amount, 0);
    w.block(2_000, &[tx]);
    assert_eq!(w.held(ModuleId::SelfName), amount);
    w.pass(7 * 24 + 1);
    (w, payer, owner)
}

fn with_kind(tx: &Tx, f: impl FnOnce(&mut Forward)) -> Tx {
    let Payload::Module { body, .. } = &tx.payload else {
        panic!()
    };
    let mut forward = <Forward as bhram_core::Decode>::from_bytes(body).unwrap();
    f(&mut forward);
    let mut out = tx.clone();
    out.payload = Payload::Module {
        kind: FORWARD,
        body: forward.to_bytes(),
    };
    out
}

#[test]
fn from_the_pool_through_a_tap_and_back_into_the_pool() {
    let (mut w, mut payer, _) = start(3);
    let bonded = w.held(ModuleId::SelfName);
    let refund = Person::new(1, 7);
    let a = w.arming(&mut payer, 25 * COIN, 0, &refund);
    let note = a.record.clone();
    let arm = w.fund(a.clone());
    println!("arming transaction: {} bytes", arm.to_bytes().len());
    // Nothing in it names the payer.
    assert!(arm.inputs.is_empty() && arm.outputs.is_empty() && arm.signers.is_empty());

    // Attacks on the transaction under way. The pool's proof covers every
    // byte but the proofs; the note's proof covers the record.
    let refused = |w: &World, tx: &Tx| w.c.ledger.check_tx(tx).unwrap_err().to_string();
    let mallory = [66; 32];
    let hers = with_kind(&arm, |f| f.data[108..140].copy_from_slice(&mallory));
    assert!(refused(&w, &hers).contains("private proof does not verify"));
    let more = with_kind(&arm, |f| f.amount = bhram(24));
    assert!(refused(&w, &more).contains("private proof does not verify"));
    let elsewhere = with_kind(&arm, |f| f.to = ModuleId::Offline as u8);
    assert!(w.c.ledger.check_tx(&elsewhere).is_err());
    let ModuleProof::Raw(both) = &arm.proof else {
        panic!()
    };
    let mut broken = arm.clone();
    let mut bytes = both.clone();
    *bytes.last_mut().unwrap() ^= 1;
    broken.proof = ModuleProof::Raw(bytes);
    assert!(refused(&w, &broken).contains("arming proof does not verify"));
    let mut without = arm.clone();
    without.proof = ModuleProof::Raw(both[..both.len() - a.proof.0.len()].to_vec());
    assert!(refused(&w, &without).contains("arming proof does not verify"));
    // The record changed before the pool's proof is made: now the pool
    // agrees and the note's proof does not.
    let mut other = a.clone();
    other.record.refund_owner = mallory;
    let other = w.fund(other);
    assert!(refused(&w, &other).contains("arming proof does not verify"));
    let mut worth = a.clone();
    worth.record.value = 5 * COIN;
    let worth = w.fund(worth);
    assert!(refused(&w, &worth).contains("arming proof does not verify"));
    // Not enough money for what the record says.
    let mut cheap = a.clone().from_pool().unwrap();
    cheap.amount = bhram(1);
    let p = &w.people[0];
    let notes = p.pick(COIN + MIN_FORWARD_FEE_MICRO);
    let terms = w.terms(MIN_FORWARD_FEE_MICRO);
    let cheap = p.pool.forward(&p.key, &terms, cheap, &notes, &[9; 32]);
    assert!(refused(&w, &cheap.unwrap()).contains("not the note's value"));

    // Before it is in a block no phone takes it.
    w.block(2_000, std::slice::from_ref(&arm));
    assert!(w.c.ledger.check_tx(&arm).is_err(), "once");
    assert_eq!(w.held(ModuleId::SelfName), bonded + 25 * COIN);
    assert_eq!(
        w.people[0].balance(),
        65 * COIN - MIN_FORWARD_FEE_MICRO,
        "change came back privately"
    );
    let (cert, phone) = w.certificate(&note);
    // `World::block` lets a minute pass.
    let armed = phone.issued_ms(&note, &cert).unwrap();
    assert_eq!(armed, w.now() - 60_000);
    let mut never = note.clone();
    never.value = 100 * COIN;
    assert!(phone.issued_ms(&never, &cert).is_err());
    let stranger = KnownValidators {
        genesis: w.c.net(),
        sets: vec![],
    };
    assert!(stranger.issued_ms(&note, &cert).is_err());

    // The tap, and what a thief can do with the claim on its way.
    let (me, claim, call) = w.tap(&mut payer, &note, 1);
    println!("claim: {} bytes", claim.to_bytes().len());
    let Call::Claim { req, tap, .. } = call else {
        panic!()
    };
    let thief = key(3, 66);
    let (stolen, _) = w.claim(&thief, &note, req.clone(), *tap.clone());
    assert!(refused(&w, &stolen).contains("payee must sign"));
    let mut turned = claim.clone();
    turned.payload = Call::Claim {
        note: note.id(),
        req: Request {
            into: w.people[2].key.address().owner(),
            ..req.clone()
        },
        tap: tap.clone(),
    }
    .payload();
    assert!(w.c.ledger.check_tx(&turned).is_err());
    // The payee itself may not take more than the fee out.
    let greedy = w.c.signed(
        claim.payload.clone(),
        vec![],
        vec![(me.commit(), COIN)],
        MIN_FEE_MICRO,
        &[&me],
    );
    assert!(w.c.ledger.check_tx(&greedy).is_err());
    let burnt = rules::MAX_CLAIM_FEE + 1;
    let burnt = w
        .c
        .signed(claim.payload.clone(), vec![], vec![], burnt, &[&me]);
    assert!(refused(&w, &burnt).contains("fee is too high"));

    w.block(2_000, std::slice::from_ref(&claim));
    assert!(refused(&w, &claim).contains("claimed already"));
    w.pass(5);
    assert_eq!(w.people[1].balance(), 0, "not before six hours");
    w.pass(2);
    // `World::block` has checked that wallets that saw only what a node
    // serves agree with the pool's record.
    assert_eq!(w.people[1].balance(), 25 * COIN - MIN_FEE_MICRO);
    assert_eq!(w.held(ModuleId::SelfName), bonded);

    // It is money like any other in the pool.
    let shop = &w.people[1];
    let to = w.people[2].key.address();
    let notes = shop.pick(10 * COIN + MIN_POOL_FEE_MICRO);
    let on = shop
        .pool
        .transfer(
            &shop.key,
            &w.terms(MIN_POOL_FEE_MICRO),
            &to,
            bhram(10),
            &notes,
            &[8; 32],
        )
        .unwrap();
    w.block(2_000, &[on]);
    assert_eq!(w.people[2].balance(), 10 * COIN);
    let epoch = w.c.ledger.epoch();
    w.c.until_epoch(epoch + 1);
}

/// One note paid twice, one never claimed; then the ledger is locked.
#[test]
fn a_copy_names_its_maker_a_refund_returns_and_a_lock_frees_bonds() {
    let (mut w, mut payer, owner) = start(3);
    // The refund goes to an address of the payer used for nothing else.
    w.people.push(Person::new(1, 1));
    w.people[3].pool = {
        // It follows the pool from its beginning, as any wallet.
        let mut p = PoolWallet::for_new_keys(w.people[3].key.viewing_key().clone());
        for (b, _) in &w.c.blocks {
            for tx in &b.txs {
                if let Ok((body, _)) = body::parse(tx) {
                    p.apply(&body);
                }
            }
        }
        p
    };
    let refund = Person::new(1, 1);
    let a = w.arming(&mut payer, 5 * COIN, 0, &refund);
    let lost = a.record.clone();
    let arm = w.fund(a);
    w.block(2_000, &[arm]);
    // A device of the same owner that lost its memory: a cheat.
    let a = w.arming(&mut payer, 25 * COIN, 1, &Person::new(1, 2));
    let note = a.record.clone();
    let arm = w.fund(a);
    w.block(2_000, &[arm]);
    let mut twin = Payer {
        s: payer.s,
        journal: MemStore::default(),
        guard: Chip([0; 32]),
        vault: payer.vault.clone(),
    };
    twin.guard.mint(&mut twin.journal, &note.id()).unwrap();
    let (_, first, _) = w.tap(&mut payer, &note, 1);
    let (_, second, _) = w.tap(&mut twin, &note, 2);
    w.block(2_000, &[first]);
    assert!(cuts_from(w.store(), 0, 9).unwrap().is_empty());
    let safe = w.c.ledger.supply().insurance + w.c.ledger.supply().burned;
    w.block(2_000, &[second]);
    let cuts = cuts_from(w.store(), 0, 9).unwrap();
    assert_eq!(cuts.len(), 1);
    assert_eq!(cuts[0].s.0, payer.s, "the copy named its maker");
    let now = w.c.ledger.supply().insurance + w.c.ledger.supply().burned;
    assert!(now - safe >= rules::penalty(&Params::V1));
    // The owner cannot save his bond any more, nor arm under it.
    let id = hash::bond_id(&payer.s);
    let run = w.call(&owner, &Call::Unbond { id }, 0, 0);
    assert!(w.c.ledger.check_tx(&run).is_err());

    // An honest bond, for the lock.
    let honest = key(3, 2);
    fund(&mut w.c, &honest, 150);
    let other = [77; 32];
    let open = Call::Bond {
        id: other,
        owner: honest.commit(),
        evidence: waived(),
    };
    let amount = rules::bond_amount(&Params::V1);
    let tx = w.call(&honest, &open, amount, 0);
    w.block(2_000, &[tx]);
    w.pass(89);
    assert_eq!(w.people[1].balance(), 25 * COIN - MIN_FEE_MICRO);
    assert_eq!(w.people[2].balance(), 25 * COIN - MIN_FEE_MICRO);
    assert_eq!(w.people[3].balance(), 5 * COIN, "nobody claimed it");
    assert!(w.store().get(&note_key(&lost.id())).is_none());
    assert_eq!(w.held(ModuleId::SelfName), amount);

    // The lock: three of four validators, a day's notice.
    let at_ms = w.now() + 25 * HOUR;
    let votes: Vec<Tx> = (0..3)
        .map(|i| {
            let v = key(1, i);
            let p = Payload::EmergencyVote {
                validator: v.commit(),
                at_ms,
            };
            w.c.signed(p, vec![], vec![], 0, &[&v])
        })
        .collect();
    w.block(2_000, &votes);
    w.pass(26);
    assert!(w.c.ledger.locked());
    let home = |w: &World, to: OwnerCommit, fee: u64| {
        let p = Call::Withdraw { id: other }.payload();
        w.c.signed(p, vec![], vec![(to, amount - fee)], fee, &[])
    };
    let good = home(&w, honest.commit(), MIN_FEE_MICRO);
    assert!(w.c.why(&good).to_string().contains("cannot withdraw yet"));
    w.pass(rules::drain_ms(&Params::V1) / HOUR + 1);
    for bad in [
        home(&w, owner.commit(), MIN_FEE_MICRO),
        home(&w, honest.commit(), COIN),
        w.call(&honest, &Call::Withdraw { id: other }, 0, amount),
        w.call(&honest, &Call::Unbond { id: other }, 0, 0),
    ] {
        assert!(w.c.ledger.check_tx(&bad).is_err());
    }
    // Made anew: a transaction waits a day at most.
    let good = home(&w, honest.commit(), MIN_FEE_MICRO);
    let before = w.c.balance(&honest);
    w.block(2_000, std::slice::from_ref(&good));
    assert_eq!(w.c.balance(&honest), before + amount - MIN_FEE_MICRO);
    assert!(w.c.ledger.check_tx(&good).is_err());
    assert!(bond(w.store(), &other).unwrap().is_none());
    assert_eq!(w.held(ModuleId::SelfName), 0);

    // The pool rests on hashes: payments inside it go on.
    let shop = &w.people[1];
    let notes = shop.pick(COIN + MIN_POOL_FEE_MICRO);
    let terms = w.terms(MIN_POOL_FEE_MICRO);
    let to = w.people[2].key.address();
    let on = shop
        .pool
        .transfer(&shop.key, &terms, &to, bhram(1), &notes, &[8; 32]);
    w.block(2_000, &[on.unwrap()]);
}

/// Paid by tap, not claimed, then the ledger is locked. The payee's phone
/// shows the note without any signature that counts, and is paid; nobody
/// can turn it to himself.
#[test]
fn a_tap_from_before_the_lock_is_paid_after_it() {
    let (mut w, mut payer, _) = start(3);
    let at_ms = w.now() + 25 * HOUR;
    let votes: Vec<Tx> = (0..3)
        .map(|i| {
            let v = key(1, i);
            let p = Payload::EmergencyVote {
                validator: v.commit(),
                at_ms,
            };
            w.c.signed(p, vec![], vec![], 0, &[&v])
        })
        .collect();
    w.block(2_000, &votes);
    w.pass(23);
    let bonded = w.held(ModuleId::SelfName);
    let a = w.arming(&mut payer, 25 * COIN, 0, &Person::new(1, 7));
    let note = a.record.clone();
    let arm = w.fund(a);
    w.block(2_000, &[arm]);
    let (_, signed, call) = w.tap(&mut payer, &note, 1);
    let bare = |c: &Chain, call: &Call| c.signed(call.payload(), vec![], vec![], 0, &[]);
    let late = bare(&w.c, &call);
    assert!(w.c.ledger.check_tx(&late).is_err(), "before the lock it signs");
    w.pass(3);
    assert!(w.c.ledger.locked());
    assert!(w.c.ledger.check_tx(&signed).is_err());
    let Call::Claim { note: id, req, tap } = call else {
        panic!()
    };
    let turned = Call::Claim {
        note: id,
        req: Request {
            into: [66; 32],
            ..req
        },
        tap,
    };
    assert!(w.c.ledger.check_tx(&bare(&w.c, &turned)).is_err());
    w.block(2_000, std::slice::from_ref(&late));
    assert!(w.c.ledger.check_tx(&late).is_err(), "once");
    w.pass(10);
    assert_eq!(w.people[1].balance(), 0, "not before the claim time is over");
    w.pass(68);
    assert_eq!(w.people[1].balance(), 25 * COIN);
    assert_eq!(w.held(ModuleId::SelfName), bonded);
}

/// The two verifiers of the arming proof differ. The arming is refused,
/// the proof goes on the chain by itself, and from there on nobody arms a
/// note. One armed before is claimed and paid; the pool goes on.
#[test]
fn a_disagreement_stops_arming_and_nothing_else() {
    let (mut w, mut payer, _) = start(3);
    let a = w.arming(&mut payer, 5 * COIN, 0, &Person::new(1, 7));
    let note = a.record.clone();
    let arm = w.fund(a);
    w.block(2_000, &[arm]);
    let a = w.arming(&mut payer, 25 * COIN, 1, &Person::new(1, 8));
    let arm = w.fund(a);
    // While they agree there is nothing to show, good proof or bad.
    let ModuleProof::Raw(both) = &arm.proof else {
        panic!()
    };
    let mut broken = arm.clone();
    let mut bytes = both.clone();
    *bytes.last_mut().unwrap() ^= 1;
    broken.proof = ModuleProof::Raw(bytes);
    assert_eq!(w.c.ledger.check_tx(&arm), Ok(()));
    assert!(matches!(w.c.why(&broken), bhram_ledger::Error::Proof(_)));
    for tx in [&arm, &broken] {
        assert_eq!(Dispute::about(tx, &SometimesFalse), None);
        assert_eq!(Dispute::about(tx, &RealProofs), None);
    }
    // One errs, in either direction.
    for (tx, which) in [(&arm, Accepted::First), (&broken, Accepted::Second)] {
        let why = lying(|| w.c.why(tx));
        assert!(is_disagreement(&why), "{why}");
        let d = lying(|| Dispute::about(tx, &SometimesFalse)).unwrap();
        assert!(w.c.ledger.check_tx(&d).is_err(), "not true for the others");
        assert_eq!(lying(|| w.c.ledger.check_tx(&d)), Ok(()));
        let Payload::Module { body, .. } = &d.payload else {
            panic!()
        };
        let said = <Dispute as bhram_core::Decode>::from_bytes(body).unwrap();
        assert_eq!(lying(|| said.settle(&d, &SometimesFalse)), Ok(which));
        let mut paid = d.clone();
        paid.fee = amt(MIN_FEE_MICRO);
        paid.valid_until_ms = arm.valid_until_ms;
        assert!(lying(|| w.c.ledger.check_tx(&paid)).is_err());
        let mut empty = d.clone();
        empty.proof = ModuleProof::None;
        assert!(lying(|| w.c.ledger.check_tx(&empty)).is_err());
    }
    let d = lying(|| Dispute::about(&arm, &SometimesFalse)).unwrap();
    lying(|| w.block(2_000, std::slice::from_ref(&d)));
    let stop = stopped(w.store()).unwrap().unwrap();
    assert_eq!((stop.dispute, stop.accepted), (d.hash(), Accepted::First));
    // Every node has the record, so even one whose verifiers agree refuses.
    assert!(w.c.why(&arm).to_string().contains("no note is armed any more"));
    assert!(lying(|| w.c.ledger.check_tx(&d)).is_err(), "once");
    let (_, claim, _) = w.tap(&mut payer, &note, 1);
    w.block(2_000, &[claim]);
    w.pass(7);
    assert_eq!(w.people[1].balance(), 5 * COIN - MIN_FEE_MICRO);
    let shop = &w.people[1];
    let notes = shop.pick(COIN + MIN_POOL_FEE_MICRO);
    let (terms, to) = (w.terms(MIN_POOL_FEE_MICRO), w.people[2].key.address());
    let on = shop
        .pool
        .transfer(&shop.key, &terms, &to, bhram(1), &notes, &[8; 32]);
    w.block(2_000, &[on.unwrap()]);
    assert_eq!(w.people[2].balance(), COIN);
}
