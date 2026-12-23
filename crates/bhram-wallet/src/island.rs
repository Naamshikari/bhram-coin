//! This device's side of island notes: notes it locked and may pay with,
//! sales it is being paid for, and, if its owner is one, the keeper.
//!
//! Three parts that share nothing but the file format: [`Desk`] (payer and
//! till) and [`Seat`] (keeper) live in two files, because a keeper's journal
//! only grows and the rest does not.
//!
//! Like offline cash, none of it is in the wallet file or in a backup. The
//! paying key and the keeper key are random numbers of this device. A file
//! is always written before anything signed leaves this module.
use crate::error::{Result, WalletError};
use crate::model::Id;
use crate::words::random;
use bhram_core::{Address, Decode, Encode, GenesisHash, Hash32, KeyPair, KeyRole, OwnerCommit, PublicKeys, Reader};
use bhram_island::journal::Persist;
use bhram_island::keeper::{Answer, Keeper};
use bhram_island::ledger::LockProof;
use bhram_island::payee::{Status as Till_, Till};
use bhram_island::payer::Purse;
use bhram_island::{
    seal_of, Lock, Message, Params, Real, Request, Roster, ShortSpend, Spend,
};
use bhram_ledger::ValidatorSet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

pub const PARAMS: Params = Params::V1;
const VERSION: u32 = 1;
const MAX_ENTRIES: usize = 512;
const MAX_KNOWN: usize = 1_000;
/// A finished entry is shown this long.
const KEEP_MS: u64 = 60 * 24 * 3_600_000;
/// Room left in a keeper's file before it must stop.
const FULL: usize = crate::vault::MAX_FILE_BYTES - 64 * 1024;
const INVITE: &[u8; 8] = b"BHRMISL2";

fn isl(e: bhram_island::Error) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn broken() -> WalletError { WalletError::BadFile("the island data of this device is damaged") }
fn no(w: &str) -> WalletError { WalletError::NotAllowed(w.into()) }
fn text(c: &OwnerCommit) -> String { Address(*c).to_string() }
fn read<T: Decode>(h: &str) -> Result<T> { hex::decode(h).ok().and_then(|b| T::from_bytes(&b).ok()).ok_or_else(broken) }
fn put(v: &impl Encode) -> String { hex::encode(v.to_bytes()) }
fn key(seed: &str, role: KeyRole) -> Result<KeyPair> {
    let s: Zeroizing<Vec<u8>> = Zeroizing::new(hex::decode(seed).map_err(|_| broken())?);
    KeyPair::from_seed(s.as_slice().try_into().map_err(|_| broken())?, role).map_err(|_| WalletError::Internal("island key"))
}

/// Collects what the journal wants written. The caller saves the whole file
/// before the signature that waits for it goes anywhere.
struct Later<'a> { log: &'a mut Vec<u8>, count: &'a mut u64 }
impl Persist for Later<'_> {
    fn append(&mut self, b: &[u8]) -> bhram_island::Result<()> { self.log.extend_from_slice(b); Ok(()) }
    fn mark(&mut self, n: u64) -> bhram_island::Result<()> { *self.count = n; Ok(()) }
}

// ---- what screens see ----

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatView { pub seat: u8, pub keeper: String, pub taken: bool }

