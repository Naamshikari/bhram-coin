//! This device's side of offline cash: its own key, its journal, the notes
//! it made and the notes it was given.
//!
//! None of this is in the wallet file. The device's key is made from random
//! bytes on this device, never from the words, and is in no backup: two
//! devices with one key could sign two payments for one note, and an honest
//! person would lose the bond. A restored wallet registers a new device.
//!
//! The file is encrypted with a key made from the words. It is always
//! written before a signature is handed out, with compare-and-swap, so two
//! windows cannot both spend a note.
use crate::error::{Result, WalletError};
use crate::model::{Id, Status};
use crate::words::random;
use bhram_core::{Address, Amount, Decode, Encode, GenesisHash, Hash32, KeyPair, KeyRole, OwnerCommit};
use bhram_ledger::ValidatorSet;
use bhram_offline::ledger::KnownValidators;
use bhram_offline::module::Call;
use bhram_offline::nearby::{self, Answer, Ask, Nearby};
use bhram_offline::number::Ladder;
use bhram_offline::proximity::{self, Distance, Ranging};
use bhram_offline::session::{self, Hello, Invite, Message, Session, Waiting};
use bhram_offline::{Accepted, ChipSigner, FlagStore, HeldNote, Journal, Lot, LotKind, Params, Persist, ProvenLot,
    ReceiverClock, Tier};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub const PARAMS: Params = Params::V1;
const VERSION: u32 = 1;
/// A finished or dead entry is shown this long.
const KEEP_MS: u64 = 60 * 24 * 3_600_000;
const MAX_ENTRIES: usize = 512;
/// An invitation is good for this long.
const WINDOW_MS: u64 = 5 * 60_000;
const MAX_OWN_ASKS: usize = 32;

fn off(e: bhram_offline::Error) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn broken() -> WalletError { WalletError::BadFile("the offline data of this device is damaged") }
fn no(w: &str) -> WalletError { WalletError::NotAllowed(w.into()) }
fn text(c: &OwnerCommit) -> String { Address(*c).to_string() }
fn read<T: Decode>(h: &str) -> Result<T> { hex::decode(h).ok().and_then(|b| T::from_bytes(&b).ok()).ok_or_else(broken) }
fn put(v: &impl Encode) -> String { hex::encode(v.to_bytes()) }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Made on this device and not given to anyone.
    Ready,
    Given,
    Received,
}

/// A note this device made.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Made {
    /// Secret of the moving number. Saved before the chain sees its top.
    ladder: String,
    top: Id,
    value: u64,
    created_ms: u64,
    /// Once it is on chain.
    lot: Option<String>,
    proof: Option<String>,
    given_to: Option<String>,
    #[serde(default)] seen: Seen,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Got { note: String, from: String, at_ms: u64, #[serde(default)] seen: Seen }

/// What the chain last said about a note.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Seen {
    pub shown: bool,
    pub settle_ms: u64,
    pub paid: bool,
    pub contested: bool,
    /// Somebody proved a copy and the money was shared out.
    pub closed: bool,
}

#[derive(Serialize, Deserialize)]
struct Data {
    version: u32,
    seed: String,
    journal: String,
    #[serde(default)] made: Vec<Made>,
    #[serde(default)] got: Vec<Got>,
    /// Validator sets of the last sync.
    #[serde(default)] sets: Vec<String>,
    #[serde(default)] synced_ms: u64,
    /// Everyone the chain has flagged, and where the list ended.
    #[serde(default)] flagged: Vec<String>,
    #[serde(default)] flags_after: Option<Id>,
}

/// One offline note as a screen shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OfflineNote {
    pub id: Id,
    #[serde(with = "crate::amount::micro")]
    pub value: u64,
    pub role: Role,
    /// `draft`: ready to be given. `bonded`: given or received, the chain
    /// does not know yet. `settling`: shown to the chain, paid at that time
    /// unless a copy turns up. `refused`: worth nothing here any more.
    #[serde(flatten)]
    pub status: Status,
    pub with: Option<String>,
    /// Until then it can be handed over.
    pub usable_until_ms: u64,
    /// Received notes: until then this device has to be online to claim
    /// it. After that the money is lost.
    pub claim_before_ms: u64,
    /// Someone proved that this note was copied.
    pub contested: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OfflineInfo {
    pub device: String,
    /// Offline notes are accepted until then; afterwards go online first.
    pub fresh_until_ms: u64,
    pub notes: Vec<OfflineNote>,
}

