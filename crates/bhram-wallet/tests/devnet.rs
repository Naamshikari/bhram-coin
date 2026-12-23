//! The wallet with real keys, the real ledger and real signatures, through
//! the HTTP format, against an in-process chain that a test can corrupt.
use bhram_core::*;
use bhram_core::keys::KeyRole;
use bhram_ledger::{Genesis, GenesisValidator, Ledger, Parent, ValidatorSet};
use bhram_wallet::bhram::{secret_hash, shared_parse, Bhram};
use bhram_wallet::host::{Clock, Expect, Node, Reply, Slot, Storage, StorageError, Swap, Unreachable};
use bhram_wallet::model::{Action, Id, PositionKind, Status, Template, Unlock as How};
use bhram_wallet::island::{NoteState, SaleState, Step as Heard};
use bhram_wallet::joint;
use bhram_wallet::node::HttpChain;
use bhram_wallet::savings::{door, Act, Move, Stage, VaultView};
use bhram_wallet::{Secret, Wallet, WalletError};
use pollster::block_on;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::result::Result;

const PW: &str = "tulip arcade 58 mill";
const B: u64 = 1_000_000;
const EPOCH_MS: u64 = 60_000;

type Tamper = Box<dyn Fn(&str, Value) -> Value>;
struct Net {
    ledger: Ledger, genesis: Genesis, keys: Vec<KeyPair>, now: u64,
    blocks: Vec<(Block, Commit)>, sets: Vec<ValidatorSet>, pool: Vec<Tx>,
    receipts: Vec<bhram_ledger::Receipt>, tamper: Option<Tamper>, down: bool, strange: bool,
    /// Drops the signatures of old blocks where nobody needs them.
    prune: bool,
    /// Takes no transactions.
    refuse: bool,
    /// Wallets that may be flagged, for the list.
    watch_flags: Vec<OwnerCommit>,
}

/// Making a leader chain is a million hashes, so each is made once.
fn leads(k: &KeyPair, number: u32, first: u64) -> std::sync::Arc<ChainSecret> {
    type Made = BTreeMap<(OwnerCommit, u32, u64), std::sync::Arc<ChainSecret>>;
    static MADE: std::sync::Mutex<Made> = std::sync::Mutex::new(Made::new());
    MADE.lock().unwrap().entry((k.commit(), number, first)).or_insert_with(|| k.leader_chain(number, first).into()).clone()
}

/// A secret of 32 bytes.
const TEA: &[u8] = b"tea with milk, 32 bytes, no less";

fn modules() -> Vec<std::sync::Arc<dyn bhram_ledger::Module>> {
    vec![std::sync::Arc::new(bhram_private::module::PrivatePool), std::sync::Arc::new(bhram_offline::module::Offline::default()),
        std::sync::Arc::new(bhram_programs::Programs), std::sync::Arc::new(bhram_island::module::Islands::new(bhram_island::Params::V1))]
}

#[derive(Clone)]
struct Dev(Rc<RefCell<Net>>);

impl Dev {
    fn new(validators: u8) -> Self {
        let keys: Vec<KeyPair> = (0..validators).map(|i| KeyPair::from_seed(&[100 + i; 32], KeyRole::Validator).unwrap()).collect();
        let genesis = Genesis { modules: modules().iter().map(|m| bhram_ledger::ModuleVersion::of(m.as_ref())).collect(), zone: None, outside: 0, time_ms: 1_800_000_000_000, epoch_ms: EPOCH_MS, validators: keys.iter()
            .map(|k| GenesisValidator { keys: k.public().clone(), chain: *leads(k, 30_000_000, 1).public(), owner: k.commit() }).collect() };
        let ledger = Ledger::genesis_with(&genesis, modules()).unwrap();
        let sets = vec![(*ledger.validators_at(1).unwrap()).clone()];
        Self(Rc::new(RefCell::new(Net { now: genesis.time_ms, ledger, genesis, keys, blocks: vec![], sets,
            pool: vec![], receipts: vec![], tamper: None, down: false, strange: false, prune: false, refuse: false, watch_flags: vec![] })))
    }
    fn genesis_hash(&self) -> GenesisHash { self.0.borrow().ledger.genesis_hash() }
    fn mine(&self) { self.mine_after(2_000); }
    fn mine_after(&self, ms: u64) {
        let mut n = self.0.borrow_mut();
        n.now += ms;
        let pool = std::mem::take(&mut n.pool);
        let (last, sigs) = n.blocks.last().map(|b| b.1.split()).unzip();
        let proposer = n.sets.last().unwrap().proposer(&n.ledger.genesis_hash(), n.ledger.height() + 1, 0).id;
        let c = n.ledger.leader_chain(&proposer).unwrap();
        let reveal = leads(n.keys.iter().find(|k| k.commit() == proposer).unwrap(), c.number, c.first_height)
            .reveal(n.ledger.height() + 1).unwrap();
        let (b, _) = n.ledger.build_block(n.now, proposer, reveal, None, last, &pool).unwrap();
        let Some(b) = b else { return };
        let h = b.header.height;
        let set = n.sets.last().unwrap().clone();
        let g = n.ledger.genesis_hash();
        let votes: Vec<Vote> = n.keys.iter().filter(|k| set.get(&k.commit()).is_some())
            .map(|k| Vote::sign(k, &g, VoteKind::Precommit, h, 0, Some(b.hash()), None).unwrap()).collect();
        let c = Commit::from_votes(h, 0, b.hash(), votes).unwrap();
        let r = n.ledger.apply_block(&b, Parent::Signed(sigs.as_ref())).unwrap();
        let next = (*n.ledger.validators_at(h + 1).unwrap()).clone();
        n.receipts.push(r);
        n.sets.push(next);
        n.blocks.push((b, c));
    }
    fn epochs(&self, k: u64) { for _ in 0..k { self.mine_after(EPOCH_MS); } }
    /// Until money asked back now may leave.
    fn released(&self) {
        let end = { let n = self.0.borrow(); n.now + bhram_ledger::params::unbonding_ms(EPOCH_MS) + EPOCH_MS };
        while self.0.borrow().now < end { self.mine_after(6 * 3_600_000); }
    }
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
            ["block", h] => { let (b, c) = self.blocks.get(h.parse::<usize>().ok()?.checked_sub(1)?)?; let at = b.header.height;
                let keep = !self.prune || l.epoch_of(at).is_none() || b.header.next_validators != self.sets[at as usize - 1].hash();
                json!({ "raw": hx(b), "commit": keep.then(|| hx(c)) }) }
            ["block", h, "proof"] => {
                let h: u64 = h.parse().ok()?;
                let e = l.epoch_of(h)?;
                let hashes: Vec<BlockHash> = self.blocks[e.first_height as usize - 1..].iter().take(e.blocks as usize).map(|(b, _)| b.hash()).collect();
                json!({ "height": l.height(), "raw": hx(&l.prove_block(h, &hashes)?) })
            }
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
                    for (i, n) in r.module_notes.iter().enumerate().filter(|(_, n)| n.owner == me) {
                        items.push((r.height, 100_000 + i, json!({ "kind": "module_payout", "id": n.id.to_string(), "height": r.height })));
                    }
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
            ["module", m, "record", key, "proof"] => {
                let key: [u8; 32] = bhram_core::hash::from_hex(key, 32).ok()?.try_into().ok()?;
                let p = l.prove_module(bhram_ledger::ModuleId::from_u8(m.parse().ok()?)?, &Hash32(key))?;
                json!({ "height": l.height(), "raw": hx(&p) })
            }
            ["private", "feed"] => {
                let after: usize = q["after"].parse().ok()?;
                let items: Vec<Value> = self.blocks.iter().flat_map(|(b, _)| b.txs.iter().filter_map(|t| {
                    let c = bhram_private::body::Compact::of(&bhram_private::body::parse(t).ok()?.0);
                    Some(json!({ "height": b.header.height, "time_ms": b.header.time_ms, "tx": t.hash().to_string(), "raw": hx(&c) }))
                })).skip(after).take(limit.min(2)).collect();
                json!({ "items": items })
            }
            ["programs", "address", a, "notes"] => {
                let mut all: Vec<_> = bhram_programs::notes_of(l.module_store(bhram_ledger::ModuleId::Programs)?, &a.parse::<Address>().ok()?.commit());
                all.sort_by_key(|n| n.0);
                if let Some(x) = q.get("after") { all.retain(|n| n.0.to_string().as_str() > *x); }
                let more = all.len() > limit.min(2);
                all.truncate(limit.min(2));
                json!({ "height": l.height(), "notes": all.iter().map(|(i, n)| json!({ "id": i.to_string(), "asset": n.asset.to_string(), "units": n.units.to_string() })).collect::<Vec<_>>(),
                    "next": more.then(|| all.last().unwrap().0.to_string()) })
            }
            ["programs", "address", a, "contracts"] => {
                let who = a.parse::<Address>().ok()?.commit();
                let store = l.module_store(bhram_ledger::ModuleId::Programs)?;
                let mut all: Vec<Hash32> = vec![];
                for t in self.blocks.iter().flat_map(|(b, _)| &b.txs) {
                    let Payload::Module { kind: bhram_programs::RUN, body } = &t.payload else { continue };
                    all.extend((0..).zip(&bhram_programs::Run::from_bytes(body).unwrap().steps).filter(|(_, s)| matches!(s, bhram_programs::Step::Create { .. }))
                        .map(|(i, _)| bhram_programs::instance_id(&t.hash().0, i)).filter(|i| bhram_programs::parties(store, i).contains(&who)));
                }
                all.sort();
                if let Some(x) = q.get("after") { all.retain(|n| n.to_string().as_str() > *x); }
                let more = all.len() > limit.min(2);
                all.truncate(limit.min(2));
                json!({ "contracts": all.iter().map(|i| i.to_string()).collect::<Vec<_>>(), "next": more.then(|| all.last().unwrap().to_string()) })
            }
            ["offline", "address", a] => {
                let me = a.parse::<Address>().ok()?.commit();
                let lots: Vec<String> = (1..200u64).map(|n| bhram_offline::module::lot_id(&me, n))
                    .filter(|i| l.prove_module(bhram_ledger::ModuleId::Offline, &bhram_offline::module::lot_key(i)).is_some())
                    .map(|i| i.to_string()).collect();
                json!({ "account": a, "devices": [], "lots": lots, "more": false })
            }
            ["offline", "flags"] => {
                let mut f: Vec<(String, String)> = self.blocks.iter().flat_map(|(b, _)| &b.txs).filter_map(|t| match &t.payload {
                    Payload::Module { kind, body } => bhram_offline::module::Call::parse(*kind, body).ok(), _ => None })
                    .flat_map(|c| bhram_offline::module::may_flag(&c)).chain(self.watch_flags.iter().copied())
                    .filter(|w| l.prove_module(bhram_ledger::ModuleId::Offline, &bhram_offline::module::flag_key(w)).is_some())
                    .map(|w| (bhram_offline::module::flag_key(&w).to_string(), Address(w).to_string())).collect();
                f.sort(); f.dedup();
                if let Some(x) = q.get("after") { f.retain(|i| i.0.as_str() > *x); }
                json!({ "flags": f.iter().take(limit).map(|(k, w)| json!({ "key": k, "who": w })).collect::<Vec<_>>(), "next": null })
            }
            ["address", a, "recovery"] => {
                let me = a.parse::<Address>().ok()?.commit();
                json!({ "address": a, "height": l.height(), "heir": Address(l.heir(&me)).to_string(), "raw": hx(&l.prove_recovery(&me)?) })
            }
            ["address", a, "positions"] => {
                let me = a.parse::<Address>().ok()?.commit();
                // The later of the two waits, as a node estimates it.
                let ready = |(e, ms): (u64, u64)| ms.max(self.genesis.time_ms + e * EPOCH_MS);
                let mut p = vec![];
                for s in l.stake_info().into_iter().filter(|s| s.owner == me) {
                    p.push(json!({ "id": s.id.to_string(), "kind": if s.ready.is_some() { "unbonding" } else { "stake" },
                        "amount": s.amount.to_string(), "ready_ms": s.ready.map(ready),
                        "duty": { "key": s.duty.map(|k| k.to_string()), "node_key": hex::encode([6; 32]), "done": s.answered } }));
                }
                for v in l.validator_info().into_iter().filter(|v| v.owner == me) {
                    if v.bond > 0 { p.push(json!({ "id": v.id.to_string(), "kind": "bond", "amount": v.bond.to_string(),
                        "chain": { "number": v.chain.number, "first_height": v.chain.first_height } })); }
                    for u in v.unbonding { p.push(json!({ "id": u.id.to_string(), "kind": "unbonding", "amount": u.amount.to_string(), "ready_ms": ready((u.ready_epoch, u.ready_ms)) })); }
                }
                json!({ "positions": p, "faucet_turns": l.faucet_count(&me) })
            }
            _ => return None,
        })
    }
}

impl Node for Dev {
    fn own(&self) -> bool { !self.0.borrow().strange }
    async fn get(&self, path: &str) -> Result<Reply, Unreachable> {
        let n = self.0.borrow();
        if n.down { return Err(Unreachable); }
        let (status, v) = match n.answer(path) { Some(v) => (200, v),
            None => (404, json!({ "error": { "code": "NOT_FOUND", "message": path } })) };
        let v = match &n.tamper { Some(t) => t(path, v), None => v };
        Ok(Reply { status, body: serde_json::to_vec(&v).unwrap() })
    }
    async fn post(&self, path: &str, body: &str) -> Result<Reply, Unreachable> {
        let mut n = self.0.borrow_mut();
        if n.down || n.refuse { return Err(Unreachable); }
        let v: Value = serde_json::from_str(body).unwrap();
        let tx = Tx::from_bytes(&bhram_core::hash::from_hex(v["raw"].as_str().unwrap(), 1 << 20).unwrap()).unwrap();
        if path == "/v1/programs/preview" {
            let who: Vec<OwnerCommit> = v["signers"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().parse::<Address>().unwrap().commit()).collect();
            let (status, v) = match bhram_programs::preview(&n.ledger, &tx, &who, n.now) {
                Ok(p) => (200, json!({ "fee": p.price.fee.to_string(), "units": p.price.units, "changes": p.changes.iter()
                    .map(|c| json!({ "account": Address(c.account).to_string(), "asset": c.asset.to_string(), "units": c.units.to_string() })).collect::<Vec<_>>() })),
                Err(e) => (400, json!({ "error": { "code": "REFUSED", "message": e.to_string() } })),
            };
            let v = match &n.tamper { Some(t) => t(path, v), None => v };
            return Ok(Reply { status, body: serde_json::to_vec(&v).unwrap() });
        }
        let known = n.blocks.iter().flat_map(|b| &b.0.txs).chain(&n.pool).any(|t| t.hash() == tx.hash());
        let (state, reason) = if known { ("pending", None) } else {
            match n.ledger.check_tx(&tx) { Ok(()) => { n.pool.push(tx); ("pending", None) }, Err(e) => ("refused", Some(e.to_string())) } };
        Ok(Reply { status: 200, body: serde_json::to_vec(&json!({ "hash": "", "state": state, "reason": reason, "height": null })).unwrap() })
    }
}
impl Clock for Dev { fn now_ms(&self) -> u64 { self.0.borrow().now } }

