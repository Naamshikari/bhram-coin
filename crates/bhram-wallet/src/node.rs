//! The chain through a node's HTTP API. What the node says is checked here:
//! everything handed on as a fact was found in a block that `light` proved.
use crate::error::{Result, WalletError};
use crate::host::{Node, Reply};
use crate::light::{Blocks, Light};
use crate::model::*;
use crate::pool::{self, FeedItem, Record};
use crate::bhram::Bhram;
use bhram_core::{Address, Decode, Encode, GenesisHash, Hash32, OwnerCommit, Payload, Tx, TxKind};
use bhram_ledger::{only_pays, BookedProof, Genesis, ModuleId, ModuleProof, NoteMark, NoteProof, PaidProof, RecoveryProof, ValidatorSet, RETURNED};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::BTreeMap;

const PAGE: usize = 200;
/// Blocks a proof may be older than the newest block.
const MAX_LAG: u64 = 5;
/// A wallet with more notes or transactions than this needs its own node.
const MAX_ITEMS: usize = 200_000;
/// Contracts naming one address that a wallet looks at.
const MAX_NAMED: usize = 2_000;
const MAX_BODY: usize = 24 * 1024 * 1024;

pub struct HttpChain<N> { node: N, genesis: GenesisHash, modules: std::sync::OnceLock<Vec<ModuleId>>,
    /// Newest block proven here, so that old records are noticed.
    newest: std::sync::atomic::AtomicU64 }

#[derive(Deserialize)] struct AssetNotesJ { notes: Vec<AssetNoteJ>, next: Option<Id> }
#[derive(Deserialize)] struct AssetNoteJ { id: Id }
#[derive(Deserialize)] struct ContractsJ { contracts: Vec<Id>, next: Option<Id> }
#[derive(Deserialize)] struct TriedJ { changes: Vec<ChangeJ> }
#[derive(Deserialize)] struct ChangeJ { account: String, asset: Id, units: String }
#[derive(Deserialize)] struct ErrBody { error: ErrInfo }
#[derive(Deserialize)] struct ErrInfo { code: String, message: String }
#[derive(Deserialize)] struct StatusJ { genesis: String, height: u64, block_time_ms: u64, vote_epoch: u64 }
#[derive(Deserialize)] struct IncomingJ { txs: Vec<Id> }
#[derive(Deserialize)] struct RawJ { raw: String }
#[derive(Deserialize)] struct BlockJ { raw: String, #[serde(default)] commit: Option<String> }
#[derive(Deserialize)] struct ProofJ { height: u64, raw: String }
#[derive(Deserialize)] struct OfflineAccountJ { lots: Vec<Id> }
#[derive(Deserialize)] struct FlagsJ { flags: Vec<FlagJ> }
#[derive(Deserialize)] struct FlagJ { key: Id, who: String }
#[derive(Deserialize)] struct FeedJ { items: Vec<FeedItemJ> }
#[derive(Deserialize)] struct FeedItemJ { height: u64, time_ms: u64, tx: Id, raw: String }
#[derive(Deserialize)] struct NotesJ { height: u64, notes: Vec<NoteJ>, next: Option<String> }
#[derive(Deserialize)] struct NoteJ { id: Id, value: Micro, #[serde(default)] version: u32, lock: Option<RawJ> }
#[derive(Deserialize)] struct HistoryJ { items: Vec<ItemJ>, next: Option<String> }
#[derive(Deserialize)] struct ItemJ { kind: String, id: Id, height: u64 }
#[derive(Deserialize)] struct PositionsJ { positions: Vec<PositionJ>, faucet_turns: u64 }
#[derive(Deserialize)] struct PositionJ { id: Id, kind: PositionKind, amount: Micro, #[serde(default)] ready_ms: Option<u64>, #[serde(default)] chain: Option<ChainJ> }
#[derive(Deserialize)] struct ChainJ { number: u32, first_height: u64 }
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

/// Who signed it, apart from this wallet.
fn payers(tx: &Tx, me: OwnerCommit) -> Vec<String> {
    tx.signer_commits().into_iter().filter(|c| *c != me).map(|c| Address(c).to_string()).collect()
}
fn bad(w: &str) -> WalletError { WalletError::BadNode(w.into()) }
fn clean(s: &str) -> String { s.chars().filter(|c| !c.is_control()).take(300).collect() }
fn unhex(s: &str) -> Result<Vec<u8>> { hex::decode(s).map_err(|_| bad("unreadable bytes")) }