/// What the chain knows about this wallet's offline account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct OfflineAccount {
    pub opened: bool,
    /// Deposit that backs nothing at the moment.
    #[serde(with = "crate::amount::micro")]
    pub free: u64,
    /// The seven days of a new wallet end here.
    pub can_make_from_ms: u64,
    /// Time of the newest block, which decides about those days.
    pub chain_ms: u64,
    pub device_registered: bool,
    /// Checked security chip: larger notes, longer life.
    pub chip: bool,
    /// This wallet was proven to have copied a note.
    pub flagged: bool,
}

/// The giver sees this after scanning the receiver's invitation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JoinView {
    pub to: String,
    #[serde(with = "crate::amount::micro")]
    pub amount: u64,
    /// Six digits; both screens must show the same.
    pub words: u32,
    pub note: Id,
}
/// The receiver sees this before saying yes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OfferView {
    pub from: String,
    #[serde(with = "crate::amount::micro")]
    pub amount: u64,
    pub words: u32,
    pub note: Id,
    pub claim_before_ms: u64,
    /// The giver's own devices already found this note twice.
    pub warned: bool,
    pub chip: bool,
}

/// What came of a message from the other device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// Receiver: the giver answered. Compare the digits.
    Connected { words: u32 },
    Offered(OfferView),
    /// Giver: the other side said yes; call `give`.
    Accepted,
    Refused,
    /// Receiver: the money is here, bonded. Send the receipt back.
    Received(OfflineNote),
    /// Giver: the receiver confirmed.
    Delivered,
    /// The other device's token for measuring the distance. Empty: it
    /// cannot measure.
    Token { token: Vec<u8> },
    /// Nothing to show.
    Noted,
}

enum Talk {
    Waiting(Box<Waiting>),
    Receiver { s: Box<Session>, offer: Option<Box<HeldNote>>, said_yes: bool },
    Giver { s: Box<Session>, made: Id, agreed: bool },
}

pub struct Phone {
    genesis: GenesisHash,
    key: KeyPair,
    journal: Journal,
    data: Data,
    /// Digest of the file this is based on; None: not on disk yet.
    pub(crate) disk: Option<[u8; 32]>,
    talk: Option<Talk>,
    chip: Option<Box<dyn ChipSigner>>,
    /// Questions about notes this device offered itself. It never answers
    /// those: it would call itself a second phone.
    own_asks: Vec<Ask>,
}

/// Collects the journal; the caller writes the file before anything that
/// was signed leaves this module.
struct Later;
impl Persist for Later { fn save(&mut self, _: &[u8]) -> bhram_offline::Result<()> { Ok(()) } }

impl Phone {
    pub fn new(genesis: GenesisHash) -> Result<Self> {
        let seed = Zeroizing::new(random::<32>()?);
        let key = device_key(&seed)?;
        let journal = Journal::new(key.commit());
        let data = Data { version: VERSION, seed: hex::encode(*seed), journal: put(&journal), made: vec![], got: vec![],
            sets: vec![], synced_ms: 0, flagged: vec![], flags_after: None };
        Ok(Self { genesis, key, journal, data, disk: None, talk: None, chip: None, own_asks: vec![] })
    }

    pub fn load(genesis: GenesisHash, plain: &[u8], disk: [u8; 32]) -> Result<Self> {
        let data: Data = serde_json::from_slice(plain).map_err(|_| broken())?;
        if data.version != VERSION { return Err(WalletError::NewerFormat(data.version)); }
        let seed: Zeroizing<Vec<u8>> = Zeroizing::new(hex::decode(&data.seed).map_err(|_| broken())?);
        let key = device_key(seed.as_slice().try_into().map_err(|_| broken())?)?;
        let journal: Journal = read(&data.journal)?;
        if journal.diary().device != key.commit() { return Err(broken()); }
        Ok(Self { genesis, key, journal, data, disk: Some(disk), talk: None, chip: None, own_asks: vec![] })
    }

