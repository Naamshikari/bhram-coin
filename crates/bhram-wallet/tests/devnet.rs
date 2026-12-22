//! The wallet with real keys, the real ledger and real signatures, through
//! the HTTP format, against an in-process chain that a test can corrupt.
use bhram_core::*;
use bhram_ledger::{Genesis, GenesisValidator, Ledger, ValidatorSet};
use bhram_wallet::bhram::{secret_hash, shared_parse, Bhram};
use bhram_wallet::host::{Clock, Expect, Node, Reply, Slot, Storage, StorageError, Swap, Unreachable};
use bhram_wallet::model::{Action, Id, PositionKind, Status, Template, Unlock as How};
use bhram_wallet::node::HttpChain;
use bhram_wallet::{Secret, Wallet, WalletError};
use pollster::block_on;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::result::Result;

const PW: &str = "test password";
const B: u64 = 1_000_000;
const EPOCH_MS: u64 = 60_000;

type Tamper = Box<dyn Fn(&str, Value) -> Value>;
struct Net {
    ledger: Ledger, genesis: Genesis, keys: Vec<KeyPair>, now: u64,
    blocks: Vec<(Block, Commit)>, sets: Vec<ValidatorSet>, pool: Vec<Tx>,
    receipts: Vec<bhram_ledger::Receipt>, tamper: Option<Tamper>, down: bool,
}

#[derive(Clone)]
struct Dev(Rc<RefCell<Net>>);