impl<N: Node> HttpChain<N> {
    pub fn new(node: N, genesis: GenesisHash) -> Self { Self { node, genesis, modules: std::sync::OnceLock::new(), newest: Default::default() } }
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

    /// A record of a ledger module, proven in a certified state.
    async fn module_proof(&self, trust: &mut String, module: ModuleId, key: Hash32) -> Result<Option<(u64, ModuleProof)>> {
        let p: ProofJ = match self.get(&format!("/v1/module/{}/record/{key}/proof", module as u8)).await {
            Ok(p) => p,
            Err(WalletError::Node { code, .. }) if code == "NOT_FOUND" => return Ok(None),
            Err(e) => return Err(e),
        };
        // An old record would hide what happened since.
        if p.height < self.newest.load(std::sync::atomic::Ordering::Relaxed).saturating_sub(MAX_LAG) { return Err(bad("an old proof")); }
        let proof = ModuleProof::from_bytes(&unhex(&p.raw)?).map_err(|_| bad("a proof that cannot be read"))?;
        let mut l = Light::load(self.genesis, trust);
        let root = l.block(self, p.height).await?.header.state_root;
        *trust = l.save();
        if proof.module != module || proof.key != key || proof.verify(&root).is_err() { return Err(bad("a proof that proves nothing")); }
        Ok(Some((p.height, proof)))
    }

    /// Notes a module paid by itself in this block, such as a settled
    /// offline note. The note's id proves module and height, the state
    /// proves owner and amount; one that is spent already is left out.
    async fn payouts(&self, trust: &mut String, address: &str, height: u64, ids: &[Id]) -> Result<Vec<TxFact>> {
        const MOST_IN_BLOCK: u32 = 4_096;
        let mut open: BTreeMap<Id, Option<ModuleId>> = ids.iter().map(|i| (*i, None)).collect();
        let modules: Vec<ModuleId> = (0..=u8::MAX).filter_map(ModuleId::from_u8).collect();
        for n in 1..=MOST_IN_BLOCK {
            if open.values().all(Option::is_some) { break; }
            for m in &modules {
                let id = Id(bhram_core::hash::tagged_hash("module-note", &[&self.genesis.0, &[*m as u8], &height.to_le_bytes(), &n.to_le_bytes()]));
                if let Some(x) = open.get_mut(&id) { *x = Some(*m); }
            }
        }
        if open.values().any(Option::is_none) { return Err(bad("a payout that no module made in that block")); }
        let mut l = Light::load(self.genesis, trust);
        let time_ms = l.block(self, height).await?.header.time_ms;
        *trust = l.save();
        let notes = self.prove_notes(trust, address, ids).await?;
        Ok(notes.into_iter().map(|n| TxFact { id: n.id, height, time_ms,
            kind: match open.get(&n.id).copied().flatten() {
                Some(ModuleId::Offline) => "offline_paid",
                Some(ModuleId::Island) => "island_paid",
                _ => crate::model::PAYOUT,
            }.into(),
            created: vec![NoteFact { height, ..n }], spent: vec![], received: 0, sent: 0, fee: 0,
            private_received: 0, private_sent: 0, contracts: vec![], with: vec![], with_claimed: false }).collect())
    }

    /// The modules of the network, by its genesis file.
    async fn has(&self, module: ModuleId) -> Result<bool> {
        if let Some(m) = self.modules.get() { return Ok(m.contains(&module)); }
        let g = Genesis::from_bytes(&Blocks::genesis(self).await?).map_err(|_| bad("a genesis file that cannot be read"))?;
        if g.hash() != self.genesis { return Err(WalletError::WrongNetwork(g.hash().to_string())); }
        Ok(self.modules.get_or_init(|| g.modules.iter().map(|m| m.id).collect()).contains(&module))
    }

    async fn positions_raw(&self, a: &str) -> Result<PositionsJ> { self.get(&format!("/v1/address/{a}/positions")).await }