    pub fn save(&mut self) -> Result<Zeroizing<Vec<u8>>> {
        self.data.journal = put(&self.journal);
        serde_json::to_vec(&self.data).map(Zeroizing::new).map_err(|_| WalletError::Internal("offline data"))
    }

    pub fn set_chip(&mut self, chip: Option<Box<dyn ChipSigner>>) { self.chip = chip; }
    pub fn device(&self) -> OwnerCommit { self.key.commit() }
    pub fn key(&self) -> &KeyPair { &self.key }

    // ---- what goes on chain ----

    /// Prepare a new note. Save before using the answer.
    pub fn make(&mut self, owner: OwnerCommit, value: u64, now_ms: u64) -> Result<Call> {
        if self.data.made.len() >= MAX_ENTRIES { return Err(no("too many offline notes on this device")); }
        let secret = Zeroizing::new(random::<32>()?);
        let ladder = Ladder::new(*secret).top();
        self.data.made.push(Made { ladder: hex::encode(*secret), top: Id(ladder.0), value, created_ms: now_ms, lot: None,
            proof: None, given_to: None, seen: Seen::default() });
        Ok(Call::Issue { owner, device: self.device(), kind: LotKind::Note, value: micro(value)?, ladder })
    }

    /// Claim a received note, or take back one of our own that was never
    /// given. Save before using the answer.
    pub fn claim(&mut self, note: Id, payout: OwnerCommit) -> Result<Call> {
        let id = Hash32(note.0);
        let held = self.held(note)?;
        let known = self.known()?;
        let chain = bhram_offline::verify_held(&PARAMS, &self.genesis, &held, &known).map_err(off)?;
        // Our own note: as it was made. A received one: as this device is
        // registered, which the caller knows and sets with `set_chip`.
        let chip = if self.made(note).is_ok() { chip_for(self.chip.as_deref(), &held.note.lot)? } else { self.chip.as_deref() };
        let hop = self.journal.redeem(&self.genesis, &chain, &id, payout, &self.key, chip, &mut Later)
            .map_err(off)?;
        Ok(Call::Redeem { note: id, hops: held.hops, claim: Some(Box::new(hop)) })
    }

    fn held(&self, note: Id) -> Result<HeldNote> {
        if let Some(g) = self.data.got.iter().map(|g| read::<HeldNote>(&g.note)).find(|h| matches!(h, Ok(h) if h.note.lot.id.0 == note.0)) {
            return g;
        }
        let m = self.made(note)?;
        if m.given_to.is_some() { return Err(no("this note was already given to someone")); }
        Ok(HeldNote { note: proven(m)?, hops: vec![], relays: vec![] })
    }
    fn made(&self, note: Id) -> Result<&Made> {
        self.data.made.iter().find(|m| lot_of(m).is_some_and(|l| l.id.0 == note.0)).ok_or_else(|| no("this device has no such offline note"))
    }

    // ---- news from the chain ----

