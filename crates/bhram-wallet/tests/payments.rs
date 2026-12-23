//! The wallet against a toy chain that crashes, stays silent, repeats itself
//! and lies. Real cryptography and the real ledger are covered elsewhere;
//! here the question is only: is money ever paid twice, lost or misreported?
use bhram_wallet::host::*;
use bhram_wallet::model::*;
use bhram_wallet::{Id, Presence, Preview, Result, Secret, Wallet, WalletError};
use pollster::block_on;
use proptest::prelude::*;
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const PW: &str = "tulip arcade 58 mill";
const FEE: u64 = 10;

fn h(parts: &[&[u8]]) -> Id {
    let mut d = Sha3_256::new();
    for p in parts { d.update((p.len() as u64).to_be_bytes()); d.update(p); }
    Id(d.finalize().into())
}

#[derive(Serialize, Deserialize, Clone)]
struct ToyTx { spends: Vec<Id>, pays: Vec<(String, u64)>, fee: u64, owner: String, until: u64 }
impl ToyTx { fn id(&self) -> Id { h(&[&serde_json::to_vec(self).unwrap()]) } }

#[derive(Clone)]
struct Coin { owner: String, value: u64, height: u64 }

#[derive(Default)]
struct Ledger { now: Rc<Cell<u64>>, coins: BTreeMap<Id, Coin>, blocks: Vec<Vec<ToyTx>>, pool: Vec<ToyTx>, minted: u64, burned: u64, seen: BTreeSet<Vec<u8>> }