    fn facts(&self, tx: &Tx, me: OwnerCommit, height: u64, time_ms: u64) -> TxFact {
        let hash = tx.hash();
        let mut spent: Vec<Id> = tx.inputs.iter().map(|i| Id(i.note.0)).collect();
        let (used, contracts) = crate::programs::traces(tx);
        spent.extend(used);
        let mut created: Vec<NoteFact> = tx.output_notes().into_iter().filter(|n| n.owner == me)
            .map(|n| NoteFact { id: Id(n.id.0), value: n.value.micro(), height, owner: None, proven: true, version: 0,
                lock: n.lock.map(|l| hex::encode(l.to_bytes())) }).collect();
        match &tx.payload {
            Payload::Withdraw { id } => spent.push(Id(id.0)),
            Payload::Faucet { to, amount, nonce } => {
                spent.push(Bhram::faucet_claim(to, *nonce));
                if *to == me {
                    created.push(NoteFact { id: Id(bhram_core::NoteId::from_tx(&hash, 0).0), value: amount.micro(),
                        height, owner: None, proven: true, version: 0, lock: None });
                }
            }
            _ => {}
        }
        let mut with: Vec<OwnerCommit> = tx.outputs.iter().map(|o| o.owner).chain(tx.signer_commits())
            .filter(|c| *c != me).collect();
        if let Payload::Recover(r) = &tx.payload {
            // The owner this wallet is told about is the other side.
            with = vec![if r.new_owner == me { r.owner() } else { r.new_owner }];
        }
        with.sort();
        with.dedup();
        TxFact { id: Id(hash.0), height, time_ms, kind: match tx.kind() {
                TxKind::Module(bhram_private::SHIELD) => "private_in".into(),
                TxKind::Module(bhram_private::UNSHIELD) => "private_out".into(),
                TxKind::Module(bhram_programs::PUBLISH) => "program_published".into(),
                TxKind::Module(bhram_programs::UPGRADE) => "program_changed".into(),
                TxKind::Module(bhram_programs::RUN) => if contracts.is_empty() { "asset_sent" } else { crate::programs::CALLED }.into(),
                TxKind::Module(bhram_island::module::LOCK) => "island_locked".into(),
                TxKind::Module(bhram_island::module::CLAIM) => "island_claimed".into(),
                // The others name themselves by number.
                TxKind::Module(n) => format!("module_{n}"),
                TxKind::Recover => match &tx.payload {
                    Payload::Recover(r) if r.new_owner == me => TAKES,
                    _ => "recovery_of_this_wallet",
                }.into(),
                k => format!("{k:?}").to_lowercase(),
            }, spent, created, contracts,
            received: 0, sent: 0, private_received: 0, private_sent: 0, fee: tx.fee.micro(), with: with.into_iter().map(|c| Address(c).to_string()).collect(), with_claimed: false }
    }
}

impl<N: Node> Blocks for HttpChain<N> {
    async fn block(&self, height: u64) -> Result<(Vec<u8>, Option<Vec<u8>>)> {
        let b: BlockJ = self.get(&format!("/v1/block/{height}")).await?;
        Ok((unhex(&b.raw)?, b.commit.as_deref().map(unhex).transpose()?))
    }
    async fn block_proof(&self, height: u64) -> Result<(u64, Vec<u8>)> {
        let p: ProofJ = self.get(&format!("/v1/block/{height}/proof")).await?;
        Ok((p.height, unhex(&p.raw)?))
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
        self.newest.fetch_max(s.height, std::sync::atomic::Ordering::Relaxed);
        Ok((s.height, b.header.time_ms))
    }

