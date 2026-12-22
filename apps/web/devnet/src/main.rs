//! TEST ONLY. A single validator with a published key, holding everything in
//! memory. Its rules are the real ones: bhram-ledger checks every payment.
//! Prints the genesis hash and the port, then answers until it is stopped.
//! `POST /test/drop {"count":n}` makes it swallow the next n answers.
use bhram_core::hash::{from_hex, to_hex};
use bhram_core::*;
use bhram_ledger::{Genesis, GenesisValidator, Ledger, Receipt, ValidatorSet};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const EPOCH_MS: u64 = 3_600_000;
struct Net {
    key: KeyPair, genesis: Genesis, ledger: Ledger, blocks: Vec<(Block, Commit)>,
    sets: Vec<ValidatorSet>, receipts: Vec<Receipt>, pool: Vec<Tx>, drop: u64, posts: Vec<String>,
}
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64 }
fn hx(b: &impl Encode) -> String { to_hex(&b.to_bytes()) }

impl Net {
    fn new() -> Self {
        let key = KeyPair::from_seed(&[100; 32]).unwrap();
        let genesis = Genesis { time_ms: now() - 10_000, epoch_ms: EPOCH_MS,
            validators: vec![GenesisValidator { keys: key.public().clone(), owner: key.commit() }] };
        let ledger = Ledger::genesis(&genesis).unwrap();
        let sets = vec![(*ledger.validators_at(1).unwrap()).clone()];
        Self { key, genesis, ledger, blocks: vec![], sets, receipts: vec![], pool: vec![], drop: 0, posts: vec![] }
    }
    fn mine(&mut self) {
        if self.pool.is_empty() { return; }
        let pool = std::mem::take(&mut self.pool);
        let last = self.blocks.last().map(|b| b.1.clone());
        let Some(b) = self.ledger.build_block(now(), self.key.commit(), last, &pool).unwrap().0 else { return };
        let (h, g) = (b.header.height, self.ledger.genesis_hash());
        let vote = Vote::sign(&self.key, &g, VoteKind::Precommit, h, 0, Some(b.hash()), None).unwrap();
        let commit = Commit::from_votes(h, 0, b.hash(), vec![vote]).unwrap();
        self.receipts.push(self.ledger.apply_block(&b).unwrap());
        self.sets.push((*self.ledger.validators_at(h + 1).unwrap()).clone());
        self.blocks.push((b, commit));
    }
    fn get(&self, path: &str) -> Option<Value> {
        let l = &self.ledger;
        let (p, q) = path.split_once('?').unwrap_or((path, ""));
        let q: BTreeMap<&str, &str> = q.split('&').filter_map(|x| x.split_once('=')).collect();
        let limit: usize = q.get("limit").and_then(|x| x.parse().ok()).unwrap_or(50);
        let me = |a: &str| a.parse::<Address>().ok().map(|a| a.commit());
        Some(match p.split('/').skip(2).collect::<Vec<_>>().as_slice() {
            ["status"] => json!({ "network": NETWORK_ID, "genesis": l.genesis_hash().to_string(), "version": "devnet",
                "health": "ok", "message": "", "height": l.height(), "block_time_ms": l.time_ms(), "epoch": 0, "peers": 0 }),
            ["genesis"] => json!({ "raw": hx(&self.genesis) }),
            ["block", h] => { let (b, c) = self.blocks.get(h.parse::<usize>().ok()?.checked_sub(1)?)?; json!({ "raw": hx(b), "commit": hx(c) }) }
            ["validators"] => json!({ "raw": hx(self.sets.get(q.get("height")?.parse::<usize>().ok()?.checked_sub(1)?)?) }),
            ["address", a, "notes"] => json!({ "address": a, "height": l.height(), "next": null, "notes": l.notes_of(&me(a)?).iter()
                .map(|n| json!({ "id": n.id.to_string(), "owner": Address(n.owner).to_string(), "value": n.value.micro().to_string(), "lock": n.lock.as_ref().map(|k| json!({ "kind": "lock", "raw": hx(k) })) })).collect::<Vec<_>>() }),
            ["address", a, "history"] => {
                let me = me(a)?;
                let mut items = vec![];
                for (r, (b, _)) in self.receipts.iter().zip(&self.blocks) {
                    for (i, t) in r.txs.iter().enumerate() {
                        if b.txs[i].signer_commits().contains(&me) || t.spent.iter().chain(&t.created).any(|n| n.owner == me) {
                            items.push(json!({ "kind": "tx", "id": t.hash.to_string(), "height": r.height }));
                        }
                    }
                }
                items.reverse();
                assert!(items.len() <= limit, "this devnet has no paging");
                json!({ "address": a, "height": l.height(), "items": if q.contains_key("before") { vec![] } else { items }, "next": null })
            }
            ["address", a, "positions"] => {
                let me = me(a)?;
                let p: Vec<Value> = l.stake_info().into_iter().filter(|s| s.owner == me).map(|s| json!({ "id": s.id.to_string(),
                    "kind": if s.ready_epoch.is_some() { "unbonding" } else { "stake" }, "amount": s.amount.to_string(),
                    "ready_ms": s.ready_epoch.map(|e| self.genesis.time_ms + e * EPOCH_MS) })).collect();
                json!({ "positions": p, "faucet_turns": l.faucet_count(&me) })
            }
            ["posts"] => json!(self.posts),
            ["notes", a] => json!(l.notes_of(&me(a)?).iter().map(|n| n.value.micro()).sum::<u64>().to_string()),
            _ => return None,
        })
    }
    fn post(&mut self, path: &str, body: &str) -> Option<Value> {
        let v: Value = serde_json::from_str(body).ok()?;
        if path == "/test/drop" { self.drop = v["count"].as_u64()?; return Some(json!({})); }
        let raw = v["raw"].as_str().filter(|_| path == "/v1/tx")?;
        self.posts.push(raw.into());
        let tx = Tx::from_bytes(&from_hex(raw, 1 << 20).ok()?).ok()?;
        let hash = tx.hash();
        let height = self.blocks.iter().find(|b| b.0.txs.iter().any(|t| t.hash() == hash)).map(|b| b.0.header.height);
        let (state, reason) = if height.is_some() { ("final", None) }
            else if self.pool.iter().any(|t| t.hash() == hash) { ("pending", None) }
            else { match self.ledger.check_tx(&tx) { Ok(()) => { self.pool.push(tx); ("pending", None) } Err(e) => ("refused", Some(e.to_string())) } };
        Some(json!({ "hash": hash.to_string(), "state": state, "reason": reason, "height": height }))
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
    let net = Arc::new(Mutex::new(Net::new()));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("{} {}", net.lock().unwrap().ledger.genesis_hash(), l.local_addr().unwrap().port());
    let miner = net.clone();
    std::thread::spawn(move || loop { std::thread::sleep(Duration::from_millis(1500)); miner.lock().unwrap().mine(); });
    for s in l.incoming().flatten() { let n = net.clone(); std::thread::spawn(move || { let _ = serve(&n, s); }); }
}