impl Ledger {
    fn mint(&mut self, to: &str, value: u64) {
        let height = self.blocks.len() as u64 + 1;
        let t = ToyTx { spends: vec![], pays: vec![(to.into(), value)], fee: 0, owner: format!("mint{height}{}", self.minted), until: 0 };
        self.minted += value;
        self.blocks.push(vec![t.clone()]);
        self.coins.insert(h(&[&t.id().0, &[0]]), Coin { owner: to.into(), value, height });
    }
    fn valid(&self, t: &ToyTx) -> bool {
        let mut total = 0;
        for s in &t.spends { match self.coins.get(s) { Some(c) if c.owner == t.owner => total += c.value, _ => return false } }
        !t.spends.is_empty() && self.now.get() <= t.until && t.fee >= FEE && total == t.fee + t.pays.iter().map(|p| p.1).sum::<u64>()
    }
    fn submit(&mut self, bytes: &[u8]) -> Submitted {
        self.seen.insert(bytes.to_vec());
        let t: ToyTx = serde_json::from_slice(bytes).unwrap();
        let known = self.blocks.iter().flatten().chain(&self.pool).any(|x| x.id() == t.id());
        let clash = self.pool.iter().any(|x| x.spends.iter().any(|s| t.spends.contains(s)));
        if known { return Submitted::Taken; }
        if clash || !self.valid(&t) {
            return Submitted::Rejected { code: "NOTE_SPENT".into(), message: "already used".into() };
        }
        self.pool.push(t);
        Submitted::Taken
    }
    fn mine(&mut self) {
        let height = self.blocks.len() as u64 + 1;
        let mut done = vec![];
        for t in std::mem::take(&mut self.pool) {
            if !self.valid(&t) { continue; }
            for s in &t.spends { self.coins.remove(s); }
            for (i, (to, v)) in t.pays.iter().enumerate() {
                if *v > 0 { self.coins.insert(h(&[&t.id().0, &[i as u8]]), Coin { owner: to.clone(), value: *v, height }); }
            }
            self.burned += t.fee;
            done.push(t);
        }
        self.blocks.push(done);
    }
    fn has(&self, addr: &str) -> u64 { self.coins.values().filter(|c| c.owner == addr).map(|c| c.value).sum() }
    fn check(&self) { assert_eq!(self.minted, self.burned + self.coins.values().map(|c| c.value).sum::<u64>()); }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Net { Good, LoseRequest, LoseReply, Refuse, HideSpends }

/// Shared by everything in one test: the chain, the disk, and a countdown
/// after which the "computer" loses power.
struct World { ledger: RefCell<Ledger>, net: Cell<Net>, fuse: Cell<i64>, dead: Cell<bool>, /** This device's clock is ahead by so much. */ ahead: Cell<u64>, now: Rc<Cell<u64>>, fake: RefCell<BTreeMap<Id, Coin>> }
impl World {
    fn new() -> Rc<Self> {
        let now = Rc::new(Cell::new(1_000_000));
        let ledger = RefCell::new(Ledger { now: now.clone(), ..Default::default() });
        Rc::new(Self { ledger, net: Cell::new(Net::Good), fuse: Cell::new(-1),
            dead: Cell::new(false), ahead: Cell::new(0), now, fake: Default::default() })
    }
    /// Counts one step. True: power goes out at this step.
    fn step(&self) -> bool {
        if self.dead.get() { return true; }
        let f = self.fuse.get();
        if f == 0 { self.dead.set(true); return true; }
        if f > 0 { self.fuse.set(f - 1); }
        false
    }
}

type Files = Rc<RefCell<BTreeMap<Slot, Vec<u8>>>>;
#[derive(Clone)]
struct Disk { w: Rc<World>, files: Files }
impl Storage for Disk {
    async fn load(&self, slot: Slot) -> std::result::Result<Option<Vec<u8>>, StorageError> {
        if self.w.dead.get() { return Err(StorageError("no power".into())); }
        Ok(self.files.borrow().get(&slot).cloned())
    }
    async fn swap(&self, slot: Slot, expect: Expect, new: &[u8]) -> std::result::Result<Swap, StorageError> {
        // Power can go before the write and between the write and the answer.
        if self.w.step() { return Err(StorageError("no power".into())); }
        let cur = self.files.borrow().get(&slot).cloned();
        let ok = match expect { Expect::Anything => true, Expect::Nothing => cur.is_none(),
            Expect::Digest(d) => cur.as_deref().map(digest) == Some(d) };
        if !ok { return Ok(Swap::Conflict); }
        self.files.borrow_mut().insert(slot, new.to_vec());
        if self.w.step() { return Err(StorageError("no power".into())); }
        Ok(Swap::Done)
    }
}

struct ToyChain(Rc<World>);
impl Chain for ToyChain {
    async fn tip(&self, _: &mut String) -> Result<(u64, u64)> {
        if self.0.dead.get() || self.0.net.get() == Net::LoseRequest { return Err(WalletError::Offline); }
        Ok((self.0.ledger.borrow().blocks.len() as u64, self.0.now.get()))
    }
    async fn history(&self, _: &mut String, a: &str, after: u64) -> Result<Vec<TxFact>> {
        if self.0.net.get() == Net::HideSpends { return Ok(vec![]); }
        let l = self.0.ledger.borrow();
        Ok(l.blocks.iter().enumerate().skip(after as usize).flat_map(|(i, b)| b.iter().map(move |t| (i, t)))
            .filter(|(_, t)| t.owner == a || t.pays.iter().any(|p| p.0 == a))
            .map(|(i, t)| TxFact { id: t.id(), height: i as u64 + 1, time_ms: 0, kind: "transfer".into(),
                spent: t.spends.clone(), received: 0, sent: 0, private_received: 0, private_sent: 0,
                created: t.pays.iter().enumerate().filter(|(_, p)| p.0 == a && p.1 > 0).map(|(n, p)| NoteFact {
                    id: h(&[&t.id().0, &[n as u8]]), value: p.1, height: i as u64 + 1, lock: None, owner: None, proven: true }).collect(), fee: t.fee, contracts: vec![], with: vec![] }).collect())
    }
    async fn reported_notes(&self, a: &str) -> Result<Vec<NoteFact>> {
        Ok(self.0.ledger.borrow().coins.iter().filter(|(_, c)| c.owner == a)
            .chain(self.0.fake.borrow().iter())
            .map(|(id, c)| NoteFact { id: *id, value: c.value, height: c.height, lock: None, owner: None, proven: true }).collect())
    }
    async fn prove_notes(&self, _: &mut String, a: &str, ids: &[Id]) -> Result<Vec<NoteFact>> {
        // Only what the ledger really has can be proven.
        Ok(self.0.ledger.borrow().coins.iter().filter(|(id, c)| c.owner == a && ids.contains(id))
            .map(|(id, c)| NoteFact { id: *id, value: c.value, height: c.height, lock: None, owner: None, proven: true }).collect())
    }
    async fn positions(&self, _: &str) -> Result<Vec<Position>> { Ok(vec![]) }
    async fn faucet_turn(&self, _: &str) -> Result<u64> { Ok(0) }
    async fn absent(&self, _: &mut String, id: Id, from: u64, until_ms: u64) -> Result<bool> {
        let l = self.0.ledger.borrow();
        Ok(self.0.now.get() > until_ms && !l.blocks[from as usize..].iter().flatten().any(|t| t.id() == id))
    }
    async fn submit(&self, bytes: &[u8]) -> Submitted {
        if self.0.step() { return Submitted::NoAnswer; }
        let r = match self.0.net.get() {
            Net::LoseRequest => Submitted::NoAnswer,
            Net::Refuse => Submitted::Rejected { code: "NO".into(), message: "because".into() },
            Net::LoseReply => { self.0.ledger.borrow_mut().submit(bytes); Submitted::NoAnswer }
            _ => self.0.ledger.borrow_mut().submit(bytes),
        };
        if self.0.step() { return Submitted::NoAnswer; }
        r
    }
}

struct Toy;
impl Protocol for Toy {
    fn network(&self) -> &str { "toy" }
    type Keys = String;
    fn unlock(&self, s: &Secret) -> Result<String> { Ok(format!("a{}", &h(&[s.words()?.as_bytes()]).to_string()[..20])) }
    fn address_of(&self, k: &String) -> String { k.clone() }
    fn valid_address(&self, a: &str) -> bool { a.starts_with('a') }
    fn release(&self, _: &[String], _: &NoteFact, _: &Unlock, _: Option<&str>, _: u64) -> Result<u64> { Err(WalletError::NoteUsed) }
    fn concerns(&self, _: &[String], _: &NoteFact) -> bool { false }
    fn watch_after(&self, _: &str, _: &Template) -> Result<Option<String>> { Ok(None) }
    fn claims(&self, _: &str, _: &Action, _: u64) -> Vec<Id> { vec![] }
    fn max_inputs(&self) -> usize { 16 }
    fn fee(&self, _: &Action, _: usize, _: bool) -> Result<u64> { Ok(FEE) }
    fn sign(&self, me: &String, p: &Plan<'_>) -> Result<Signed> {
        let me = me.clone();
        let mut pays = vec![];
        if let Action::Send { to, amount, .. } = p.action { pays.push((to.clone(), *amount)); }
        if p.change > 0 { pays.push((me.clone(), p.change)); }
        let t = ToyTx { spends: p.notes.iter().map(|n| n.id).collect(), pays, fee: p.fee, owner: me, until: p.valid_until_ms };
        Ok(Signed { id: t.id(), bytes: serde_json::to_vec(&t).unwrap() })
    }
}

struct Time(Rc<World>);
impl Clock for Time { fn now_ms(&self) -> u64 { self.0.now.get() + self.0.ahead.get() } }

type W = Wallet<Disk, ToyChain, Toy, Time>;
fn device(w: &Rc<World>, files: &Files) -> W {
    Wallet::new(Disk { w: w.clone(), files: files.clone() }, ToyChain(w.clone()), Toy, Time(w.clone()))
}
fn send(to: &str, amount: u64) -> Action { Action::Send { to: to.into(), amount, note: None } }

/// Opening costs a real Argon2id run; the crash tests share one secret and
/// clone the files instead of creating wallets over and over.
fn fresh(w: &Rc<World>, coins: &[u64]) -> (W, Files, String) {
    let files: Files = Default::default();
    let mut a = device(w, &files);
    let me = block_on(a.create(PW)).unwrap().address;
    for c in coins { w.ledger.borrow_mut().mint(&me, *c); }
    block_on(a.sync()).unwrap();
    (a, files, me)
}

#[test]
fn plain_payment_and_double_click() {
    let w = World::new();
    let (mut a, _, me) = fresh(&w, &[100, 60]);
    assert_eq!(a.balance().unwrap().available, 160);
    let p = block_on(a.prepare(send("abob", 30))).unwrap();
    assert_eq!((p.amount, p.fee, p.total, p.change), (30, 10, 40, 20));
    assert!(w.ledger.borrow().seen.is_empty(), "a preview sends nothing");
    let x = block_on(a.confirm(&p.draft)).unwrap();
    let y = block_on(a.confirm(&p.draft)).unwrap();
    assert_eq!((x.id, &x.status), (y.id, &Status::Pending));
    let b = a.balance().unwrap();
    assert_eq!((b.available, b.pending), (100, 60));
    let again = block_on(a.prepare(send("abob", 30))).unwrap();
    assert_eq!(again.same_as_pending, Some(x.id));
    w.ledger.borrow_mut().mine();
    let r = block_on(a.sync()).unwrap();
    assert_eq!(r.finished, vec![x.id]);
    assert!(matches!(a.payment(x.id).unwrap().status, Status::Final { .. }));
    assert_eq!(w.ledger.borrow().has("abob"), 30);
    assert_eq!(a.balance().unwrap().available, w.ledger.borrow().has(&me));
    // The second preview chose the 100 note, which is still there.
    block_on(a.confirm(&again.draft)).unwrap();
}

#[test]
fn power_cut_at_every_step_pays_exactly_once() {
    let w0 = World::new();
    let (_, files0, me) = fresh(&w0, &[100, 100, 100]);
    let mut cuts = 0;
    for fuse in 0.. {
        let w = World::new();
        for _ in 0..3 { w.ledger.borrow_mut().mint(&me, 100); }
        let files: Files = Rc::new(RefCell::new(files0.borrow().clone()));
        let mut a = device(&w, &files);
        block_on(a.open(PW)).unwrap();
        block_on(a.sync()).unwrap();
        w.fuse.set(fuse);
        let p = block_on(a.prepare(send("abob", 30))).unwrap();
        let _ = block_on(a.confirm(&p.draft));
        let cut = w.dead.get();
        drop(a);
        // Power is back.
        w.dead.set(false);
        w.fuse.set(-1);
        w.now.set(w.now.get() + 3_600_000);
        let mut a = device(&w, &files);
        block_on(a.open(PW)).unwrap();
        if a.payments().unwrap().is_empty() {
            // The screen shows no payment, so the person pays again.
            assert!(w.ledger.borrow().seen.is_empty(), "sent but not remembered (step {fuse})");
            let p = block_on(a.prepare(send("abob", 30))).unwrap();
            block_on(a.confirm(&p.draft)).unwrap();
        }
        for _ in 0..3 { block_on(a.sync()).unwrap(); w.ledger.borrow_mut().mine(); }
        block_on(a.sync()).unwrap();
        assert_eq!(w.ledger.borrow().has("abob"), 30, "step {fuse}");
        assert_eq!(w.ledger.borrow().seen.len(), 1, "different bytes were sent (step {fuse})");
        assert_eq!(a.payments().unwrap().len(), 1);
        assert_eq!(a.balance().unwrap().available, w.ledger.borrow().has(&me));
        w.ledger.borrow().check();
        if !cut { break; }
        cuts += 1;
    }
    assert!(cuts >= 5, "only {cuts} crash points reached");
}

#[test]
fn silence_and_refusals_never_fail_a_payment() {
    for net in [Net::LoseRequest, Net::LoseReply, Net::Refuse] {
        let w = World::new();
        let (mut a, _, _) = fresh(&w, &[100, 100]);
        w.net.set(net);
        let p = block_on(a.prepare(send("abob", 30))).unwrap();
        let x = block_on(a.confirm(&p.draft)).unwrap();
        assert_eq!(x.status, Status::Pending, "{net:?}");
        assert_eq!(x.node_said.is_some(), net == Net::Refuse);
        for _ in 0..5 { w.now.set(w.now.get() + 600_000); let _ = block_on(a.sync()); }
        assert_eq!(a.payment(x.id).unwrap().status, Status::Pending);
        assert_eq!(a.balance().unwrap().pending, 100, "its money stays reserved");
        w.net.set(Net::Good);
        w.now.set(w.now.get() + 600_000);
        block_on(a.sync()).unwrap();
        w.ledger.borrow_mut().mine();
        block_on(a.sync()).unwrap();
        assert!(matches!(a.payment(x.id).unwrap().status, Status::Final { .. }));
        assert_eq!((w.ledger.borrow().has("abob"), w.ledger.borrow().seen.len()), (30, 1));
    }
}

#[test]
fn two_devices_with_the_same_words() {
    let w = World::new();
    let (mut a, _, me) = fresh(&w, &[100]);
    let words = block_on(a.reveal(PW)).unwrap();
    let files_b: Files = Default::default();
    let mut b = device(&w, &files_b);
    let i = block_on(b.restore(PW, Secret::from_words(&words).unwrap())).unwrap();
    assert!(i.address == me && i.backed_up && !a.info().unwrap().backed_up);
    block_on(b.sync()).unwrap();
    assert!(matches!(block_on(b.prepare(send("acarol", 50))), Err(WalletError::RestoredWait(_))));
    w.now.set(w.now.get() + 86_400_001);
    w.ledger.borrow_mut().mine();
    for x in [&mut a, &mut b] { block_on(x.sync()).unwrap(); }
    let pa = block_on(a.prepare(send("abob", 30))).unwrap();
    let pb = block_on(b.prepare(send("acarol", 50))).unwrap();
    let xa = block_on(a.confirm(&pa.draft)).unwrap();
    let xb = block_on(b.confirm(&pb.draft)).unwrap();
    assert!(xb.node_said.unwrap().contains("already used"));
    w.ledger.borrow_mut().mine();
    block_on(a.sync()).unwrap();
    block_on(b.sync()).unwrap();
    assert!(matches!(a.payment(xa.id).unwrap().status, Status::Final { .. }));
    assert_eq!(b.payment(xb.id).unwrap().status, Status::Refused { by: Some(xa.id) });
    // Both now agree on what is left, and B can pay with it.
    assert_eq!(a.balance().unwrap(), b.balance().unwrap());
    assert_eq!(b.balance().unwrap().available, 60);
    assert_eq!(w.ledger.borrow().has("acarol"), 0);
}

#[test]
fn two_windows_share_one_file() {
    let w = World::new();
    let (mut a, files, _) = fresh(&w, &[100, 100]);
    let mut b = device(&w, &files);
    block_on(b.open(PW)).unwrap();
    let pa = block_on(a.prepare(send("abob", 30))).unwrap();
    let pb = block_on(b.prepare(send("abob", 30))).unwrap();
    let xa = block_on(a.confirm(&pa.draft)).unwrap();
    // B had picked the same note before it knew about A's payment.
    assert_eq!(block_on(b.confirm(&pb.draft)).err(), Some(WalletError::NoteUsed));
    assert_eq!(b.payments().unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), vec![xa.id]);
    let pb = block_on(b.prepare(send("abob", 30))).unwrap();
    assert_eq!(pb.same_as_pending, Some(xa.id));
    block_on(b.confirm(&pb.draft)).unwrap();
    // A saves again without wiping what B did.
    block_on(a.sync()).unwrap();
    assert_eq!(a.payments().unwrap().len(), 2);
    drop((a, b));
    let mut c = device(&w, &files);
    block_on(c.open(PW)).unwrap();
    assert_eq!(c.payments().unwrap().len(), 2);
}

