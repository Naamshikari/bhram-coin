//! Island notes in the open wallet: the two files of this device, what it
//! asks of the chain, and the messages of a payment.
use super::*;
use crate::island::{approval, Desk, IslandNote, IslandView, KeeperView, Office, PayView, Round, Sale, Seat, SeatView, Seen, Step, PARAMS};
use crate::model::ModuleCall;
use crate::vault::{open_local, seal_local};
use bhram_core::hash::tagged_hash;
use bhram_core::{Address, Amount, Decode, Hash32, KeyPair, OwnerCommit};
use bhram_island::module::{self, Call, IslandRec, KeeperRec, NoteRec, PayerRec};
use bhram_island::params::KEEPERS;
use bhram_island::Roster;

/// Notes of this wallet looked at in one refresh; the next one goes on.
const MAX_LOCKS: u64 = 64;

fn owner(a: &str) -> Result<OwnerCommit> {
    a.parse::<Address>().map(|a| a.commit()).map_err(|e| WalletError::BadAddress(e.to_string()))
}
fn no<T>(w: impl Into<String>) -> Result<T> { Err(WalletError::NotAllowed(w.into())) }
fn text(c: OwnerCommit) -> String { Address(c).to_string() }
fn micro(v: u64) -> Result<Amount> { Amount::from_micro(v).map_err(|_| WalletError::BadAmount("more than can ever exist")) }
fn coins(v: u64) -> String { crate::amount::format(v) }

/// What an island action brings to the chain besides the fee.
#[derive(Default)]
pub(super) struct Terms {
    pub deposit: Option<u64>,
    /// Paid out at once: a claim with five votes.
    pub income: u64,
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    fn island_box(&self, what: &str) -> Result<(Zeroizing<[u8; 32]>, Vec<u8>)> {
        let s = self.open_session()?;
        Ok((Zeroizing::new(tagged_hash("wallet-island-file", &[s.secret.bytes(), what.as_bytes()])),
            format!("bhram-{what}/{}/{}", s.vault.network(), s.vault.address()).into_bytes()))
    }
    fn island_net(&self) -> Result<bhram_core::GenesisHash> {
        self.protocol.offline().ok_or_else(|| WalletError::NotAllowed("this network has no islands".into()))
    }
    async fn island_file(&self, slot: Slot, what: &str) -> Result<Option<(Zeroizing<Vec<u8>>, [u8; 32])>> {
        let (key, about) = self.island_box(what)?;
        let Some(b) = self.storage.load(slot).await.map_err(storage)? else { return Ok(None) };
        // Never overwritten: it may be the only copy of another wallet's.
        let plain = open_local(&key, &about, &b).ok_or_else(|| WalletError::NotAllowed(
            "this device holds the island notes or keeper of another wallet; open that wallet first".into()))?;
        Ok(Some((plain, digest(&b))))
    }

    /// Payer and till of this device; made on first use.
    async fn desk(&mut self) -> Result<&mut Desk> {
        if self.desk.is_none() {
            let g = self.island_net()?;
            self.desk = Some(match self.island_file(Slot::Island, "island").await? {
                None => Desk::new(g)?,
                Some((plain, disk)) => Desk::load(g, &plain, disk)?,
            });
        }
        self.desk.as_mut().ok_or(WalletError::Internal("island side"))
    }
    /// This device's keeper, if it is one.
    async fn seat(&mut self) -> Result<Option<&mut Seat>> {
        if self.seat.is_none() {
            let g = self.island_net()?;
            if let Some((plain, disk)) = self.island_file(Slot::Keeper, "keeper").await? {
                let mark = self.counter().await?;
                self.seat = Some(Seat::load(g, &plain, mark, disk)?);
            }
        }
        Ok(self.seat.as_mut())
    }
    async fn counter(&self) -> Result<u64> {
        self.storage.mark().await.map_err(storage)?.ok_or_else(|| WalletError::NotAllowed(
            "this device has no counter that a restore does not touch, so it cannot be a keeper".into()))
    }

