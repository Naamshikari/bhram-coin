//! The chain through a node's HTTP API. What the node says is checked here:
//! everything handed on as a fact was found in a block that `light` proved.
use crate::error::{Result, WalletError};
use crate::host::{Node, Reply};
use crate::light::{Blocks, Light};
use crate::model::*;
use crate::bhram::Bhram;
use bhram_core::{Address, Decode, Encode, GenesisHash, OwnerCommit, Payload, Tx, TxKind};
use bhram_ledger::NoteProof;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::BTreeMap;

const PAGE: usize = 200;
/// A wallet with more notes or transactions than this needs its own node.
const MAX_ITEMS: usize = 200_000;
const MAX_BODY: usize = 24 * 1024 * 1024;

pub struct HttpChain<N> { node: N, genesis: GenesisHash }

#[derive(Deserialize)] struct ErrBody { error: ErrInfo }
#[derive(Deserialize)] struct ErrInfo { code: String, message: String }
#[derive(Deserialize)] struct StatusJ { genesis: String, height: u64, block_time_ms: u64 }
#[derive(Deserialize)] struct RawJ { raw: String }
#[derive(Deserialize)] struct BlockJ { raw: String, commit: String }
#[derive(Deserialize)] struct ProofJ { height: u64, raw: String }
#[derive(Deserialize)] struct NotesJ { height: u64, notes: Vec<NoteJ>, next: Option<String> }
#[derive(Deserialize)] struct NoteJ { id: Id, value: Micro, lock: Option<RawJ> }
#[derive(Deserialize)] struct HistoryJ { items: Vec<ItemJ>, next: Option<String> }
#[derive(Deserialize)] struct ItemJ { kind: String, id: Id, height: u64 }
#[derive(Deserialize)] struct PositionsJ { positions: Vec<PositionJ>, faucet_turns: u64 }
#[derive(Deserialize)] struct PositionJ { id: Id, kind: PositionKind, amount: Micro, #[serde(default)] ready_ms: Option<u64> }
#[derive(Deserialize)] struct SubmittedJ { state: String, reason: Option<String> }

/// Decimal string of micro units.
struct Micro(u64);
impl<'de> Deserialize<'de> for Micro {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> core::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let ok = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        s.parse().ok().filter(|_| ok).map(Micro).ok_or_else(|| serde::de::Error::custom("amount"))
    }
}

fn bad(w: &str) -> WalletError { WalletError::BadNode(w.into()) }
fn clean(s: &str) -> String { s.chars().filter(|c| !c.is_control()).take(300).collect() }
fn unhex(s: &str) -> Result<Vec<u8>> { hex::decode(s).map_err(|_| bad("unreadable bytes")) }

impl<N: Node> HttpChain<N> {
    pub fn new(node: N, genesis: GenesisHash) -> Self { Self { node, genesis } }
    pub fn node(&self) -> &N { &self.node }

    fn read<T: DeserializeOwned>(r: core::result::Result<Reply, crate::host::Unreachable>) -> Result<T> {
        let r = r.map_err(|_| WalletError::Offline)?;
        if r.body.len() > MAX_BODY { return Err(bad("an answer that is far too long")); }
        if r.status == 200 { return serde_json::from_slice(&r.body).map_err(|_| bad("an answer this version cannot read")); }
        match serde_json::from_slice::<ErrBody>(&r.body) {
            Ok(e) => Err(WalletError::Node { code: clean(&e.error.code), message: clean(&e.error.message) }),
            // A proxy or a half-started server, not a decision.
            Err(_) => Err(WalletError::Offline),
        }
    }
    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> { Self::read(self.node.get(path).await) }

    async fn positions_raw(&self, a: &str) -> Result<PositionsJ> { self.get(&format!("/v1/address/{a}/positions")).await }