#[test]
fn giving_up_on_a_payment_cannot_pay_twice() {
    for original_wins in [true, false] {
        let w = World::new();
        let (mut a, _, me) = fresh(&w, &[100]);
        w.net.set(if original_wins { Net::LoseReply } else { Net::LoseRequest });
        let p = block_on(a.prepare(send("abob", 30))).unwrap();
        let x = block_on(a.confirm(&p.draft)).unwrap();
        let c = block_on(a.prepare(Action::Cancel { payment: x.id })).unwrap();
        assert_eq!((c.change, c.fee, c.amount), (90, 10, 0));
        w.net.set(Net::Good);
        let y = block_on(a.confirm(&c.draft)).unwrap();
        assert_eq!(a.balance().unwrap().pending, 100, "shared notes count once");
        assert!(block_on(a.prepare(send("abob", 30))).is_err());
        w.now.set(w.now.get() + 600_000);
        block_on(a.sync()).unwrap();
        w.ledger.borrow_mut().mine();
        block_on(a.sync()).unwrap();
        let (won, lost) = if original_wins { (x.id, y.id) } else { (y.id, x.id) };
        assert!(matches!(a.payment(won).unwrap().status, Status::Final { .. }));
        assert_eq!(a.payment(lost).unwrap().status, Status::Refused { by: Some(won) });
        assert_eq!(w.ledger.borrow().has("abob"), if original_wins { 30 } else { 0 });
        assert_eq!(a.balance().unwrap().available, w.ledger.borrow().has(&me));
        assert!(block_on(a.prepare(Action::Cancel { payment: x.id })).is_err());
    }
}

