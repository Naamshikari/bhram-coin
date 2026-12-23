//! TEST ONLY. A single validator with a published key, holding everything in
//! memory. Its rules are the real ones: bhram-ledger, the private pool and
//! offline cash check every payment. It speaks the node's own HTTP format.
//! Prints the genesis hash and the port, then answers until it is stopped.
//!
//! `POST /test/drop {"count":n}` makes it swallow the next n answers.
//! `BHRAM_DEVNET_DAYS_AGO=n` lets its clock start n days in the past;
//! `POST /test/minutes {"count":n}` lets n minutes pass, for private money
//! that just came in; `POST /test/today {}` jumps to the present. So a test can have an offline
//! account that is older than seven days.
use bhram_core::keys::KeyRole;
use bhram_core::*;
use bhram_ledger::{Genesis, GenesisValidator, Ledger, Parent, Receipt, ValidatorSet};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const EPOCH_MS: u64 = 3_600_000;
struct Net {
    key: KeyPair, leads: ChainSecret, genesis: Genesis, ledger: Ledger, blocks: Vec<(Block, Commit)>,
    sets: Vec<ValidatorSet>, receipts: Vec<Receipt>, pool: Vec<Tx>, drop: u64, posts: Vec<String>,
    /// How far its clock is behind.
    behind: u64,
}
fn hx(b: &impl Encode) -> String { bhram_core::hash::to_hex(&b.to_bytes()) }
fn modules() -> Vec<Arc<dyn bhram_ledger::Module>> {
    vec![Arc::new(bhram_private::module::PrivatePool), Arc::new(bhram_offline::module::Offline::default())]
}

impl Net {
    fn new(behind: u64) -> Self {
        let key = KeyPair::from_seed(&[100; 32], KeyRole::Validator).unwrap();
        let leads = key.leader_chain(1, 1);
        let time_ms = now() - behind - 10_000;
        let genesis = Genesis { modules: modules().iter().map(|m| bhram_ledger::ModuleVersion::of(m.as_ref())).collect(), zone: None, outside: 0, time_ms, epoch_ms: EPOCH_MS,
            validators: vec![GenesisValidator { keys: key.public().clone(), chain: *leads.public(), owner: key.commit() }] };
        let ledger = Ledger::genesis_with(&genesis, modules()).unwrap();
        let sets = vec![(*ledger.validators_at(1).unwrap()).clone()];
        Self { key, leads, genesis, ledger, blocks: vec![], sets, receipts: vec![], pool: vec![], drop: 0, posts: vec![], behind }
    }
    /// `always`: also without payments, so that the chain's clock moves.
    fn mine(&mut self, always: bool) {
        // Blocks keep their distance; a payment waits for the next look.
        let early = now() - self.behind < self.ledger.time_ms() + bhram_ledger::params::MIN_BLOCK_MS;
        if !always && (self.pool.is_empty() || early) { return; }
        let pool = std::mem::take(&mut self.pool);
        let (last, sigs) = self.blocks.last().map(|b| b.1.split()).unzip();
        let reveal = self.leads.reveal(self.ledger.height() + 1).unwrap();
        let Some(b) = self.ledger.build_block(now() - self.behind, self.key.commit(), reveal, None, last, &pool).unwrap().0 else { return };
        let (h, g) = (b.header.height, self.ledger.genesis_hash());
        let vote = Vote::sign(&self.key, &g, VoteKind::Precommit, h, 0, Some(b.hash()), None).unwrap();
        let commit = Commit::from_votes(h, 0, b.hash(), vec![vote]).unwrap();
        self.receipts.push(self.ledger.apply_block(&b, Parent::Signed(sigs.as_ref())).unwrap());
        self.sets.push((*self.ledger.validators_at(h + 1).unwrap()).clone());
        self.blocks.push((b, commit));
    }
    fn post(&mut self, path: &str, body: &str) -> Option<Value> {
        let v: Value = serde_json::from_str(body).ok()?;
        if path == "/test/drop" { self.drop = v["count"].as_u64()?; return Some(json!({})); }
        if path == "/test/today" {
            self.mine(false);
            for behind in [60_000, 0] { self.behind = behind; self.mine(true); }
            return Some(json!({ "height": self.ledger.height() }));
        }
        if path == "/test/minutes" {
            self.mine(false);
            // Empty blocks keep their distance too.
            for _ in 0..2 { self.behind = self.behind.saturating_sub(v["count"].as_u64()? * 30_000); self.mine(true); }
            return Some(json!({ "height": self.ledger.height() }));
        }
        let raw = v["raw"].as_str().filter(|_| path == "/v1/tx")?;
        self.posts.push(raw.into());
        let tx = Tx::from_bytes(&bhram_core::hash::from_hex(raw, 1 << 20).ok()?).ok()?;
        let hash = tx.hash();
        let height = self.blocks.iter().find(|b| b.0.txs.iter().any(|t| t.hash() == hash)).map(|b| b.0.header.height);
        let (state, reason) = if height.is_some() { ("final", None) }
            else if self.pool.iter().any(|t| t.hash() == hash) { ("pending", None) }
            else { match self.ledger.check_tx(&tx) { Ok(()) => { self.pool.push(tx); ("pending", None) } Err(e) => ("refused", Some(e.to_string())) } };
        Some(json!({ "hash": hash.to_string(), "state": state, "reason": reason, "height": height }))
    }
}
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64 }