    async fn swap_file(&mut self, slot: Slot, what: &str, plain: &[u8], old: Option<[u8; 32]>) -> Result<[u8; 32]> {
        let (key, about) = self.island_box(what)?;
        let bytes = seal_local(&key, &about, plain)?;
        if bytes.len() > crate::vault::MAX_FILE_BYTES { return no("the island file of this device is full"); }
        match self.storage.swap(slot, old.map_or(Expect::Nothing, Expect::Digest), &bytes).await {
            Ok(Swap::Done) => Ok(digest(&bytes)),
            Ok(Swap::Conflict) => Err(WalletError::ChangedElsewhere),
            Err(e) => Err(storage(e)),
        }
    }
    /// If it is not certain that the file is written, forget what is in
    /// memory: nothing signed may leave.
    async fn save_desk(&mut self) -> Result<()> {
        let Some(d) = self.desk.take() else { return Ok(()) };
        let new = self.swap_file(Slot::Island, "island", &d.save()?, d.disk).await?;
        self.desk = Some(d);
        if let Some(d) = &mut self.desk { d.disk = Some(new); }
        Ok(())
    }
    /// File first, counter second, and only then may a vote leave.
    async fn save_seat(&mut self) -> Result<()> {
        let Some(mut s) = self.seat.take() else { return Ok(()) };
        s.disk = Some(self.swap_file(Slot::Keeper, "keeper", &s.save()?, s.disk).await?);
        self.storage.set_mark(s.mark()).await.map_err(storage)?;
        self.seat = Some(s);
        Ok(())
    }

    async fn island_rec<T: Decode>(&self, trust: &mut String, key: Hash32) -> Result<Option<T>> {
        self.chain.island_record(trust, Id(key.0)).await?
            .map(|b| T::from_bytes(&b).map_err(|_| WalletError::BadNode("an island record that cannot be read".into()))).transpose()
    }
    fn trust(&self) -> Result<String> { Ok(self.open_session()?.state.trust.clone()) }

    // ---- on the chain ----

    pub(super) async fn sync_island(&mut self) -> Result<()> {
        // Devices that never used it do not get a file from looking.
        if self.protocol.offline().is_none()
            || (self.desk.is_none() && self.storage.load(Slot::Island).await.map_err(storage)?.is_none()) { return Ok(()); }
        self.desk().await?;
        let genesis = self.island_net()?;
        let now = self.clock.now_ms();
        let me = owner(&self.info()?.address)?;
        let mut trust = self.trust()?;
        let payer: Option<PayerRec> = self.island_rec(&mut trust, module::payer_key(&me)).await?;
        let Some(set) = self.chain.validators_now(&mut trust).await? else { return Ok(()) };
        let Some(desk) = self.desk.as_mut() else { return Ok(()) };
        let first = desk.looked().saturating_add(1);
        let last = payer.map_or(0, |p| p.locks).min(desk.looked().saturating_add(MAX_LOCKS));
        let mut wanted: Vec<Id> = (first..=last).map(|n| Id(module::lock_id(&genesis, &me, n).0)).collect();
        wanted.extend(desk.old_proofs(&set));
        for id in wanted {
            // None: closed already, before this device ever saw it.
            if let Some(p) = self.chain.island_proof(&mut trust, id).await? { desk.learn_note(&p, &set, now)?; }
        }
        desk.looked_up_to(last);
        let read = |b: Option<Vec<u8>>| b.map(|b| NoteRec::from_bytes(&b).map_err(|_| WalletError::BadNode("an island record that cannot be read".into()))).transpose();
        for id in desk.open_notes() {
            let r = read(self.chain.island_record(&mut trust, Id(module::note_key(&Hash32(id.0)).0)).await?)?;
            if r.is_none_or(|r| r.certified.is_some()) { desk.close_note(id); }
        }
        for (sale, lock) in desk.open_sales() {
            let was = desk.sale_seen(sale);
            let seen = match read(self.chain.island_record(&mut trust, Id(module::note_key(&Hash32(lock.0)).0)).await?)? {
                Some(r) => {
                    let claimed = r.claims.iter().any(|c| c.challenge.0 == sale.0);
                    Seen { claimed, paid: r.certified.is_some_and(|w| w.challenge.0 == sale.0), alone: claimed && r.claims.len() == 1 && !r.copied, closed: false }
                }
                None => Seen { closed: true, paid: was.alone, ..was },
            };
            desk.learn_sale(sale, seen);
        }
        desk.synced(&set, now);
        self.open_session()?;
        self.session_mut()?.state.trust = trust;
        self.save_desk().await
    }