#[test]
fn a_payment_nobody_took_ends_after_its_time() {
    let w = World::new();
    let (mut a, _, me) = fresh(&w, &[100]);
    w.net.set(Net::Refuse);
    let p = block_on(a.prepare(send("abob", 30))).unwrap();
    let x = block_on(a.confirm(&p.draft)).unwrap();
    w.now.set(w.now.get() + 3_600_000);
    w.ledger.borrow_mut().mine();
    block_on(a.sync()).unwrap();
    assert_eq!(a.payment(x.id).unwrap().status, Status::Pending, "this block may still have it");
    w.now.set(w.now.get() + 1);
    w.ledger.borrow_mut().mine();
    // A node that says nothing about old transactions proves nothing...
    block_on(a.sync()).unwrap();
    assert_eq!(a.payment(x.id).unwrap().status, Status::Refused { by: None });
    assert_eq!(a.balance().unwrap().available, w.ledger.borrow().has(&me));
    // ...and the bytes are dead for ever.
    let raw = w.ledger.borrow().seen.iter().next().cloned();
    if let Some(r) = raw { assert!(matches!(w.ledger.borrow_mut().submit(&r), Submitted::Rejected { .. })); }
}

#[test]
fn a_node_that_hides_things_cannot_change_an_outcome() {
    let w = World::new();
    let (mut a, _, _) = fresh(&w, &[100, 50]);
    let p = block_on(a.prepare(send("abob", 85))).unwrap();
    let x = block_on(a.confirm(&p.draft)).unwrap();
    w.ledger.borrow_mut().mine();
    w.net.set(Net::HideSpends);
    let _ = block_on(a.sync());
    assert_eq!(a.payment(x.id).unwrap().status, Status::Pending);
    // 50 plus the change of 5, which the state proves although the history
    // hides where it came from. The spent 100 is not offered again.
    assert_eq!(a.balance().unwrap().available, 55);
    // Invented income is shown apart and never called available.
    w.net.set(Net::Good);
    w.fake.borrow_mut().insert(Id([5; 32]), Coin { owner: a.info().unwrap().address, value: 1_000_000, height: 1 });
    block_on(a.sync()).unwrap();
    let b = a.balance().unwrap();
    assert_eq!((b.available, b.reported), (55, 1_000_000));
    w.fake.borrow_mut().clear();
    // An older chain is refused, not believed.
    w.net.set(Net::Good);
    block_on(a.sync()).unwrap();
    let cut = w.ledger.borrow_mut().blocks.split_off(1);
    assert!(matches!(block_on(a.sync()), Err(WalletError::BadNode(_))));
    w.ledger.borrow_mut().blocks.extend(cut);
    assert!(matches!(a.payment(x.id).unwrap().status, Status::Final { .. }));
}