    pub fn wants_flags_after(&self) -> Option<Id> { self.data.flags_after }
    /// Notes whose state on chain matters.
    pub fn open_notes(&self) -> Vec<Id> {
        self.data.made.iter().filter(|m| !over(&m.seen)).filter_map(|m| lot_of(m).map(|l| Id(l.id.0)))
            .chain(self.data.got.iter().filter(|g| !over(&g.seen)).filter_map(|g| read::<HeldNote>(&g.note).ok().map(|h| Id(h.note.lot.id.0))))
            .collect()
    }
    pub fn lacks_proof(&self, lot: Id) -> bool {
        !self.data.made.iter().any(|m| m.proof.is_some() && lot_of(m).is_some_and(|l| l.id.0 == lot.0))
    }
    /// A lot of this wallet, with the certificate for it.
    pub fn learn_lot(&mut self, lot: &Lot, certificate: &[u8]) {
        if lot.device != self.device() { return; }
        if let Some(m) = self.data.made.iter_mut().find(|m| m.top.0 == lot.ladder.0) {
            m.lot = Some(put(lot));
            m.proof = Some(hex::encode(certificate));
        }
    }
    pub fn seen(&self, note: Id) -> Seen {
        self.data.made.iter().find(|m| lot_of(m).is_some_and(|l| l.id.0 == note.0)).map(|m| m.seen.clone())
            .or_else(|| self.data.got.iter().find(|g| read::<HeldNote>(&g.note).is_ok_and(|h| h.note.lot.id.0 == note.0)).map(|g| g.seen.clone()))
            .unwrap_or_default()
    }
    pub fn learn_state(&mut self, note: Id, seen: &Seen) {
        for m in &mut self.data.made { if lot_of(m).is_some_and(|l| l.id.0 == note.0) { m.seen = seen.clone(); } }
        for g in &mut self.data.got {
            if read::<HeldNote>(&g.note).is_ok_and(|h| h.note.lot.id.0 == note.0) { g.seen = seen.clone(); }
        }
    }
    pub fn learn_flags(&mut self, who: &[OwnerCommit], last: Option<Id>) {
        for w in who { let t = text(w); if !self.data.flagged.contains(&t) { self.data.flagged.push(t); } }
        if last.is_some() { self.data.flags_after = last; }
    }
    /// Everything above came from a certified state no older than this.
    pub fn synced(&mut self, set: &ValidatorSet, now_ms: u64) {
        let s = put(set);
        self.data.sets.retain(|x| *x != s);
        self.data.sets.push(s);
        let extra = self.data.sets.len().saturating_sub(bhram_offline::ledger::MAX_SETS);
        self.data.sets.drain(..extra);
        self.data.synced_ms = now_ms;
        let old = |t: u64| now_ms.saturating_sub(t) > KEEP_MS;
        // A note that never came on chain within a day never will.
        self.data.made.retain(|m| !old(m.created_ms) && (m.lot.is_some() || now_ms.saturating_sub(m.created_ms) < 24 * 3_600_000));
        self.data.got.retain(|g| !old(g.at_ms));
    }

    fn known(&self) -> Result<KnownValidators> {
        Ok(KnownValidators { genesis: self.genesis, sets: self.data.sets.iter().map(|s| read(s)).collect::<Result<_>>()? })
    }
    fn flags(&self) -> Result<FlagStore> {
        let mut f = FlagStore::default();
        let who: Vec<OwnerCommit> = self.data.flagged.iter().filter_map(|a| a.parse::<Address>().ok()).map(|a| a.commit()).collect();
        f.sync(who).map_err(off)?;
        Ok(f)
    }
    fn clock(&self, now_ms: u64) -> ReceiverClock { ReceiverClock { now_ms, last_sync_ms: self.data.synced_ms } }

    // ---- looking ----

    pub fn info(&self, now_ms: u64) -> OfflineInfo {
        let mut notes: Vec<OfflineNote> = self.data.made.iter().filter_map(|m| {
            let l = lot_of(m)?;
            let role = if m.given_to.is_some() { Role::Given } else { Role::Ready };
            Some(view(&l, role, m.given_to.clone(), &m.seen, now_ms))
        }).collect();
        notes.extend(self.data.got.iter().filter_map(|g| {
            let h: HeldNote = read(&g.note).ok()?;
            Some(view(&h.note.lot, Role::Received, Some(g.from.clone()), &g.seen, now_ms))
        }));
        OfflineInfo { device: text(&self.device()), notes,
            fresh_until_ms: if self.data.synced_ms == 0 { 0 } else { self.data.synced_ms.saturating_add(PARAMS.fresh_ms) } }
    }

    // ---- handing over ----

    /// Receiver, first step: what the giver scans.
    pub fn invite(&mut self, value: u64, now_ms: u64) -> Result<Vec<u8>> {
        self.clock(now_ms).check_fresh(&PARAMS).map_err(off)?;
        let r = Zeroizing::new(random::<128>()?);
        let w = session::invite(&self.genesis, &self.key, micro(value)?, now_ms, now_ms.saturating_add(WINDOW_MS), &r).map_err(off)?;
        let bytes = w.invite().to_bytes();
        self.talk = Some(Talk::Waiting(Box::new(w)));
        Ok(bytes)
    }