    fn facts(&self, tx: &Tx, me: OwnerCommit, height: u64, time_ms: u64) -> TxFact {
        let hash = tx.hash();
        let mut spent: Vec<Id> = tx.inputs.iter().map(|i| Id(i.note.0)).collect();
        let mut created: Vec<NoteFact> = tx.output_notes().into_iter().filter(|n| n.owner == me)
            .map(|n| NoteFact { id: Id(n.id.0), value: n.value.micro(), height, owner: None, proven: true,
                lock: n.lock.map(|l| hex::encode(l.to_bytes())) }).collect();
        match &tx.payload {
            Payload::Withdraw { id } => spent.push(Id(id.0)),
            Payload::Faucet { to, amount, nonce } => {
                spent.push(Bhram::faucet_claim(to, *nonce));
                if *to == me {
                    created.push(NoteFact { id: Id(bhram_core::NoteId::from_tx(&hash, 0).0), value: amount.micro(),
                        height, owner: None, proven: true, lock: None });
                }
            }
            _ => {}
        }
        let mut with: Vec<OwnerCommit> = tx.outputs.iter().map(|o| o.owner).chain(tx.signer_commits())
            .filter(|c| *c != me).collect();
        with.sort();
        with.dedup();
        TxFact { id: Id(hash.0), height, time_ms, kind: match tx.kind() {
                // Pool, offline cash and zones name themselves by number.
                TxKind::Module(n) => format!("module_{n}"),
                k => format!("{k:?}").to_lowercase(),
            }, spent, created,
            received: 0, sent: 0, fee: tx.fee.micro(), with: with.into_iter().map(|c| Address(c).to_string()).collect() }
    }
}

impl<N: Node> Blocks for HttpChain<N> {
    async fn block(&self, height: u64) -> Result<(Vec<u8>, Vec<u8>)> {
        let b: BlockJ = self.get(&format!("/v1/block/{height}")).await?;
        Ok((unhex(&b.raw)?, unhex(&b.commit)?))
    }
    async fn validators(&self, height: u64) -> Result<Vec<u8>> {
        unhex(&self.get::<RawJ>(&format!("/v1/validators?height={height}")).await?.raw)
    }
    async fn genesis(&self) -> Result<Vec<u8>> { unhex(&self.get::<RawJ>("/v1/genesis").await?.raw) }
}

impl<N: Node> Chain for HttpChain<N> {
    async fn tip(&self, trust: &mut String) -> Result<(u64, u64)> {
        let s: StatusJ = self.get("/v1/status").await?;
        if s.genesis != self.genesis.to_string() { return Err(WalletError::WrongNetwork(clean(&s.genesis))); }
        if s.height == 0 { return Ok((0, s.block_time_ms)); }
        let mut l = Light::load(self.genesis, trust);
        let b = l.block(self, s.height).await?;
        *trust = l.save();
        Ok((s.height, b.header.time_ms))
    }

    async fn history(&self, trust: &mut String, address: &str, after: u64) -> Result<Vec<TxFact>> {
        let me = address.parse::<Address>().map_err(|e| WalletError::BadAddress(e.to_string()))?.commit();
        // The node only tells us where to look.
        let mut at: BTreeMap<u64, Vec<Id>> = BTreeMap::new();
        let (mut before, mut count) = (None::<String>, 0usize);
        'pages: loop {
            let q = before.as_deref().map(|b| format!("&before={b}")).unwrap_or_default();
            let h: HistoryJ = self.get(&format!("/v1/address/{address}/history?limit={PAGE}{q}")).await?;
            for i in &h.items {
                if i.height <= after { break 'pages; }
                if i.kind == "tx" { at.entry(i.height).or_default().push(i.id); }
                count = count.saturating_add(1);
                if count > MAX_ITEMS { return Err(bad("an endless history")); }
            }
            match h.next {
                Some(n) if !h.items.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_' || b == b':' || b == b',') => before = Some(n),
                Some(_) => return Err(bad("an unreadable history")),
                None => break,
            }
        }
        let mut l = Light::load(self.genesis, trust);
        let mut out = Vec::new();
        for (height, ids) in at {
            let b = l.block(self, height).await?;
            let mut found = 0usize;
            for tx in &b.txs {
                let id = Id(tx.hash().0);
                if !ids.contains(&id) { continue; }
                found = found.saturating_add(1);
                out.push(self.facts(tx, me, height, b.header.time_ms));
            }
            let mut ids = ids;
            ids.sort();
            ids.dedup();
            if found < ids.len() { return Err(bad("a transaction that is not in its block")); }
        }
        *trust = l.save();
        Ok(out)
    }