#[test]
fn passwords_backup_flag_and_words() {
    let w = World::new();
    let (mut a, files, me) = fresh(&w, &[]);
    assert!(!a.info().unwrap().backed_up);
    assert_eq!(block_on(a.reveal("wrong one")).err(), Some(WalletError::WrongPassword));
    let words = block_on(a.reveal(PW)).unwrap();
    let l: Vec<&str> = words.split(' ').collect();
    assert!(block_on(a.confirm_backup(&[(1, l[0]), (2, l[1])])).is_err());
    assert!(block_on(a.confirm_backup(&[(1, l[0]), (2, l[1]), (9, "nope")])).is_err());
    assert!(!a.info().unwrap().backed_up);
    block_on(a.confirm_backup(&[(1, l[0]), (7, l[6]), (24, l[23])])).unwrap();
    let shares = block_on(a.reveal_shares(PW, 2, 3)).unwrap();
    assert_eq!(Toy.address(&Secret::from_shares(&[&*shares[0], &*shares[2]]).unwrap()).unwrap(), me);
    a.lock();
    assert_eq!(a.balance().err(), Some(WalletError::Locked));
    assert_eq!(block_on(a.create(PW)).err(), Some(WalletError::WalletExists));

    // Three free mistakes, then a wait that survives a restart and that even
    // the right password has to sit out.
    for _ in 0..3 { assert_eq!(block_on(a.open("wrong one")).err(), Some(WalletError::WrongPassword)); }
    let mut b = device(&w, &files);
    assert_eq!(block_on(b.presence()).unwrap(), Presence::Locked);
    assert_eq!(block_on(b.open(PW)).err(), Some(WalletError::TryLater { wait_seconds: 5 }));
    w.now.set(w.now.get() + 5_000);
    assert!(block_on(b.open(PW)).unwrap().backed_up, "the flag is saved");
    block_on(b.change_password(PW, "copper violin 31 lane")).unwrap();
    b.lock();
    assert_eq!(block_on(b.open(PW)).err(), Some(WalletError::WrongPassword));
    block_on(b.open("copper violin 31 lane")).unwrap();
}

#[test]
fn password_changed_in_another_window() {
    let w = World::new();
    let (mut a, files, _) = fresh(&w, &[100]);
    let mut b = device(&w, &files);
    block_on(b.open(PW)).unwrap();
    block_on(b.change_password(PW, "copper violin 31 lane")).unwrap();
    let p = block_on(a.prepare(send("abob", 30))).unwrap();
    assert_eq!(block_on(a.confirm(&p.draft)).err(), Some(WalletError::ChangedElsewhere));
    assert!(w.ledger.borrow().seen.is_empty(), "not saved, so not sent");
}