    async fn history(&self, trust: &mut String, address: &str, after: u64) -> Result<Vec<TxFact>> {
        let me = address.parse::<Address>().map_err(|e| WalletError::BadAddress(e.to_string()))?.commit();
        // The node only tells us where to look.
        let mut at: BTreeMap<u64, Vec<Id>> = BTreeMap::new();
        let mut payouts: BTreeMap<u64, Vec<Id>> = BTreeMap::new();
        let (mut before, mut count) = (None::<String>, 0usize);
        'pages: loop {
            let q = before.as_deref().map(|b| format!("&before={b}")).unwrap_or_default();
            let h: HistoryJ = self.get(&format!("/v1/address/{address}/history?limit={PAGE}{q}")).await?;
            for i in &h.items {
                if i.height <= after { break 'pages; }
                match i.kind.as_str() {
                    "tx" => at.entry(i.height).or_default().push(i.id),
                    crate::model::PAYOUT => payouts.entry(i.height).or_default().push(i.id),
                    // Rewards reach the wallet as proven notes.
                    _ => {}
                }
                count = count.saturating_add(1);
                if count > MAX_ITEMS { return Err(bad("an endless history")); }
            }
            match h.next {
                Some(n) if !h.items.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_' || b == b':' || b == b',') => before = Some(n),
                Some(_) => return Err(bad("an unreadable history")),
                None => break,
            }
        }
        let mut out = Vec::new();
        for (height, ids) in payouts { out.extend(self.payouts(trust, address, height, &ids).await?); }
        let mut l = Light::load(self.genesis, trust);
        // Final by votes, but what they ask for besides paying can have
        // failed: (id, note that brings the money back, its value).
        let mut acts = Vec::new();
        let mut bare = Vec::new();
        for (height, mut ids) in at {
            let b = l.block(self, height).await?;
            ids.sort();
            ids.dedup();
            let mut take = |tx: &Tx| {
                out.push(self.facts(tx, me, height, b.header.time_ms));
                if tx.last_epoch > 0 && !only_pays(tx) && tx.signer_commits().contains(&me) {
                    let hash = tx.hash();
                    let back = tx.total_out().map_or(0, |t| t.micro()).saturating_sub(tx.fee.micro());
                    acts.push((Id(hash.0), Id(bhram_core::NoteId::from_tx(&hash, RETURNED).0), back));
                }
            };
            for tx in &b.txs {
                let id = Id(tx.hash().0);
                if !ids.contains(&id) { continue; }
                ids.retain(|i| *i != id);
                take(tx);
            }
            // The others were booked by the record in this block.
            for id in ids {
                let Some(note) = &b.record else { return Err(bad("a transaction that is not in its block")) };
                let p: ProofJ = match self.get(&format!("/v1/block/{height}/booked/{id}")).await {
                    Err(WalletError::Node { code, .. }) if code == "NOT_FOUND" => return Err(bad("a transaction that is not in its block")),
                    r => r?,
                };
                let p = BookedProof::from_bytes(&unhex(&p.raw)?).map_err(|_| bad("a proof that cannot be read"))?;
                let tx = p.verify(&note.body).map_err(|_| bad("a proof that proves nothing"))?;
                if tx.hash().0 != id.0 { return Err(bad("another transaction than asked for")); }
                take(tx);
                // The record keeps no signatures. Who paid is then only what
                // the node still has.
                if tx.signers.is_empty() { bare.push(id); }
            }
        }
        *trust = l.save();
        for id in bare {
            let Ok(r) = self.get::<RawJ>(&format!("/v1/tx/{id}/signed")).await else { continue };
            let Some(tx) = unhex(&r.raw).ok().and_then(|b| Tx::from_bytes(&b).ok()) else { continue };
            if tx.hash().0 != id.0 || tx.check_signatures().is_err() { continue; }
            for t in out.iter_mut().filter(|t| t.id == id) {
                let who = payers(&tx, me);
                t.with_claimed = !who.is_empty();
                t.with.retain(|w| !who.contains(w));
                t.with.splice(0..0, who);
            }
        }
        for (id, note, value) in acts {
            let there = self.prove_notes(trust, address, &[note]).await?;
            let spent = out.iter().any(|t| t.spent.contains(&note));
            if there.is_empty() && !spent { continue; }
            for t in out.iter_mut().filter(|t| t.id == id) {
                t.kind = crate::model::CAME_BACK.into();
                t.created = if there.is_empty() { vec![NoteFact { id: note, value, height: t.height, lock: None, owner: None, proven: true, version: 0 }] } else { there.clone() };
            }
        }
        // Stable: in a block, modules pay before the transactions.
        out.sort_by_key(|t| t.height);
        Ok(out)
    }