    async fn reported_notes(&self, address: &str) -> Result<Vec<NoteFact>> {
        let (mut out, mut after) = (Vec::new(), None::<Id>);
        loop {
            let q = after.map(|a| format!("&after={a}")).unwrap_or_default();
            let n: NotesJ = self.get(&format!("/v1/address/{address}/notes?limit={PAGE}{q}")).await?;
            out.extend(n.notes.into_iter().map(|x| NoteFact { id: x.id, value: x.value.0, height: n.height,
                lock: x.lock.map(|l| l.raw), owner: None, proven: false }));
            if out.len() > MAX_ITEMS { return Err(bad("an endless list of notes")); }
            let Some(next) = n.next else { return Ok(out) };
            let next: Id = next.parse().map_err(|()| bad("an unreadable list of notes"))?;
            if Some(next) <= after { return Err(bad("an unreadable list of notes")); }
            after = Some(next);
        }
    }

    async fn prove_notes(&self, trust: &mut String, address: &str, ids: &[Id]) -> Result<Vec<NoteFact>> {
        let owner = address.parse::<Address>().map_err(|e| WalletError::BadAddress(e.to_string()))?.commit();
        let mut l = Light::load(self.genesis, trust);
        let mut roots = BTreeMap::new();
        let mut out = Vec::new();
        for id in ids {
            let p: ProofJ = match self.get(&format!("/v1/note/{id}/proof")).await {
                Ok(p) => p,
                // Spent a moment ago, or never there.
                Err(WalletError::Node { .. }) => continue,
                Err(e) => return Err(e),
            };
            let root = match roots.get(&p.height) {
                Some(r) => *r,
                None => {
                    let r = l.block(self, p.height).await?.header.state_root;
                    roots.insert(p.height, r);
                    r
                }
            };
            let Ok(proof) = NoteProof::from_bytes(&unhex(&p.raw)?) else { continue };
            let Ok(n) = proof.verify(&root) else { continue };
            if n.id.0 != id.0 || n.owner != owner { continue; }
            out.push(NoteFact { id: *id, value: n.value.micro(), height: p.height, owner: None, proven: true,
                lock: n.lock.as_ref().map(|l| hex::encode(l.to_bytes())) });
        }
        *trust = l.save();
        Ok(out)
    }

    async fn positions(&self, address: &str) -> Result<Vec<Position>> {
        Ok(self.positions_raw(address).await?.positions.into_iter().map(|p|
            Position { id: p.id, kind: p.kind, amount: p.amount.0, ready_ms: p.ready_ms }).collect())
    }
    async fn faucet_turn(&self, address: &str) -> Result<u64> { Ok(self.positions_raw(address).await?.faucet_turns) }

    async fn absent(&self, trust: &mut String, id: Id, from: u64, to: u64) -> Result<bool> {
        let mut l = Light::load(self.genesis, trust);
        let mut seen = false;
        l.walk(self, from, to, |b| seen |= b.txs.iter().any(|t| t.hash().0 == id.0)).await?;
        *trust = l.save();
        Ok(!seen)
    }

    async fn submit(&self, bytes: &[u8]) -> Submitted {
        let body = format!("{{\"raw\":\"{}\"}}", hex::encode(bytes));
        match Self::read::<SubmittedJ>(self.node.post("/v1/tx", &body).await) {
            Ok(s) if s.state == "refused" => Submitted::Rejected { code: "REFUSED".into(),
                message: clean(&s.reason.unwrap_or_default()) },
            Ok(_) => Submitted::Taken,
            Err(WalletError::Node { code, message }) => Submitted::Rejected { code, message },
            Err(_) => Submitted::NoAnswer,
        }
    }
}