#[test]
fn backup_restores_unfinished_payments() {
    let w = World::new();
    let (mut a, _, me) = fresh(&w, &[100, 100]);
    w.net.set(Net::LoseRequest);
    let p = block_on(a.prepare(Action::Send { to: "abob".into(), amount: 30, note: Some("rent".into()) })).unwrap();
    let x = block_on(a.confirm(&p.draft)).unwrap();
    let file = block_on(a.export_backup(PW, "walnut ferry 77 loft")).unwrap();
    w.net.set(Net::Good);

    let files: Files = Default::default();
    let mut b = device(&w, &files);
    assert_eq!(block_on(b.import_backup(&file, "guess guess", "meadow plinth 46 oar")).err(), Some(WalletError::WrongPassword));
    let r = block_on(b.import_backup(&file, "walnut ferry 77 loft", "meadow plinth 46 oar")).unwrap();
    assert!(r.new_on_this_device && r.recovery_secret);
    assert_eq!((r.address.as_str(), r.payments_added, r.unfinished_payments, r.history_entries), (me.as_str(), 1, 1, 2));
    w.now.set(w.now.get() + 600_000);
    block_on(b.sync()).unwrap();
    w.ledger.borrow_mut().mine();
    block_on(b.sync()).unwrap();
    block_on(a.sync()).unwrap();
    assert!(matches!(b.payment(x.id).unwrap().status, Status::Final { .. }));
    assert_eq!((w.ledger.borrow().has("abob"), w.ledger.borrow().seen.len()), (30, 1));

    // The old file again: nothing is undone.
    let r = block_on(b.import_backup(&file, "walnut ferry 77 loft", "")).unwrap();
    assert_eq!((r.new_on_this_device, r.payments_added, r.payments_already_here, r.unfinished_payments), (false, 0, 1, 0));
    let (mut c, _, _) = fresh(&w, &[]);
    assert!(matches!(block_on(c.import_backup(&file, "walnut ferry 77 loft", "")), Err(WalletError::NotAllowed(_))));
    // A backup is not opened by mistake as the wallet.
    files.borrow_mut().insert(Slot::Wallet, file);
    assert!(matches!(block_on(device(&w, &files).open("walnut ferry 77 loft")), Err(WalletError::BadFile(_))));
}

#[test]
fn thousands_of_notes() {
    let w = World::new();
    let (mut a, _, me) = fresh(&w, &[]);
    { let mut l = w.ledger.borrow_mut(); for i in 0..5_000 { l.mint(&me, 11 + i % 7); } }
    block_on(a.sync()).unwrap();
    assert_eq!(a.notes().unwrap().len(), 5_000);
    assert!(matches!(block_on(a.prepare(send("abob", 5_000))), Err(WalletError::TooManyNotes { .. })));
    assert_eq!(a.max_sendable().unwrap(), 16 * 17 - FEE);
    let p = block_on(a.prepare(Action::Combine {})).unwrap();
    assert_eq!((p.notes_used, p.change), (16, 16 * 11 - FEE));
    block_on(a.confirm(&p.draft)).unwrap();
    w.ledger.borrow_mut().mine();
    block_on(a.sync()).unwrap();
    assert_eq!(a.balance().unwrap().available, w.ledger.borrow().has(&me));
}

#[test]
fn bad_requests_are_refused_before_anything_happens() {
    let w = World::new();
    let (mut a, _, _) = fresh(&w, &[100]);
    for (act, code) in [(send("bob", 1), "BAD_ADDRESS"), (send("abob", 0), "BAD_AMOUNT"),
        (send("abob", 91), "INSUFFICIENT"), (send("abob", u64::MAX), "BAD_AMOUNT"),
        (Action::Unstake { position: Id([1; 32]) }, "NOT_ALLOWED"),
        (Action::Cancel { payment: Id([1; 32]) }, "UNKNOWN_PAYMENT"), (Action::Combine {}, "NOT_ALLOWED")] {
        assert_eq!(block_on(a.prepare(act.clone())).err().map(|e| e.code()), Some(code), "{act:?}");
    }
    assert_eq!(block_on(a.confirm("nonsense")).err().map(|e| e.code()), Some("STALE_DRAFT"));
    let p = block_on(a.prepare(send("abob", 90))).unwrap();
    w.now.set(w.now.get() + 11 * 60_000);
    assert_eq!(block_on(a.confirm(&p.draft)).err().map(|e| e.code()), Some("STALE_DRAFT"));
    assert!(w.ledger.borrow().seen.is_empty());
}

#[derive(Clone, Debug)]
enum Op { Pay(u8, u64), Sync(u8), Mine, Net(u8), Restart(u8), Wait, Income(u64), Cancel(u8), Redeliver(usize), Fuse(u8, i64) }
fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0..3u8, 1..80u64).prop_map(|(d, v)| Op::Pay(d, v)), 4 => (0..3u8).prop_map(Op::Sync), 3 => Just(Op::Mine),
        2 => (0..4u8).prop_map(Op::Net), 1 => (0..3u8).prop_map(Op::Restart), 1 => Just(Op::Wait),
        1 => (20..200u64).prop_map(Op::Income), 1 => (0..3u8).prop_map(Op::Cancel),
        2 => any::<usize>().prop_map(Op::Redeliver), 1 => (0..3u8, 0..6i64).prop_map(|(d, f)| Op::Fuse(d, f)),
    ]
}