    async fn reported_notes(&self, address: &str) -> Result<Vec<NoteFact>> {
        let (mut out, mut after) = (Vec::new(), None::<Id>);
        loop {
            let q = after.map(|a| format!("&after={a}")).unwrap_or_default();
            let n: NotesJ = self.get(&format!("/v1/address/{address}/notes?limit={PAGE}{q}")).await?;
            out.extend(n.notes.into_iter().map(|x| NoteFact { id: x.id, value: x.value.0, height: n.height,
                lock: x.lock.map(|l| l.raw), owner: None, proven: false, version: x.version }));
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
            out.push(NoteFact { id: *id, value: n.value.micro(), height: p.height, owner: None, proven: true, version: 0,
                lock: n.lock.as_ref().map(|l| hex::encode(l.to_bytes())) });
        }
        *trust = l.save();
        Ok(out)
    }

    async fn positions(&self, address: &str) -> Result<Vec<Position>> {
        Ok(self.positions_raw(address).await?.positions.into_iter().map(|p|
            Position { id: p.id, kind: p.kind, amount: p.amount.0, ready_ms: p.ready_ms, owner: None,
                leads: p.chain.map(|c| (c.number, c.first_height)) }).collect())
    }
    async fn faucet_turn(&self, address: &str) -> Result<u64> { Ok(self.positions_raw(address).await?.faucet_turns) }

    async fn absent(&self, trust: &mut String, id: Id, from: u64, to: u64) -> Result<bool> {
        let mut l = Light::load(self.genesis, trust);
        let mut seen = false;
        l.walk(self, from, to, |b| seen |= b.txs.iter().any(|t| t.hash().0 == id.0)).await?;
        *trust = l.save();
        Ok(!seen)
    }

    async fn vote_epoch(&self) -> Result<Option<u64>> {
        Ok(Some(self.get::<StatusJ>("/v1/status").await?.vote_epoch))
    }

    async fn lapsed(&self, trust: &mut String, payer: &str, note: Id, last: u64) -> Result<bool> {
        let p: ProofJ = self.get(&format!("/v1/note/{note}/mark")).await?;
        let mut l = Light::load(self.genesis, trust);
        let b = l.block(self, p.height).await?;
        *trust = l.save();
        // One record more than needed: the reports of the last epoch are
        // surely in it.
        let Some(r) = b.record.filter(|r| r.epoch > last) else { return Ok(false) };
        let m = NoteMark::from_bytes(&unhex(&p.raw)?).map_err(|_| bad("a proof that cannot be read"))?;
        if m.note.0 != note.0 || !m.is_free(&r.body).map_err(|_| bad("a proof that proves nothing"))? { return Ok(false); }
        // Still there after that record, so nothing has spent it.
        Ok(self.prove_notes(trust, payer, &[note]).await?.iter().any(|n| n.height >= p.height))
    }

    async fn incoming(&self, address: &str) -> Result<Vec<Id>> {
        Ok(self.get::<IncomingJ>(&format!("/v1/address/{address}/incoming")).await?.txs)
    }

    async fn counted(&self, trust: &mut String, address: &str, id: Id, height: u64, now: u64) -> Result<Option<Counted>> {
        let me = address.parse::<Address>().map_err(|e| WalletError::BadAddress(e.to_string()))?.commit();
        let p: ProofJ = match self.get(&format!("/v1/count/{id}")).await {
            Ok(p) => p,
            Err(WalletError::Node { code, .. }) if code == "NOT_FOUND" => return Ok(None),
            Err(e) => return Err(e),
        };
        // An older block may not know of a quarrel.
        if p.height < height { return Err(bad("votes that fit an old block")); }
        let proof = PaidProof::from_bytes(&unhex(&p.raw)?).map_err(|_| bad("votes that cannot be read"))?;
        let mut l = Light::load(self.genesis, trust);
        let root = l.block(self, p.height).await?.header.state_root;
        *trust = l.save();
        let tx = &proof.tx;
        if tx.hash().0 != id.0 { return Err(bad("another transaction than asked for")); }
        // What one does besides paying shows only in a block.
        if !only_pays(tx) { return Ok(None); }
        let paid = proof.verify(&self.genesis, &root, now).map_err(|e| WalletError::BadNode(format!("votes that do not count: {e}")))?;
        let mut fact = self.facts(tx, me, 0, now);
        let notes = core::mem::take(&mut fact.created);
        let who = payers(tx, me);
        fact.with_claimed = false;
        match paid.payer {
            // The spent note itself says whose it was.
            Some(c) if c != me => {
                let c = Address(c).to_string();
                fact.with.retain(|w| *w != c);
                fact.with.insert(0, c);
            }
            Some(_) => {}
            None => {
                fact.with_claimed = !who.is_empty();
                fact.with.retain(|w| !who.contains(w));
                fact.with.splice(0..0, who);
            }
        }
        Ok(Some(Counted { fact, notes, raw: hex::encode(tx.to_bytes()), count: hex::encode(proof.count.to_bytes()), epoch: paid.epoch }))
    }