/// An island as the chain has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IslandView {
    pub id: Id,
    #[serde(with = "crate::amount::micro")] pub bond: u64,
    #[serde(with = "crate::amount::micro")] pub cap: u64,
    /// Value of the notes locked to it now.
    #[serde(with = "crate::amount::micro")] pub locked: u64,
    pub fee_ppm: u32,
    pub seats: Vec<SeatView>,
    /// Seven keepers are there; notes can be locked to it.
    pub open: bool,
    /// The owner of this wallet approved it by hand, or sits on it. Only
    /// then does a payment on it count as final here.
    pub approved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum NoteState {
    Ready,
    /// Signed away on this device.
    Given,
    /// On chain nothing is locked any more: the payee has it, or it came
    /// back because nobody claimed it.
    Closed,
}
/// A note this device can pay with on an island.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IslandNote {
    pub id: Id,
    pub island: Id,
    #[serde(with = "crate::amount::micro")] pub value: u64,
    #[serde(with = "crate::amount::micro")] pub bond: u64,
    #[serde(flatten)] pub state: NoteState,
    /// Without five keepers it can be paid until then (0: never).
    pub bonded_until_ms: u64,
    pub usable_until_ms: u64,
    /// If nobody claims it, everything is back then.
    pub back_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SaleState {
    /// Nobody has paid yet.
    Open,
    /// Paid, and fewer than five keepers have answered. NOT PAID for the
    /// person behind the counter.
    Waiting,
    /// Five keepers of an island this wallet's owner approved.
    IslandFinal,
    /// The payer's bond stands behind it; a copy is possible.
    Bonded,
    /// Five keepers, but of an island nobody here approved. They may all be
    /// the payer's friends.
    UnknownIsland,
    /// The payer signed this note away twice. Hand nothing over.
    Copied,
    /// Shown to the chain, which decides then.
    Settling { until_ms: u64 },
    Paid,
    /// The chain has closed the note and shared out what was there; the
    /// balance says what came.
    Closed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sale {
    pub id: Id,
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    #[serde(flatten)] pub state: SaleState,
    pub votes: usize,
    pub island: Option<Id>,
    pub lock: Option<Id>,
    pub at_ms: u64,
    /// The payer's screen has to show the same six digits.
    pub digits: String,
    /// Be online and claim before then, or the money goes back.
    pub claim_before_ms: Option<u64>,
    /// `island_accept` is possible until then.
    pub bond_until_ms: Option<u64>,
    /// Two payments of one note are in hand: `island_report` them.
    pub copy_proof: bool,
}

/// Whom to ask, and with what. Send `short` first; who does not know the
/// note answers "unknown", and `island_receive` returns the full message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Round { pub seats: Vec<SeatView>, #[serde(skip)] pub short: Vec<u8> }

/// What a request says, before signing. A payment without internet cannot
/// be taken back, so the payer sees whom it pays; the keepers never do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AskView {
    #[serde(with = "crate::amount::micro")] pub amount: u64,
    pub to: String,
    /// The seller's screen shows the same six digits. Another number means
    /// that somebody put a request of his own in between.
    pub digits: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PayView { pub note: Id, #[serde(with = "crate::amount::micro")] pub amount: u64 }

/// What came of a message from another device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// Something changed about a sale here.
    Sale(Sale),
    /// This device's keeper answered.
    Voted { lock: Id },
    /// This device's keeper had seen another payment of that note.
    Conflict { lock: Id },
    /// Nothing to show.
    Noted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeeperView {
    /// To be named when an island is opened.
    pub key: String,
    pub island: Option<Id>,
    pub seat: Option<u8>,
    /// Payments it has signed for.
    pub notes: usize,
    /// Tenths of a percent of the journal in use. Full: leave, and join
    /// with a new key.
    pub used_permille: u64,
    /// From the chain; None before it joined or without a node.
    pub office: Option<Office>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Office {
    pub owner: String,
    #[serde(with = "crate::amount::micro")] pub bond: u64,
    #[serde(with = "crate::amount::micro")] pub earned: u64,
    pub slashed: bool,
    /// 0 while in office; else when the bond is free.
    pub free_ms: u64,
}

// ---- payer and till ----

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Mine {
    lock: String,
    proof: String,
    /// Set the proof was signed by.
    set: String,
    at_ms: u64,
    #[serde(default)] closed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Paid { lock: String, roster: String, spend: String, proof: String, at_ms: u64 }
#[derive(Clone, Debug, Serialize, Deserialize)]
struct SaleRow {
    payee: String,
    number: String,
    amount: u64,
    at_ms: u64,
    #[serde(default)] paid: Option<Paid>,
    /// Votes and conflicts as they came: (message, time).
    #[serde(default)] heard: Vec<(String, u64)>,
    /// Time and last sync when the bond was accepted.
    #[serde(default)] bonded: Option<(u64, u64)>,
    #[serde(default)] seen: Seen,
}
/// What the chain last said about a sale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub claimed: bool,
    pub paid: bool,
    pub closed: bool,
    /// Nobody else claimed that note: at the end it is ours.
    #[serde(default)] pub alone: bool,
}

#[derive(Serialize, Deserialize)]
struct Known { lock: String, keys: String }

#[derive(Serialize, Deserialize)]
struct Data {
    version: u32,
    seed: String,
    purse: String,
    marks: u64,
    /// Seals given out so far; see [`Desk::seal`].
    #[serde(default)] seals: u64,
    #[serde(default)] approved: Vec<Id>,
    #[serde(default)] notes: Vec<Mine>,
    /// Locks of this wallet looked at so far.
    #[serde(default)] looked: u64,
    #[serde(default)] sales: Vec<SaleRow>,
    #[serde(default)] sets: Vec<String>,
    #[serde(default)] synced_ms: u64,
    /// Notes of other people this device may be asked about, and the
    /// rosters they were locked to.
    #[serde(default)] known: Vec<Known>,
    #[serde(default)] rosters: Vec<String>,
}

pub struct Desk {
    genesis: GenesisHash,
    key: KeyPair,
    purse: Purse,
    data: Data,
    tills: BTreeMap<Id, Till>,
    pub(crate) disk: Option<[u8; 32]>,
}

impl Desk {
    pub fn new(genesis: GenesisHash) -> Result<Self> {
        let seed = Zeroizing::new(random::<32>()?);
        let (mut log, mut marks) = (Vec::new(), 0);
        let purse = Purse::create(genesis, &mut Later { log: &mut log, count: &mut marks }).map_err(isl)?;
        let seed = hex::encode(*seed);
        Ok(Self { genesis, key: key(&seed, KeyRole::Wallet)?, purse, tills: BTreeMap::new(), disk: None,
            data: Data { version: VERSION, seed, purse: hex::encode(log), marks, seals: 0, approved: vec![], notes: vec![], looked: 0,
                sales: vec![], sets: vec![], synced_ms: 0, known: vec![], rosters: vec![] } })
    }
    pub fn load(genesis: GenesisHash, plain: &[u8], disk: [u8; 32]) -> Result<Self> {
        let data: Data = serde_json::from_slice(plain).map_err(|_| broken())?;
        if data.version != VERSION { return Err(WalletError::NewerFormat(data.version)); }
        let log = hex::decode(&data.purse).map_err(|_| broken())?;
        let (purse, good) = Purse::open(genesis, &log, data.marks).map_err(isl)?;
        // The file is replaced as a whole, so nothing in it is half done.
        if good != log.len() { return Err(broken()); }
        Ok(Self { genesis, key: key(&data.seed, KeyRole::Wallet)?, purse, data, tills: BTreeMap::new(), disk: Some(disk) })
    }
    pub fn save(&self) -> Result<Zeroizing<Vec<u8>>> {
        serde_json::to_vec(&self.data).map(Zeroizing::new).map_err(|_| WalletError::Internal("island data"))
    }
    pub fn spend_key(&self) -> OwnerCommit { self.key.commit() }
    /// The seal of a new note. Its secret comes from this device's random
    /// number and a counter, and leaves the device only when the note is
    /// paid. Save before using the answer.
    pub fn seal(&mut self) -> Hash32 {
        self.data.seals = self.data.seals.saturating_add(1);
        seal_of(&self.opening(self.data.seals))
    }
    fn opening(&self, n: u64) -> Hash32 {
        Hash32(bhram_core::hash::tagged_hash("bhram-wallet/island-opening", &[self.data.seed.as_bytes(), &n.to_le_bytes()]))
    }

    pub fn approved(&self) -> &[Id] { &self.data.approved }
    pub fn approve(&mut self, island: Id, yes: bool) {
        self.data.approved.retain(|i| *i != island);
        if yes { self.data.approved.push(island); }
    }

    // ---- news from the chain ----

    pub fn looked(&self) -> u64 { self.data.looked }
    pub fn looked_up_to(&mut self, n: u64) { self.data.looked = self.data.looked.max(n); }
    /// Notes whose proof is missing or signed by validators who may have
    /// left since: a payee who synced later would not know them.
    pub fn old_proofs(&self, set: &ValidatorSet) -> Vec<Id> {
        let s = put(set);
        self.data.notes.iter().filter(|m| !m.closed && m.set != s).filter_map(lock_of).filter(|l| self.purse.paid(&l.id).is_none())
            .map(|l| Id(l.id.0)).collect()
    }
    pub fn learn_note(&mut self, proof: &[u8], set: &ValidatorSet, now_ms: u64) -> Result<()> {
        let p = LockProof::from_bytes(proof).map_err(|_| broken())?;
        let lock = Lock::from_bytes(&p.lock.value).map_err(|_| broken())?;
        if lock.spend_key != self.key.commit() { return Ok(()); }
        let new = Mine { lock: put(&lock), proof: hex::encode(proof), set: put(set), at_ms: now_ms, closed: false };
        let full = self.data.notes.len() >= MAX_ENTRIES;
        match self.data.notes.iter_mut().find(|m| m.lock == new.lock) {
            Some(m) => (m.proof, m.set) = (new.proof, new.set),
            None if full => return Err(no("too many island notes on this device")),
            None => self.data.notes.push(new),
        }
        Ok(())
    }
    pub fn open_notes(&self) -> Vec<Id> { self.data.notes.iter().filter(|m| !m.closed).filter_map(lock_of).map(|l| Id(l.id.0)).collect() }
    pub fn close_note(&mut self, id: Id) {
        for m in &mut self.data.notes { if lock_of(m).is_some_and(|l| l.id.0 == id.0) { m.closed = true; } }
    }
    /// (sale, note) that the chain has not finished.
    pub fn open_sales(&self) -> Vec<(Id, Id)> {
        self.data.sales.iter().filter(|s| !s.seen.paid && !s.seen.closed)
            .filter_map(|s| Some((sale_id(s)?, Id(paid_lock(s)?.id.0)))).collect()
    }
    pub fn sale_seen(&self, sale: Id) -> Seen { self.row(sale).map(|s| s.seen).unwrap_or_default() }
    pub fn learn_sale(&mut self, sale: Id, seen: Seen) {
        if let Some(s) = self.data.sales.iter_mut().find(|s| sale_id(s) == Some(sale)) { s.seen = seen; }
    }
    pub fn synced(&mut self, set: &ValidatorSet, now_ms: u64) {
        let s = put(set);
        self.data.sets.retain(|x| *x != s);
        self.data.sets.push(s);
        let extra = self.data.sets.len().saturating_sub(bhram_offline::ledger::MAX_SETS);
        self.data.sets.drain(..extra);
        self.data.synced_ms = now_ms;
        let old = |t: u64| now_ms.saturating_sub(t) > KEEP_MS;
        self.data.notes.retain(|m| !m.closed || !old(m.at_ms));
        // A request nobody paid is forgotten after a day.
        self.data.sales.retain(|s| if s.paid.is_some() { !old(s.at_ms) } else { now_ms.saturating_sub(s.at_ms) < 24 * 3_600_000 });
        self.tidy(now_ms);
    }
    fn tidy(&mut self, now_ms: u64) {
        self.data.known.retain(|k| read::<Lock>(&k.lock).is_ok_and(|l| l.claim_until_ms > now_ms));
        let used: Vec<(Hash32, u32)> = self.data.known.iter().filter_map(|k| read::<Lock>(&k.lock).ok()).map(|l| (l.island, l.roster)).collect();
        self.data.rosters.retain(|r| read::<Roster>(r).is_ok_and(|r| used.contains(&(r.island, r.version))));
    }

    // ---- looking ----

    pub fn notes(&self) -> Vec<IslandNote> {
        self.data.notes.iter().filter_map(|m| {
            let l = lock_of(m)?;
            let state = if self.purse.paid(&l.id).is_some() { NoteState::Given } else if m.closed { NoteState::Closed } else { NoteState::Ready };
            Some(IslandNote { id: Id(l.id.0), island: Id(l.island.0), value: l.value.micro(), bond: l.bond.micro(), state,
                bonded_until_ms: l.bonded_until_ms, usable_until_ms: l.spend_until_ms, back_ms: l.claim_until_ms })
        }).collect()
    }
    pub fn sales(&mut self) -> Result<Vec<Sale>> {
        let ids: Vec<Id> = self.data.sales.iter().filter_map(sale_id).collect();
        ids.into_iter().map(|i| self.sale(i)).collect()
    }
    fn row(&self, id: Id) -> Result<&SaleRow> { self.data.sales.iter().find(|s| sale_id(s) == Some(id)).ok_or_else(|| no("no such sale on this device")) }

    /// The running till, rebuilt from the file if needed. Everything is
    /// checked again on the way.
    fn till(&mut self, id: Id) -> Result<&mut Till> {
        if !self.tills.contains_key(&id) {
            let s = self.row(id)?;
            let mut t = Till::new(self.genesis, owner(&s.payee)?, read::<Hash32>(&s.number)?.0);
            if let Some(p) = &s.paid {
                t.receive(&Real, &read(&p.lock)?, &read(&p.roster)?, read(&p.spend)?, p.at_ms).map_err(isl)?;
                // A fifth vote that came too late stays without effect.
                for (m, at) in &s.heard { let _ = t.hear(&Real, read(m)?, *at); }
                if let Some((at, sync)) = s.bonded { t.accept_bonded(&PARAMS, at, sync).map_err(isl)?; }
            }
            self.tills.insert(id, t);
        }
        self.tills.get_mut(&id).ok_or(WalletError::Internal("till"))
    }
    pub fn sale(&mut self, id: Id) -> Result<Sale> {
        let (status, copy_proof) = { let t = self.till(id)?; (t.status(), t.copy_proof().is_some()) };
        let certified = matches!(status, Till_::IslandFinal { .. });
        let seats = self.till(id)?.missing().len();
        let s = self.row(id)?;
        let lock = paid_lock(s);
        let approved = lock.is_some_and(|l| self.data.approved.contains(&Id(l.island.0)));
        let state = match status {
            _ if s.seen.paid => SaleState::Paid,
            _ if s.seen.closed => SaleState::Closed,
            _ if s.seen.claimed => SaleState::Settling { until_ms: lock.map_or(0, |l| l.claim_until_ms) },
            _ if lock.is_none() => SaleState::Open,
            Till_::IslandFinal { .. } if approved => SaleState::IslandFinal,
            Till_::Copy => SaleState::Copied,
            _ if copy_proof => SaleState::Copied,
            _ if s.bonded.is_some() => SaleState::Bonded,
            Till_::IslandFinal { .. } => SaleState::UnknownIsland,
            _ => SaleState::Waiting,
        };
        let bond = lock.filter(|l| !l.bond.is_zero() && s.bonded.is_none() && !certified);
        Ok(Sale { id, amount: s.amount, digits: self.digits(&Hash32(id.0), s.amount), state, votes: bhram_island::params::KEEPERS.saturating_sub(seats), island: lock.map(|l| Id(l.island.0)),
            lock: lock.map(|l| Id(l.id.0)), at_ms: s.at_ms, claim_before_ms: lock.map(|l| l.claim_until_ms),
            bond_until_ms: bond.map(|l| l.bonded_until_ms), copy_proof })
    }

    // ---- being paid ----

    /// Ask for exactly this amount. Save before showing the invitation.
    pub fn sell(&mut self, payee: OwnerCommit, amount: u64, now_ms: u64) -> Result<(Id, Vec<u8>)> {
        if self.data.sales.len() >= MAX_ENTRIES { return Err(no("too many sales on this device")); }
        if !(PARAMS.min_note..=PARAMS.max_note).contains(&amount) { return Err(WalletError::BadAmount("an island note can be 1 to 25 BHRAM")); }
        let number = random::<32>()?;
        let t = Till::new(self.genesis, payee, number);
        let asked = *t.request();
        let c = asked.challenge();
        self.data.sales.push(SaleRow { payee: text(&payee), number: put(&Hash32(number)), amount, at_ms: now_ms, paid: None,
            heard: vec![], bonded: None, seen: Seen::default() });
        self.tills.insert(Id(c.0), t);
        let mut m = INVITE.to_vec();
        self.genesis.encode(&mut m);
        asked.encode(&mut m);
        amount.encode(&mut m);
        Ok((Id(c.0), m))
    }
    /// Messages for the keepers who have not voted yet.
    pub fn round(&mut self, id: Id) -> Result<Round> {
        let missing = self.till(id)?.missing();
        let p = self.row(id)?.paid.as_ref().ok_or_else(|| no("nobody has paid this sale yet"))?;
        let (roster, spend): (Roster, Spend) = (read(&p.roster)?, read(&p.spend)?);
        let seats = missing.iter().filter_map(|s| Some(SeatView { seat: *s, keeper: text(&roster.key(*s).ok()?.commit()), taken: true })).collect();
        Ok(Round { seats, short: Message::Short(Box::new(ShortSpend::from(&spend))).to_bytes() })
    }
    pub fn accept_bonded(&mut self, id: Id, now_ms: u64) -> Result<()> {
        let sync = self.data.synced_ms;
        self.till(id)?.accept_bonded(&PARAMS, now_ms, sync).map_err(isl)?;
        if let Some(s) = self.data.sales.iter_mut().find(|s| sale_id(s) == Some(id)) { s.bonded = Some((now_ms, sync)); }
        Ok(())
    }
    pub fn claim(&mut self, id: Id) -> Result<bhram_island::module::Call> {
        let t = self.till(id)?;
        let spend = t.payment().cloned().ok_or_else(|| no("nobody has paid this sale yet"))?;
        Ok(bhram_island::module::Call::Claim { spend: Box::new(spend), request: *t.request(), certificate: t.certificate().cloned().map(Box::new) })
    }
    pub fn certified(&mut self, id: Id) -> Result<bool> { Ok(self.till(id)?.certificate().is_some()) }
    pub fn report(&mut self, id: Id) -> Result<bhram_island::module::Call> {
        let p = self.till(id)?.copy_proof().cloned().ok_or_else(|| no("there is no proof of a copy here"))?;
        Ok(bhram_island::module::Call::CopyProof(Box::new(p)))
    }

    // ---- paying ----

    /// Sign a note away. This cannot be undone; the same invitation again
    /// gives the same bytes. Save before using the answer.
    pub fn pay(&mut self, invite: &[u8], note: Option<Id>, now_ms: u64) -> Result<(PayView, Vec<u8>)> {
        let (request, amount) = self.read_invite(invite)?;
        let challenge = request.challenge();
        let mut fits: Vec<(Lock, String)> = self.data.notes.iter().filter(|m| !m.closed)
            .filter_map(|m| Some((lock_of(m)?, m.proof.clone())))
            .filter(|(l, _)| l.value.micro() == amount && note.is_none_or(|n| n.0 == l.id.0)
                && now_ms < l.spend_until_ms && self.purse.paid(&l.id).is_none_or(|c| *c == challenge)).collect();
        // The one already signed for this sale first, then the oldest.
        fits.sort_by_key(|(l, _)| (self.purse.paid(&l.id).is_none(), l.spend_until_ms, l.id));
        let (lock, proof) = fits.into_iter().next().ok_or_else(|| no("no island note of exactly this amount is ready on this device"))?;
        let mut log = hex::decode(&self.data.purse).map_err(|_| broken())?;
        let opening = (1..=self.data.seals).rev().map(|n| self.opening(n)).find(|o| seal_of(o) == lock.seal)
            .ok_or_else(|| no("this device does not have the secret of this note"))?;
        let spend = self.purse.pay(&self.key, &lock, challenge, opening, &mut Later { log: &mut log, count: &mut self.data.marks }).map_err(isl)?;
        self.data.purse = hex::encode(log);
        let proof = hex::decode(proof).map_err(|_| broken())?;
        Ok((PayView { note: Id(lock.id.0), amount }, Message::Ask { spend: Box::new(spend), proof }.to_bytes()))
    }
    pub fn look(&self, invite: &[u8]) -> Result<AskView> {
        let (r, amount) = self.read_invite(invite)?;
        Ok(AskView { amount, to: text(&r.payee), digits: self.digits(&r.challenge(), amount) })
    }
    fn digits(&self, challenge: &Hash32, amount: u64) -> String {
        crate::says::digits(&bhram_core::hash::tagged_hash("wallet-island-digits", &[&self.genesis.0, &challenge.0, &amount.to_le_bytes()]))
    }
    fn read_invite(&self, b: &[u8]) -> Result<(Request, u64)> {
        let bad = || WalletError::BadRequest("not an island sale");
        let mut r = Reader::new(b.strip_prefix(INVITE).ok_or_else(bad)?);
        let (g, c, a) = (GenesisHash::decode(&mut r).map_err(|_| bad())?, Request::decode(&mut r).map_err(|_| bad())?, r.u64().map_err(|_| bad())?);
        if r.remaining() != 0 { return Err(bad()); }
        if g != self.genesis { return Err(WalletError::WrongNetwork(g.to_string())); }
        Ok((c, a))
    }
    /// Shows a note to keepers before it is paid, so that the payment
    /// itself is short.
    pub fn meet(&self, note: Id) -> Result<Vec<u8>> {
        let m = self.data.notes.iter().find(|m| lock_of(m).is_some_and(|l| l.id.0 == note.0)).ok_or_else(|| no("this device has no such island note"))?;
        Ok(Message::Meet { keys: Box::new(self.key.public().clone()), proof: hex::decode(&m.proof).map_err(|_| broken())? }.to_bytes())
    }

    // ---- messages ----

    fn check(&self, proof: &[u8]) -> Result<(Lock, Roster)> {
        let p = LockProof::from_bytes(proof).map_err(|_| no("the proof of this note cannot be read"))?;
        let sets: Vec<ValidatorSet> = self.data.sets.iter().map(|s| read(s)).collect::<Result<_>>()?;
        if sets.is_empty() { return Err(no("go online once first: this device knows no validators yet")); }
        p.check(&self.genesis, &sets).map_err(isl)
    }
    fn learn_known(&mut self, lock: &Lock, roster: &Roster, keys: &PublicKeys, now_ms: u64) -> Result<()> {
        if keys.commit() != lock.spend_key { return Err(no("these are not the keys of this note")); }
        let l = put(lock);
        if self.data.known.iter().any(|k| k.lock == l) { return Ok(()); }
        if self.data.known.len() >= MAX_KNOWN { self.tidy(now_ms); }
        // Only speed is lost: the payer then sends the whole proof.
        if self.data.known.len() >= MAX_KNOWN { return Ok(()); }
        self.data.known.push(Known { lock: l, keys: put(keys) });
        let r = put(roster);
        if !self.data.rosters.contains(&r) { self.data.rosters.push(r); }
        Ok(())
    }
    fn find(&self, lock: &Hash32) -> Option<(Lock, Roster, PublicKeys)> {
        let (l, k) = self.data.known.iter().find_map(|k| Some((read::<Lock>(&k.lock).ok().filter(|l| l.id == *lock)?, k)))?;
        let r = self.data.rosters.iter().filter_map(|r| read::<Roster>(r).ok()).find(|r| r.island == l.island && r.version == l.roster)?;
        Some((l, r, read(&k.keys).ok()?))
    }
    /// A sale waiting for this keeper's word.
    fn sale_of(&self, lock: &Hash32, challenge: Option<&Hash32>) -> Option<Id> {
        self.data.sales.iter().filter(|s| paid_lock(s).is_some_and(|l| l.id == *lock)).filter_map(sale_id)
            .find(|i| challenge.is_none_or(|c| c.0 == i.0))
    }
    fn hear(&mut self, id: Id, m: Message, now_ms: u64) -> Result<Step> {
        let raw = put(&m);
        let till = self.till(id)?;
        let votes = till.missing().len();
        let r = till.hear(&Real, m, now_ms);
        // A fifth vote after the note's time counts as a vote and still
        // makes no certificate; the screen then keeps saying "waiting".
        if till.missing().len() == votes { r.map_err(isl)?; }
        if let Some(s) = self.data.sales.iter_mut().find(|s| sale_id(s) == Some(id)) {
            if s.heard.len() < 64 && !s.heard.iter().any(|h| h.0 == raw) { s.heard.push((raw, now_ms)); }
        }
        Ok(Step::Sale(self.sale(id)?))
    }

    /// A message from another device. Save both files before sending the
    /// reply.
    pub fn receive(&mut self, seat: Option<&mut Seat>, bytes: &[u8], now_ms: u64) -> Result<(Step, Option<Vec<u8>>)> {
        let m = Message::from_bytes(bytes).map_err(|_| no("not an island message"))?;
        let (lock, roster, spend) = match m {
            Message::Meet { keys, proof } => {
                let (l, r) = self.check(&proof)?;
                self.learn_known(&l, &r, &keys, now_ms)?;
                return Ok((Step::Noted, None));
            }
            Message::Vote(v) => {
                let id = self.sale_of(&v.lock, Some(&v.challenge)).ok_or_else(|| no("a vote about something else"))?;
                return Ok((self.hear(id, Message::Vote(v), now_ms)?, None));
            }
            Message::Conflict(s) => {
                let id = self.sale_of(&s.lock, None).ok_or_else(|| no("an answer about something else"))?;
                return Ok((self.hear(id, Message::Conflict(s), now_ms)?, None));
            }
            Message::Unknown(l) => {
                let id = self.sale_of(&l, None).ok_or_else(|| no("an answer about something else"))?;
                let p = self.row(id)?.paid.as_ref().ok_or(WalletError::Internal("sale"))?;
                let ask = Message::Ask { spend: Box::new(read(&p.spend)?), proof: hex::decode(&p.proof).map_err(|_| broken())? };
                return Ok((Step::Noted, Some(ask.to_bytes())));
            }
            Message::Short(s) => {
                let Some((l, r, k)) = self.find(&s.lock) else { return Ok((Step::Noted, Some(Message::Unknown(s.lock).to_bytes()))) };
                (l, r, s.with(k))
            }
            Message::Ask { spend, proof } => {
                let (l, r) = self.check(&proof)?;
                let id = Id(spend.challenge.0);
                if let Ok(row) = self.row(id) {
                    if row.amount != l.value.micro() { return Err(no("this note is not worth the amount of the sale")); }
                    let new = row.paid.is_none();
                    self.till(id)?.receive(&Real, &l, &r, (*spend).clone(), now_ms).map_err(isl)?;
                    if new {
                        let p = Paid { lock: put(&l), roster: put(&r), spend: put(&*spend), proof: hex::encode(&proof), at_ms: now_ms };
                        if let Some(s) = self.data.sales.iter_mut().find(|s| sale_id(s) == Some(id)) { s.paid = Some(p); }
                    }
                    // The till's own keeper needs no radio.
                    let own = seat.and_then(|s| s.answer(&l, &r, &spend, now_ms).ok());
                    let step = match own {
                        Some(a) => self.hear(id, a, now_ms)?,
                        None => Step::Sale(self.sale(id)?),
                    };
                    return Ok((step, None));
                }
                self.learn_known(&l, &r, &spend.keys, now_ms)?;
                (l, r, *spend)
            }
        };
        let seat = seat.ok_or_else(|| no("this device is not a keeper"))?;
        let a = seat.answer(&lock, &roster, &spend, now_ms)?;
        let id = Id(lock.id.0);
        let step = if matches!(a, Message::Conflict(_)) { Step::Conflict { lock: id } } else { Step::Voted { lock: id } };
        Ok((step, Some(a.to_bytes())))
    }
}

fn owner(a: &str) -> Result<OwnerCommit> { a.parse::<Address>().map(|a| a.commit()).map_err(|_| broken()) }
fn lock_of(m: &Mine) -> Option<Lock> { read(&m.lock).ok() }
fn paid_lock(s: &SaleRow) -> Option<Lock> { read(&s.paid.as_ref()?.lock).ok() }
fn sale_id(s: &SaleRow) -> Option<Id> {
    let r = bhram_island::Request { payee: owner(&s.payee).ok()?, number: read(&s.number).ok()? };
    Some(Id(r.challenge().0))
}

// ---- keeper ----

#[derive(Serialize, Deserialize)]
struct Head {
    version: u32,
    secret: String,
    /// The device's counter when this key was made. A copy of this file
    /// from before the key took its seat has a counter that fits no more.
    base: u64,
    #[serde(default)] seat: Option<(Id, u8)>,
}

/// A keeper key, and once it has a seat the journal that goes with it.
pub struct Seat {
    genesis: GenesisHash,
    head: Head,
    log: Vec<u8>,
    count: u64,
    key: KeyPair,
    keeper: Option<Keeper>,
    pub(crate) disk: Option<[u8; 32]>,
}
fn sign_with(s: &[u8; 32]) -> bhram_island::Result<Box<dyn bhram_island::Sign>> { Ok(Box::new(KeyPair::from_seed(s, KeyRole::Validator)?)) }

impl Seat {
    /// `mark` is what the device's counter says now.
    pub fn new(genesis: GenesisHash, mark: u64) -> Result<Self> {
        let secret = Zeroizing::new(random::<32>()?);
        let head = Head { version: VERSION, secret: hex::encode(*secret), base: mark, seat: None };
        Ok(Self { genesis, key: key(&head.secret, KeyRole::Validator)?, head, log: Vec::new(), count: 0, keeper: None, disk: None })
    }
    pub fn load(genesis: GenesisHash, plain: &[u8], mark: u64, disk: [u8; 32]) -> Result<Self> {
        let n = plain.first_chunk::<4>().map(|n| u32::from_le_bytes(*n) as usize).ok_or_else(broken)?;
        let (h, log) = plain.get(4..).and_then(|p| p.split_at_checked(n)).ok_or_else(broken)?;
        let head: Head = serde_json::from_slice(h).map_err(|_| broken())?;
        if head.version != VERSION { return Err(WalletError::NewerFormat(head.version)); }
        let older = || no("this is an older copy of the keeper's journal; its key must never sign again. Leave the seat and join with a new key");
        let marks = mark.checked_sub(head.base).ok_or_else(older)?;
        let k = key(&head.secret, KeyRole::Validator)?;
        let (keeper, count) = match head.seat {
            None if marks == 0 && log.is_empty() => (None, 0),
            None => return Err(older()),
            Some((island, seat)) => {
                // The power went between the file and the counter right
                // after the first record: the same rule as for later ones.
                let (keeper, good) = Keeper::open(genesis, Hash32(island.0), seat, log, marks.max(u64::from(log_has_one(log))), sign_with).map_err(isl)?;
                if good != log.len() { return Err(broken()); }
                let n = keeper.records();
                (Some(keeper), n)
            }
        };
        Ok(Self { genesis, head, log: log.to_vec(), count, key: k, keeper, disk: Some(disk) })
    }
    pub fn save(&self) -> Result<Zeroizing<Vec<u8>>> {
        let h = Zeroizing::new(serde_json::to_vec(&self.head).map_err(|_| WalletError::Internal("keeper"))?);
        let mut o = Vec::with_capacity(self.log.len().saturating_add(h.len()).saturating_add(4));
        o.extend_from_slice(&u32::try_from(h.len()).map_err(|_| WalletError::Internal("keeper"))?.to_le_bytes());
        o.extend_from_slice(&h);
        o.extend_from_slice(&self.log);
        Ok(Zeroizing::new(o))
    }
    /// What the device's counter has to say after this state was saved.
    pub fn mark(&self) -> u64 { self.head.base.saturating_add(self.count) }
    pub fn key(&self) -> &KeyPair { &self.key }
    pub fn commit(&self) -> OwnerCommit { self.key.commit() }
    pub fn place(&self) -> Option<(Id, u8)> { self.head.seat }

    /// Start the journal for this seat. Save before the chain hears of it.
    pub fn sit(&mut self, island: Id, seat: u8) -> Result<()> {
        if let Some(have) = self.head.seat {
            return if have == (island, seat) { Ok(()) } else { Err(no("this keeper key belongs to another seat; make a new one")) };
        }
        let secret: Zeroizing<Vec<u8>> = Zeroizing::new(hex::decode(&self.head.secret).map_err(|_| broken())?);
        let k = Keeper::create(self.genesis, Hash32(island.0), seat, secret.as_slice().try_into().map_err(|_| broken())?, sign_with,
            &mut Later { log: &mut self.log, count: &mut self.count }).map_err(isl)?;
        self.keeper = Some(k);
        self.head.seat = Some((island, seat));
        Ok(())
    }
    fn answer(&mut self, lock: &Lock, roster: &Roster, spend: &Spend, now_ms: u64) -> Result<Message> {
        if self.log.len() >= FULL { return Err(no("the keeper's journal is full: leave the seat and join with a new key")); }
        let k = self.keeper.as_mut().ok_or_else(|| no("this device has no seat yet"))?;
        let a = k.answer(&Real, lock, roster, spend, now_ms, &mut Later { log: &mut self.log, count: &mut self.count }).map_err(isl)?;
        Ok(match a { Answer::Vote(v) => Message::Vote(v), Answer::Conflict(s) => Message::Conflict(s) })
    }
    pub fn approve(&self, roster: &Roster, seat: u8, key: &OwnerCommit, owner: &OwnerCommit, until_ms: u64) -> Result<String> {
        let k = self.keeper.as_ref().ok_or_else(|| no("this device has no seat yet"))?;
        k.approve(roster, seat, key, owner, until_ms).map(|a| put(&a)).map_err(isl)
    }
    pub fn view(&self, office: Option<Office>) -> KeeperView {
        KeeperView { key: text(&self.commit()), island: self.head.seat.map(|s| s.0), seat: self.head.seat.map(|s| s.1),
            notes: self.keeper.as_ref().map_or(0, Keeper::notes),
            used_permille: (self.log.len() as u64).saturating_mul(1000).div_euclid(FULL as u64), office }
    }
}
/// Only the first record: 4 bytes length, body, 32 bytes checksum.
fn log_has_one(log: &[u8]) -> bool {
    log.first_chunk::<4>().is_some_and(|n| log.len() as u64 == u64::from(u32::from_le_bytes(*n)).saturating_add(36))
}
pub(crate) fn approval(h: &str) -> Result<bhram_island::Approval> {
    hex::decode(h).ok().and_then(|b| Decode::from_bytes(&b).ok()).ok_or_else(|| no("an approval cannot be read"))
}