type Saved = (BTreeMap<Slot, Vec<u8>>, String);
fn start_file() -> (BTreeMap<Slot, Vec<u8>>, String) {
    thread_local!(static ONE: RefCell<Option<Saved>> = const { RefCell::new(None) });
    ONE.with(|o| o.borrow_mut().get_or_insert_with(|| {
        let w = World::new();
        let (_, f, me) = fresh(&w, &[]);
        let m = f.borrow().clone();
        (m, me)
    }).clone())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, max_shrink_iters: 60, ..Default::default() })]
    /// Devices 0 and 1 share one file (two windows); device 2 has the same
    /// words on another machine. Anything can happen in any order.
    #[test]
    fn whatever_happens_the_books_balance(ops in prop::collection::vec(op(), 1..45)) {
        let (file, me) = start_file();
        let w = World::new();
        let shared: Files = Rc::new(RefCell::new(file.clone()));
        let own: Files = Rc::new(RefCell::new(file));
        let disk = |d: u8| if d < 2 { shared.clone() } else { own.clone() };
        for v in [100, 90, 80, 70] { w.ledger.borrow_mut().mint(&me, v); }
        let open = |d: u8| { let mut x = device(&w, &disk(d)); block_on(x.open(PW)).unwrap(); x };
        let mut dev: Vec<W> = (0..3).map(open).collect();
        let mut wanted: BTreeMap<Id, u64> = BTreeMap::new();
        let mut decided: BTreeMap<(bool, Id), Status> = BTreeMap::new();
        for o in ops {
            match o {
                Op::Pay(d, v) => if let Ok(p) = block_on(dev[d as usize].prepare(send("abob", v))) {
                    if let Ok(x) = block_on(dev[d as usize].confirm(&p.draft)) { wanted.insert(x.id, v); }
                },
                Op::Cancel(d) => {
                    let a = &mut dev[d as usize];
                    let open = a.payments().ok().and_then(|p| p.into_iter().find(|p| p.status == Status::Pending));
                    if let Some(x) = open { if let Ok(p) = block_on(a.prepare(Action::Cancel { payment: x.id })) {
                        let _ = block_on(a.confirm(&p.draft)); } }
                }
                Op::Sync(d) => { let _ = block_on(dev[d as usize].sync()); }
                Op::Mine => w.ledger.borrow_mut().mine(),
                Op::Net(n) => w.net.set([Net::Good, Net::LoseRequest, Net::LoseReply, Net::Refuse][n as usize]),
                Op::Wait => w.now.set(w.now.get() + 600_000),
                Op::Income(v) => w.ledger.borrow_mut().mint(&me, v),
                Op::Redeliver(i) => {
                    // The network delivers some old message once more.
                    let mut l = w.ledger.borrow_mut();
                    let old: Vec<Vec<u8>> = l.seen.iter().cloned().collect();
                    if !old.is_empty() { l.submit(&old[i % old.len()]); }
                }
                Op::Restart(d) => dev[d as usize] = open(d),
                Op::Fuse(d, f) => {
                    w.fuse.set(f);
                    if let Ok(p) = block_on(dev[d as usize].prepare(send("abob", 7))) { let _ = block_on(dev[d as usize].confirm(&p.draft)); }
                    w.fuse.set(-1); w.dead.set(false);
                    w.now.set(w.now.get() + 3_600_000);
                    for d in 0..3 { dev[d as usize] = open(d); }
                    for x in dev.iter().flat_map(|d| d.payments().unwrap()) {
                        if let Action::Send { amount, .. } = x.action { wanted.insert(x.id, amount); }
                    }
                }
            }
            for (i, d) in dev.iter().enumerate() {
                let Ok(ps) = d.payments() else { continue };
                let ids: BTreeSet<Id> = ps.iter().map(|p| p.id).collect();
                prop_assert_eq!(ids.len(), ps.len());
                for p in ps {
                    // A decided payment stays decided.
                    if p.status != Status::Pending {
                        let was = decided.entry((i < 2, p.id)).or_insert_with(|| p.status.clone());
                        prop_assert_eq!(&*was, &p.status);
                    }
                }
            }
            w.ledger.borrow().check();
        }
        // Calm down and let everything finish.
        w.net.set(Net::Good);
        for _ in 0..4 {
            w.now.set(w.now.get() + 600_000);
            for d in 0..3u8 { if dev[d as usize].payments().is_err() { dev[d as usize] = open(d); } block_on(dev[d as usize].sync()).unwrap(); }
            w.ledger.borrow_mut().mine();
        }
        for d in &mut dev { block_on(d.sync()).unwrap(); }
        let l = w.ledger.borrow();
        let on_chain: BTreeSet<Id> = l.blocks.iter().flatten().map(|t| t.id()).collect();
        let paid: u64 = wanted.iter().filter(|(id, _)| on_chain.contains(id)).map(|(_, v)| v).sum();
        prop_assert_eq!(l.has("abob"), paid, "bob got something nobody confirmed");
        for d in &dev {
            let b = d.balance().unwrap();
            prop_assert_eq!((b.available, b.pending), (l.has(&me), 0));
            for p in d.payments().unwrap() {
                match p.status {
                    Status::Final { .. } => prop_assert!(on_chain.contains(&p.id)),
                    Status::Refused { by } => prop_assert!(!on_chain.contains(&p.id) && by.is_none_or(|b| on_chain.contains(&b))),
                    s => prop_assert!(false, "still {:?}", s),
                }
            }
        }
    }
}

const B: u64 = 1_000_000;
const MINUTE: u64 = 60_000;
/// Time passes and the chain goes on.
fn pass(w: &Rc<World>, a: &mut W, ms: u64) {
    w.now.set(w.now.get() + ms);
    w.ledger.borrow_mut().mine();
    block_on(a.sync()).unwrap();
}
fn waits(r: Result<Payment>) -> u64 {
    match r { Err(WalletError::Waits { until_ms, .. }) => until_ms, r => panic!("{r:?}") }
}
fn codes(p: &Preview) -> Vec<&str> { p.notices.iter().map(|n| n.code).collect() }