impl Dev {
    fn new(validators: u8) -> Self {
        let keys: Vec<KeyPair> = (0..validators).map(|i| KeyPair::from_seed(&[100 + i; 32]).unwrap()).collect();
        let genesis = Genesis { modules: vec![], zone: None, time_ms: 1_800_000_000_000, epoch_ms: EPOCH_MS, validators: keys.iter()
            .map(|k| GenesisValidator { keys: k.public().clone(), lottery_key: k.lottery_key(), owner: k.commit() }).collect() };
        let ledger = Ledger::genesis(&genesis).unwrap();
        let sets = vec![(*ledger.validators_at(1).unwrap()).clone()];
        Self(Rc::new(RefCell::new(Net { now: genesis.time_ms, ledger, genesis, keys, blocks: vec![], sets,
            pool: vec![], receipts: vec![], tamper: None, down: false })))
    }
    fn genesis_hash(&self) -> GenesisHash { self.0.borrow().ledger.genesis_hash() }
    fn mine(&self) { self.mine_after(2_000); }
    fn mine_after(&self, ms: u64) {
        let mut n = self.0.borrow_mut();
        n.now += ms;
        let pool = std::mem::take(&mut n.pool);
        let last = n.blocks.last().map(|b| b.1.clone());
        let proposer = n.sets.last().unwrap().proposer(&n.ledger.genesis_hash(), n.ledger.height() + 1, 0).id;
        let lottery = n.keys.iter().find(|k| k.commit() == proposer).unwrap().lottery_prove(&n.ledger.lottery_message()).unwrap();
        let (b, _) = n.ledger.build_block(n.now, proposer, lottery, last, &pool).unwrap();
        let Some(b) = b else { return };
        let h = b.header.height;
        let set = n.sets.last().unwrap().clone();
        let g = n.ledger.genesis_hash();
        let votes: Vec<Vote> = n.keys.iter().filter(|k| set.get(&k.commit()).is_some())
            .map(|k| Vote::sign(k, &g, VoteKind::Precommit, h, 0, Some(b.hash()), None).unwrap()).collect();
        let c = Commit::from_votes(h, 0, b.hash(), votes).unwrap();
        let r = n.ledger.apply_block(&b).unwrap();
        let next = (*n.ledger.validators_at(h + 1).unwrap()).clone();
        n.receipts.push(r);
        n.sets.push(next);
        n.blocks.push((b, c));
    }
    fn epochs(&self, k: u64) { for _ in 0..k { self.mine_after(EPOCH_MS); } }
    fn tamper(&self, f: impl Fn(&str, Value) -> Value + 'static) { self.0.borrow_mut().tamper = Some(Box::new(f)); }
    fn honest(&self) { self.0.borrow_mut().tamper = None; }
}

fn hx(b: &impl Encode) -> String { hex(&b.to_bytes()) }
fn hex(b: &[u8]) -> String { bhram_core::hash::to_hex(b) }

impl Net {
    fn answer(&self, path: &str) -> Option<Value> {
        let l = &self.ledger;
        let (p, q) = path.split_once('?').unwrap_or((path, ""));
        let q: BTreeMap<&str, &str> = q.split('&').filter_map(|x| x.split_once('=')).collect();
        let note = |n: &Note| json!({ "id": n.id.to_string(), "owner": Address(n.owner).to_string(),
            "value": n.value.micro().to_string(), "lock": n.lock.as_ref().map(|l| json!({ "kind": "x", "raw": hx(l) })) });
        let limit: usize = q.get("limit").map_or(50, |l| l.parse().unwrap());
        Some(match p.split('/').skip(2).collect::<Vec<_>>().as_slice() {
            ["status"] => json!({ "genesis": l.genesis_hash().to_string(), "height": l.height(), "block_time_ms": l.time_ms() }),
            ["genesis"] => json!({ "raw": hx(&self.genesis) }),
            ["block", h] => { let (b, c) = self.blocks.get(h.parse::<usize>().ok()?.checked_sub(1)?)?; json!({ "raw": hx(b), "commit": hx(c) }) }
            ["validators"] => json!({ "raw": hx(self.sets.get(q["height"].parse::<usize>().ok()? - 1)?) }),
            ["address", a, "notes"] => {
                let me = a.parse::<Address>().ok()?.commit();
                let mut all = l.notes_of(&me);
                all.sort_by_key(|n| n.id);
                if let Some(x) = q.get("after") { all.retain(|n| n.id.to_string().as_str() > *x); }
                let more = all.len() > limit;
                all.truncate(limit);
                json!({ "address": a, "height": l.height(), "notes": all.iter().map(note).collect::<Vec<_>>(),
                    "next": more.then(|| all.last().unwrap().id.to_string()) })
            }
            ["address", a, "history"] => {
                let me = a.parse::<Address>().ok()?.commit();
                let mut items = vec![];
                for (r, (b, _)) in self.receipts.iter().zip(&self.blocks) {
                    for (i, t) in r.txs.iter().enumerate() {
                        let signer = b.txs[i].signer_commits().contains(&me);
                        if signer || t.spent.iter().chain(&t.created).any(|n| n.owner == me) {
                            items.push((r.height, i, json!({ "kind": "tx", "id": t.hash.to_string(), "height": r.height })));
                        }
                    }
                }
                items.reverse();
                if let Some(x) = q.get("before") {
                    let (h, i) = x.split_once('-').unwrap();
                    let k = (h.parse::<u64>().unwrap(), i.parse::<usize>().unwrap());
                    items.retain(|x| (x.0, x.1) < k);
                }
                let more = items.len() > limit;
                items.truncate(limit);
                let next = more.then(|| { let x = items.last().unwrap(); format!("{}-{}", x.0, x.1) });
                json!({ "address": a, "height": l.height(), "items": items.into_iter().map(|x| x.2).collect::<Vec<_>>(), "next": next })
            }
            ["note", id, "proof"] => {
                let p = l.prove_note(&NoteId(bhram_core::hash::from_hex(id, 32).ok()?.try_into().ok()?))?;
                json!({ "height": l.height(), "raw": hx(&p) })
            }
            ["address", a, "positions"] => {
                let me = a.parse::<Address>().ok()?.commit();
                let ready = |e: u64| self.genesis.time_ms + e * EPOCH_MS;
                let mut p = vec![];
                for s in l.stake_info().into_iter().filter(|s| s.owner == me) {
                    p.push(json!({ "id": s.id.to_string(), "kind": if s.ready_epoch.is_some() { "unbonding" } else { "stake" },
                        "amount": s.amount.to_string(), "ready_ms": s.ready_epoch.map(ready) }));
                }
                for v in l.validator_info().into_iter().filter(|v| v.owner == me) {
                    if v.bond > 0 { p.push(json!({ "id": v.id.to_string(), "kind": "bond", "amount": v.bond.to_string() })); }
                    for (id, amount, e) in v.unbonding { p.push(json!({ "id": id.to_string(), "kind": "unbonding", "amount": amount.to_string(), "ready_ms": ready(e) })); }
                }
                json!({ "positions": p, "faucet_turns": l.faucet_count(&me) })
            }
            _ => return None,
        })
    }
}

impl Node for Dev {
    async fn get(&self, path: &str) -> Result<Reply, Unreachable> {
        let n = self.0.borrow();
        if n.down { return Err(Unreachable); }
        let (status, v) = match n.answer(path) { Some(v) => (200, v),
            None => (404, json!({ "error": { "code": "NOT_FOUND", "message": path } })) };
        let v = match &n.tamper { Some(t) => t(path, v), None => v };
        Ok(Reply { status, body: serde_json::to_vec(&v).unwrap() })
    }
    async fn post(&self, _: &str, body: &str) -> Result<Reply, Unreachable> {
        let mut n = self.0.borrow_mut();
        if n.down { return Err(Unreachable); }
        let v: Value = serde_json::from_str(body).unwrap();
        let tx = Tx::from_bytes(&bhram_core::hash::from_hex(v["raw"].as_str().unwrap(), 1 << 20).unwrap()).unwrap();
        let known = n.blocks.iter().flat_map(|b| &b.0.txs).chain(&n.pool).any(|t| t.hash() == tx.hash());
        let (state, reason) = if known { ("pending", None) } else {
            match n.ledger.check_tx(&tx) { Ok(()) => { n.pool.push(tx); ("pending", None) }, Err(e) => ("refused", Some(e.to_string())) } };
        Ok(Reply { status: 200, body: serde_json::to_vec(&json!({ "hash": "", "state": state, "reason": reason, "height": null })).unwrap() })
    }
}
impl Clock for Dev { fn now_ms(&self) -> u64 { self.0.borrow().now } }

#[derive(Default)]
struct Mem(RefCell<BTreeMap<Slot, Vec<u8>>>);
impl Storage for Mem {
    async fn load(&self, s: Slot) -> Result<Option<Vec<u8>>, StorageError> { Ok(self.0.borrow().get(&s).cloned()) }
    async fn swap(&self, s: Slot, e: Expect, b: &[u8]) -> Result<Swap, StorageError> {
        let cur = self.0.borrow().get(&s).cloned();
        let ok = match e { Expect::Anything => true, Expect::Nothing => cur.is_none(),
            Expect::Digest(d) => cur.as_deref().map(bhram_wallet::host::digest) == Some(d) };
        if ok { self.0.borrow_mut().insert(s, b.to_vec()); }
        Ok(if ok { Swap::Done } else { Swap::Conflict })
    }
}

type W = Wallet<Mem, HttpChain<Dev>, Bhram, Dev>;
fn wallet(d: &Dev) -> (W, String) {
    let g = d.genesis_hash();
    let mut w = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    let a = block_on(w.create(PW)).unwrap().address;
    (w, a)
}
fn act(w: &mut W, d: &Dev, a: Action) -> Id {
    let p = block_on(w.prepare(a.clone())).unwrap_or_else(|e| panic!("{a:?}: {e}"));
    let x = block_on(w.confirm(&p.draft)).unwrap();
    assert_eq!(x.node_said, None, "{a:?}");
    d.mine();
    block_on(w.sync()).unwrap();
    assert!(matches!(w.payment(x.id).unwrap().status, Status::Final { .. }), "{a:?}");
    x.id
}
/// What the ledger itself says this address owns.
fn truth(d: &Dev, a: &str) -> u64 {
    d.0.borrow().ledger.notes_of(&a.parse::<Address>().unwrap().commit()).iter().map(|n| n.value.micro()).sum()
}
fn send(to: &str, amount: u64) -> Action { Action::Send { to: to.into(), amount, note: None } }

#[test]
fn faucet_pay_stake_and_back() {
    let d = Dev::new(1);
    let ((mut a, aa), (mut b, bb)) = (wallet(&d), wallet(&d));
    let f = act(&mut a, &d, Action::Faucet { amount: 100 * B });
    act(&mut a, &d, Action::Faucet { amount: 50 * B });
    assert_eq!(a.balance().unwrap().available, 150 * B);
    act(&mut a, &d, send(&bb, 30 * B));
    let fee = 1_000;
    block_on(b.sync()).unwrap();
    assert_eq!((a.balance().unwrap().available, b.balance().unwrap().available), (120 * B - fee, 30 * B));
    let h = a.history(0, 10).unwrap();
    assert_eq!((h.len(), h[0].kind.as_str(), h[2].id), (3, "transfer", f));
    assert_eq!((h[0].sent - h[0].received, h[0].with.clone()), (30 * B + fee, vec![bb.clone()]));

    act(&mut a, &d, Action::Stake { amount: 20 * B });
    let bal = a.balance().unwrap();
    assert_eq!((bal.staked, bal.available), (20 * B, 100 * B - 2 * fee));
    let s = a.positions().unwrap()[0].id;
    act(&mut a, &d, Action::Unstake { position: s });
    let p = a.positions().unwrap()[0].clone();
    assert_eq!((p.kind, a.balance().unwrap().unbonding), (PositionKind::Unbonding, 20 * B));
    assert!(matches!(block_on(a.prepare(Action::Withdraw { position: p.id })), Err(WalletError::NotAllowed(_))));
    d.epochs(6);
    block_on(a.sync()).unwrap();
    let w = block_on(a.prepare(Action::Withdraw { position: p.id })).unwrap();
    assert_eq!((w.total, w.receives, w.fee), (0, 20 * B - fee, fee));
    act(&mut a, &d, Action::Withdraw { position: p.id });
    assert!(a.positions().unwrap().is_empty());
    assert_eq!((a.balance().unwrap().available, truth(&d, &aa)), (120 * B - 4 * fee, 120 * B - 4 * fee));
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn the_four_locks_on_the_real_ledger() {
    let d = Dev::new(1);
    let ((mut a, aa), (mut b, bb), (mut c, cc)) = (wallet(&d), wallet(&d), wallet(&d));
    for w in [&mut a, &mut c] { act(w, &d, Action::Faucet { amount: 100 * B }); }
    let now = d.0.borrow().now;
    let lock = |template, amount| Action::LockUp { template, amount, note: None };

    // Timelock to B.
    act(&mut a, &d, lock(Template::Timelock { to: bb.clone(), unlock_at_ms: now + 60_000 }, 5 * B));
    block_on(b.sync()).unwrap();
    assert_eq!((b.balance().unwrap().locked, b.balance().unwrap().available), (5 * B, 0));
    let n = b.notes().unwrap()[0].id;
    let open = |note, how| Action::Release { note, how, to: None };
    assert!(block_on(b.prepare(open(n, How::Key))).is_err());
    d.mine_after(60_000);
    act(&mut b, &d, open(n, How::Key));
    assert_eq!(b.balance().unwrap().available, 5 * B - 1_000);

    // Hashlock: B claims one with the secret, A gets the other back.
    let now = d.0.borrow().now;
    let t = Template::Hashlock { to: bb.clone(), hash: secret_hash(b"tea"), refund_to: None, refund_at_ms: now + 60_000 };
    act(&mut a, &d, lock(t.clone(), 3 * B));
    act(&mut a, &d, lock(t, 4 * B));
    block_on(b.sync()).unwrap();
    let ours = |w: &W, v: u64| w.notes().unwrap().into_iter().find(|n| n.value == v && n.lock.is_some()).unwrap();
    let claim = ours(&b, 3 * B).id;
    act(&mut b, &d, open(claim, How::Claim { preimage: hex(b"tea") }));
    d.mine_after(60_000);
    block_on(a.sync()).unwrap();
    let back = ours(&a, 4 * B);
    assert_eq!(back.owner.as_deref(), Some(bb.as_str()));
    act(&mut a, &d, open(back.id, How::Refund));

    // Allowance from A to C: twice in one period, rest stays, revoked.
    let before = c.balance().unwrap().available;
    act(&mut a, &d, lock(Template::Allowance { to: cc.clone(), limit: 2 * B, period_ms: 3_600_000, revocable: true, expires_at_ms: None, payees: vec![] }, 10 * B));
    block_on(c.watch(&aa)).unwrap();
    block_on(c.sync()).unwrap();
    let al = ours(&c, 10 * B);
    assert!(block_on(c.prepare(open(al.id, How::Draw { amount: 2 * B + 1 }))).is_err());
    act(&mut c, &d, open(al.id, How::Draw { amount: B }));
    let rest = ours(&c, 9 * B);
    assert!(block_on(c.prepare(open(rest.id, How::Draw { amount: B + 1 }))).is_err());
    act(&mut c, &d, open(rest.id, How::Draw { amount: B }));
    assert_eq!(c.balance().unwrap().available, before + 2 * B - 2_000);
    block_on(a.sync()).unwrap();
    let left = ours(&a, 8 * B).id;
    act(&mut a, &d, open(left, How::Key));

    // An agent's budget: C may spend it, only at B, until it ends.
    let now = d.0.borrow().now;
    act(&mut a, &d, lock(Template::Allowance { to: cc.clone(), limit: 3 * B, period_ms: 3_600_000, revocable: false,
        expires_at_ms: Some(now + 600_000), payees: vec![bb.clone()] }, 7 * B));
    block_on(c.sync()).unwrap();
    let budget = ours(&c, 7 * B).id;
    let pay = |note, to: Option<&str>, amount| Action::Release { note, how: How::Draw { amount }, to: to.map(Into::into) };
    for bad in [pay(budget, None, B), pay(budget, Some(&aa), B), pay(budget, Some(&bb), 4 * B)] {
        assert!(matches!(block_on(c.prepare(bad)), Err(WalletError::NotAllowed(_))));
    }
    let had = truth(&d, &bb);
    act(&mut c, &d, pay(budget, Some(&bb), 2 * B));
    assert_eq!(truth(&d, &bb), had + 2 * B - 1_000);
    block_on(a.sync()).unwrap();
    let left = ours(&a, 5 * B).id;
    assert!(block_on(a.prepare(open(left, How::Key))).is_err(), "not before it ends");
    d.mine_after(600_000);
    block_on(c.sync()).unwrap();
    assert!(block_on(c.prepare(pay(left, Some(&bb), B))).is_err(), "not after it ends");
    act(&mut a, &d, open(left, How::Key));

    // 2 of 3: A starts, C approves and sends.
    act(&mut a, &d, lock(Template::MultiKey { needed: 2, members: vec![aa.clone(), bb.clone(), cc.clone()] }, 6 * B));
    let shared = ours(&a, 6 * B);
    let group = shared.owner.clone().unwrap();
    block_on(c.watch(&group)).unwrap();
    block_on(c.sync()).unwrap();
    let text = block_on(a.shared_start(shared.id, &bb)).unwrap();
    assert!(matches!(block_on(a.shared_send(&text)), Err(WalletError::NotAllowed(_))), "one signature is not enough");
    let v = c.shared_view(&text).unwrap();
    assert_eq!((v.to.as_str(), v.receives, v.needed, v.signed_by.len()), (bb.as_str(), 6 * B - 1_000, 2, 1));
    let full = block_on(c.shared_approve(&text)).unwrap();
    assert!(shared_parse(&full).unwrap().signers.len() == 2);
    let x = block_on(c.shared_send(&full)).unwrap();
    assert_eq!(block_on(c.shared_send(&full)).unwrap().id, x.id);
    d.mine();
    for w in [&mut a, &mut b, &mut c] { block_on(w.sync()).unwrap(); }
    assert!(matches!(c.payment(x.id).unwrap().status, Status::Final { .. }));
    for (w, ad) in [(&a, &aa), (&b, &bb), (&c, &cc)] {
        let b = w.balance().unwrap();
        assert_eq!(b.available + b.locked, truth(&d, ad));
    }
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn bonding_a_validator_and_following_the_new_set() {
    let d = Dev::new(1);
    let (mut a, aa) = wallet(&d);
    // The faucet gives 1,000 per address; the bond minimum is 1,000 plus fee.
    let (mut b, _) = wallet(&d);
    for _ in 0..10 { act(&mut a, &d, Action::Faucet { amount: 100 * B }); act(&mut b, &d, Action::Faucet { amount: 100 * B }); }
    act(&mut b, &d, send(&aa, 900 * B));
    block_on(a.sync()).unwrap();
    act(&mut a, &d, Action::Bond { amount: 1_500 * B });
    assert_eq!(a.balance().unwrap().bonded, 1_500 * B);
    // The new validator starts to vote.
    let words = block_on(a.reveal(PW)).unwrap();
    let s = Secret::from_words(&words).unwrap();
    assert_eq!(block_on(a.reveal_validator_seed("not the password")).err(), Some(WalletError::WrongPassword));
    // What a node does with the exported seed.
    let seed = block_on(a.reveal_validator_seed(PW)).unwrap();
    let seed: [u8; 32] = bhram_core::hash::from_hex(&seed, 32).unwrap().try_into().unwrap();
    d.0.borrow_mut().keys.push(KeyPair::from_seed(&seed).unwrap());
    d.epochs(3);
    assert_eq!(d.0.borrow().sets.last().unwrap().members().len(), 2);
    block_on(a.sync()).unwrap();
    let b = a.balance().unwrap();
    assert_eq!((b.available, b.reported), (truth(&d, &aa), 0), "epoch rewards are proven from the state");
    assert!(b.available > 400 * B - 10_000 && a.notes().unwrap().iter().any(|n| !a.history(0, 99).unwrap().iter().any(|t| t.height == n.height)));
    act(&mut a, &d, Action::Unbond { amount: 1_500 * B });
    assert_eq!(a.balance().unwrap().unbonding, 1_500 * B);
    // Rewards can be spent like anything else: this takes every note.
    let all = a.max_sendable().unwrap();
    assert_eq!(all + 1_000, a.balance().unwrap().available);
    act(&mut a, &d, send(&aa, all));
    // A wallet that was away the whole time checks its way to the end.
    let g = d.genesis_hash();
    let mut late = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    d.epochs(8);
    block_on(late.restore(PW, s)).unwrap();
    block_on(late.sync()).unwrap();
    block_on(a.sync()).unwrap();
    assert_eq!(late.balance().unwrap(), a.balance().unwrap());
}

#[test]
fn a_lying_node_is_caught() {
    let d = Dev::new(4);
    let ((mut a, aa), (_, bb)) = (wallet(&d), wallet(&d));
    act(&mut a, &d, Action::Faucet { amount: 60 * B });
    act(&mut a, &d, Action::Faucet { amount: 40 * B });
    let before = a.balance().unwrap();
    let forged = |d: &Dev, change: fn(&mut Block)| {
        // A whole block with a payment that never happened, but no quorum.
        let n = d.0.borrow();
        let (mut b, _) = n.blocks.last().unwrap().clone();
        change(&mut b);
        b.header.body = Block::body_hash(&b.last_commit, &b.txs);
        let v = Vote::sign(&n.keys[0], &n.ledger.genesis_hash(), VoteKind::Precommit, b.header.height, 0, Some(b.hash()), None).unwrap();
        (hx(&b), hx(&Commit::from_votes(b.header.height, 0, b.hash(), [v]).unwrap()))
    };
    let (raw, commit) = forged(&d, |b| b.header.time_ms += 1);
    d.mine_after(60_000);
    let same = |mut v: Value, k: &str, x: Value| { v[k] = x; v };
    let lies: Vec<(&str, Tamper)> = vec![
        ("one signature of four", Box::new(move |p, v| if p.starts_with("/v1/block/") { json!({ "raw": raw, "commit": commit }) } else { v })),
        ("another network", Box::new(move |p, v| if p == "/v1/status" { same(v, "genesis", json!("00".repeat(32))) } else { v })),
        ("a taller chain", Box::new(move |p, v| if p == "/v1/status" { same(v, "height", json!(9_999)) } else { v })),
        ("an older chain", Box::new(move |p, v| if p == "/v1/status" { same(v, "height", json!(1)) } else { v })),
        ("transactions swapped under a real header", Box::new(|p, mut v| {
            if p.starts_with("/v1/block/") {
                let mut b = Block::from_bytes(&bhram_core::hash::from_hex(v["raw"].as_str().unwrap(), 1 << 24).unwrap()).unwrap();
                let hash = b.hash();
                b.txs.clear();
                b.last_commit = None;
                assert_eq!(b.hash(), hash);
                v["raw"] = json!(hx(&b));
            }
            v
        })),
        ("nonsense", Box::new(|_, _| json!("hello"))),
    ];
    for (what, t) in lies {
        d.0.borrow_mut().tamper = Some(t);
        let e = block_on(a.sync()).expect_err(what);
        assert!(!matches!(e, WalletError::Internal(_)), "{what}: {e}");
        assert_eq!(a.balance().unwrap(), before, "{what}");
    }
    // A made-up transaction in the history of an honest block.
    d.tamper(|p, mut v| { if p.contains("/history") { v["items"] = json!([{ "kind": "tx", "id": "11".repeat(32), "height": 3 }]); } v });
    assert!(matches!(block_on(a.sync()), Err(WalletError::BadNode(_))));

    // Invented money, with a proof that belongs to another note.
    let me = aa.clone();
    d.tamper(move |p, mut v| {
        if p.contains(&format!("{me}/notes")) {
            let mut n = v["notes"][0].clone();
            n["id"] = json!("22".repeat(32));
            n["value"] = json!("5000000");
            v["notes"].as_array_mut().unwrap().push(n);
        }
        v
    });
    block_on(a.sync()).unwrap();
    assert_eq!((a.balance().unwrap().available, a.balance().unwrap().reported), (before.available, 5_000_000));

    // Hiding a payment does not make the wallet pay it again.
    d.honest();
    let p = block_on(a.prepare(send(&bb, 10 * B))).unwrap();
    let x = block_on(a.confirm(&p.draft)).unwrap();
    d.mine();
    d.tamper(|p, mut v| { if p.contains("/history") { v["items"] = json!([]); } v });
    for _ in 0..5 { d.mine_after(60_000); let _ = block_on(a.sync()); }
    assert_eq!(a.payment(x.id).unwrap().status, Status::Pending);
    // Not even after its last block: the wallet reads the blocks itself.
    for _ in 0..250 { d.mine_after(60_000); }
    let _ = block_on(a.sync());
    assert_eq!(a.payment(x.id).unwrap().status, Status::Pending);
    // It saw the payment in a block, so it does not believe that history.
    d.honest();
    block_on(a.sync()).unwrap();
    assert!(matches!(a.payment(x.id).unwrap().status, Status::Final { .. }));
    let e = d.0.borrow().ledger.epoch();
    assert!(e > 100);
    assert_eq!(a.balance().unwrap().available, truth(&d, &aa));
}