    async fn show_count(&self, c: &Counted) -> Result<()> {
        let body = format!("{{\"raw\":\"{}{}\"}}", c.raw, c.count);
        Self::read::<IncomingJ>(self.node.post("/v1/count", &body).await).map(|_| ())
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

    async fn recovery(&self, trust: &mut String, address: &str) -> Result<Option<Takeover>> {
        let who = address.parse::<Address>().map_err(|e| WalletError::BadAddress(e.to_string()))?.commit();
        let p: ProofJ = self.get(&format!("/v1/address/{address}/recovery")).await?;
        let proof = RecoveryProof::from_bytes(&unhex(&p.raw)?).map_err(|_| bad("a proof that cannot be read"))?;
        // Before the first block nobody can have started one. Only believed
        // while this wallet has never seen a block.
        if p.height == 0 && Light::load(self.genesis, trust).is_new() { return Ok(None); }
        // An old block would hide a recovery that started since.
        if p.height < self.tip(trust).await?.0.saturating_sub(MAX_LAG) { return Err(bad("an old proof about a recovery")); }
        let mut l = Light::load(self.genesis, trust);
        let root = l.block(self, p.height).await?.header.state_root;
        *trust = l.save();
        if proof.owner != who { return Err(bad("a proof about another wallet")); }
        let r = proof.verify(&root).map_err(|_| bad("a proof that proves nothing"))?;
        Ok(r.map(|r| Takeover { new_owner: Address(r.new_owner).to_string(), at_ms: r.at_ms }))
    }

    async fn pool_record(&self, trust: &mut String) -> Result<Option<Record>> {
        if !self.has(ModuleId::PrivatePool).await? { return Ok(None); }
        let key = bhram_private::state::meta_key();
        match self.module_proof(trust, ModuleId::PrivatePool, key).await? {
            Some((height, p)) => pool::record(height, &p.value).map(Some),
            // Nothing paid in yet, says the node. An empty pool is all a
            // wallet can believe from that; one with payments refuses it.
            None => {
                let (height, _) = self.tip(trust).await?;
                Ok(Some(Record { height, meta: Default::default() }))
            }
        }
    }

    async fn pool_feed(&self, after: u64) -> Result<Vec<FeedItem>> {
        let f: FeedJ = self.get(&format!("/v1/private/feed?after={after}&limit={PAGE}")).await?;
        f.items.into_iter().map(|i| Ok(FeedItem { height: i.height, time_ms: i.time_ms, tx: i.tx, raw: unhex(&i.raw)? })).collect()
    }

    async fn offline_lots(&self, address: &str) -> Result<Vec<Id>> {
        match self.get::<OfflineAccountJ>(&format!("/v1/offline/address/{address}")).await {
            Ok(a) => Ok(a.lots),
            Err(WalletError::Node { code, .. }) if code == "NOT_FOUND" => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }
    async fn offline_record(&self, trust: &mut String, key: Id) -> Result<Option<OfflineRecord>> {
        let Some((height, record)) = self.module_proof(trust, ModuleId::Offline, Hash32(key.0)).await? else { return Ok(None) };
        let mut l = Light::load(self.genesis, trust);
        let (block, commit) = l.certified(self, height).await?;
        let value = record.value.clone();
        let certificate = bhram_offline::ledger::Certificate { header: block.header, commit, record }.to_bytes();
        Ok(Some(OfflineRecord { value, certificate }))
    }
    async fn island_record(&self, trust: &mut String, key: Id) -> Result<Option<Vec<u8>>> {
        Ok(self.module_proof(trust, ModuleId::Island, Hash32(key.0)).await?.map(|(_, p)| p.value))
    }
    async fn island_proof(&self, trust: &mut String, lock: Id) -> Result<Option<Vec<u8>>> {
        use bhram_island::{ledger::LockProof, module, Lock};
        let id = Hash32(lock.0);
        // Both records have to come from one block; the chain moves on
        // between the two questions.
        for _ in 0..8 {
            let Some((height, lock)) = self.module_proof(trust, ModuleId::Island, module::lock_key(&id)).await? else { return Ok(None) };
            let l = Lock::from_bytes(&lock.value).map_err(|_| bad("a record that cannot be read"))?;
            let Some((h, roster)) = self.module_proof(trust, ModuleId::Island, module::roster_key(&l.island, l.roster)).await? else { return Ok(None) };
            if h != height { continue; }
            let mut light = Light::load(self.genesis, trust);
            let (block, commit) = light.certified(self, height).await?;
            return Ok(Some(LockProof { header: block.header, commit, lock, roster }.to_bytes()));
        }
        Err(WalletError::Offline)
    }
    async fn offline_flags(&self, after: Option<Id>) -> Result<Vec<(Id, String)>> {
        let q = after.map(|a| format!("&after={a}")).unwrap_or_default();
        let f: FlagsJ = self.get(&format!("/v1/offline/flags?limit={PAGE}{q}")).await?;
        Ok(f.flags.into_iter().map(|f| (f.key, f.who)).collect())
    }
    async fn program_record(&self, trust: &mut String, key: Id) -> Result<Option<Vec<u8>>> {
        Ok(self.module_proof(trust, ModuleId::Programs, Hash32(key.0)).await?.map(|(_, p)| p.value))
    }
    async fn asset_notes(&self, address: &str) -> Result<Option<Vec<Id>>> {
        if !self.has(ModuleId::Programs).await? { return Ok(None); }
        let (mut out, mut after) = (Vec::new(), None::<Id>);
        loop {
            let q = after.map(|a| format!("&after={a}")).unwrap_or_default();
            let n: AssetNotesJ = self.get(&format!("/v1/programs/address/{address}/notes?limit={PAGE}{q}")).await?;
            out.extend(n.notes.into_iter().map(|x| x.id));
            if out.len() > MAX_ITEMS { return Err(bad("an endless list of asset notes")); }
            match n.next {
                None => return Ok(Some(out)),
                Some(x) if Some(x) <= after => return Err(bad("an unreadable list of asset notes")),
                next => after = next,
            }
        }
    }
    async fn contracts_of(&self, address: &str) -> Result<Option<Vec<Id>>> {
        if !self.has(ModuleId::Programs).await? { return Ok(None); }
        let (mut out, mut after) = (Vec::new(), None::<Id>);
        loop {
            let q = after.map(|a| format!("&after={a}")).unwrap_or_default();
            let c: ContractsJ = self.get(&format!("/v1/programs/address/{address}/contracts?limit={PAGE}{q}")).await?;
            out.extend(c.contracts);
            // Anybody can name anybody in a contract, at a price.
            if out.len() >= MAX_NAMED { return Ok(Some(out)); }
            match c.next {
                None => return Ok(Some(out)),
                Some(x) if Some(x) <= after => return Err(bad("an unreadable list of contracts")),
                next => after = next,
            }
        }
    }
    async fn try_call(&self, unsigned: &[u8], signers: &[String]) -> Result<Vec<(String, Id, i128)>> {
        let body = serde_json::json!({ "raw": hex::encode(unsigned), "signers": signers }).to_string();
        let t: TriedJ = Self::read(self.node.post("/v1/programs/preview", &body).await)?;
        t.changes.into_iter().filter(|c| signers.contains(&c.account))
            .map(|c| Ok((c.account, c.asset, c.units.parse().map_err(|_| bad("an unreadable preview"))?))).collect()
    }
    async fn validators_now(&self, trust: &mut String) -> Result<Option<ValidatorSet>> {
        let (height, _) = self.tip(trust).await?;
        Ok(Light::load(self.genesis, trust).set_of(height).cloned())
    }
}