    /// Refuses what the chain would refuse today, and says what the action
    /// brings.
    pub(super) async fn island_terms(&mut self, a: &Action) -> Result<Terms> {
        let mut t = Terms::default();
        match a {
            Action::IslandOpen { keepers, bond, cap, fee_ppm } => {
                let mut k: Vec<OwnerCommit> = keepers.iter().map(|k| owner(k)).collect::<Result<_>>()?;
                k.sort();
                k.dedup();
                if keepers.len() != KEEPERS || k.len() != KEEPERS { return no("seven different keeper keys are needed"); }
                if *bond < PARAMS.min_keeper_bond { return no(format!("each keeper has to put up at least {}", coins(PARAMS.min_keeper_bond))); }
                if *cap == 0 || *cap > bond.saturating_mul(PARAMS.cap_ratio) { return no(format!("the notes of the island can be worth up to {} together", coins(bond.saturating_mul(PARAMS.cap_ratio)))); }
                if u64::from(*fee_ppm) > PARAMS.max_fee_ppm { return no("the keepers' fee can be at most half a percent"); }
            }
            Action::IslandJoin { island, seat, approvals } => {
                let mut trust = self.trust()?;
                let key = match self.seat().await? {
                    None => return no("make a keeper key on this device first"),
                    Some(s) if s.place().is_some_and(|p| p != (*island, *seat)) => return no("this keeper key belongs to another seat; make a new one"),
                    Some(s) => s.commit(),
                };
                let r = self.need_island(&mut trust, *island).await?;
                if self.island_rec::<KeeperRec>(&mut trust, module::keeper_key(&key)).await?.is_some() { return no("a keeper key is used only once; make a new one"); }
                let Some(s) = r.seats.get(usize::from(*seat)) else { return no("no such seat"); };
                if s.taken { return no("this seat is taken"); }
                if r.roster == 0 && s.keeper != key { return no("this seat was given to another key"); }
                if approvals.len() != if r.roster == 0 { 0 } else { bhram_island::params::QUORUM } { return no("five keepers have to approve a newcomer; the first seven need nobody"); }
                for x in approvals { approval(x)?; }
                t.deposit = Some(r.bond.micro());
            }
            Action::IslandLeave { keeper } | Action::IslandCollect { keeper } => {
                let mut trust = self.trust()?;
                let Some(k) = self.island_rec::<KeeperRec>(&mut trust, module::keeper_key(&owner(keeper)?)).await? else { return no("no such keeper"); };
                if k.owner != owner(&self.info()?.address)? { return no("this keeper belongs to another wallet"); }
                let (_, now) = self.chain.tip(&mut trust).await?;
                if matches!(a, Action::IslandLeave { .. }) {
                    if k.slashed || k.free_ms != 0 { return no("this keeper is not in office"); }
                } else {
                    let bond = if k.free_ms != 0 && now >= k.free_ms { k.bond.micro() } else { 0 };
                    t.income = k.earned.micro().saturating_add(bond);
                    if t.income == 0 { return no("there is nothing to collect yet"); }
                }
            }
            Action::IslandLock { island, amount, fallback, minutes } => {
                let mut trust = self.trust()?;
                let r = self.need_island(&mut trust, *island).await?;
                if !(PARAMS.min_note..=PARAMS.max_note).contains(amount) {
                    return Err(WalletError::BadAmount("an island note can be 1 to 25 BHRAM"));
                }
                let ms = u64::from(*minutes).saturating_mul(60_000);
                if ms == 0 || ms > PARAMS.max_spend_ms { return no("a note can be paid for one minute to seven days"); }
                if r.roster == 0 || r.seats.iter().any(|s| !s.taken) { return no("this island has an empty seat; no note can be locked to it now"); }
                if r.locked.micro().saturating_add(*amount) > r.cap.micro() { return no("this island is full"); }
                let me = owner(&self.info()?.address)?;
                let p: Option<PayerRec> = self.island_rec(&mut trust, module::payer_key(&me)).await?;
                let (_, now) = self.chain.tip(&mut trust).await?;
                if p.is_some_and(|p| p.flagged) { return no("this wallet was proven to have copied an island note"); }
                if *fallback {
                    let from = p.map_or(u64::MAX, |p| p.since_ms.saturating_add(PARAMS.wallet_age_ms));
                    if now < from { return no("a note with a fallback is possible seven days after this wallet's first island note"); }
                }
                let v = micro(*amount)?;
                let isl = module::Islands::new(PARAMS);
                let bad = |_| WalletError::BadAmount("too large");
                t.deposit = Some(amount.saturating_add(isl.keeper_fee(&r, v).map_err(bad)?.micro()).saturating_add(isl.bond_for(v, *fallback).map_err(bad)?.micro()));
            }
            Action::IslandClaim { sale } => {
                let d = self.desk().await?;
                let s = d.sale(*sale)?;
                d.claim(*sale)?;
                if d.certified(*sale)? { t.income = s.amount; }
            }
            Action::IslandReport { sale } => { self.desk().await?.report(*sale)?; }
            _ => {}
        }
        Ok(t)
    }
    async fn need_island(&self, trust: &mut String, id: Id) -> Result<IslandRec> {
        self.island_rec(trust, module::island_key(&Hash32(id.0))).await?.ok_or_else(|| WalletError::NotAllowed("no such island".into()))
    }