#[test]
fn confirm_refuses_a_large_first_payment_until_it_has_waited() {
    let w = World::new();
    let (mut a, files, _) = fresh(&w, &[40 * B, 40 * B]);
    let big = || send("astranger", 20 * B);
    let p = block_on(a.prepare(big())).unwrap();
    assert_eq!(codes(&p), ["stranger"]);
    waits(block_on(a.confirm(&p.draft)));
    assert!(w.ledger.borrow().seen.is_empty() && a.payments().unwrap().is_empty(), "nothing was signed or sent");

    let p = block_on(a.prepare(big())).unwrap();
    let x = block_on(a.wait_start(&p.draft)).unwrap();
    let p = block_on(a.prepare(big())).unwrap();
    assert_eq!(block_on(a.wait_start(&p.draft)).unwrap().id, x.id, "one wait for one payment");
    assert_eq!((x.to.as_str(), x.over, x.until_ms - x.since_ms), ("astranger", false, 30 * MINUTE));
    // The device's clock set forward does not help: the chain's counts.
    w.ahead.set(60 * MINUTE);
    let p = block_on(a.wait_send(x.id)).unwrap();
    waits(block_on(a.confirm(&p.draft)));
    w.ahead.set(0);
    pass(&w, &mut a, 29 * MINUTE);
    let p = block_on(a.wait_send(x.id)).unwrap();
    waits(block_on(a.confirm(&p.draft)));

    // The wait is in the file, not only in this program.
    let mut a = device(&w, &files);
    block_on(a.open(PW)).unwrap();
    pass(&w, &mut a, MINUTE);
    assert!(a.waits().unwrap()[0].over);
    let p = block_on(a.wait_send(x.id)).unwrap();
    block_on(a.confirm(&p.draft)).unwrap();
    assert!(a.waits().unwrap().is_empty());
    // It was good for one payment only.
    let p = block_on(a.prepare(big())).unwrap();
    waits(block_on(a.confirm(&p.draft)));
    w.ledger.borrow_mut().mine();
    assert_eq!(w.ledger.borrow().has("astranger"), 20 * B);
}

#[test]
fn a_stopped_payment_stays_stopped() {
    let w = World::new();
    let (mut a, files, _) = fresh(&w, &[40 * B]);
    let mut b = device(&w, &files);
    let p = block_on(a.prepare(send("astranger", 20 * B))).unwrap();
    let x = block_on(a.wait_start(&p.draft)).unwrap();
    block_on(b.open(PW)).unwrap();
    pass(&w, &mut a, 31 * MINUTE);
    // Ready to go in one window; the other one says stop.
    let p = block_on(a.wait_send(x.id)).unwrap();
    assert!(p.notices.iter().all(|n| n.level < bhram_wallet::policy::Level::Wait));
    block_on(b.wait_stop(x.id)).unwrap();
    waits(block_on(a.confirm(&p.draft)));
    assert!(a.payments().unwrap().is_empty() && a.waits().unwrap().is_empty() && w.ledger.borrow().seen.is_empty());
    assert_eq!(block_on(a.wait_send(x.id)).unwrap_err(), WalletError::UnknownPayment);
}

#[test]
fn two_drafts_or_two_windows_do_not_get_two_pockets() {
    let w = World::new();
    let (mut a, files, _) = fresh(&w, &[9 * B; 6]);
    let small = |to: &str| send(to, 6 * B);
    let p = block_on(a.prepare(small("ashop"))).unwrap();
    let q = block_on(a.prepare(small("aother"))).unwrap();
    let mut b = device(&w, &files);
    block_on(b.open(PW)).unwrap();
    let r = block_on(b.prepare(small("athird"))).unwrap();
    for p in [&p, &q, &r] { assert_eq!(codes(p), ["new_payee"]); }
    block_on(a.confirm(&p.draft)).unwrap();
    // Twelve to strangers would be too many for a day.
    waits(block_on(a.confirm(&q.draft)));
    waits(block_on(b.confirm(&r.draft)));
    assert_eq!((b.payments().unwrap().len(), w.ledger.borrow().seen.len()), (1, 1));
    assert_eq!(a.pocket().unwrap().left, 44 * B);
}

#[test]
fn the_pocket_is_looser_only_after_a_day() {
    let w = World::new();
    let (mut a, _, _) = fresh(&w, &[400 * B]);
    use bhram_wallet::policy::Values;
    let v = a.pocket().unwrap().rules;
    assert_eq!((v, a.pocket().unwrap().spare), (Values::default(), Some(350 * B)));
    block_on(a.set_pocket(Values { limit: 200 * B, large: 200 * B, stranger_wait_ms: 0 })).unwrap();
    let p = block_on(a.prepare(send("ashop", 100 * B))).unwrap();
    assert_eq!(waits(block_on(a.confirm(&p.draft))), w.now.get() + 24 * 60 * MINUTE);
    pass(&w, &mut a, 24 * 60 * MINUTE);
    let p = block_on(a.prepare(send("ashop", 100 * B))).unwrap();
    block_on(a.confirm(&p.draft)).unwrap();
    let k = block_on(a.set_pocket(Values { limit: 20 * B, ..v })).unwrap();
    assert_eq!((k.rules.limit, k.left, k.next), (20 * B, 0, None));
}