    /// Giver, first step: read the invitation and answer with two messages
    /// to send in this order. Nothing is given yet.
    pub fn join(&mut self, invite: &[u8], now_ms: u64) -> Result<(JoinView, Vec<Vec<u8>>)> {
        let i = Invite::from_bytes(invite).map_err(|_| no("this is not an offline payment request"))?;
        i.verify(&self.genesis).map_err(off)?;
        if now_ms > i.until_ms || now_ms.saturating_add(bhram_offline::params::CLOCK_TOLERANCE_MS) < i.from_ms {
            return Err(no("this request is out of date, or a clock is wrong"));
        }
        let value = i.value.micro();
        let to = text(&i.receiver());
        let m = self.data.made.iter().find(|m| m.value == value && !over(&m.seen) && m.proof.is_some()
            // The same receiver again: the first try broke off.
            && m.given_to.as_ref().is_none_or(|g| *g == to)
            && lot_of(m).is_some_and(|l| value <= PARAMS.age_limit(l.tier, now_ms.saturating_sub(l.issued_ms))))
            .ok_or_else(|| no("there is no offline note of exactly this amount ready on this device; make one while online"))?;
        let held = HeldNote { note: proven(m)?, hops: vec![], relays: vec![] };
        let note = Id(held.note.lot.id.0);
        let (hello, mut s) = session::hello(&self.genesis, &self.key, &i, &Zeroizing::new(random::<80>()?)).map_err(off)?;
        let offer = s.seal(&Message::Offer { held: Box::new(held), relay: None, warned: false }).map_err(off)?;
        let v = JoinView { to, amount: value, words: s.words(), note };
        if self.own_asks.len() >= MAX_OWN_ASKS { self.own_asks.remove(0); }
        self.own_asks.push(s.ask(&Hash32(note.0)));
        self.talk = Some(Talk::Giver { s: Box::new(s), made: note, agreed: false });
        Ok((v, vec![hello.to_bytes(), offer]))
    }

    /// Any message from the other device. If this changed anything that
    /// must survive, the second value is true: save before going on.
    pub fn receive(&mut self, bytes: &[u8], now_ms: u64) -> Result<(Step, Option<Vec<u8>>, bool)> {
        let talk = self.talk.take().ok_or_else(|| no("no offline payment is going on"))?;
        match talk {
            Talk::Waiting(w) => {
                let h = match Hello::from_bytes(bytes) {
                    Ok(h) => h,
                    // Noise on the radio must not end the payment.
                    Err(_) => { self.talk = Some(Talk::Waiting(w)); return Err(no("this message belongs to something else")); }
                };
                let s = w.finish(&self.genesis, &h).map_err(off)?;
                let words = s.words();
                self.talk = Some(Talk::Receiver { s: Box::new(s), offer: None, said_yes: false });
                Ok((Step::Connected { words }, None, false))
            }
            Talk::Receiver { mut s, mut offer, said_yes } => {
                let r = self.as_receiver(&mut s, &mut offer, said_yes, bytes, now_ms);
                self.talk = Some(Talk::Receiver { s, offer, said_yes });
                r
            }
            Talk::Giver { mut s, made, mut agreed } => {
                let m = s.open(bytes).map_err(off);
                let r = match m {
                    Ok(Message::Accept) => { agreed = true; Ok((Step::Accepted, None, false)) }
                    Ok(Message::Refuse) => Ok((Step::Refused, None, false)),
                    Ok(Message::Receipt(_)) => Ok((Step::Delivered, None, false)),
                    Ok(Message::RangingToken(token)) => Ok((Step::Token { token }, None, false)),
                    Ok(_) => Ok((Step::Noted, None, false)),
                    Err(e) => Err(e),
                };
                self.talk = Some(Talk::Giver { s, made, agreed });
                r
            }
        }
    }