    /// The ledger call behind an island action. Whatever this device has to
    /// keep is on disk before the chain can know it.
    pub(super) async fn island_call(&mut self, a: &Action, deposit: u64, fee_from_note: Option<u64>) -> Result<Option<ModuleCall>> {
        let me = match self.info() { Ok(i) => owner(&i.address).unwrap_or(OwnerCommit::ZERO), Err(e) => return Err(e) };
        let mut release = 0;
        let call = match a {
            Action::IslandOpen { keepers, bond, cap, fee_ppm } => {
                let seats: Vec<OwnerCommit> = keepers.iter().map(|k| owner(k)).collect::<Result<_>>()?;
                let c = Call::Open { salt: Hash32(random::<32>()?), seats: seats.try_into().map_err(|_| WalletError::Internal("seats"))?,
                    bond: micro(*bond)?, cap: micro(*cap)?, fee_ppm: *fee_ppm };
                // Whoever names all seven has approved them.
                let id = Id(module::island_id(&self.island_net()?, &c.body()).0);
                self.desk().await?.approve(id, true);
                self.save_desk().await?;
                c
            }
            Action::IslandJoin { island, seat, approvals } => {
                let s = self.seat().await?.ok_or(WalletError::Internal("keeper"))?;
                s.sit(*island, *seat)?;
                let keys = Box::new(s.key().public().clone());
                self.save_seat().await?;
                self.desk().await?.approve(*island, true);
                self.save_desk().await?;
                Call::Join { island: Hash32(island.0), seat: *seat, keys, owner: me, approvals: approvals.iter().map(|x| approval(x)).collect::<Result<_>>()? }
            }
            Action::IslandLeave { keeper } => Call::Leave { keeper: owner(keeper)? },
            Action::IslandCollect { keeper } => Call::Collect { keeper: owner(keeper)? },
            Action::IslandLock { island, amount, fallback, minutes } => {
                let mut trust = self.trust()?;
                let roster = self.need_island(&mut trust, *island).await?.roster;
                let desk = self.desk().await?;
                let (spend_key, seal) = (desk.spend_key(), desk.seal());
                self.save_desk().await?;
                Call::Lock { owner: me, island: Hash32(island.0), roster, spend_key, seal, value: micro(*amount)?, fallback: *fallback,
                    spend_ms: u64::from(*minutes).saturating_mul(60_000) }
            }
            Action::IslandClaim { sale } => { release = fee_from_note.unwrap_or(0); self.desk().await?.claim(*sale)? }
            Action::IslandReport { sale } => self.desk().await?.report(*sale)?,
            _ => return Ok(None),
        };
        Ok(Some(ModuleCall { kind: call.kind(), body: call.body(), deposit, release, pays_fee: release > 0 }))
    }
    /// The keeper key signs its own joining.
    pub(super) fn island_signer(&self, a: &Action) -> Option<&KeyPair> {
        self.seat.as_ref().filter(|_| matches!(a, Action::IslandJoin { .. })).map(Seat::key)
    }