impl Net {
    fn get(&self, path: &str) -> Option<Value> {
        let l = &self.ledger;
        let (p, q) = path.split_once('?').unwrap_or((path, ""));
        let q: BTreeMap<&str, &str> = q.split('&').filter_map(|x| x.split_once('=')).collect();
        let note = |n: &Note| json!({ "id": n.id.to_string(), "owner": Address(n.owner).to_string(),
            "value": n.value.micro().to_string(), "lock": n.lock.as_ref().map(|l| json!({ "kind": "x", "raw": hx(l) })) });
        let limit: usize = q.get("limit").map_or(50, |l| l.parse().unwrap_or(50));
        Some(match p.split('/').skip(2).collect::<Vec<_>>().as_slice() {
            ["status"] => json!({ "network": NETWORK_ID, "genesis": l.genesis_hash().to_string(), "version": "devnet", "health": "ok",
                "message": "", "height": l.height(), "block_time_ms": l.time_ms(), "epoch": l.epoch(), "peers": 0 }),
            // For tests: what was sent, and what the ledger says an address has.
            ["posts"] => json!(self.posts),
            ["notes", a] => json!(l.notes_of(&a.parse::<Address>().ok()?.commit()).iter().map(|n| n.value.micro()).sum::<u64>().to_string()),
            ["genesis"] => json!({ "raw": hx(&self.genesis) }),
            ["block", h] => { let (b, c) = self.blocks.get(h.parse::<usize>().ok()?.checked_sub(1)?)?; json!({ "raw": hx(b), "commit": hx(c) }) }
            ["block", h, "proof"] => {
                let h: u64 = h.parse().ok()?;
                let e = l.epoch_of(h)?;
                let hashes: Vec<BlockHash> = self.blocks[e.first_height as usize - 1..].iter().take(e.blocks as usize).map(|(b, _)| b.hash()).collect();
                json!({ "height": l.height(), "raw": hx(&l.prove_block(h, &hashes)?) })
            }
            ["validators"] => json!({ "raw": hx(self.sets.get(q.get("height")?.parse::<usize>().ok()? - 1)?) }),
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
                    let (h, i) = x.split_once('-')?;
                    let k = (h.parse::<u64>().ok()?, i.parse::<usize>().ok()?);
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
                let after: usize = q.get("after")?.parse().ok()?;
                let items: Vec<Value> = self.blocks.iter().flat_map(|(b, _)| b.txs.iter().filter_map(|t| {
                    let c = bhram_private::body::Compact::of(&bhram_private::body::parse(t).ok()?.0);
                    Some(json!({ "height": b.header.height, "time_ms": b.header.time_ms, "tx": t.hash().to_string(), "raw": hx(&c) }))
                })).skip(after).take(limit).collect();
                json!({ "items": items })
            }
            ["offline", "address", a] => {
                let me = a.parse::<Address>().ok()?.commit();
                let lots: Vec<String> = (1..200u64).map(|n| bhram_offline::module::lot_id(&me, n))
                    .take_while(|i| l.prove_module(bhram_ledger::ModuleId::Offline, &bhram_offline::module::lot_key(i)).is_some())
                    .map(|i| i.to_string()).collect();
                json!({ "account": a, "devices": [], "lots": lots, "more": false })
            }
            ["offline", "flags"] => {
                let mut f: Vec<(String, String)> = self.blocks.iter().flat_map(|(b, _)| &b.txs).filter_map(|t| match &t.payload {
                    Payload::Module { kind, body } => bhram_offline::module::Call::parse(*kind, body).ok(), _ => None })
                    .flat_map(|c| bhram_offline::module::may_flag(&c))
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
                        "amount": s.amount.to_string(), "ready_ms": s.ready.map(ready) }));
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

fn serve(net: &Mutex<Net>, mut s: TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut r = BufReader::new(s.try_clone()?);
    let (mut line, mut length) = (String::new(), 0usize);
    r.read_line(&mut line)?;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() { break; }
        if let Some((k, v)) = h.split_once(':') { if k.eq_ignore_ascii_case("content-length") { length = v.trim().parse().unwrap_or(0); } }
    }
    let mut body = vec![0; length.min(1 << 21)];
    r.read_exact(&mut body)?;
    let mut w = line.split(' ');
    let (method, path) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    let answer = {
        let mut n = net.lock().unwrap();
        let a = match method { "GET" => n.get(path), "POST" => n.post(path, &String::from_utf8_lossy(&body)), _ => Some(json!({})) };
        // The request counts, the answer is lost.
        if method == "POST" && path == "/v1/tx" && n.drop > 0 { n.drop -= 1; return Ok(()); }
        a
    };
    let (status, text) = match answer { Some(v) => ("200 OK", v.to_string()),
        None => ("404 Not Found", json!({ "error": { "code": "NOT_FOUND", "message": path } }).to_string()) };
    write!(s, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\naccess-control-allow-origin: *\r\naccess-control-allow-headers: content-type\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len())
}

fn main() {
    let days: u64 = std::env::var("BHRAM_DEVNET_DAYS_AGO").ok().map_or(0, |d| d.parse().unwrap());
    let net = Arc::new(Mutex::new(Net::new(days * 86_400_000)));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("{} {}", net.lock().unwrap().ledger.genesis_hash(), l.local_addr().unwrap().port());
    let miner = net.clone();
    std::thread::spawn(move || loop { std::thread::sleep(Duration::from_millis(1500)); miner.lock().unwrap().mine(false); });
    for s in l.incoming().flatten() { let n = net.clone(); std::thread::spawn(move || { let _ = serve(&n, s); }); }
}