    fn as_receiver(&mut self, s: &mut Session, offer: &mut Option<Box<HeldNote>>, said_yes: bool, bytes: &[u8], now_ms: u64)
        -> Result<(Step, Option<Vec<u8>>, bool)> {
        let known = self.known()?;
        let flags = self.flags()?;
        let clock = self.clock(now_ms);
        match s.open(bytes).map_err(off)? {
            Message::Offer { held, warned, .. } => {
                let giver = s.giver.commit();
                self.journal.check_offer(&PARAMS, &self.genesis, &clock, &held, &giver, &known, &flags).map_err(off)?;
                let l = &held.note.lot;
                if l.value != s.value() { return Err(no("the note has a different amount than was asked for")); }
                let v = OfferView { from: text(&l.owner), amount: l.value.micro(), words: s.words(), note: Id(l.id.0),
                    claim_before_ms: PARAMS.deadline(l.tier, l.issued_ms), warned, chip: l.tier == Tier::Chip };
                *offer = Some(held);
                Ok((Step::Offered(v), None, false))
            }
            Message::Deliver(hop) => {
                let mut held = offer.clone().filter(|_| said_yes).ok_or_else(|| no("this payment was not agreed to"))?;
                held.hops.push(*hop);
                let mine = *s.invitation();
                let a = self.journal.accept(&PARAMS, &self.genesis, &clock, &held, &mine, &known, &flags, &mut Later).map_err(off)?;
                let (chain, new) = match a { Accepted::New(c) => (c, true), Accepted::Again(c) => (c, false) };
                let l = held.note.lot.clone();
                let from = text(&l.owner);
                if new { self.data.got.push(Got { note: put(&*held), from: from.clone(), at_ms: now_ms, seen: Seen::default() }); }
                let receipt = s.seal(&Message::Receipt(chain.tip)).map_err(off)?;
                Ok((Step::Received(view(&l, Role::Received, Some(from), &Seen::default(), now_ms)), Some(receipt), true))
            }
            Message::RangingToken(token) => Ok((Step::Token { token }, None, false)),
            _ => Ok((Step::Noted, None, false)),
        }
    }

    /// Receiver: yes or no to the offer.
    pub fn answer(&mut self, yes: bool) -> Result<Vec<u8>> {
        let Some(Talk::Receiver { s, offer: Some(_), said_yes }) = &mut self.talk else { return Err(no("there is no offer to answer")) };
        *said_yes = yes;
        s.seal(if yes { &Message::Accept } else { &Message::Refuse }).map_err(off)
    }

    /// Giver, last step: sign the note over. From here on it belongs to
    /// this receiver and nobody else, whether the message arrives or not.
    /// Save before sending the answer.
    pub fn give(&mut self, now_ms: u64) -> Result<Vec<u8>> {
        let Some(Talk::Giver { s, made, agreed: true }) = &mut self.talk else { return Err(no("the other side has not agreed yet")) };
        let note = *made;
        let m = self.data.made.iter_mut().find(|m| lot_of(m).is_some_and(|l| l.id.0 == note.0)).ok_or_else(broken)?;
        let lot = lot_of(m).ok_or_else(broken)?;
        let secret: Zeroizing<Vec<u8>> = Zeroizing::new(hex::decode(&m.ladder).map_err(|_| broken())?);
        let ladder = Ladder::new(secret.as_slice().try_into().map_err(|_| broken())?);
        let chain = bhram_offline::verify_chain(&PARAMS, &self.genesis, &lot, &[], |_| None).map_err(off)?;
        let chip = chip_for(self.chip.as_deref(), &lot)?;
        let hop = self.journal.pay(&self.genesis, &chain, &lot.id, &lot, &ladder, s.invitation(), now_ms, &self.key,
            chip, &mut Later).map_err(off)?;
        m.given_to = Some(text(&s.invitation().receiver));
        s.seal(&Message::Deliver(Box::new(hop))).map_err(off)
    }

    pub fn hang_up(&mut self) { self.talk = None; }

    // ---- a second phone with the same note ----

    /// Receiver, once there is an offer: ask this into the room.
    pub fn nearby_question(&self) -> Option<Vec<u8>> {
        match &self.talk { Some(Talk::Receiver { s, offer: Some(h), .. }) => Some(s.ask(&h.note.lot.id).to_bytes()), _ => None }
    }
    /// Any phone: what to say to such a question. None: not about a note
    /// made here, or asked by the very person this device gives it to.
    pub fn nearby_reply(&self, question: &[u8]) -> Result<Option<Vec<u8>>> {
        let Ok(ask) = Ask::from_bytes(question) else { return Ok(None) };
        if self.own_asks.contains(&ask) { return Ok(None); }
        // Also for a note that was already given: whoever offers it now has
        // a copy.
        let Some(l) = self.data.made.iter().filter_map(lot_of).find(|l| ask.is_about(&l.id)) else { return Ok(None) };
        Ok(Some(nearby::answer(&l.id, &ask, random::<16>()?, &self.key).map_err(off)?.to_bytes()))
    }
    /// Receiver: does this answer prove that another phone holds the
    /// giver's key for this note?
    pub fn nearby_is_copy(&self, answer: &[u8]) -> bool {
        let (Some(Talk::Receiver { s, offer: Some(h), .. }), Ok(a)) = (&self.talk, Answer::from_bytes(answer)) else { return false };
        let id = &h.note.lot.id;
        nearby::judge(id, &s.ask(id), &s.giver, &s.givers_phone, &[a]) == Nearby::SecondPhone
    }