    /// An island as the chain has it.
    pub async fn island(&mut self, id: Id) -> Result<IslandView> {
        let mut trust = self.trust()?;
        let r = self.need_island(&mut trust, id).await?;
        let approved = self.desk().await?.approved().contains(&id);
        Ok(IslandView { id, bond: r.bond.micro(), cap: r.cap.micro(), locked: r.locked.micro(), fee_ppm: r.fee_ppm,
            open: r.roster > 0 && r.seats.iter().all(|s| s.taken), approved,
            seats: (0u8..).zip(&r.seats).map(|(n, s)| SeatView { seat: n, keeper: text(s.keeper), taken: s.taken }).collect() })
    }
    /// Islands the owner of this wallet approved.
    pub async fn islands(&mut self) -> Result<Vec<Id>> { Ok(self.desk().await?.approved().to_vec()) }
    /// Say that these seven are people the owner of this wallet knows.
    /// Payments on an island count as final here only after that: one
    /// person can hold all seven seats.
    pub async fn island_approve(&mut self, id: Id, yes: bool) -> Result<()> {
        self.desk().await?.approve(id, yes);
        self.save_desk().await
    }

    // ---- keeper ----

    /// This device's keeper key, to be named for a seat. `new`: replace one
    /// that has no seat, was slashed, or has its bond back.
    pub async fn island_keeper_key(&mut self, new: bool) -> Result<String> {
        let mark = self.counter().await?;
        if self.storage.load(Slot::Keeper).await.map_err(storage)?.is_some() {
            if !new { return Ok(self.seat().await?.map(|s| text(s.commit())).unwrap_or_default()); }
            // A journal that cannot be used any more may go; its key is dead.
            if let Ok(Some(s)) = self.seat().await {
                let key = s.commit();
                if s.place().is_some() {
                    let mut trust = self.trust()?;
                    let r: Option<KeeperRec> = self.island_rec(&mut trust, module::keeper_key(&key)).await?;
                    if r.is_some_and(|r| !r.slashed && !r.bond.is_zero()) {
                        return no("this device is still a keeper: old notes count on it until its bond is free and collected");
                    }
                }
            }
        }
        let old = self.storage.load(Slot::Keeper).await.map_err(storage)?.map(|b| digest(&b));
        let mut s = Seat::new(self.island_net()?, mark)?;
        s.disk = old;
        let key = text(s.commit());
        self.seat = Some(s);
        self.save_seat().await?;
        Ok(key)
    }
    pub async fn island_keeper(&mut self) -> Result<Option<KeeperView>> {
        let Some(key) = self.seat().await?.map(|s| s.commit()) else { return Ok(None) };
        let mut trust = self.trust()?;
        // Without a node the rest is still true.
        let r: Option<KeeperRec> = match self.island_rec(&mut trust, module::keeper_key(&key)).await {
            Err(WalletError::Offline) => None,
            r => r?,
        };
        let office = r.map(|r| Office { owner: text(r.owner), bond: r.bond.micro(), earned: r.earned.micro(), slashed: r.slashed, free_ms: r.free_ms });
        Ok(self.seat().await?.map(|s| s.view(office)))
    }
    /// Say yes to a new keeper for an empty seat of this keeper's island.
    /// The person decides. The text goes to the newcomer and
    /// counts for seven days.
    pub async fn island_admit(&mut self, seat: u8, key: &str, key_owner: &str) -> Result<String> {
        let (key, who) = (owner(key)?, owner(key_owner)?);
        let Some(island) = self.seat().await?.and_then(|s| s.place()).map(|p| p.0) else { return no("this device has no seat"); };
        let mut trust = self.trust()?;
        let r = self.need_island(&mut trust, island).await?;
        if r.seats.get(usize::from(seat)).is_none_or(|s| s.taken) { return no("this seat is not empty"); }
        let Some(roster) = self.island_rec::<Roster>(&mut trust, module::roster_key(&Hash32(island.0), r.roster)).await? else { return no("this island never had seven keepers"); };
        // Counted from the chain's clock, not from this device's.
        let until_ms = self.chain.tip(&mut trust).await?.1.saturating_add(bhram_island::params::APPROVAL_MS);
        self.seat().await?.ok_or(WalletError::Internal("keeper"))?.approve(&roster, seat, &key, &who, until_ms)
    }