#[derive(Default)]
struct Mem { files: RefCell<BTreeMap<Slot, Vec<u8>>>, fail: std::cell::Cell<bool>, count: std::cell::Cell<u64> }
impl Storage for Mem {
    async fn load(&self, s: Slot) -> Result<Option<Vec<u8>>, StorageError> { Ok(self.files.borrow().get(&s).cloned()) }
    async fn swap(&self, s: Slot, e: Expect, b: &[u8]) -> Result<Swap, StorageError> {
        if self.fail.get() { return Err(StorageError("disk full".into())); }
        let cur = self.files.borrow().get(&s).cloned();
        let ok = match e { Expect::Anything => true, Expect::Nothing => cur.is_none(),
            Expect::Digest(d) => cur.as_deref().map(bhram_wallet::host::digest) == Some(d) };
        if ok { self.files.borrow_mut().insert(s, b.to_vec()); }
        Ok(if ok { Swap::Done } else { Swap::Conflict })
    }
    async fn mark(&self) -> Result<Option<u64>, StorageError> { Ok(Some(self.count.get())) }
    async fn set_mark(&self, n: u64) -> Result<(), StorageError> { self.count.set(n); Ok(()) }
}

type W = Wallet<Mem, HttpChain<Dev>, Bhram, Dev>;
/// For tests about something else: nothing waits.
fn open_pocket(w: &mut W) {
    block_on(w.set_pocket(bhram_wallet::policy::Values { limit: u64::MAX, large: u64::MAX, stranger_wait_ms: 0 })).unwrap();
}
fn wallet(d: &Dev) -> (W, String) {
    let g = d.genesis_hash();
    let mut w = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    let a = block_on(w.create(PW)).unwrap().address;
    open_pocket(&mut w);
    (w, a)
}
fn act(w: &mut W, d: &Dev, a: Action) -> Id {
    let p = block_on(w.prepare(a.clone())).unwrap_or_else(|e| panic!("{a:?}: {e}"));
    let x = block_on(w.confirm(&p.draft)).unwrap();
    assert_eq!(x.node_said, None, "{a:?}");
    d.mine();
    block_on(w.sync()).unwrap();
    assert!(matches!(w.payment(x.id).unwrap().status, Status::Final { .. }), "{a:?}");
    if x.private || matches!(a, Action::PrivateIn { .. }) { settled(w, d); }
    x.id
}
/// Private money can be spent once the minute it came in is over.
fn settled(w: &mut W, d: &Dev) {
    for _ in 0..2 { d.mine_after(61_000); }
    block_on(w.sync()).unwrap();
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
    let s = a.positions().unwrap()[0].clone();
    assert_eq!(s.duty.unwrap().key, None);
    let s = s.id;
    // Named and taken back by the owner; each time only the fee is paid.
    for (on, key) in [(true, Some(Id([6; 32]))), (false, None)] {
        act(&mut a, &d, Action::Duty { position: s, on });
        assert_eq!(a.positions().unwrap()[0].duty.clone().unwrap().key, key);
    }
    assert_eq!(a.balance().unwrap().available, 100 * B - 4 * fee);
    act(&mut a, &d, Action::Unstake { position: s });
    let p = a.positions().unwrap()[0].clone();
    assert_eq!((p.kind, a.balance().unwrap().unbonding), (PositionKind::Unbonding, 20 * B));
    assert!(matches!(block_on(a.prepare(Action::Withdraw { position: p.id })), Err(WalletError::NotAllowed(_))));
    d.released();
    block_on(a.sync()).unwrap();
    let w = block_on(a.prepare(Action::Withdraw { position: p.id })).unwrap();
    assert_eq!((w.total, w.receives, w.fee), (0, 20 * B - fee, fee));
    act(&mut a, &d, Action::Withdraw { position: p.id });
    assert!(a.positions().unwrap().is_empty());
    assert_eq!((a.balance().unwrap().available, truth(&d, &aa)), (120 * B - 6 * fee, 120 * B - 6 * fee));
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
    let t = Template::Hashlock { to: bb.clone(), hash: secret_hash(TEA).unwrap(), refund_to: None, refund_at_ms: now + 60_000 };
    act(&mut a, &d, lock(t.clone(), 3 * B));
    act(&mut a, &d, lock(t, 4 * B));
    block_on(b.sync()).unwrap();
    let ours = |w: &W, v: u64| w.notes().unwrap().into_iter().find(|n| n.value == v && n.lock.is_some()).unwrap();
    let claim = ours(&b, 3 * B).id;
    act(&mut b, &d, open(claim, How::Claim { preimage: hex(TEA) }));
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
    // A signature without an end is not asked for and not given.
    for until in [0, u64::MAX] {
        let mut t = shared_parse(&text).unwrap();
        t.valid_until_ms = until;
        t.signers.clear();
        let t = format!("bhram-shared:{}", hex::encode(bhram_core::Encode::to_bytes(&t)));
        assert!(c.shared_view(&t).is_err() && block_on(c.shared_approve(&t)).is_err());
    }
    let v = c.shared_view(&text).unwrap();
    assert!(v.until_ms > 0);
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
    d.0.borrow_mut().keys.push(KeyPair::from_seed(&seed, KeyRole::Validator).unwrap());
    // Its leader chain counts from the first block after the last one that
    // could have held the bond (plus the ledger's wait), and two epochs on.
    let first = a.positions().unwrap().iter().find_map(|p| p.leads).unwrap().1;
    while d.0.borrow().ledger.height() < first { d.mine(); }
    d.epochs(3);
    assert_eq!(d.0.borrow().sets.last().unwrap().members().len(), 2);
    block_on(a.sync()).unwrap();
    let b = a.balance().unwrap();
    assert_eq!((b.available, b.reported), (truth(&d, &aa), 0), "epoch rewards are proven from the state");
    let h = a.history(0, 1000).unwrap();
    assert!(h.iter().filter(|t| t.kind == bhram_wallet::model::REWARD).map(|t| t.received).sum::<u64>() > 0, "and shown as such, once each");
    assert_eq!(h.iter().map(|t| t.id).collect::<std::collections::BTreeSet<_>>().len(), h.len());
    assert!(b.available > 400 * B - 10_000);
    act(&mut a, &d, Action::Unbond { amount: 1_500 * B, position: None });
    assert_eq!(a.balance().unwrap().unbonding, 1_500 * B);
    // Rewards can be spent like anything else: this takes every note.
    let all = a.max_sendable().unwrap();
    assert_eq!(all + 1_000, a.balance().unwrap().available);
    act(&mut a, &d, send(&aa, all));
    // A wallet that was away the whole time checks its way to the end.
    let g = d.genesis_hash();
    let mut late = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    d.epochs(8);
    d.0.borrow_mut().prune = true;
    block_on(late.restore(PW, s)).unwrap();
    open_pocket(&mut late);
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
        b.header.body = Block::body_hash(&b.parent_commit, &b.txs);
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
                b.parent_commit = None;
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

// ---- recovery with the backup key ----

use bhram_wallet::RecoveryState as Rs;
fn words(w: &W) -> Secret { Secret::from_words(&block_on(w.reveal(PW)).unwrap()).unwrap() }
fn recover(w: &mut W, d: &Dev, lost: Secret) -> Id {
    let p = block_on(w.prepare_recovery(lost)).unwrap();
    assert_eq!((p.amount, p.total, p.fee), (0, 0, 1_000));
    let x = block_on(w.confirm(&p.draft)).unwrap();
    assert_eq!(x.node_said, None);
    assert_eq!(block_on(w.confirm(&p.draft)).unwrap().id, x.id, "a double click");
    d.mine();
    sync(w);
    assert!(matches!(w.payment(x.id).unwrap().status, Status::Final { .. }));
    x.id
}

#[test]
fn a_recovery_is_seen_stopped_and_at_last_taken_over() {
    let d = Dev::new(1);
    let ((mut old, oa), (mut new, na)) = (wallet(&d), wallet(&d));
    act(&mut old, &d, Action::Faucet { amount: 60 * B });
    act(&mut old, &d, Action::Faucet { amount: 40 * B });
    act(&mut old, &d, Action::Stake { amount: 10 * B });
    let now = d.0.borrow().now;
    act(&mut old, &d, Action::LockUp { template: Template::Timelock { to: oa.clone(), unlock_at_ms: now + HOUR }, amount: 3 * B, note: None });
    assert_eq!((sync(&mut old).recovery_error, old.info().unwrap().taken_over), (None, None));

    // Not into itself, not by an ordinary preview, not without a record.
    let (own, lost) = (words(&new), words(&old));
    assert!(matches!(block_on(new.prepare_recovery(own)), Err(WalletError::NotAllowed(_))));
    assert!(block_on(new.prepare(Action::Recover { from: oa.clone() })).is_err());
    assert!(block_on(old.prepare(Action::CancelRecovery {})).is_err(), "nothing to cancel");
    recover(&mut new, &d, lost.clone());
    let v = new.recoveries().unwrap();
    assert_eq!((v.len(), v[0].address.as_str(), v[0].state, v[0].mine), (1, oa.as_str(), Rs::Waiting, false));
    assert_eq!(new.balance().unwrap(), Default::default(), "nothing is ours yet");
    assert!(block_on(new.prepare(Action::Collect { from: oa.clone() })).is_err());
    assert!(block_on(new.prepare_recovery(lost.clone())).is_err(), "it is on its way already");

    // The old wallet sees it, and a node cannot keep it quiet.
    let warned = sync(&mut old).taken_over.unwrap();
    assert_eq!((warned.state, warned.new_owner.as_deref()), (Rs::Waiting, Some(na.as_str())));
    let empty = d.0.borrow().ledger.prove_recovery(&na.parse::<Address>().unwrap().commit()).map(|p| hx(&p)).unwrap();
    d.tamper(move |p, mut v| { if p.ends_with("/recovery") { v["raw"] = json!(empty); } v });
    let r = sync(&mut old);
    assert!(r.recovery_error.is_some() && r.taken_over.is_some(), "the last warning stays");
    d.tamper(|p, v| if p.ends_with("/recovery") { json!({ "error": 1 }) } else { v });
    assert!(sync(&mut old).recovery_error.is_some());
    d.honest();

    // It still pays as before, and stops the recovery.
    act(&mut old, &d, send(&na, B));
    act(&mut old, &d, Action::CancelRecovery {});
    assert_eq!((sync(&mut old).taken_over, sync(&mut new).recovery_error), (None, None));
    assert_eq!(new.recoveries().unwrap()[0].state, Rs::None);

    // The second time nobody stops it. After seven days the rights pass.
    recover(&mut new, &d, lost);
    for _ in 0..29 { d.mine_after(6 * HOUR); }
    sync(&mut old); sync(&mut new);
    let v = new.recoveries().unwrap();
    assert_eq!((v[0].state, v[0].mine), (Rs::InForce, true));
    let left = truth(&d, &oa) - 3 * B;
    assert_eq!((v[0].left, new.balance().unwrap().recovered, new.balance().unwrap().locked), (left, left, 3 * B));
    let o = old.balance().unwrap();
    assert_eq!((o.passed_on, o.available, o.locked), (left + 3 * B, 0, 0), "the lock passed on too");
    assert_eq!(old.info().unwrap().taken_over.unwrap().state, Rs::InForce);
    for a in [send(&na, B), Action::CancelRecovery {}, Action::Combine {}] { assert!(block_on(old.prepare(a)).is_err()); }

    // Money, locks and stakes come over.
    let before = new.balance().unwrap().available;
    let p = block_on(new.prepare(Action::Collect { from: oa.clone() })).unwrap();
    assert_eq!((p.receives, p.total), (left - 1_000, 0));
    act(&mut new, &d, Action::Collect { from: oa.clone() });
    assert_eq!((new.balance().unwrap().available, new.balance().unwrap().recovered), (before + left - 1_000, 0));
    let l = new.locks().unwrap();
    assert!(l.len() == 1 && l[0].mine);
    act(&mut new, &d, Action::Release { note: l[0].id, how: How::Key, to: None });
    let s = new.positions().unwrap();
    assert_eq!((s.len(), s[0].owner.as_deref()), (1, Some(oa.as_str())));
    act(&mut new, &d, Action::Unstake { position: s[0].id });
    d.released();
    sync(&mut new);
    let s = new.positions().unwrap()[0].id;
    act(&mut new, &d, Action::Withdraw { position: s });
    assert_eq!(new.balance().unwrap().available, truth(&d, &na));
    assert!(new.positions().unwrap().is_empty() && d.0.borrow().ledger.notes_of(&oa.parse::<Address>().unwrap().commit()).iter().all(|n| n.lock.is_none()));

    // The new wallet restored from its own words knows it too.
    let g = d.genesis_hash();
    let mut again = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    block_on(again.restore(PW, words(&new))).unwrap();
    open_pocket(&mut again);
    sync(&mut again);
    assert_eq!((again.recoveries().unwrap(), again.balance().unwrap()), (new.recoveries().unwrap(), new.balance().unwrap()));
    d.0.borrow().ledger.audit().unwrap();
}

// ---- private pool ----

fn private_address(w: &W) -> String { w.info().unwrap().private_address.unwrap() }
fn sync(w: &mut W) -> bhram_wallet::SyncReport { block_on(w.sync()).unwrap() }

#[test]
fn private_money_in_across_and_out() {
    let d = Dev::new(1);
    let ((mut a, aa), (mut b, _)) = (wallet(&d), wallet(&d));
    act(&mut a, &d, Action::Faucet { amount: 100 * B });
    let fee = bhram_wallet::pool::FEE;
    act(&mut a, &d, Action::PrivateIn { amount: 50 * B });
    let bal = a.balance().unwrap();
    assert_eq!((bal.available, bal.private), (50 * B - fee, 50 * B));

    let pb = private_address(&b);
    // An ordinary address is not a private one, and the other way round.
    assert!(matches!(block_on(a.prepare(Action::PrivateSend { to: aa.clone(), amount: B, note: None })), Err(WalletError::BadAddress(_))));
    assert!(matches!(block_on(a.prepare(send(&pb, B))), Err(WalletError::BadAddress(_))));
    let pay = |v| Action::PrivateSend { to: pb.clone(), amount: v, note: Some("rent".into()) };
    assert!(matches!(block_on(a.prepare(pay(50 * B))), Err(WalletError::Insufficient { .. })), "the fee is not there");
    let p = block_on(a.prepare(pay(20 * B))).unwrap();
    assert_eq!((p.amount, p.fee, p.total, p.change, p.notes_used), (20 * B, fee, 20 * B + fee, 30 * B - fee, 1));
    let x = block_on(a.confirm(&p.draft)).unwrap();
    assert_eq!(x.node_said, None);
    // Its only note is on its way, so nothing else can use it.
    assert_eq!((a.balance().unwrap().private, a.balance().unwrap().pending), (0, 50 * B));
    assert!(block_on(a.prepare(pay(B))).is_err());
    d.mine();
    assert_eq!(sync(&mut a).private_error, None);
    assert!(matches!(a.payment(x.id).unwrap().status, Status::Final { .. }));
    assert_eq!(a.balance().unwrap().private, 30 * B - fee);
    sync(&mut b);
    assert_eq!(b.balance().unwrap().private, 20 * B);
    let h = &b.history(0, 9).unwrap()[0];
    assert_eq!((h.private_received, h.with.len(), h.id), (20 * B, 0, x.id));
    let h = &a.history(0, 9).unwrap()[0];
    assert_eq!((h.private_sent - h.private_received, h.fee, h.kind.as_str()), (20 * B + fee, fee, "private_send"));

    // Out again, to A in the open.
    let before = truth(&d, &aa);
    let soon = block_on(b.prepare(Action::PrivateOut { amount: 5 * B, to: Some(aa.clone()) }));
    assert!(matches!(&soon, Err(WalletError::NotAllowed(t)) if t.contains("about a minute")), "{soon:?}");
    settled(&mut b, &d);
    act(&mut b, &d, Action::PrivateOut { amount: 5 * B, to: Some(aa.clone()) });
    assert_eq!((truth(&d, &aa), b.balance().unwrap().private), (before + 5 * B, 15 * B - fee));
    sync(&mut a);
    assert_eq!(a.balance().unwrap().available, truth(&d, &aa));

    // The 24 words alone find everything again.
    let s = Secret::from_words(&block_on(a.reveal(PW)).unwrap()).unwrap();
    let g = d.genesis_hash();
    let mut again = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    block_on(again.restore(PW, s)).unwrap();
    open_pocket(&mut again);
    block_on(again.sync()).unwrap();
    assert_eq!(again.balance().unwrap(), a.balance().unwrap());
    // Closing and opening keeps the place in the pool.
    let was = a.balance().unwrap();
    a.lock();
    block_on(a.open(PW)).unwrap();
    assert_eq!(a.balance().unwrap(), was);
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn a_node_cannot_hide_or_bend_private_payments() {
    let d = Dev::new(1);
    let (mut a, _) = wallet(&d);
    act(&mut a, &d, Action::Faucet { amount: 100 * B });
    for _ in 0..3 { act(&mut a, &d, Action::PrivateIn { amount: 10 * B }); }
    // Made after those payments: begins at the record, reads none of them.
    let (mut b, _) = wallet(&d);
    let pb = private_address(&b);
    let p = block_on(a.prepare(Action::PrivateSend { to: pb, amount: 4 * B, note: None })).unwrap();
    let x = block_on(a.confirm(&p.draft)).unwrap();
    d.mine();
    let before = (a.balance().unwrap(), b.balance().unwrap());
    let feed = |f: fn(&mut Vec<Value>)| move |p: &str, mut v: Value| {
        if p.contains("/private/feed") { f(v["items"].as_array_mut().unwrap()); }
        v
    };
    let lies: [fn(&mut Vec<Value>); 5] = [
        |i| i.clear(),
        |i| { let c = i[0].clone(); i.push(c); i.swap(0, 1); i.truncate(1); let h = i[0]["raw"].as_str().unwrap().len(); i[0]["raw"] = json!("00".repeat(h / 2)); },
        // One letter of an encrypted note, which only its owner could miss.
        |i| { let mut r = i[0]["raw"].as_str().unwrap().to_string(); let n = r.len() - 9; let c = if &r[n..=n] == "0" { "1" } else { "0" }; r.replace_range(n..=n, c); i[0]["raw"] = json!(r); },
        |i| i[0]["raw"] = json!("abc"),
        |i| i[0]["height"] = json!(9_999),
    ];
    for (n, l) in lies.into_iter().enumerate() {
        d.tamper(feed(l));
        for w in [&mut a, &mut b] { assert!(sync(w).private_error.is_some(), "lie {n}"); }
        assert_eq!(a.payment(x.id).unwrap().status, Status::Pending, "lie {n}");
        assert_eq!((a.balance().unwrap(), b.balance().unwrap()), before, "lie {n}");
    }
    // Denying the pool or the record does not work either.
    d.tamper(|p, v| if p.contains("/module/1/") { json!({ "error": { "code": "NOT_FOUND", "message": "" } }) } else { v });
    assert!(sync(&mut a).private_error.is_some());
    d.honest();
    let asked = Rc::new(RefCell::new(vec![]));
    let log = asked.clone();
    d.tamper(move |p, v| { if p.contains("/private/feed") { log.borrow_mut().push(p.to_string()); } v });
    assert_eq!(sync(&mut b).private_error, None);
    assert!(asked.borrow().iter().all(|p| p.contains("after=3&")), "{:?}", asked.borrow());
    assert_eq!(b.balance().unwrap().private, 4 * B);
    sync(&mut a);
    assert!(matches!(a.payment(x.id).unwrap().status, Status::Final { .. }));
}

#[test]
fn private_payments_that_wait_die_or_are_taken_back() {
    let d = Dev::new(1);
    let ((mut a, _), (b, _)) = (wallet(&d), wallet(&d));
    let fee = bhram_wallet::pool::FEE;
    act(&mut a, &d, Action::Faucet { amount: 100 * B });
    for v in [10, 11, 12] { act(&mut a, &d, Action::PrivateIn { amount: v * B }); }
    let pay = |v| Action::PrivateSend { to: private_address(&b), amount: v, note: None };
    // Two notes at most pay at once.
    assert_eq!(a.max_private().unwrap(), 23 * B - fee);
    assert!(matches!(block_on(a.prepare(pay(25 * B))), Err(WalletError::TooManyNotes { .. })));
    act(&mut a, &d, Action::PrivateCombine {});
    assert_eq!(a.max_private().unwrap(), 33 * B - 2 * fee);
    let start = a.balance().unwrap().private;

    // Lost on the way: nothing arrives at the node.
    d.0.borrow_mut().down = true;
    let p = match block_on(a.prepare(pay(5 * B))) { Ok(p) => p, Err(e) => panic!("{e}") };
    let x = block_on(a.confirm(&p.draft)).unwrap();
    d.0.borrow_mut().down = false;
    // Taken back with the same notes, before the first one was seen.
    let c = block_on(a.prepare(Action::Cancel { payment: x.id })).unwrap();
    let c = block_on(a.confirm(&c.draft)).unwrap();
    d.mine();
    sync(&mut a);
    assert!(matches!(a.payment(c.id).unwrap().status, Status::Final { .. }));
    assert_eq!(a.payment(x.id).unwrap().status, Status::Refused { by: Some(c.id) });
    // The second one pays the next higher fee, or no node would take it instead.
    assert_eq!(a.balance().unwrap().private, start - 4 * fee);
    settled(&mut a, &d);

    // Never sent at all: after its last block it is provably dead.
    let p = block_on(a.prepare(pay(5 * B))).unwrap();
    d.0.borrow_mut().down = true;
    let x = block_on(a.confirm(&p.draft)).unwrap();
    d.0.borrow_mut().down = false;
    d.0.borrow_mut().refuse = true;
    wait(&d, DAY);
    sync(&mut a);
    assert_eq!(a.payment(x.id).unwrap().status, Status::Refused { by: None });
    assert_eq!(a.balance().unwrap().private, start - 4 * fee);
}

// ---- offline cash ----

use bhram_wallet::offline::{Role, Step};
const HOUR: u64 = 3_600_000;

fn offline(w: &mut W) -> bhram_wallet::offline::OfflineInfo { block_on(w.offline_info()).unwrap() }
/// A pair of devices, the first able to pay offline.
fn offline_pair(d: &Dev) -> ((W, String), (W, String)) {
    let ((mut a, aa), (mut b, bb)) = (wallet(d), wallet(d));
    for _ in 0..3 { act(&mut a, d, Action::Faucet { amount: 100 * B }); }
    act(&mut a, d, Action::OfflineDeposit { amount: 200 * B });
    act(&mut a, d, Action::OfflineRegister { evidence: None });
    let i = block_on(a.offline_account()).unwrap();
    assert_eq!((i.opened, i.free, i.device_registered, i.chip, i.flagged), (true, 200 * B, true, false, false));
    let now = d.0.borrow().now;
    let refused = |w: &mut W, a: Action| assert!(matches!(block_on(w.prepare(a.clone())), Err(WalletError::NotAllowed(_))), "{a:?}");
    refused(&mut a, Action::OfflineMake { amount: B });
    refused(&mut b, Action::OfflineMake { amount: B });
    d.mine_after(i.can_make_from_ms - now);
    refused(&mut a, Action::OfflineMake { amount: 26 * B });
    refused(&mut a, Action::OfflineWithdraw { amount: 201 * B });
    offline(&mut b);
    for w in [&mut a, &mut b] { assert_eq!(sync(w).offline_error, None); }
    ((a, aa), (b, bb))
}
/// Everything up to the receiver's yes. Returns the digits both saw.
fn agree(a: &mut W, b: &mut W, amount: u64) {
    let invite = block_on(b.offline_invite(amount)).unwrap();
    let (v, m) = block_on(a.offline_join(&invite)).unwrap();
    assert_eq!(v.amount, amount);
    let Step::Connected { words } = block_on(b.offline_receive(&m[0])).unwrap().0 else { panic!() };
    assert_eq!(words, v.words);
    let Step::Offered(o) = block_on(b.offline_receive(&m[1])).unwrap().0 else { panic!() };
    assert_eq!((o.amount, o.words, o.warned), (amount, words, false));
    let yes = block_on(b.offline_answer(true)).unwrap();
    assert_eq!(block_on(a.offline_receive(&yes)).unwrap().0, Step::Accepted);
}

#[test]
fn a_note_goes_from_hand_to_hand_and_is_paid() {
    let d = Dev::new(1);
    let ((mut a, _), (mut b, bb)) = offline_pair(&d);
    assert!(matches!(block_on(b.offline_receive(b"x")), Err(WalletError::NotAllowed(_))));
    act(&mut a, &d, Action::OfflineMake { amount: 20 * B });
    let n = offline(&mut a).notes[0].clone();
    assert_eq!((n.value, n.role.clone(), n.status.clone()), (20 * B, Role::Ready, Status::Draft));
    assert_eq!(n.usable_until_ms - d.0.borrow().now, 30 * 60_000 - 60_000, "30 minutes without a chip, less one block");

    // No internet from here.
    d.0.borrow_mut().down = true;
    d.0.borrow_mut().now += 60_000;
    let odd = block_on(b.offline_invite(19 * B)).unwrap();
    assert!(block_on(a.offline_join(&odd)).is_err(), "only the exact amount");
    agree(&mut a, &mut b, 20 * B);
    let hop = block_on(a.offline_give()).unwrap();
    let (step, receipt) = block_on(b.offline_receive(&hop)).unwrap();
    let Step::Received(got) = step else { panic!() };
    assert_eq!((got.value, &got.status, got.claim_before_ms), (20 * B, &Status::Bonded, n.claim_before_ms));
    assert_eq!(block_on(a.offline_receive(&receipt.unwrap())).unwrap().0, Step::Delivered);
    assert_eq!(offline(&mut a).notes[0].status, Status::Bonded);

    // The giver cannot spend it again, to somebody else or on the chain.
    let (mut c, _) = wallet(&d);
    d.0.borrow_mut().down = false;
    d.mine();
    offline(&mut c);
    sync(&mut c);
    let i = block_on(c.offline_invite(20 * B)).unwrap();
    assert!(block_on(a.offline_join(&i)).is_err());
    let p = block_on(a.prepare(Action::OfflineClaim { note: n.id })).unwrap();
    assert!(block_on(a.confirm(&p.draft)).is_err());

    // B needs a little public money for the fee, then claims.
    act(&mut b, &d, Action::Faucet { amount: B });
    let before = truth(&d, &bb);
    act(&mut b, &d, Action::OfflineClaim { note: n.id });
    let until = d.0.borrow().now + 6 * HOUR;
    for w in [&mut a, &mut b] {
        sync(w);
        assert_eq!(offline(w).notes[0].status, Status::Settling { until_ms: until });
    }
    d.mine_after(6 * HOUR);
    d.mine_after(60_000);
    for w in [&mut a, &mut b] {
        assert_eq!(sync(w).offline_error, None);
        assert!(matches!(offline(w).notes[0].status, Status::Final { .. }), "{:?}", offline(w).notes[0]);
    }
    assert_eq!(truth(&d, &bb), before + 20 * B - 1_000);
    assert_eq!(b.balance().unwrap().available, truth(&d, &bb));
    let h = b.history(0, 1).unwrap();
    assert_eq!((h[0].kind.as_str(), h[0].received), ("offline_paid", 20 * B));
    // The bond comes back and can be taken out.
    d.mine_after(40 * HOUR);
    d.mine_after(60_000);
    act(&mut a, &d, Action::OfflineWithdraw { amount: 200 * B });
    assert_eq!(block_on(a.offline_account()).unwrap().free, 0);
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn a_device_never_signs_a_note_away_twice() {
    let d = Dev::new(1);
    let ((mut a, _), (mut b, _)) = offline_pair(&d);
    act(&mut a, &d, Action::OfflineMake { amount: 10 * B });
    let note = offline(&mut a).notes[0].id;
    // The message is lost after signing. A second try to the same person
    // works, to another one it does not, also after a restart.
    agree(&mut a, &mut b, 10 * B);
    let _lost = block_on(a.offline_give()).unwrap();
    a.lock();
    block_on(a.open(PW)).unwrap();
    assert_eq!(offline(&mut a).notes[0].role, Role::Given);
    let (mut c, _) = wallet(&d);
    offline(&mut c);
    sync(&mut c);
    let i = block_on(c.offline_invite(10 * B)).unwrap();
    assert!(block_on(a.offline_join(&i)).is_err());
    agree(&mut a, &mut b, 10 * B);
    let hop = block_on(a.offline_give()).unwrap();
    assert!(matches!(block_on(b.offline_receive(&hop)).unwrap().0, Step::Received(_)));
    assert!(block_on(b.offline_receive(&hop)).is_err(), "the same message again");
    assert_eq!(offline(&mut b).notes.len(), 1);

    // A disk that fails: the signature stays inside.
    // One that waits uses the deposit as well: of 200, 50 and 120 are taken.
    let p = block_on(a.prepare(Action::OfflineMake { amount: 24 * B })).unwrap();
    d.0.borrow_mut().down = true;
    block_on(a.confirm(&p.draft)).unwrap();
    d.0.borrow_mut().down = false;
    assert!(matches!(block_on(a.prepare(Action::OfflineMake { amount: 7 * B })), Err(WalletError::NotAllowed(_))));
    sync(&mut a);
    assert_eq!(block_on(a.resend(true)).unwrap(), 1);
    d.mine();
    sync(&mut a);
    act(&mut a, &d, Action::OfflineDeposit { amount: 50 * B });
    act(&mut a, &d, Action::OfflineMake { amount: 7 * B });
    agree(&mut a, &mut b, 7 * B);
    a.storage().fail.set(true);
    assert!(block_on(a.offline_give()).is_err());
    a.storage().fail.set(false);
    let seven = offline(&mut a).notes.into_iter().find(|n| n.value == 7 * B).unwrap();
    assert_eq!(seven.role, Role::Ready, "nothing was given");
    agree(&mut a, &mut b, 7 * B);
    let hop = block_on(a.offline_give()).unwrap();
    assert!(matches!(block_on(b.offline_receive(&hop)).unwrap().0, Step::Received(_)));

    // Neither the key nor the notes are in a backup; a restored wallet is
    // a new device.
    let file = block_on(a.export_backup(PW, "walnut ferry 77 loft")).unwrap();
    let g = d.genesis_hash();
    let mut other = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    block_on(other.import_backup(&file, "walnut ferry 77 loft", PW)).unwrap();
    let (x, y) = (offline(&mut other), offline(&mut a));
    assert!(x.notes.is_empty() && x.device != y.device);
    assert!(y.notes.iter().any(|n| n.id == note));
}

#[test]
fn stale_flagged_and_late_notes_are_refused() {
    let d = Dev::new(1);
    let ((mut a, _), (mut b, _)) = offline_pair(&d);
    act(&mut a, &d, Action::OfflineMake { amount: 10 * B });
    // Longer than 24 hours offline: go online first.
    d.0.borrow_mut().now += 25 * HOUR;
    assert!(block_on(b.offline_invite(10 * B)).is_err());
    d.mine();
    sync(&mut b);
    let i = block_on(b.offline_invite(10 * B)).unwrap();
    assert!(block_on(a.offline_join(&i)).is_err(), "the note is older than 30 minutes");
    // Not given and out of time: taken back.
    d.mine_after(6 * HOUR);
    sync(&mut a);
    assert_eq!(offline(&mut a).notes[0].status, Status::Refused { by: None });
    d.mine_after(8 * HOUR);
    d.mine_after(60_000);
    assert_eq!(block_on(a.offline_account()).unwrap().free, 210 * B, "bond and value are back in the deposit");

    // A node that calls an honest wallet a copier.
    act(&mut a, &d, Action::OfflineMake { amount: 5 * B });
    let who = a.info().unwrap().address;
    let key = bhram_offline::module::flag_key(&who.parse::<Address>().unwrap().commit()).to_string();
    d.tamper(move |p, v| if p.contains("/offline/flags") { json!({ "flags": [{ "key": key, "who": who }] }) } else { v });
    assert!(sync(&mut b).offline_error.is_some());
    d.honest();
    assert_eq!(sync(&mut b).offline_error, None);
    agree(&mut a, &mut b, 5 * B);
}

/// Seven keepers on seven devices, their island, and its id.
fn island(d: &Dev) -> (Vec<W>, Id) {
    let mut k: Vec<W> = (0..7).map(|_| wallet(d).0).collect();
    let keepers: Vec<String> = k.iter_mut().map(|w| block_on(w.island_keeper_key(false)).unwrap()).collect();
    for w in &mut k { for _ in 0..2 { act(w, d, Action::Faucet { amount: 100 * B }); } }
    let few = Action::IslandOpen { keepers: keepers[..6].to_vec(), bond: 100 * B, cap: 300 * B, fee_ppm: 1_000 };
    assert!(block_on(k[0].prepare(few)).is_err());
    act(&mut k[0], d, Action::IslandOpen { keepers, bond: 100 * B, cap: 300 * B, fee_ppm: 1_000 });
    let id = block_on(k[0].islands()).unwrap()[0];
    for n in 0..7u8 {
        assert!(!block_on(k[0].island(id)).unwrap().open);
        if n > 0 { assert!(block_on(k[usize::from(n)].prepare(Action::IslandJoin { island: id, seat: 0, approvals: vec![] })).is_err()); }
        act(&mut k[usize::from(n)], d, Action::IslandJoin { island: id, seat: n, approvals: vec![] });
    }
    assert!(block_on(k[0].island(id)).unwrap().open);
    (k, id)
}
fn heard(s: Heard) -> bhram_wallet::island::Sale { if let Heard::Sale(s) = s { s } else { panic!("{s:?}") } }
/// One keeper is asked over the air and its answer brought back.
fn ask(till: &mut W, keeper: &mut W, sale: Id) -> bhram_wallet::island::Sale {
    let r = block_on(till.island_round(sale)).unwrap();
    let mut answer = block_on(keeper.island_receive(&r.short)).unwrap().1.unwrap();
    let (step, more) = block_on(till.island_receive(&answer)).unwrap();
    if let Some(full) = more {
        assert_eq!(step, Heard::Noted);
        answer = block_on(keeper.island_receive(&full)).unwrap().1.unwrap();
        return heard(block_on(till.island_receive(&answer)).unwrap().0);
    }
    heard(step)
}

#[test]
fn five_neighbours_finish_a_payment_without_internet() {
    let d = Dev::new(1);
    let (mut k, isl) = island(&d);
    let ((mut a, aa), (mut b, bb)) = (wallet(&d), wallet(&d));
    act(&mut a, &d, Action::Faucet { amount: 100 * B });
    let lock = |amount, fallback| Action::IslandLock { island: isl, amount, fallback, minutes: 600 };
    assert!(block_on(a.prepare(lock(10 * B, true))).is_err(), "the fallback needs seven days");
    assert!(block_on(a.prepare(lock(26 * B, false))).is_err());
    let p = block_on(a.prepare(lock(10 * B, false))).unwrap();
    assert_eq!((p.amount, p.total), (10 * B + 10_000, 10 * B + 11_000), "with the keepers' tenth of a percent");
    act(&mut a, &d, lock(10 * B, false));
    act(&mut a, &d, lock(12 * B, false));
    let n = block_on(a.island_notes()).unwrap();
    assert_eq!((n.len(), &n[0].state, n[0].value), (2, &NoteState::Ready, 10 * B));
    // B has no money at all; looking once online is enough.
    block_on(b.island_notes()).unwrap();
    assert!(matches!(block_on(b.island_sell(100)), Err(WalletError::BadAmount(_))));
    let (early, invite) = block_on(b.island_sell(10 * B)).unwrap();
    for w in k.iter_mut().chain([&mut a, &mut b]) { assert_eq!(sync(w).island_error, None); }

    // No internet from here. Keeper 0 already knows the note.
    d.0.borrow_mut().down = true;
    let meet = block_on(a.island_meet(n[0].id)).unwrap();
    assert_eq!(block_on(k[0].island_receive(&meet)).unwrap(), (Heard::Noted, None));
    let (asked, own) = (block_on(a.island_look(&invite)).unwrap(), b.info().unwrap().address);
    assert_eq!((asked.amount, asked.to.as_str(), asked.digits.as_str()), (10 * B, own.as_str(), early.digits.as_str()));
    let (v, m) = block_on(a.island_pay(&invite, None)).unwrap();
    assert_eq!(v.note, n[0].id);
    assert_eq!(block_on(a.island_pay(&invite, None)).unwrap().1, m, "the same sale, the same bytes");
    assert_eq!(block_on(a.island_notes()).unwrap()[0].state, NoteState::Given);
    let (_, other) = block_on(b.island_sell(10 * B)).unwrap();
    assert!(block_on(a.island_pay(&other, None)).is_err(), "a note is signed away once");
    let s = heard(block_on(b.island_receive(&m)).unwrap().0);
    assert_eq!((s.id, s.state, s.votes), (early.id, SaleState::Waiting, 0));
    assert!(block_on(b.island_accept(s.id)).is_err(), "no bond stands behind it");
    let before = k[1].storage().files.borrow()[&Slot::Keeper].clone();
    for (i, w) in k.iter_mut().take(5).enumerate() {
        // The till is closed and opened again in the middle.
        if i == 3 { b.lock(); block_on(b.open(PW)).unwrap(); }
        assert_eq!(ask(&mut b, w, early.id).votes, i + 1);
    }
    let s = block_on(b.island_sales()).unwrap().into_iter().find(|s| s.id == early.id).unwrap();
    assert_eq!(s.state, SaleState::UnknownIsland, "nobody here said who the seven are");
    block_on(b.island_approve(isl, true)).unwrap();
    assert_eq!(block_on(b.island_sales()).unwrap().into_iter().find(|s| s.id == early.id).unwrap().state, SaleState::IslandFinal);

    // An older copy of a keeper's file is never used again.
    let short = block_on(b.island_round(early.id)).unwrap().short;
    k[1].lock();
    let now = k[1].storage().files.borrow_mut().insert(Slot::Keeper, before).unwrap();
    block_on(k[1].open(PW)).unwrap();
    assert!(block_on(k[1].island_receive(&short)).is_err());
    k[1].lock();
    k[1].storage().files.borrow_mut().insert(Slot::Keeper, now);
    block_on(k[1].open(PW)).unwrap();
    assert!(matches!(block_on(k[1].island_receive(&short)).unwrap().0, Heard::Voted { .. }));

    // Online again. The note itself pays the fee.
    d.0.borrow_mut().down = false;
    act(&mut b, &d, Action::IslandClaim { sale: early.id });
    assert_eq!(truth(&d, &bb), 10 * B - 1_000);
    assert_eq!(b.balance().unwrap().available, truth(&d, &bb));
    assert_eq!(block_on(b.island_sales()).unwrap().into_iter().find(|s| s.id == early.id).unwrap().state, SaleState::Paid);
    let c = block_on(k[0].island_keeper()).unwrap().unwrap();
    assert_eq!((c.notes, c.office.unwrap().earned), (1, 2_000));
    act(&mut k[0], &d, Action::IslandCollect { keeper: c.key.clone() });
    assert!(block_on(k[0].island_keeper_key(true)).is_err(), "still in office");

    // The second note is never paid and comes back by itself.
    let left = truth(&d, &aa);
    // Longer gaps between blocks count as a halt of the chain and move
    // the note's end, so this takes many blocks.
    for _ in 0..600 { d.mine_after(9 * 60_000); if truth(&d, &aa) != left { break; } }
    assert_eq!(truth(&d, &aa), left + 12 * B + 12_000);
    assert_eq!(sync(&mut a).island_error, None);
    assert_eq!(block_on(a.island_notes()).unwrap().iter().find(|x| x.id == n[1].id).unwrap().state, NoteState::Closed);

    // A keeper leaves, a newcomer needs five of the others.
    let key = block_on(k[6].island_keeper()).unwrap().unwrap().key;
    act(&mut k[6], &d, Action::IslandLeave { keeper: key });
    assert!(block_on(a.prepare(lock(5 * B, false))).is_err(), "an empty seat");
    let (mut z, za) = wallet(&d);
    for _ in 0..2 { act(&mut z, &d, Action::Faucet { amount: 100 * B }); }
    let zk = block_on(z.island_keeper_key(false)).unwrap();
    let approvals: Vec<String> = k.iter_mut().take(5).map(|w| block_on(w.island_admit(6, &zk, &za)).unwrap()).collect();
    assert!(block_on(z.prepare(Action::IslandJoin { island: isl, seat: 6, approvals: approvals[..4].to_vec() })).is_err());
    act(&mut z, &d, Action::IslandJoin { island: isl, seat: 6, approvals });
    assert!(block_on(a.island(isl)).unwrap().open);
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn a_note_signed_twice_is_caught_and_the_bond_pays() {
    let d = Dev::new(1);
    let (mut k, isl) = island(&d);
    let ((mut a, _), (mut b, bb), (mut c, _)) = (wallet(&d), wallet(&d), wallet(&d));
    for _ in 0..2 { act(&mut a, &d, Action::Faucet { amount: 100 * B }); }
    act(&mut b, &d, Action::Faucet { amount: B });
    let lock = |fallback| Action::IslandLock { island: isl, amount: 10 * B, fallback, minutes: 600 };
    act(&mut a, &d, lock(false));
    for _ in 0..1_200 { d.mine_after(9 * 60_000); }
    act(&mut a, &d, lock(true));
    let n = block_on(a.island_notes()).unwrap().into_iter().find(|n| n.bond == 50 * B).unwrap();
    for w in [&mut b, &mut c] { block_on(w.island_approve(isl, true)).unwrap(); }
    for w in k.iter_mut().chain([&mut b, &mut c]) { assert_eq!(sync(w).island_error, None); }

    d.0.borrow_mut().down = true;
    let ((s1, i1), (s2, i2)) = (block_on(b.island_sell(10 * B)).unwrap(), block_on(c.island_sell(10 * B)).unwrap());
    // The cheat goes back to an older copy of his own file.
    let before = a.storage().files.borrow().clone();
    let m1 = block_on(a.island_pay(&i1, Some(n.id))).unwrap().1;
    a.lock();
    *a.storage().files.borrow_mut() = before;
    block_on(a.open(PW)).unwrap();
    let m2 = block_on(a.island_pay(&i2, Some(n.id))).unwrap().1;
    block_on(b.island_receive(&m1)).unwrap();
    block_on(c.island_receive(&m2)).unwrap();
    // Two keepers are near B, who takes the bond.
    for w in k.iter_mut().take(2) { ask(&mut b, w, s1.id); }
    let s = block_on(b.island_accept(s1.id)).unwrap();
    assert_eq!((s.state, s.votes), (SaleState::Bonded, 2));
    // The next shop asks one of them and hears of it.
    let s = ask(&mut c, &mut k[1], s2.id);
    assert_eq!((s.state, s.copy_proof), (SaleState::Copied, true));
    assert!(block_on(c.island_accept(s2.id)).is_err());

    d.0.borrow_mut().down = false;
    act(&mut c, &d, Action::Faucet { amount: B });
    act(&mut c, &d, Action::IslandReport { sale: s2.id });
    act(&mut b, &d, Action::IslandClaim { sale: s1.id });
    assert!(matches!(block_on(b.island_sales()).unwrap()[0].state, SaleState::Settling { .. }));
    assert!(matches!(block_on(a.prepare(lock(false))), Err(WalletError::NotAllowed(_))), "flagged for good");
    let had = truth(&d, &bb);
    for _ in 0..700 { d.mine_after(9 * 60_000); }
    assert_eq!(sync(&mut b).island_error, None);
    assert_eq!(truth(&d, &bb), had + 10 * B, "the only claim gets the whole note");
    assert_eq!(block_on(b.island_sales()).unwrap()[0].state, SaleState::Closed);
    let h = b.history(0, 1).unwrap();
    assert_eq!((h[0].kind.as_str(), h[0].received), ("island_paid", 10 * B));
    d.0.borrow().ledger.audit().unwrap();
}

fn example(name: &str) -> (Vec<u8>, Id) {
    let p = format!("{}/../bhram-lang/examples/{name}.bhs", env!("CARGO_MANIFEST_DIR"));
    let c = bhram_lang::compile(&std::fs::read_to_string(p).unwrap()).unwrap();
    (c.bytes.clone(), Id(c.hash))
}
fn at(a: &str) -> String { format!("@{a}") }
fn start(package: Id, values: Vec<String>) -> Action { Action::ProgramStart { package, assets: vec![], values, budget: None, with: vec![] } }
fn call(contract: Id, name: &str, values: Vec<String>) -> Action { Action::ProgramCall { contract, call: name.into(), values, budget: None, slip_bps: 0, with: vec![] } }

#[test]
fn a_shop_makes_its_own_points() {
    let d = Dev::new(1);
    let ((mut shop, sa), (mut ana, aa)) = (wallet(&d), wallet(&d));
    for w in [&mut shop, &mut ana] { act(w, &d, Action::Faucet { amount: 50 * B }); }
    let (bytes, package) = example("loyalty");
    let publish = Action::ProgramPublish { package: hex(&bytes) };
    let p = block_on(shop.prepare(publish.clone())).unwrap();
    assert_eq!((p.call.as_ref().unwrap().package, p.total), (package, p.fee));
    assert!(block_on(shop.prepare(start(package, vec![at(&sa)]))).is_err(), "not published yet");
    act(&mut shop, &d, publish.clone());
    assert!(block_on(ana.prepare(publish)).is_err(), "published already");
    let mut bent = bytes.clone();
    bent.push(0);
    assert!(block_on(shop.prepare(Action::ProgramPublish { package: hex(&bent) })).is_err());
    assert_eq!(block_on(ana.package(package)).unwrap().name, "Loyalty");

    // The shop starts it. What the budget leaves comes back.
    assert!(block_on(shop.prepare(start(package, vec!["5".into()]))).is_err());
    act(&mut shop, &d, start(package, vec![at(&sa)]));
    let c = shop.contracts().unwrap()[0];
    let v = block_on(ana.contract(c)).unwrap();
    assert_eq!((v.name.as_str(), v.terms[0].value.clone(), v.can_change), ("Loyalty", Some(at(&sa)), false));
    let points = v.assets.iter().find(|a| a.0 == "Points").unwrap().1.unwrap();

    // It makes points for Ana; she pays with them and gives some back.
    assert!(block_on(ana.prepare(call(c, "issue", vec!["1.00 Points".into(), at(&aa)]))).is_err(), "only the shop");
    let p = block_on(shop.prepare(call(c, "issue", vec!["10.50 Points".into(), at(&aa)]))).unwrap();
    assert!(p.call.unwrap().signs_inside);
    act(&mut shop, &d, call(c, "issue", vec!["10.50 Points".into(), at(&aa)]));
    assert_eq!((sync(&mut ana).program_error, sync(&mut shop).program_error), (None, None));
    let has = |w: &W| w.assets().unwrap().iter().find(|a| a.asset == points).map_or(0, |a| a.units);
    let one = ana.assets().unwrap()[0].clone();
    assert_eq!((one.symbol.as_str(), one.decimals, one.units, one.issuer), ("Points", 2, 1050, Some(c)));
    let pay = |units, to: &str| Action::AssetSend { asset: points, units, to: to.into() };
    assert!(block_on(ana.prepare(pay(1051, &sa))).is_err());
    act(&mut ana, &d, pay(50, &sa));
    sync(&mut shop);
    assert_eq!((has(&ana), has(&shop)), (1000, 50));
    let p = block_on(ana.prepare(call(c, "redeem", vec!["3.00 Points".into()]))).unwrap();
    let ch = p.call.unwrap().changes;
    let gave = ch.iter().find(|x| x.asset == Some(points)).unwrap();
    assert_eq!((gave.gives, gave.units, gave.symbol.as_str()), (true, 300, "Points"));
    act(&mut ana, &d, call(c, "redeem", vec!["3.00 Points".into()]));
    assert_eq!((has(&ana), block_on(ana.contract(c)).unwrap().state[0].value.as_deref()), (700, Some("3.00 Points")));
    for (w, a) in [(&shop, &sa), (&ana, &aa)] { assert_eq!(w.balance().unwrap().available, truth(&d, a)); }
    assert_eq!(ana.history(0, 1).unwrap()[0].kind, "program_called");

    // The same words on a new device find points and contract again.
    let g = d.genesis_hash();
    let mut again = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    block_on(again.restore(PW, words(&ana))).unwrap();
    open_pocket(&mut again);
    sync(&mut again);
    assert_eq!((has(&again), again.contracts().unwrap()), (700, vec![c]));

    d.0.borrow().ledger.audit().unwrap();
}

/// The vault of a lost wallet, with a thief's request running in it.
#[test]
fn a_wallet_taken_over_brings_its_vaults_and_can_stop_a_thief() {
    let d = Dev::new(1);
    let ((mut old, oa), (mut new, na), (_, cold)) = (wallet(&d), wallet(&d), wallet(&d));
    for w in [&mut old, &mut new] { act(w, &d, Action::Faucet { amount: 60 * B }); }
    let (_, package) = example("savings");
    for n in ["10.0 BHRAM", "20.0 BHRAM"] { act(&mut old, &d, start(package, vec![at(&oa), at(&cold), n.into()])); }
    let both = old.contracts().unwrap();
    assert_eq!((both.len(), new.contracts().unwrap().len()), (2, 0));
    recover(&mut new, &d, words(&old));
    for _ in 0..29 { d.mine_after(6 * HOUR); }
    // The old words are known to the thief, but no longer count.
    act(&mut new, &d, send(&oa, B));
    assert_eq!(sync(&mut new).program_error, None);
    assert_eq!((new.contracts().unwrap(), new.signs_for().unwrap()), (both.clone(), vec![na.clone(), oa.clone()]));
    assert!(block_on(old.prepare(call(both[0], "ask", vec!["1.0 BHRAM".into(), at(&oa)]))).is_err());

    let stage = |w: &W| w.vaults().unwrap().into_iter().find(|v| v.vault == both[0]).unwrap().stage;
    act(&mut new, &d, call(both[0], "ask", vec!["5.0 BHRAM".into(), at(&na)]));
    assert_eq!(stage(&new), Stage::Owner);
    act(&mut new, &d, call(both[0], "take_request_back", vec![]));
    assert_eq!(stage(&new), Stage::Quiet);
    act(&mut new, &d, call(both[0], "rescue", vec![]));
    assert!(block_on(new.contract(both[0])).is_err(), "it ended");
    assert!(truth(&d, &cold) >= 20 * B);
    // A vault of its own is signed with its own name.
    act(&mut new, &d, start(package, vec![at(&na), at(&cold), "3.0 BHRAM".into()]));
    assert_eq!(new.contracts().unwrap().len(), 3);
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn a_node_cannot_make_a_call_worse_than_shown() {
    let d = Dev::new(1);
    let ((mut a, aa), (_, bb)) = (wallet(&d), wallet(&d));
    act(&mut a, &d, Action::Faucet { amount: 50 * B });
    let (bytes, package) = example("vault");
    act(&mut a, &d, Action::ProgramPublish { package: hex(&bytes) });
    let open = start(package, vec![format!("[{}]", at(&aa)), "1".into(), "10.0 BHRAM".into()]);
    let before = a.balance().unwrap().available;
    let p = block_on(a.prepare(open.clone())).unwrap();
    assert!(p.total > 10 * B && p.total < 11 * B);
    act(&mut a, &d, open);
    assert_eq!(a.balance().unwrap().available, before - p.total, "exactly as shown");
    let c = a.contracts().unwrap()[0];
    let more = call(c, "deposit", vec!["2.0 BHRAM".into()]);
    let get = call(c, "spend", vec!["4.0 BHRAM".into(), at(&aa)]);
    let p = block_on(a.prepare(get.clone())).unwrap();
    assert_eq!((p.receives, p.total), (4 * B - p.fee, 0));

    let bend = |to: &'static str| d.tamper(move |p, mut v| { if p.ends_with("preview") { v["changes"][0]["units"] = json!(to); } v });
    // It says less leaves than really does: the network refuses the call.
    bend("-1000");
    let p = block_on(a.prepare(more.clone())).unwrap();
    assert_eq!(p.total, 1_000);
    let x = block_on(a.confirm(&p.draft)).unwrap();
    assert!(x.node_said.unwrap().contains("more than the"));
    d.honest();
    act(&mut a, &d, Action::Cancel { payment: x.id });
    // A node of somebody else refuses too, but its sentences stay out.
    bend("-1000");
    d.0.borrow_mut().strange = true;
    let p = block_on(a.prepare(more.clone())).unwrap();
    let x = block_on(a.confirm(&p.draft)).unwrap();
    let said = x.node_said.unwrap();
    assert!(!said.contains("more than the") && said.contains("somebody else's node"), "{said}");
    d.0.borrow_mut().strange = false;
    d.honest();
    act(&mut a, &d, Action::Cancel { payment: x.id });
    // It says more comes than really does: the same.
    bend("5000000");
    let p = block_on(a.prepare(get.clone())).unwrap();
    let x = block_on(a.confirm(&p.draft)).unwrap();
    assert!(x.node_said.unwrap().contains("instead of at least"));
    d.honest();
    act(&mut a, &d, Action::Cancel { payment: x.id });
    // More than the payment even holds, or nonsense.
    for t in ["-999999999999", "-170141183460469231731687303715884105728", "x"] {
        bend(t);
        assert!(block_on(a.prepare(more.clone())).is_err(), "{t}");
    }
    // Other code for the contract, or another contract.
    d.tamper(|p, mut v| { if p.contains("/module/4/") { v["raw"] = json!("00"); } v });
    assert!(block_on(a.prepare(more.clone())).is_err() && block_on(a.contract(c)).is_err());
    d.honest();
    act(&mut a, &d, more);
    act(&mut a, &d, get);
    assert_eq!(a.balance().unwrap().available, truth(&d, &aa));
    assert_eq!(block_on(a.contract(c)).unwrap().holds[0].value.as_deref(), Some("8.000000 BHRAM"));
    assert_ne!(aa, bb);
    d.0.borrow().ledger.audit().unwrap();
}

// ---- vaults, and one transaction signed on two devices ----

const DAY: u64 = 24 * HOUR;
/// Final for this wallet.
#[track_caller]
fn vault_act(w: &mut W, d: &Dev, a: Act) {
    sync(w);
    let p = block_on(w.prepare_vault(&a)).unwrap_or_else(|e| panic!("{a:?}: {e}"));
    let x = block_on(w.confirm(&p.draft)).unwrap();
    assert_eq!(x.node_said, None, "{a:?}");
    d.mine();
    sync(w);
    assert!(matches!(w.payment(x.id).unwrap().status, Status::Final { .. }), "{a:?}");
}
/// The second device sees what it signs, signs and sends.
#[track_caller]
fn both_sign(first: &mut W, second: &mut W, d: &Dev, vault: Id, to: &str) {
    let p = block_on(first.prepare_vault(&Act::Agree { vault, to: to.into() })).unwrap();
    let x = block_on(first.confirm(&p.draft)).unwrap();
    let t = block_on(second.joint_sign(&first.joint_text(x.id).unwrap())).unwrap();
    assert_eq!(block_on(second.joint_send(&t)).unwrap().node_said, None);
    d.mine();
    for w in [first, second] {
        sync(w);
        assert!(matches!(w.payment(x.id).unwrap().status, Status::Final { .. }));
    }
}
fn seen(w: &mut W, vault: Id) -> VaultView {
    assert_eq!(sync(w).program_error, None);
    w.vaults().unwrap().into_iter().find(|v| v.vault == vault).unwrap()
}
fn wait(d: &Dev, mut ms: u64) {
    while ms > 0 { let n = ms.min(12 * HOUR); d.mine_after(n); ms -= n; }
}
/// Owner, recovery wallet, and a vault of 50.
fn two(d: &Dev) -> ((W, String), (W, String), Id) {
    let ((mut me, a), (mut cold, c)) = (wallet(d), wallet(d));
    for w in [&mut me, &mut cold] { act(w, d, Action::Faucet { amount: 100 * B }); }
    sync(&mut me);
    vault_act(&mut me, d, Act::Start { amount: 50 * B, recovery: c.clone() });
    let v = me.vaults().unwrap();
    assert_eq!((v.len(), v[0].amount, v[0].stage, v[0].is_owner, v[0].is_recovery), (1, 50 * B, Stage::Quiet, true, false));
    ((me, a), (cold, c), v[0].vault)
}
/// A copy of a wallet on somebody else's device.
fn stolen(d: &Dev, w: &W) -> W {
    let g = d.genesis_hash();
    let mut t = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    block_on(t.restore(PW, words(w))).unwrap();
    open_pocket(&mut t);
    sync(&mut t);
    t
}

#[test]
fn a_vault_lives_with_both_wallets() {
    let d = Dev::new(1);
    let ((mut me, a), (mut cold, c), v) = two(&d);
    let x = seen(&mut cold, v);
    assert_eq!((x.is_owner, x.is_recovery, x.alarm, x.can), (false, true, false, vec![Move::PutIn, Move::Fetch, Move::Agree]));
    assert!(block_on(me.prepare_vault(&Act::Start { amount: B, recovery: a.clone() })).is_err());
    assert!(block_on(cold.prepare_vault(&Act::Rescue { vault: v })).is_err());
    assert!(block_on(me.prepare_vault(&Act::Ask { vault: v, amount: 51 * B, to: None })).is_err());

    // A request is seen by both; only the device that made it knows it.
    vault_act(&mut me, &d, Act::PutIn { vault: v, amount: 5 * B });
    vault_act(&mut me, &d, Act::Ask { vault: v, amount: 10 * B, to: None });
    let mut again = stolen(&d, &me);
    for (w, here, mine) in [(&mut me, true, true), (&mut cold, false, false), (&mut again, false, true)] {
        let l = seen(w, v);
        assert!(l.alarm);
        let l = l.leaving.unwrap();
        assert_eq!((l.amount, l.to.as_str(), l.to_me, l.asked_here), (10 * B, a.as_str(), mine, here));
        assert!(l.left_ms > DAY - 60_000 && l.left_ms <= DAY, "{}", l.left_ms);
    }
    assert!(block_on(me.prepare_vault(&Act::Finish { vault: v })).is_err());
    wait(&d, DAY);
    let x = seen(&mut cold, v);
    assert!(x.alarm && x.leaving.unwrap().left_ms == 0 && x.can.contains(&Move::Refuse), "the no counts until it is paid");
    sync(&mut me);
    let before = truth(&d, &a);
    vault_act(&mut me, &d, Act::Finish { vault: v });
    assert!(truth(&d, &a) > before + 9 * B);
    assert_eq!((seen(&mut me, v).amount, seen(&mut me, v).stage), (45 * B, Stage::Quiet));
    vault_act(&mut me, &d, Act::Ask { vault: v, amount: B, to: Some(c.clone()) });
    vault_act(&mut me, &d, Act::TakeBack { vault: v });

    // The owner's stop, and what is left on the screen.
    vault_act(&mut me, &d, Act::Rescue { vault: v });
    assert!(truth(&d, &c) >= 145 * B - 10_000);
    for w in [&mut me, &mut cold] {
        let x = seen(w, v);
        assert_eq!((x.stage, x.alarm, x.can.len(), x.leaving), (Stage::Closed, false, 0, None));
    }
    d.0.borrow().ledger.audit().unwrap();
}

/// The table of the vault: who has which key, and who gets the coins.
#[test]
fn every_solved_case_of_stolen_and_lost_keys() {
    // Owner key stolen, both at hand: rescue.
    let d = Dev::new(1);
    let ((mut me, _), (_, c), v) = two(&d);
    let (mut thief, (_, t)) = (stolen(&d, &me), wallet(&d));
    vault_act(&mut thief, &d, Act::Ask { vault: v, amount: 50 * B, to: Some(t.clone()) });
    wait(&d, 20 * HOUR);
    let l = seen(&mut me, v);
    assert_eq!((l.alarm, l.leaving.unwrap().to.as_str()), (true, t.as_str()));
    vault_act(&mut me, &d, Act::Rescue { vault: v });
    wait(&d, DAY);
    assert_eq!((truth(&d, &t), truth(&d, &c) >= 150 * B), (0, true));

    // Owner key stolen, only the recovery key left: one no holds for good.
    let ((me, _), (mut cold, c), v) = two(&d);
    let mut thief = stolen(&d, &me);
    drop(me);
    vault_act(&mut thief, &d, Act::Ask { vault: v, amount: 50 * B, to: Some(t.clone()) });
    wait(&d, 20 * HOUR);
    assert!(seen(&mut cold, v).alarm);
    vault_act(&mut cold, &d, Act::Refuse { vault: v });
    wait(&d, 5 * DAY);
    assert_eq!(seen(&mut thief, v).stage, Stage::Dispute);
    for a in [Act::Ask { vault: v, amount: B, to: Some(t.clone()) }, Act::Finish { vault: v }, Act::Fetch { vault: v }] {
        assert!(block_on(thief.prepare_vault(&a)).is_err(), "{a:?}");
    }
    // He can refuse each fetch. The one he misses brings the coins.
    vault_act(&mut cold, &d, Act::Fetch { vault: v });
    let left = seen(&mut cold, v).leaving.unwrap().left_ms;
    assert!(left > 29 * DAY && left <= 30 * DAY);
    sync(&mut thief);
    vault_act(&mut thief, &d, Act::RefuseFetch { vault: v });
    sync(&mut cold);
    vault_act(&mut cold, &d, Act::Fetch { vault: v });
    wait(&d, 30 * DAY);
    sync(&mut cold);
    let before = truth(&d, &c);
    vault_act(&mut cold, &d, Act::Finish { vault: v });
    assert_eq!((truth(&d, &t), truth(&d, &c) > before + 49 * B), (0, true));

    // Recovery key stolen, both at hand: a no, then both to a new address.
    let ((mut me, _), (mut cold, _), v) = two(&d);
    let (mut thief, (_, new)) = (stolen(&d, &cold), wallet(&d));
    vault_act(&mut thief, &d, Act::Fetch { vault: v });
    wait(&d, 6 * DAY);
    assert!(seen(&mut me, v).alarm);
    vault_act(&mut me, &d, Act::RefuseFetch { vault: v });
    sync(&mut thief);
    vault_act(&mut thief, &d, Act::Fetch { vault: v });
    sync(&mut me);
    both_sign(&mut me, &mut cold, &d, v, &new);
    let x = seen(&mut thief, v);
    assert_eq!((x.stage, x.alarm, x.can), (Stage::Both, false, vec![Move::Agree]), "he can do nothing more");
    wait(&d, DAY);
    sync(&mut me);
    vault_act(&mut me, &d, Act::Finish { vault: v });
    assert_eq!(truth(&d, &new), 50 * B);

    // Recovery key stolen, only the owner key left: each fetch refused.
    let ((mut me, a), (cold, _), v) = two(&d);
    let mut thief = stolen(&d, &cold);
    drop(cold);
    for days in [7, 30] {
        sync(&mut thief);
        vault_act(&mut thief, &d, Act::Fetch { vault: v });
        wait(&d, (days - 1) * DAY);
        assert!(seen(&mut me, v).alarm);
        assert!(block_on(thief.prepare_vault(&Act::Finish { vault: v })).is_err());
        vault_act(&mut me, &d, Act::RefuseFetch { vault: v });
    }
    assert!(block_on(me.prepare_vault(&Act::Ask { vault: v, amount: B, to: None })).is_err(), "and the owner cannot get at them either");
    assert_eq!(seen(&mut me, v).amount, 50 * B);

    // Owner key lost, no thief.
    let ((_, _), (mut cold, c), v) = two(&d);
    vault_act(&mut cold, &d, Act::Fetch { vault: v });
    wait(&d, 7 * DAY);
    sync(&mut cold);
    let before = truth(&d, &c);
    vault_act(&mut cold, &d, Act::Finish { vault: v });
    assert!(truth(&d, &c) > before + 49 * B);

    // Recovery key lost, no thief.
    let _ = a;
    let ((mut me, a), (_, _), v) = two(&d);
    vault_act(&mut me, &d, Act::Ask { vault: v, amount: 50 * B, to: None });
    wait(&d, DAY);
    sync(&mut me);
    let before = truth(&d, &a);
    vault_act(&mut me, &d, Act::Finish { vault: v });
    assert!(truth(&d, &a) > before + 49 * B);
    d.0.borrow().ledger.audit().unwrap();
}

/// The 24 words of a stolen key take its rights in the vault back, if the
/// thief lets seven days pass.
#[test]
fn the_words_of_a_stolen_key_against_the_vault() {
    let d = Dev::new(1);
    let ((mut me, _), (cold, _), v) = two(&d);
    let ((mut new, n), (_, safe)) = (wallet(&d), wallet(&d));
    act(&mut new, &d, Action::Faucet { amount: 100 * B });
    let mut thief = stolen(&d, &cold);
    vault_act(&mut thief, &d, Act::Fetch { vault: v });
    vault_act(&mut me, &d, Act::RefuseFetch { vault: v });
    recover(&mut new, &d, words(&cold));
    // The thief sees it and can stop it, as often as he looks.
    assert!(sync(&mut thief).taken_over.is_some());
    act(&mut thief, &d, Action::CancelRecovery {});
    recover(&mut new, &d, words(&cold));
    assert_eq!(new.vaults().unwrap().len(), 0, "not before its time");
    wait(&d, 7 * DAY);
    let x = seen(&mut new, v);
    assert_eq!((x.is_owner, x.is_recovery, x.inherited.is_some(), x.stage), (false, true, true, Stage::Dispute));
    sync(&mut thief);
    assert_eq!(thief.vaults().unwrap(), []);
    assert!(block_on(thief.prepare(call(v, "fetch", vec![]))).is_err());
    // The contract still knows the old name; the new wallet signs for it.
    sync(&mut me);
    both_sign(&mut me, &mut new, &d, v, &safe);
    // Taken over on both sides: one wallet has both keys and needs nobody.
    recover(&mut new, &d, words(&me));
    wait(&d, 7 * DAY);
    let x = seen(&mut new, v);
    assert!(x.is_owner && x.is_recovery && x.can.contains(&Move::Rescue));
    let p = block_on(new.prepare_vault(&Act::Agree { vault: v, to: n.clone() })).unwrap();
    assert_eq!(p.call.unwrap().with, Vec::<String>::new());
    vault_act(&mut new, &d, Act::Agree { vault: v, to: n.clone() });
    wait(&d, DAY);
    sync(&mut new);
    vault_act(&mut new, &d, Act::Finish { vault: v });
    assert_eq!(truth(&d, &safe), 0);
    assert!(truth(&d, &n) > 149 * B);
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn one_transaction_two_devices() {
    let d = Dev::new(1);
    let ((mut me, a), (mut cold, c), v) = two(&d);
    let (mut other, o) = wallet(&d);
    act(&mut other, &d, Action::Faucet { amount: B });
    for w in [&mut me, &mut cold] { sync(w); }
    let p = block_on(me.prepare_vault(&Act::Agree { vault: v, to: o.clone() })).unwrap();
    let q = p.call.clone().unwrap();
    assert_eq!((q.with, q.signs_inside, p.total), (vec![c.clone()], true, p.fee));
    let x = block_on(me.confirm(&p.draft)).unwrap();
    let j = x.joint.clone().unwrap();
    assert_eq!((x.sends, j.waits, j.payer.as_str(), Some(j.until_ms)), (0, true, a.as_str(), q.until_ms));
    assert!(x.valid_until_ms > 0, "the signature ends in any case");
    // Its note is kept for it, and nothing is ever sent by itself.
    assert_eq!(me.balance().unwrap().pending, x.input_total);
    assert_eq!(sync(&mut me).resent, 0);
    assert!(d.0.borrow().pool.is_empty());
    me.lock();
    block_on(me.open(PW)).unwrap();

    // What the other device sees comes from the bytes and the chain.
    let t = me.joint_text(x.id).unwrap();
    let y = block_on(cold.joint_view(&t)).unwrap();
    assert_eq!((y.contract, y.call.as_str(), y.values.len(), y.values[0].name.as_str(), y.values[0].value.clone()), (Some(v), "agree", 1, "to", Some(at(&o))));
    assert_eq!((y.vault.as_ref().unwrap().amount, y.payer.as_str(), y.fee, y.gets.len(), y.complete, y.expired, y.refused_now), (50 * B, a.as_str(), 0, 0, false, false, None));
    assert_eq!(y.signers.iter().map(|s| (s.address.as_str(), s.signed, s.mine)).collect::<Vec<_>>(), [(a.as_str(), true, false), (c.as_str(), false, true)]);
    assert!(block_on(cold.joint_send(&t)).is_err() && block_on(me.joint_send(&t)).is_err(), "one is missing");
    assert!(block_on(other.joint_sign(&t)).is_err(), "a stranger");

    // Over QR codes, back as text: here the first device sends.
    let parts = joint::to_parts(&t).unwrap();
    assert!(parts.len() > 3 && parts.iter().all(|p| bhram_wallet::request::qr(p).is_ok()), "{}", parts.len());
    let got = joint::from_parts(&parts.iter().rev().cloned().collect::<Vec<_>>()).unwrap().text.unwrap();
    assert_eq!(got, t);
    let full = block_on(cold.joint_sign(&got)).unwrap();
    assert_eq!(block_on(cold.joint_sign(&full)).unwrap(), full, "twice changes nothing");
    let broken: String = full.to_lowercase().chars().enumerate().flat_map(|(i, c)| if i % 70 == 69 { vec!['\r', '\n', c] } else { vec![c] }).collect();
    assert!(block_on(me.joint_view(&broken)).unwrap().complete);
    let z = block_on(me.joint_send(&broken)).unwrap();
    assert_eq!((z.id, z.node_said.clone(), z.joint.unwrap().waits, z.sends), (x.id, None, false, 1));
    assert_eq!(block_on(cold.joint_send(&full)).unwrap().id, x.id, "and the second too, to the same end");
    d.mine();
    for w in [&mut me, &mut cold] {
        sync(w);
        assert!(matches!(w.payment(x.id).unwrap().status, Status::Final { .. }));
    }
    assert_eq!((truth(&d, &c), cold.balance().unwrap().pending), (100 * B, 0), "the second device paid nothing");
    assert!(seen(&mut me, v).leaving.unwrap().asked_here && seen(&mut cold, v).leaving.unwrap().asked_here);
}

#[test]
fn a_joint_transaction_is_bound_and_ends() {
    let d = Dev::new(1);
    let ((mut me, a), (mut cold, c), v) = two(&d);
    let (_, o) = wallet(&d);
    let waiting = |me: &mut W| { let p = block_on(me.prepare_vault(&Act::Agree { vault: v, to: o.clone() })).unwrap(); block_on(me.confirm(&p.draft)).unwrap() };
    let x = waiting(&mut me);
    let t = me.joint_text(x.id).unwrap();

    // Any changed letter is noticed: nothing outside the signature counts.
    let from = "BHRAM-JOINT:".len();
    for i in (from..t.len()).step_by(t.len() / 60) {
        let c = if &t[i..=i] == "A" { "B" } else { "A" };
        assert!(block_on(cold.joint_sign(&format!("{}{c}{}", &t[..i], &t[i + 1..]))).is_err(), "letter {i}");
    }
    // Another network, with the very same keys.
    let far = Dev::new(2);
    let g = far.genesis_hash();
    let mut twin = Wallet::new(Mem::default(), HttpChain::new(far.clone(), g), Bhram::new(g), far.clone());
    block_on(twin.restore(PW, words(&cold))).unwrap();
    open_pocket(&mut twin);
    assert!(matches!(block_on(twin.joint_view(&t)), Err(WalletError::WrongNetwork(_))));

    // A first signer who wants the other's money, asks for more than one
    // thing, or whose own signature is missing.
    let tx = joint::from_text(&t).unwrap();
    let k = bhram_wallet::bhram::keys(&words(&me), KeyRole::Wallet).unwrap();
    let forged = |f: &dyn Fn(&mut Tx, &mut bhram_programs::Run)| {
        let mut n = tx.clone();
        let Payload::Module { kind, body } = &tx.payload else { panic!() };
        let mut run = bhram_programs::Run::from_bytes(body).unwrap();
        f(&mut n, &mut run);
        n.payload = Payload::Module { kind: *kind, body: run.to_bytes() };
        n.signers.clear();
        n.sign(&k).unwrap();
        joint::to_text(&n)
    };
    assert!(block_on(cold.joint_sign(&forged(&|_, _| ()))).is_ok(), "the way of forging works");
    let theirs = d.0.borrow().ledger.notes_of(&c.parse::<Address>().unwrap().commit())[0].clone();
    let who = c.parse::<Address>().unwrap().commit();
    type Forge<'a> = &'a dyn Fn(&mut Tx, &mut bhram_programs::Run);
    let bad: [Forge<'_>; 4] = [
        &|n, _| n.inputs.push(TxIn { note: theirs.id, unlock: Unlock::Key }),
        &|_, r| r.guarantees.push(bhram_programs::Guarantee { account: who, gives: vec![bhram_programs::Limit { asset: bhram_programs::NATIVE, units: 9 }], gets: vec![] }),
        &|_, r| { let s = r.steps[0].clone(); r.steps.push(s); },
        &|_, r| r.steps = vec![bhram_programs::Step::Send { asset: bhram_programs::NATIVE, units: 1, to: who }],
    ];
    for (i, f) in bad.iter().enumerate() { assert!(block_on(cold.joint_sign(&forged(*f))).is_err(), "forgery {i}"); }
    let mut bare = tx.clone();
    bare.signers.clear();
    assert!(block_on(cold.joint_sign(&joint::to_text(&bare))).is_err());

    // It can be given up like any payment.
    let p = block_on(me.prepare(Action::Cancel { payment: x.id })).unwrap();
    block_on(me.confirm(&p.draft)).unwrap();
    d.mine();
    sync(&mut me);
    assert!(matches!(me.payment(x.id).unwrap().status, Status::Refused { by: Some(_) }));
    let full = block_on(cold.joint_sign(&t)).unwrap();
    assert!(block_on(cold.joint_view(&full)).unwrap().refused_now.is_some());

    // After 23 hours it is over, for the wallets and for the network.
    let x = waiting(&mut me);
    let t = me.joint_text(x.id).unwrap();
    let full = block_on(cold.joint_sign(&t)).unwrap();
    wait(&d, bhram_wallet::programs::JOINT_LIFE_MS - 60_000);
    sync(&mut me);
    assert_eq!(me.payment(x.id).unwrap().status, Status::Pending);
    d.mine_after(120_000);
    assert!(block_on(cold.joint_sign(&t)).is_err() && block_on(cold.joint_send(&full)).is_err());
    let r = d.0.borrow().ledger.check_tx(&joint::from_text(&full).unwrap());
    assert!(r.is_err(), "{r:?}");
    sync(&mut me);
    assert_eq!((me.payment(x.id).unwrap().status, me.balance().unwrap().pending), (Status::Refused { by: None }, 0));
    assert_eq!(me.balance().unwrap().available, truth(&d, &a));
    assert_eq!(seen(&mut cold, v).stage, Stage::Quiet);
}

// ---- after a restore ----

/// The old device signed a payment that no block has yet, and is lost.
#[test]
fn a_restored_wallet_waits_before_it_pays_again() {
    let d = Dev::new(1);
    let ((mut old, a), (_, shop)) = (wallet(&d), wallet(&d));
    assert_eq!(old.info().unwrap().restore_wait, None, "a new wallet waits for nothing");
    act(&mut old, &d, Action::Faucet { amount: 100 * B });
    act(&mut old, &d, Action::PrivateIn { amount: 30 * B });
    act(&mut old, &d, send(&shop, 7 * B));
    let private = private_address(&old);
    act(&mut old, &d, Action::PrivateSend { to: private.clone(), amount: 3 * B, note: None });
    act(&mut old, &d, Action::PrivateOut { amount: 5 * B, to: Some(shop.clone()) });
    let p = block_on(old.prepare(send(&shop, 20 * B))).unwrap();
    d.0.borrow_mut().refuse = true;
    let lost = block_on(old.confirm(&p.draft)).unwrap();
    d.0.borrow_mut().refuse = false;

    let g = d.genesis_hash();
    let mut new = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    let w = block_on(new.restore(PW, words(&old))).unwrap().restore_wait.unwrap();
    open_pocket(&mut new);
    assert_eq!((w.until_ms, w.left_ms), (None, None));
    assert_eq!(sync(&mut new).private_error, None);
    let w = new.info().unwrap().restore_wait.unwrap();
    assert!(w.left_ms.unwrap() <= DAY && w.left_ms.unwrap() > DAY - 60_000 && w.why.contains("in 24 hours"), "{w:?}");
    let refused = |w: &mut W, a: Action| matches!(block_on(w.prepare(a)), Err(WalletError::RestoredWait(_)));
    let waits = [send(&shop, 20 * B), Action::PrivateSend { to: private.clone(), amount: B, note: None }, Action::PrivateOut { amount: B, to: Some(shop.clone()) }];
    for a in &waits { assert!(refused(&mut new, a.clone()), "{a:?}"); }
    // Money of its own may move.
    assert!(block_on(new.prepare(send(&a, B))).is_ok());
    // Closing, opening and reading everything again change nothing.
    let until = w.until_ms;
    new.lock();
    block_on(new.open(PW)).unwrap();
    block_on(new.resync()).unwrap();
    assert_eq!(new.info().unwrap().restore_wait.unwrap().until_ms, until);

    // Half an hour later the forgotten payment goes through after all.
    wait(&d, HOUR / 2);
    let raw = bhram_core::hash::from_hex(&lost.raw, 1 << 20).unwrap();
    d.0.borrow_mut().pool.push(Tx::from_bytes(&raw).unwrap());
    d.mine();
    sync(&mut new);
    assert!(refused(&mut new, waits[0].clone()));
    wait(&d, DAY);
    assert!(refused(&mut new, waits[0].clone()), "time alone is not enough, it has to look");
    sync(&mut new);
    assert_eq!(new.info().unwrap().restore_wait, None);
    // Now it can pay, and is asked about the ones that look the same.
    let p = block_on(new.prepare(send(&shop, 20 * B))).unwrap();
    assert_eq!(p.paid_before.iter().map(|p| (p.id, p.private)).collect::<Vec<_>>(), [(lost.id, false)]);
    let p = block_on(new.prepare(Action::PrivateOut { amount: 5 * B, to: Some(shop.clone()) })).unwrap();
    assert_eq!((p.paid_before.len(), p.paid_before[0].private), (1, true));
    assert_eq!(block_on(new.prepare(send(&shop, 21 * B))).unwrap().paid_before, []);
    act(&mut new, &d, Action::PrivateSend { to: private, amount: B, note: None });
    act(&mut new, &d, send(&shop, B));
    assert_eq!(truth(&d, &shop), (7 + 5 + 20 + 1) * B);
    d.0.borrow().ledger.audit().unwrap();
}

/// Saying no to a thief must not wait, and needs a few coins.
#[test]
fn a_restored_or_empty_recovery_wallet() {
    let d = Dev::new(1);
    let ((mut me, _), (cold, c)) = (wallet(&d), wallet(&d));
    act(&mut me, &d, Action::Faucet { amount: 100 * B });
    assert!(block_on(me.vault_recovery_poor(&c)).unwrap());
    vault_act(&mut me, &d, Act::Start { amount: 50 * B, recovery: c.clone() });
    let v = me.vaults().unwrap()[0].clone();
    assert!(v.recovery_empty && v.can.contains(&Move::Feed));
    let mut late = stolen(&d, &cold);
    let x = seen(&mut late, v.vault);
    assert!(x.recovery_empty && !x.can.contains(&Move::Feed));
    vault_act(&mut me, &d, Act::Ask { vault: v.vault, amount: 50 * B, to: None });
    sync(&mut late);
    assert!(block_on(late.prepare_vault(&Act::Refuse { vault: v.vault })).is_err(), "nothing to pay the fee with");
    vault_act(&mut me, &d, Act::Feed { vault: v.vault });
    assert!(!seen(&mut me, v.vault).recovery_empty && !block_on(me.vault_recovery_poor(&c)).unwrap());
    // Restored a moment ago, and in time.
    assert!(late.restore_wait().unwrap().is_some());
    vault_act(&mut late, &d, Act::Refuse { vault: v.vault });
    vault_act(&mut late, &d, Act::Fetch { vault: v.vault });
    assert_eq!(seen(&mut me, v.vault).stage, Stage::Recovery);
    assert!(matches!(block_on(late.prepare(send(&v.owner, 1_000))), Err(WalletError::RestoredWait(_))));
}

// ---- the vault every wallet starts with ----

/// A wallet with 100 from the faucet and nearly all of it in its vault.
fn with_safe(d: &Dev, limit: u64, recovery: &str, heir: Option<String>) -> (W, String, Id) {
    let (mut me, a) = wallet(d);
    act(&mut me, d, Action::Faucet { amount: 100 * B });
    let amount = me.first_amount().unwrap();
    assert!(amount > 95 * B);
    vault_act(&mut me, d, Act::StartPocket { amount, recovery: recovery.into(), limit, heir });
    let v = me.vaults().unwrap();
    assert_eq!((v.len(), v[0].amount, v[0].is_owner), (1, amount, true));
    (me, a, v[0].vault)
}
/// Does the chores and names the calls it made.
fn chores(w: &mut W, d: &Dev) -> Vec<String> {
    sync(w);
    let done = block_on(w.chores()).unwrap();
    d.mine();
    sync(w);
    done.iter().map(|p| {
        assert!(matches!(w.payment(p.id).unwrap().status, Status::Final { .. }), "{:?}", p.action);
        match &p.action { Action::ProgramCall { call, .. } => call.clone(), Action::Send { .. } => "feed".into(), a => format!("{a:?}") }
    }).collect()
}

#[test]
fn the_network_holds_the_limit_and_payments_find_their_way() {
    let d = Dev::new(1);
    let ((_, cold), (mut shop, s)) = (wallet(&d), wallet(&d));
    let (mut me, a, v) = with_safe(&d, 20 * B, &cold, None);
    assert_eq!(chores(&mut me, &d), ["feed"], "the recovery wallet gets its fees once");
    assert!(chores(&mut me, &d).is_empty());
    let k = me.pocket().unwrap();
    assert_eq!((k.contract, k.rules.limit, k.left), (Some(v), 20 * B, 20 * B));
    assert!(k.reach < 23 * B, "one pocket and the fees, not two: {}", k.reach);

    // An ordinary payment goes out of the vault by itself.
    let p = block_on(me.prepare(send(&s, 15 * B))).unwrap();
    let by = p.asked.unwrap();
    assert_eq!((by.to.as_str(), by.amount, by.from_safe, by.waits), (s.as_str(), 15 * B, true, false));
    act(&mut me, &d, send(&s, 15 * B));
    assert_eq!((truth(&d, &s), me.pocket().unwrap().left), (15 * B, 5 * B));

    // Somebody with the words and an app without rules: the network says no.
    let mut thief = stolen(&d, &me);
    wait(&d, 25 * HOUR);
    sync(&mut thief);
    let spend = |n: &str| call(v, "spend", vec![format!("{n} BHRAM"), at(&s), door(None)]);
    assert!(block_on(thief.prepare(spend("20.000001"))).is_err());
    act(&mut thief, &d, spend("20.0"));
    assert!(block_on(thief.prepare(spend("0.000001"))).is_err());
    act(&mut thief, &d, call(v, "set_limit", vec!["90.0 BHRAM".into()]));
    assert!(block_on(thief.prepare(spend("1.0"))).is_err(), "a higher limit waits");
    act(&mut thief, &d, call(v, "ask", vec!["40.0 BHRAM".into(), at(&s), door(None)]));
    let x = seen(&mut me, v);
    assert!(x.alarm && !x.leaving.as_ref().unwrap().asked_here && x.pocket.unwrap().raise.is_some());
    vault_act(&mut me, &d, Act::TakeBack { vault: v });
    vault_act(&mut me, &d, Act::SetLimit { vault: v, limit: 20 * B });
    assert_eq!(truth(&d, &s), 35 * B);
    wait(&d, 25 * HOUR);

    // More than the pocket: it leaves after a day, by itself.
    sync(&mut me);
    let p = block_on(me.prepare(send(&s, 30 * B))).unwrap();
    assert!(p.asked.as_ref().unwrap().waits);
    act(&mut me, &d, send(&s, 30 * B));
    assert_eq!(truth(&d, &s), 35 * B);
    assert!(!chores(&mut me, &d).contains(&"finish".to_string()));
    wait(&d, 24 * HOUR);
    assert!(chores(&mut me, &d).contains(&"finish".to_string()));
    assert_eq!(truth(&d, &s), 65 * B);

    // Coins that come in the ordinary way go into the vault; to the vault's
    // address they never lie outside.
    let before = seen(&mut me, v).amount;
    sync(&mut shop);
    act(&mut shop, &d, send(&a, 10 * B));
    assert_eq!(chores(&mut me, &d), ["deposit"]);
    let inside = seen(&mut me, v).amount;
    assert!(inside > before + 9 * B);
    let to = me.pocket().unwrap().address.unwrap();
    assert!(to.starts_with("bhrv1"));
    let outside = truth(&d, &a);
    let id = act(&mut shop, &d, Action::Send { to: to.clone(), amount: 5 * B, note: Some("tea".into()) });
    let x = shop.payment(id).unwrap().asked.unwrap();
    assert_eq!((x.note.as_deref(), x.from_safe), (Some("tea"), false));
    assert_eq!((seen(&mut me, v).amount, truth(&d, &a)), (inside + 5 * B, outside));
    // From vault to vault, as the address says, with the note kept here.
    let (mut other, o, u) = with_safe(&d, 20 * B, &cold, None);
    let noted = |n: u64, t: &str| Action::Send { to: to.clone(), amount: n, note: Some(t.into()) };
    let id = act(&mut other, &d, noted(7 * B, "rent"));
    let x = other.payment(id).unwrap();
    assert!(matches!(&x.action, Action::ProgramCall { call, values, .. } if call == "spend" && values[1..] == [at(&a), door(Some(v))]));
    let x = x.asked.unwrap();
    assert_eq!((x.to.as_str(), x.note.as_deref(), x.waits), (to.as_str(), Some("rent"), false));
    assert_eq!((seen(&mut me, v).amount, truth(&d, &a)), (inside + 12 * B, outside));
    assert_eq!(other.pocket().unwrap().left, 13 * B, "it counts as any payment");
    // More than the pocket: a day later, straight into the vault.
    let id = act(&mut other, &d, noted(30 * B, "car"));
    let x = other.payment(id).unwrap().asked.unwrap();
    assert_eq!((x.waits, x.note.as_deref()), (true, Some("car")));
    let l = seen(&mut other, u).leaving.unwrap();
    assert_eq!((l.to.as_str(), l.into.as_deref(), l.to_me, l.shut), (a.as_str(), Some(to.as_str()), false, false));
    wait(&d, 24 * HOUR);
    sync(&mut other);
    let done = block_on(other.chores()).unwrap();
    assert!(matches!(&done[0].action, Action::ProgramCall { call, .. } if call == "finish"));
    assert_eq!(done[0].asked.as_ref().unwrap().note.as_deref(), Some("car"));
    d.mine();
    assert_eq!((seen(&mut me, v).amount, truth(&d, &a)), (inside + 42 * B, outside));
    assert!(truth(&d, &o) < 3 * B && seen(&mut other, u).stage == Stage::Quiet);
    // Somebody else finishes it: it goes the same way.
    act(&mut other, &d, noted(21 * B, "sofa"));
    wait(&d, 24 * HOUR);
    sync(&mut shop);
    act(&mut shop, &d, call(u, "finish", vec![]));
    assert_eq!((seen(&mut me, v).amount, truth(&d, &a)), (inside + 63 * B, outside));
    // The person beside a vault has to be its owner.
    sync(&mut other);
    assert!(block_on(other.prepare(call(u, "spend", vec!["1.0 BHRAM".into(), at(&s), door(Some(v))]))).is_err());
    // A vault that is closed takes nothing. What was asked for goes to its
    // owner's address then.
    act(&mut other, &d, noted(22 * B, "boat"));
    vault_act(&mut me, &d, Act::Rescue { vault: v });
    let had = truth(&d, &a);
    sync(&mut shop);
    assert!(block_on(shop.prepare(send(&to, B))).is_err());
    wait(&d, 24 * HOUR);
    // The wallet says so and leaves it to its owner.
    assert!(!chores(&mut other, &d).contains(&"finish".to_string()));
    let l = seen(&mut other, u).leaving.unwrap();
    assert!(l.shut && l.left_ms == 0 && l.asked_here);
    vault_act(&mut other, &d, Act::Finish { vault: u });
    assert_eq!((truth(&d, &a), seen(&mut other, u).stage), (had + 22 * B, Stage::Quiet));
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn an_heir_gets_the_safe_after_a_year_of_silence() {
    let d = Dev::new(1);
    let ((_, cold), (mut child, c)) = (wallet(&d), wallet(&d));
    act(&mut child, &d, Action::Faucet { amount: B });
    let (mut me, _, v) = with_safe(&d, 20 * B, &cold, Some(c.clone()));
    chores(&mut me, &d);
    let safe = me.pocket().unwrap().address.unwrap();
    block_on(child.follow_safe(&safe)).unwrap();
    let x = seen(&mut child, v);
    assert_eq!((x.is_heir, x.is_owner, x.is_recovery, x.alarm), (true, false, false, false));
    assert!(!x.can.contains(&Move::Inherit) && block_on(child.prepare_vault(&Act::Inherit { vault: v })).is_err());

    vault_act(&mut me, &d, Act::SetLimit { vault: v, limit: 40 * B });
    let k = me.pocket().unwrap();
    assert_eq!((k.rules.limit, k.next.map(|n| n.0.limit)), (20 * B, Some(40 * B)));
    wait(&d, 181 * DAY);
    assert_eq!(chores(&mut me, &d), ["alive"]);
    assert_eq!(me.pocket().unwrap().rules.limit, 40 * B);
    wait(&d, 200 * DAY);
    sync(&mut child);
    assert!(block_on(child.prepare_vault(&Act::Inherit { vault: v })).is_err(), "the sign of life counts");
    wait(&d, 166 * DAY);
    vault_act(&mut child, &d, Act::Inherit { vault: v });
    assert!(seen(&mut me, v).alarm);
    sync(&mut child);
    assert!(block_on(child.prepare_vault(&Act::FinishInherit { vault: v })).is_err());
    wait(&d, 30 * DAY);
    vault_act(&mut child, &d, Act::FinishInherit { vault: v });
    assert!(truth(&d, &c) > 90 * B);
    assert_eq!(seen(&mut me, v).stage, Stage::Closed);
}

#[test]
fn the_second_words_on_paper_bring_the_safe_back() {
    let d = Dev::new(1);
    let (mut first, _) = wallet(&d);
    let paper = first.second_words().unwrap();
    let w: Vec<&str> = paper.split(' ').collect();
    assert_eq!(w.len(), 24);
    assert_ne!(paper.as_str(), first_words(&first), "not the words of this device");
    assert!(first.second_words_written(&[(1, w[0]), (2, w[1])]).is_err());
    assert!(first.second_words_written(&[(1, w[0]), (2, w[1]), (3, "wrong")]).is_err());
    let recovery = first.second_words_written(&[(1, w[0]), (9, w[8]), (24, w[23])]).unwrap();
    assert!(first.second_words_written(&[(1, w[0]), (9, w[8]), (24, w[23])]).is_err(), "forgotten");

    let (mut me, _, v) = with_safe(&d, 20 * B, &recovery, None);
    chores(&mut me, &d);
    drop(me);
    // The device is gone. Only the paper is left.
    let g = d.genesis_hash();
    let mut old = Wallet::new(Mem::default(), HttpChain::new(d.clone(), g), Bhram::new(g), d.clone());
    block_on(old.restore(PW, Secret::from_words(&paper).unwrap())).unwrap();
    assert_eq!(old.info().unwrap().address, recovery);
    assert!(seen(&mut old, v).is_recovery);
    vault_act(&mut old, &d, Act::Fetch { vault: v });
    wait(&d, 7 * DAY);
    vault_act(&mut old, &d, Act::Finish { vault: v });
    assert!(truth(&d, &recovery) > 95 * B);
}
fn first_words(w: &W) -> String { words(w).words().unwrap().to_string() }

// ---- money locked for a shop ----

use bhram_wallet::armed::{self, Move as Do};
#[track_caller]
fn lock_act(w: &mut W, d: &Dev, a: armed::Act) -> bhram_wallet::Preview {
    sync(w);
    let p = block_on(w.prepare_armed(&a)).unwrap_or_else(|e| panic!("{a:?}: {e}"));
    let x = block_on(w.confirm(&p.draft)).unwrap();
    assert_eq!(x.node_said, None, "{a:?}");
    d.mine();
    sync(w);
    assert!(matches!(w.payment(x.id).unwrap().status, Status::Final { .. }), "{a:?}");
    p
}
/// Customer and shop, and 50 locked for two hours.
fn at_the_shop(d: &Dev) -> ((W, String), (W, String), Id) {
    let ((mut me, a), (mut shop, s)) = (wallet(d), wallet(d));
    for w in [&mut me, &mut shop] { act(w, d, Action::Faucet { amount: 100 * B }); }
    let p = lock_act(&mut me, d, armed::Act::Arm { shop: s.clone(), amount: 50 * B, lasts_ms: 2 * HOUR });
    for w in [bhram_wallet::says::ARMED_OPEN, bhram_wallet::says::ARMED_STUCK] { assert!(p.says.warnings.iter().any(|x| x == w), "{w}"); }
    sync(&mut shop);
    let (mine, theirs) = (me.armed().unwrap(), shop.armed().unwrap());
    assert_eq!((mine.len(), mine[0].is_shop, mine[0].pot, &mine[0].can), (1, false, 50 * B, &vec![Do::Pay]));
    assert_eq!((theirs.len(), theirs[0].is_shop, theirs[0].id, &theirs[0].can), (1, true, mine[0].id, &vec![Do::Take, Do::Release]));
    ((me, a), (shop, s), mine[0].id)
}

#[test]
fn locked_money_pays_a_shop_that_has_no_network() {
    let d = Dev::new(1);
    let ((mut me, a), (mut shop, s), c) = at_the_shop(&d);
    let (had, got) = (truth(&d, &a), truth(&d, &s));
    // Nobody has a network at the till.
    d.0.borrow_mut().down = true;
    assert!(block_on(me.armed_promise(c, 51 * B)).is_err(), "more than is locked");
    assert!(block_on(me.armed_promise(c, 1)).is_err(), "finer than a step");
    let m = block_on(me.armed_promise(c, 12_340_000)).unwrap();
    assert!(block_on(me.armed_promise(c, 12_350_000)).is_err(), "one price only");
    assert_eq!(me.armed_show(c).unwrap(), m);
    assert!(block_on(shop.armed_check(c, 12_350_000, &m)).unwrap_err().to_string().contains("NOT PAID"));
    assert!(block_on(shop.armed_check(c, 12_340_000, &m[..m.len() - 8])).is_err());
    let good = block_on(shop.armed_check(c, 12_340_000, &m.to_lowercase())).unwrap();
    assert!(good.plain().contains("12.34"));
    assert_eq!((shop.armed().unwrap()[0].stage, &shop.armed().unwrap()[0].can), (armed::Stage::Promised, &vec![]));
    d.0.borrow_mut().down = false;
    sync(&mut shop);
    assert_eq!(block_on(shop.armed_collect()).unwrap(), 1);
    assert_eq!(block_on(shop.armed_collect()).unwrap(), 0, "once");
    d.mine();
    for w in [&mut me, &mut shop] { sync(w); assert!(w.armed().unwrap().is_empty()); }
    assert_eq!(truth(&d, &a), had + 50 * B - 12_340_000);
    let gain = truth(&d, &s) - got;
    assert!(gain > 12_300_000 && gain < 12_340_000, "{gain}");
    d.0.borrow().ledger.audit().unwrap();
}

#[test]
fn locked_money_comes_back_and_a_restored_wallet_signs_no_price() {
    let d = Dev::new(1);
    let ((mut me, a), (mut shop, _), c) = at_the_shop(&d);
    let mut again = stolen(&d, &me);
    let v = again.armed().unwrap();
    assert!(v[0].forgotten && v[0].can.is_empty(), "{v:?}");
    assert!(block_on(again.armed_promise(c, B)).is_err());
    assert!(block_on(me.prepare_armed(&armed::Act::Back { contract: c })).is_err(), "not before the end");
    // In the last hour the shop takes nothing any more.
    d.mine_after(HOUR + 60_000);
    sync(&mut shop);
    assert_eq!(shop.armed().unwrap()[0].can, [Do::Release]);
    let had = truth(&d, &a);
    d.mine_after(HOUR);
    sync(&mut again);
    assert_eq!(again.armed().unwrap()[0].can, [Do::Back]);
    lock_act(&mut again, &d, armed::Act::Back { contract: c });
    assert!(truth(&d, &a) > had + 49 * B);
    sync(&mut me);
    assert!(me.armed().unwrap().is_empty());
}

#[test]
fn money_for_a_shop_is_pocket_and_a_stranger_waits() {
    let d = Dev::new(1);
    let ((mut me, _), (mut shop, _), c) = at_the_shop(&d);
    lock_act(&mut shop, &d, armed::Act::Release { contract: c });
    sync(&mut me);
    let (_, other) = wallet(&d);
    block_on(me.set_pocket(bhram_wallet::policy::Values { limit: 60 * B, large: 10 * B, stranger_wait_ms: 30 * 60_000 })).unwrap();
    let arm = armed::Act::Arm { shop: other, amount: 20 * B, lasts_ms: 2 * HOUR };
    let p = block_on(me.prepare_armed(&arm)).unwrap();
    assert!(matches!(block_on(me.confirm(&p.draft)), Err(WalletError::Waits { .. })));
    let w = block_on(me.wait_start(&p.draft)).unwrap();
    d.mine_after(31 * 60_000);
    sync(&mut me);
    // Fresh secrets and a fresh end, and the wait still counts.
    let p = block_on(me.wait_send(w.id)).unwrap();
    block_on(me.confirm(&p.draft)).unwrap();
    d.mine();
    sync(&mut me);
    let v = me.armed().unwrap();
    assert_eq!(v.len(), 1);
    assert!(v[0].end_ms > d.0.borrow().now + HOUR);
    assert!(me.pocket().unwrap().offline >= 20 * B);
}