    fn session(&self) -> Option<&Session> {
        match &self.talk { Some(Talk::Giver { s, .. } | Talk::Receiver { s, .. }) => Some(s), _ => None }
    }
    /// Key of the frames of the running payment, for the radio layer.
    pub fn frame_key(&self) -> Option<[u8; 32]> { self.session().map(|s| *s.frame_key()) }
    /// Key for measuring the distance, where the platform lets us set one.
    pub fn ranging_key(&self) -> Option<[u8; 16]> { self.session().map(|s| *s.uwb_key()) }
    pub fn token(&mut self, token: Vec<u8>) -> Result<Vec<u8>> {
        match &mut self.talk {
            Some(Talk::Giver { s, .. } | Talk::Receiver { s, .. }) => s.seal(&Message::RangingToken(token)).map_err(off),
            _ => Err(no("the other device has not answered yet")),
        }
    }
    /// The only source of the word "near". `report`: from this device's own
    /// radio; its `session` is filled in here.
    pub fn how_far(&self, report: Option<Ranging>, now_ms: u64) -> Distance {
        self.session().map_or(Distance::NotChecked, |s| {
            let r = report.map(|r| Ranging { session: s.id(), ..r });
            proximity::judge(s, r.as_ref(), now_ms)
        })
    }
}

/// A hop signed with the wrong keys is worthless and cannot be signed again.
fn chip_for<'a>(chip: Option<&'a dyn ChipSigner>, lot: &Lot) -> Result<Option<&'a dyn ChipSigner>> {
    match (chip, &lot.chip) {
        (_, None) => Ok(None),
        (Some(c), Some(_)) => Ok(Some(c)),
        (None, Some(_)) => Err(no("this note needs this device's security chip")),
    }
}
fn device_key(seed: &[u8; 32]) -> Result<KeyPair> { KeyPair::from_seed(seed, KeyRole::Wallet).map_err(|_| WalletError::Internal("device key")) }
fn micro(v: u64) -> Result<Amount> { Amount::from_micro(v).map_err(|_| WalletError::BadAmount("more than can ever exist")) }
fn lot_of(m: &Made) -> Option<Lot> { read(m.lot.as_deref()?).ok() }
fn proven(m: &Made) -> Result<ProvenLot> {
    let proof = m.proof.as_deref().ok_or_else(|| no("this note is not on the chain yet; refresh first"))?;
    Ok(ProvenLot { lot: lot_of(m).ok_or_else(broken)?, proof: hex::decode(proof).map_err(|_| broken())? })
}
fn over(s: &Seen) -> bool { s.paid || s.closed }

fn view(l: &Lot, role: Role, with: Option<String>, seen: &Seen, now_ms: u64) -> OfflineNote {
    let life = PARAMS.tier(l.tier).zero_ms;
    let usable = (0..=life.div_euclid(60_000)).rev().map(|m| m.saturating_mul(60_000))
        .find(|a| l.value.micro() <= PARAMS.age_limit(l.tier, *a)).unwrap_or(0);
    let claim_before_ms = PARAMS.deadline(l.tier, l.issued_ms);
    let status = if seen.paid && !seen.closed { Status::Final { height: 0, time_ms: seen.settle_ms } }
        else if seen.closed { Status::Refused { by: None } }
        else if seen.settle_ms > 0 { Status::Settling { until_ms: seen.settle_ms } }
        else if now_ms >= claim_before_ms { Status::Refused { by: None } }
        else if role == Role::Ready { Status::Draft }
        else { Status::Bonded };
    OfflineNote { id: Id(l.id.0), value: l.value.micro(), role, status, with, usable_until_ms: l.issued_ms.saturating_add(usable),
        claim_before_ms, contested: seen.contested }
}