    // Without internet from here on.

    /// Notes this device can pay with on an island.
    pub async fn island_notes(&mut self) -> Result<Vec<IslandNote>> { Ok(self.desk().await?.notes()) }
    pub async fn island_sales(&mut self) -> Result<Vec<Sale>> { self.desk().await?.sales() }
    /// Till: ask for exactly this amount. The bytes go to the payer.
    pub async fn island_sell(&mut self, amount: u64) -> Result<(Sale, NoteText)> {
        let (me, now) = (owner(&self.info()?.address)?, self.clock.now_ms());
        let d = self.desk().await?;
        let (id, m) = d.sell(me, amount, now)?;
        let s = d.sale(id)?;
        self.save_desk().await?;
        Ok((s, m))
    }
    /// Payer: what a sale asks for. Show all of it before `island_pay`.
    pub async fn island_look(&mut self, invite: &[u8]) -> Result<crate::island::AskView> { self.desk().await?.look(invite) }
    /// Payer: pay a sale. Signing is paying; it cannot be undone. The same
    /// sale again gives the same bytes. To take a note home early, pay it
    /// to a sale of one's own.
    pub async fn island_pay(&mut self, invite: &[u8], note: Option<Id>) -> Result<(PayView, NoteText)> {
        let now = self.clock.now_ms();
        let r = self.desk().await?.pay(invite, note, now)?;
        self.save_desk().await?;
        Ok(r)
    }
    /// Payer: show a note to the keepers beforehand, which makes the
    /// payment itself short.
    pub async fn island_meet(&mut self, note: Id) -> Result<NoteText> { self.desk().await?.meet(note) }
    /// Till: whom to ask now.
    pub async fn island_round(&mut self, sale: Id) -> Result<Round> { self.desk().await?.round(sale) }
    /// Till: take the payer's bond instead of five keepers.
    pub async fn island_accept(&mut self, sale: Id) -> Result<Sale> {
        let now = self.clock.now_ms();
        let d = self.desk().await?;
        d.accept_bonded(sale, now)?;
        let s = d.sale(sale)?;
        self.save_desk().await?;
        Ok(s)
    }
    /// Any device: a message arrived. The reply is returned only after this
    /// device's files are saved.
    pub async fn island_receive(&mut self, bytes: &[u8]) -> Result<(Step, Option<NoteText>)> {
        let now = self.clock.now_ms();
        // A till must work even if this device's keeper journal is refused.
        let keeper_trouble = self.seat().await.err();
        self.desk().await?;
        let Some(d) = self.desk.as_mut() else { return Err(WalletError::Internal("island side")) };
        let before = self.seat.as_ref().map(Seat::mark);
        let r = d.receive(self.seat.as_mut(), bytes, now);
        // Something may be written even when the answer is no.
        if before != self.seat.as_ref().map(Seat::mark) { self.save_seat().await?; }
        self.save_desk().await?;
        r.map_err(|e| keeper_trouble.filter(|_| e == WalletError::NotAllowed("this device is not a keeper".into())).unwrap_or(e))
    }
}
