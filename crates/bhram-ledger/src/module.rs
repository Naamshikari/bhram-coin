//! Parts that plug into the ledger: the private pool, offline cash,
//! zones.
//!
//! A module owns one bucket of the supply and one key-value table. It
//! decides what its transactions mean; the ledger decides about money.
//! Every unit that enters or leaves the bucket goes through the few
//! moves below, each checked against the bucket, so a faulty module can
//! at worst lose track of its own bucket, never create a coin.
//!
//! Everything runs on the working copy of the block. An error refuses
//! the whole transaction and leaves no trace. An error from `on_block` or
//! `on_epoch` leaves no trace either and stops the module, not the network
//! (`rules.rs`).
//!
//! Money leaves a bucket at most at the day's rate (`bhram_law::exit`).
//! What is above it waits in [`Due`] and is paid by the ledger on a later
//! day, first come first served. A module need not know.
//!
//! A module transaction may come without any signature, paid from the
//! bucket. Nothing then ties its contents to its author except the
//! module's own proof, so that proof must cover the outputs, the fee,
//! `valid_until_ms` and the genesis hash, and `apply` must record something
//! that makes a second copy fail (a nullifier, a claim number). The
//! ledger cannot check this for a module. Notes spent as inputs are the
//! exception: they need their owners' signatures here as everywhere.
//!
//! The list of modules with their versions is part of the genesis file: a
//! node that lacks one, or has another version, is on another chain and
//! refuses to start. Later versions come by vote.

use crate::error::{Error, Result};
use crate::state::{add, sub, Ledger, Signers};
use crate::table::Table;
use bhram_pieces::check::Trace;
use bhram_core::encoding::put_bytes;
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, Decode, Encode, GenesisHash, Hash32, Note, NoteId};
use bhram_core::{OwnerCommit, PublicKeys, Reader, Tx};
use bhram_law::exit::Meter;
use std::fmt;

/// Work units for expensive proofs one block may ask for. One unit is
/// about a millisecond on an ordinary computer; a STARK proof should
/// state what it really costs.
pub const MAX_VERIFY_UNITS: u32 = 300;
/// Module transactions that carry evidence are free, so few per block.
pub const MAX_FREE_MODULE_TXS: u32 = 4;
/// Waiting payments one module makes in one block.
const MAX_DUE_PER_BLOCK: usize = 64;
/// Largest value in a module's table.
pub const MAX_VALUE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum ModuleId {
    PrivatePool = 1,
    Offline = 2,
    Zones = 3,
    Programs = 4,
    Island = 5,
    SelfName = 6,
}
impl ModuleId {
    pub fn from_u8(n: u8) -> Option<Self> {
        [
            Self::PrivatePool,
            Self::Offline,
            Self::Zones,
            Self::Programs,
            Self::Island,
            Self::SelfName,
        ]
        .into_iter()
        .find(|m| *m as u8 == n)
    }
}

/// What a module says about a transaction before any expensive work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Quote {
    /// Verification work, in units; counted against the block.
    pub verify_units: u32,
    /// From the transaction's inputs into the bucket.
    pub deposit: Amount,
    /// From the bucket to the transaction's outputs and fee.
    pub release: Amount,
    /// New to this chain, into the bucket: coins locked on the main
    /// network. Only in a zone.
    pub import: Amount,
    /// Out of the bucket and off this chain. Only in a zone.
    pub export: Amount,
    /// Proof of cheating: may be free and unsigned, a few per block.
    pub evidence: bool,
}

pub trait Module: Send + Sync {
    fn id(&self) -> ModuleId;
    /// Raise it with every change of behaviour.
    fn version(&self) -> u16;
    /// Its settings, exactly as the genesis file must state them.
    fn params(&self) -> Vec<u8> {
        Vec::new()
    }
    /// Transaction kinds it handles, within `MODULE_KINDS`.
    fn kinds(&self) -> &[u8];
    /// Must a transaction of this kind carry a proof beside its signers
    /// (`Tx::proof`), which `apply` verifies? The proof is outside the
    /// transaction id, so with `false` the ledger refuses any: whoever
    /// passes a payment on could otherwise attach waste to it.
    fn takes_proof(&self, _kind: u8) -> bool {
        false
    }

    /// Is the proof of this kind history, needed to rebuild something the
    /// ledger holds only a root of? Then the pieces keep it for good with the
    /// records, not for a while with the other proofs.
    fn keeps_proof(&self, _kind: u8) -> bool {
        false
    }

    /// What the proof beside this transaction proves, as bytes from the
    /// transaction alone, if members are paid to check it again later. With
    /// `Some` here, [`Module::trace`] must work. See docs/PIECES.md.
    fn statement(&self, _tx: &Tx) -> Option<Vec<u8>> {
        None
    }
    /// Check a proof again, whole and without a cache, and say what was
    /// computed on the way. Decides nothing about money.
    fn trace(&self, _key: &Hash32, _statement: &[u8], _proof: &[u8]) -> Option<Trace> {
        None
    }

    /// May a transaction of this kind, without inputs and signers, still
    /// happen under the emergency lock? Only if it rests on nothing that
    /// Ed25519 or ML-DSA protect: a proof over hashes, not evidence made
    /// of signatures.
    fn survives_lock(&self, _kind: u8) -> bool {
        false
    }

    /// Cheap checks only: decode, look things up, state the money. The
    /// ledger refuses the transaction here if it does not pay, does not
    /// balance or does not fit the block, before `apply` may spend time
    /// on proofs. Signatures are not verified yet.
    fn quote(&self, view: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<Quote>;

    /// Everything else. Signatures are verified, inputs are gone, and
    /// the deposit is already in the bucket; the quoted release is taken
    /// out afterwards.
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()>;

    /// Money from another module, already in this one's bucket. `data`
    /// says what it is for; the sender has checked who may send it, and
    /// nobody has signed. An error sends everything back, and it is
    /// as if this had never been called. Refused unless a module takes it.
    fn receive(
        &self,
        _cx: &mut Cx<'_>,
        _from: ModuleId,
        _amount: Amount,
        _data: &[u8],
    ) -> Result<()> {
        Err(Error::Module(format!(
            "{} takes no money from modules",
            self.id()
        )))
    }

    /// Before the transactions of every block. Bounded work: whatever is
    /// left over must wait for the next block.
    fn on_block(&self, _cx: &mut Cx<'_>) -> Result<()> {
        Ok(())
    }
    /// After an epoch was paid and closed; `cx.epoch()` is the new one.
    fn on_epoch(&self, _cx: &mut Cx<'_>) -> Result<()> {
        Ok(())
    }

    /// Kinds by which money that is inside can leave. They work while the
    /// module stands still and when nothing may go in any more, as long as
    /// they pay nothing in, and no later version may drop one.
    fn exits(&self) -> &[u8] {
        &[]
    }

    /// The same version with other settings, for new rules that change
    /// nothing else. `None`: its settings cannot change.
    fn tuned(&self, _settings: &[u8]) -> Option<std::sync::Arc<dyn Module>> {
        None
    }
    /// Read the records that version `from` left, higher or, on the way
    /// back, lower than this one. Must move no money. An error means it
    /// cannot: the new rules are then thrown out, or the module stops.
    fn take_over(&self, _cx: &mut Cx<'_>, from: u16) -> Result<()> {
        if from == self.version() {
            Ok(())
        } else {
            Err(Error::Module(format!(
                "{} {} does not read the records of version {from}",
                self.id(),
                self.version()
            )))
        }
    }

    /// Work to check a claim on this module's trap; `None`: it has none.
    fn trap_units(&self) -> Option<u32> {
        None
    }
    /// Does `proof` show something this module's rules make impossible, and
    /// is it made for `claimant` on this network, so that a copy is worth
    /// nothing to anybody else? Whoever can do that can also steal here.
    fn trap(&self, _: &GenesisHash, _claimant: &OwnerCommit, _proof: &[u8]) -> Result<()> {
        Err(Error::Module(format!("{} has no trap", self.id())))
    }

    /// Recount from its own records. Must equal the bucket; checked at
    /// every epoch and by `Ledger::audit`.
    fn held(&self, store: &Store) -> Result<u128>;
}

/// A module's table. Part of the state root and of snapshots.
#[derive(Clone)]
pub struct Store(pub(crate) Table<Hash32, Blob>);
#[derive(Clone)]
pub(crate) struct Blob(Vec<u8>);
impl Blob {
    /// The bytes a table stores for a value.
    pub fn bytes_of(value: &[u8]) -> Vec<u8> {
        let mut o = Vec::with_capacity(value.len() + 4);
        put_bytes(&mut o, value);
        o
    }
}
impl Encode for Blob {
    fn encode(&self, o: &mut Vec<u8>) {
        put_bytes(o, &self.0);
    }
}
impl Decode for Blob {
    const MAX_BYTES: usize = MAX_VALUE_BYTES + 4;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        r.bytes(MAX_VALUE_BYTES, "module value").map(Self)
    }
}
impl Store {
    pub fn get(&self, k: &Hash32) -> Option<&[u8]> {
        self.0.get(k).map(|b| b.0.as_slice())
    }
    /// Decode a record; `None` if absent.
    pub fn read<T: Decode>(&self, k: &Hash32) -> Result<Option<T>> {
        self.get(k)
            .map(|b| T::from_bytes(b).map_err(Error::from))
            .transpose()
    }
    pub fn contains(&self, k: &Hash32) -> bool {
        self.0.contains(k)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// All records in key order. Linear: not for every block.
    pub fn iter(&self) -> impl Iterator<Item = (&Hash32, &[u8])> {
        self.0.iter().map(|(k, b)| (k, b.0.as_slice()))
    }
    /// Records from `from` on, in key order.
    pub fn from(&self, from: &Hash32) -> impl Iterator<Item = (&Hash32, &[u8])> {
        self.0.from(from).map(|(k, b)| (k, b.0.as_slice()))
    }
    pub fn put(&mut self, k: Hash32, v: Vec<u8>) -> Result<()> {
        if v.len() > MAX_VALUE_BYTES {
            return Err(Error::Module("value too large".into()));
        }
        self.0.insert(k, Blob(v));
        Ok(())
    }
    pub fn write<T: Encode>(&mut self, k: Hash32, v: &T) -> Result<()> {
        self.put(k, v.to_bytes())
    }
    pub fn delete(&mut self, k: &Hash32) {
        self.0.remove(k);
    }
}

/// One waiting payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payable {
    pub to: OwnerCommit,
    pub amount: u64,
}
impl Encode for Payable {
    fn encode(&self, o: &mut Vec<u8>) {
        self.to.encode(o);
        self.amount.encode(o);
    }
}
impl Decode for Payable {
    const MAX_BYTES: usize = 40;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            to: Decode::decode(r)?,
            amount: r.u64()?,
        })
    }
}

/// Payments above the day's rate, in the order they came. The money is
/// still in the bucket, but the module can no longer use it.
#[derive(Clone)]
pub(crate) struct Due {
    pub sum: u64,
    /// Numbers of the next one to pay and the next one to come.
    pub first: u64,
    pub next: u64,
    pub list: Table<Hash32, Payable>,
}
impl Due {
    fn new() -> Self {
        Self {
            sum: 0,
            first: 0,
            next: 0,
            list: Table::new(),
        }
    }
    fn key(n: u64) -> Hash32 {
        Hash32(tagged_hash("module-due", &[&n.to_le_bytes()]))
    }
    fn add(&mut self, to: OwnerCommit, amount: u64) -> Result<()> {
        self.sum = add(self.sum, amount)?;
        self.list.insert(Self::key(self.next), Payable { to, amount });
        self.next = add(self.next, 1)?;
        Ok(())
    }
    pub fn iter(&self) -> impl Iterator<Item = Payable> + '_ {
        (self.first..self.next).filter_map(|n| self.list.get(&Self::key(n)).copied())
    }
}

#[derive(Clone)]
pub(crate) struct ModuleState {
    pub bucket: u64,
    pub store: Store,
    pub meter: Meter,
    pub due: Due,
}
/// What the module's own records say, and what it already paid out.
pub(crate) fn held_and_waiting(m: &dyn Module, s: &ModuleState) -> Result<u128> {
    let waiting: u128 = s.due.iter().map(|p| u128::from(p.amount)).sum();
    if waiting != u128::from(s.due.sum) {
        return Err(Error::Supply("recount of waiting payments"));
    }
    m.held(&s.store)?
        .checked_add(waiting)
        .ok_or(Error::Overflow)
}
impl ModuleState {
    pub fn new() -> Self {
        Self {
            bucket: 0,
            store: Store(Table::new()),
            meter: Meter::default(),
            due: Due::new(),
        }
    }
    /// What the module still has at its own disposal.
    pub fn free(&self) -> u64 {
        self.bucket.saturating_sub(self.due.sum)
    }
    fn came(&mut self, amount: u64) -> Result<()> {
        self.bucket = add(self.bucket, amount)?;
        self.meter.came(amount);
        Ok(())
    }
    fn take(&mut self, amount: u64) -> Result<()> {
        if amount > self.free() {
            return Err(Error::Module("not enough in the module's bucket".into()));
        }
        self.bucket = sub(self.bucket, amount, "module bucket")?;
        Ok(())
    }
    /// Money for somebody, at the day's rate. In a zone coins only pass
    /// through; the rate holds on the main network, where they lie.
    fn leave(&mut self, amount: u64, zone: bool) -> Result<()> {
        if zone {
            self.meter.passed(amount);
        } else if !self.meter.leave(amount) {
            return Err(Error::ExitRate);
        }
        self.take(amount)
    }
    fn sink(&mut self, amount: u64) -> Result<()> {
        self.take(amount)?;
        self.meter.sank(amount);
        Ok(())
    }
    /// For the state root, beside the table.
    pub fn guard(&self, id: ModuleId) -> [u8; 32] {
        tagged_hash(
            "module-guard",
            &[
                &[id as u8],
                &self.meter.to_bytes(),
                &self.due.sum.to_le_bytes(),
                &self.due.first.to_le_bytes(),
                &self.due.next.to_le_bytes(),
                &self.due.list.root().0,
            ],
        )
    }
}

/// Reading only.
pub struct View<'a> {
    pub(crate) ledger: &'a Ledger,
    pub(crate) mine: &'a ModuleState,
}
impl View<'_> {
    pub fn store(&self) -> &Store {
        &self.mine.store
    }
    /// Without payments that wait for a later day.
    pub fn bucket(&self) -> u64 {
        self.mine.free()
    }
    pub fn height(&self) -> u64 {
        self.ledger.height
    }
    /// Block time, unix milliseconds: the only clock.
    pub fn time_ms(&self) -> u64 {
        self.ledger.time_ms
    }
    pub fn epoch(&self) -> u64 {
        self.ledger.epoch
    }
    pub fn genesis_hash(&self) -> GenesisHash {
        self.ledger.genesis_hash
    }
    /// Who holds the rights of `who` now, followed to the end; `who`
    /// itself until a recovery is in force.
    pub fn heir(&self, who: &OwnerCommit) -> OwnerCommit {
        self.ledger.heir(who)
    }
    /// Since when only backup keys and proofs count; `None` before the
    /// emergency lock.
    pub fn locked_since(&self) -> Option<u64> {
        let since = self.ledger.emergency.lock.locks_at_ms;
        since.filter(|t| *t <= self.ledger.time_ms)
    }
    /// The least a new validator must bond now.
    pub fn min_bond(&self) -> u64 {
        self.ledger.min_bond()
    }
    /// Where this chain belongs, if it is a zone.
    pub fn origin(&self) -> Option<crate::ZoneOrigin> {
        self.ledger.genesis.zone
    }
    /// A validator by any key it ever used.
    pub fn bonded(&self, key: &OwnerCommit) -> Option<Bonded> {
        let l = self.ledger;
        let name = l.key_owner.get(key)?;
        let v = l.validators.get(name)?;
        Some(Bonded {
            name: *name,
            keys: v.keys.clone(),
            owner: l.heir(&v.owner),
            bond: v.bond,
            banned: v.banned,
        })
    }
    /// The network's validators, for certificates about them.
    pub fn validators(&self) -> &crate::ValidatorSet {
        &self.ledger.next_set
    }
}

/// A validator as modules see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bonded {
    /// Permanent name.
    pub name: OwnerCommit,
    /// The key it votes with now.
    pub keys: PublicKeys,
    /// Who owns the bond and is paid.
    pub owner: OwnerCommit,
    /// Without what is on its way out.
    pub bond: u64,
    pub banned: bool,
}

/// What a module may do.
pub struct Cx<'a> {
    pub(crate) ledger: &'a mut Ledger,
    pub(crate) mine: ModuleState,
    pub(crate) id: ModuleId,
    pub(crate) signers: &'a Signers,
    pub(crate) spent: Vec<Note>,
    pub(crate) created: Vec<Note>,
}
impl Cx<'_> {
    pub fn view(&self) -> View<'_> {
        View {
            ledger: self.ledger,
            mine: &self.mine,
        }
    }
    pub fn height(&self) -> u64 {
        self.ledger.height
    }
    pub fn time_ms(&self) -> u64 {
        self.ledger.time_ms
    }
    pub fn epoch(&self) -> u64 {
        self.ledger.epoch
    }
    pub fn genesis_hash(&self) -> GenesisHash {
        self.ledger.genesis_hash
    }
    /// Did whoever holds the rights of `who` now sign? Ask here for every
    /// signature the module relies on: one that nobody asked for refuses
    /// the transaction.
    pub fn signed_by(&self, who: &OwnerCommit) -> bool {
        self.signed(&self.heir(who))
    }
    /// Did exactly this key sign?
    pub fn signed(&self, key: &OwnerCommit) -> bool {
        self.signers.has(key)
    }
    /// See [`Ledger::heir`].
    pub fn heir(&self, who: &OwnerCommit) -> OwnerCommit {
        self.ledger.heir(who)
    }
    /// The notes this transaction spent; empty outside one.
    pub fn spent(&self) -> &[Note] {
        &self.spent
    }
    /// See [`View::bucket`].
    pub fn bucket(&self) -> u64 {
        self.mine.free()
    }
    pub fn store(&self) -> &Store {
        &self.mine.store
    }
    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.mine.store
    }

    /// Stand still from the next transaction on: nothing in, and only
    /// exits. For a module that finds itself broken. New rules or a repair
    /// end it.
    pub fn stop(&mut self) {
        self.ledger.stop_module(self.id, crate::rules::Why::Itself);
    }
    /// From the bucket to a new note, or, above the day's rate, on a later
    /// day (`None`).
    pub fn pay(&mut self, owner: OwnerCommit, amount: Amount) -> Result<Option<Note>> {
        if amount.is_zero() || owner.is_zero() {
            return Err(Error::Module("empty payment".into()));
        }
        let zone = self.ledger.genesis.zone.is_some();
        let n = amount.micro();
        if n > self.mine.free() {
            return Err(Error::Module("not enough in the module's bucket".into()));
        }
        // First come, first served.
        if !zone && (self.mine.due.sum > 0 || n > self.mine.meter.room()) {
            self.mine.due.add(owner, n)?;
            return Ok(None);
        }
        self.mine.leave(n, zone)?;
        let note = self.ledger.module_note(self.id, owner, amount)?;
        self.created.push(note.clone());
        Ok(Some(note))
    }
    /// From the bucket out of existence.
    pub fn burn(&mut self, amount: Amount) -> Result<()> {
        self.mine.sink(amount.micro())?;
        let t = &mut self.ledger.totals;
        t.burned = add(t.burned, amount.micro())?;
        let f = &mut self.ledger.flows;
        f.modules_burned = add(f.modules_burned, amount.micro())?;
        Ok(())
    }
    pub fn to_insurance(&mut self, amount: Amount) -> Result<()> {
        self.mine.sink(amount.micro())?;
        let t = &mut self.ledger.totals;
        t.insurance = add(t.insurance, amount.micro())?;
        let f = &mut self.ledger.flows;
        f.modules_insured = add(f.modules_insured, amount.micro())?;
        Ok(())
    }
    /// From the insurance pool into the bucket. How much a module may
    /// ask for is the module's rule to state and keep.
    pub fn from_insurance(&mut self, amount: Amount) -> Result<()> {
        let t = &mut self.ledger.totals;
        t.insurance = t
            .insurance
            .checked_sub(amount.micro())
            .ok_or_else(|| Error::Module("not enough insurance".into()))?;
        let f = &mut self.ledger.flows;
        f.to_modules = add(f.to_modules, amount.micro())?;
        self.mine.came(amount.micro())
    }
    /// From this bucket into another module's, which records it or
    /// refuses. Refused, nothing at all has changed. A module still at
    /// work, up the chain of such moves, cannot be paid.
    pub fn send_to(&mut self, to: ModuleId, amount: Amount, data: &[u8]) -> Result<()> {
        if amount.is_zero() {
            return Err(Error::Module("empty payment".into()));
        }
        let module = self.ledger.running.iter().find(|m| m.id() == to).cloned();
        let module =
            module.ok_or_else(|| Error::Module(format!("{to} is not part of this network")))?;
        if !self.ledger.modules.contains_key(&to) {
            return Err(Error::Module(format!("{to} is still at work")));
        }
        if !self.ledger.takes_money(to) {
            return Err(Error::Module(format!("{to} takes nothing in now")));
        }
        let from = self.id;
        let (before, mine) = (self.ledger.clone(), self.mine.clone());
        // It leaves this module for good, so it counts like a payment. It
        // cannot wait: the other module acts on it now.
        let zone = self.ledger.genesis.zone.is_some();
        self.mine.leave(amount.micro(), zone)?;
        let done = self.ledger.with_module(to, &Signers::default(), &[], |cx| {
            cx.mine.came(amount.micro())?;
            module.receive(cx, from, amount, data)
        });
        match done {
            Ok((_, made)) => {
                self.created.extend(made);
                Ok(())
            }
            Err(e) => {
                *self.ledger = before;
                self.mine = mine;
                Err(e)
            }
        }
    }
    /// Burn everything a validator has at stake and ban it for good, as
    /// for a double vote on this chain: it signed `a` and `b` on `network`.
    pub fn slash(
        &mut self,
        network: GenesisHash,
        keys: &PublicKeys,
        a: &bhram_core::Vote,
        b: &bhram_core::Vote,
    ) -> Result<()> {
        bhram_core::Vote::verify_conflict(a, b, &network, keys)?;
        let name = *self
            .ledger
            .key_owner
            .get(&keys.commit())
            .ok_or(Error::UnknownValidator)?;
        self.ledger.slash(&name, network, keys.clone(), a, b)
    }
    pub fn insurance(&self) -> u64 {
        self.ledger.totals.insurance
    }
}

/// Entry in the genesis file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleVersion {
    pub id: ModuleId,
    pub version: u16,
    /// The module's own settings, in its own encoding. Fixed for the
    /// life of the network.
    pub params: Vec<u8>,
}
/// Largest [`ModuleVersion::params`].
pub const MAX_PARAMS_BYTES: usize = 4096;
impl ModuleVersion {
    /// The entry a genesis file needs for this module.
    pub fn of(m: &dyn Module) -> Self {
        Self {
            id: m.id(),
            version: m.version(),
            params: m.params(),
        }
    }
    /// The same as a rule: what the network begins with.
    pub fn rule(&self) -> bhram_law::ModuleRule {
        bhram_law::ModuleRule {
            id: self.id as u8,
            version: self.version,
            open: true,
            settings: self.params.clone(),
        }
    }
}
impl Encode for ModuleVersion {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(self.id as u8);
        self.version.encode(o);
        put_bytes(o, &self.params);
    }
}
impl Decode for ModuleVersion {
    const MAX_BYTES: usize = 7 + MAX_PARAMS_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            id: ModuleId::from_u8(r.u8()?).ok_or(CoreError::Invalid("module"))?,
            version: r.u16()?,
            params: r.bytes(MAX_PARAMS_BYTES, "module settings")?,
        })
    }
}
impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PrivatePool => "private pool",
            Self::Offline => "offline cash",
            Self::Zones => "zones",
            Self::Programs => "programs",
            Self::Island => "island",
            Self::SelfName => "self-naming notes",
        })
    }
}

/// What a module transaction moved.
pub(crate) struct Moved {
    /// To the outputs and the fee; only the fee if `later`.
    pub released: u64,
    pub kept: u64,
    pub created: Vec<Note>,
    /// The outputs wait for a later day.
    pub later: bool,
}
fn add_one(n: u32) -> Result<u32> {
    n.checked_add(1).ok_or(Error::Overflow)
}

impl Ledger {
    /// Run `f` with the module's own state taken out, so the module and
    /// the rest of the ledger can be changed at the same time.
    pub(crate) fn with_module<R>(
        &mut self,
        id: ModuleId,
        signers: &Signers,
        spent: &[Note],
        f: impl FnOnce(&mut Cx<'_>) -> Result<R>,
    ) -> Result<(R, Vec<Note>)> {
        let mine = self
            .modules
            .remove(&id)
            .ok_or_else(|| Error::Module(format!("{id} is not part of this network")))?;
        let mut cx = Cx {
            ledger: self,
            mine,
            id,
            signers,
            spent: spent.to_vec(),
            created: Vec::new(),
        };
        let r = f(&mut cx)?;
        let Cx { mine, created, .. } = cx;
        self.modules.insert(id, mine);
        Ok((r, created))
    }

    fn module_note(&mut self, from: ModuleId, owner: OwnerCommit, amount: Amount) -> Result<Note> {
        self.module_notes = add_one(self.module_notes)?;
        let id = NoteId(tagged_hash(
            "module-note",
            &[
                &self.genesis_hash.0,
                &[from as u8],
                &self.height.to_le_bytes(),
                &self.module_notes.to_le_bytes(),
            ],
        ));
        self.create_note(id, amount, owner, None)
    }
    /// Room in the block for work nobody pays for.
    pub(crate) fn free_work(&mut self, units: u32) -> Result<()> {
        self.free_module_txs = self.free_module_txs.saturating_add(1);
        if self.free_module_txs > MAX_FREE_MODULE_TXS {
            return Err(Error::BlockFull("evidence"));
        }
        self.work(units)
    }
    fn work(&mut self, units: u32) -> Result<()> {
        self.verify_units = self.verify_units.saturating_add(units);
        if self.verify_units > MAX_VERIFY_UNITS {
            return Err(Error::BlockFull("proof work"));
        }
        Ok(())
    }
    /// May money go into this module now?
    fn takes_money(&self, id: ModuleId) -> bool {
        self.stop_of(id).is_none()
            && self
                .rules
                .record
                .now
                .get(&(id as u8))
                .is_some_and(|r| r.open)
    }

    /// A module transaction, up to but without the outputs.
    pub(crate) fn module_tx(
        &mut self,
        tx: &Tx,
        signers: &Signers,
        spent: &[Note],
    ) -> Result<Moved> {
        let bhram_core::Payload::Module { kind, body } = &tx.payload else {
            return Err(Error::Module("not a module transaction".into()));
        };
        let module = self
            .running
            .iter()
            .find(|m| m.kinds().contains(kind))
            .cloned()
            .ok_or(Error::Core(CoreError::UnknownTxKind(*kind)))?;
        if module.takes_proof(*kind) != matches!(tx.proof, bhram_core::ModuleProof::Raw(_)) {
            return Err(Error::Module("a proof is missing or not wanted".into()));
        }
        let id = module.id();
        let mine = self
            .modules
            .get(&id)
            .ok_or_else(|| Error::Module(format!("{id} is not part of this network")))?;
        let quote = module.quote(&View { ledger: self, mine }, tx, *kind, body)?;
        let free = mine.free();

        // Standing still or closed: out, never in.
        let stays = quote
            .deposit
            .micro()
            .saturating_add(quote.import.micro())
            .saturating_sub(quote.export.micro());
        if stays > 0 && !self.takes_money(id) {
            return Err(Error::Module(format!("{id} takes nothing in now")));
        }
        if self.stop_of(id).is_some() && !quote.evidence && !module.exits().contains(kind) {
            return Err(Error::Module(format!("{id} stands still: only exits work")));
        }

        // No work for those who do not pay, balance or fit.
        let mut units = quote.verify_units;
        if quote.evidence && tx.fee.is_zero() {
            let bare = tx.inputs.is_empty() && tx.outputs.is_empty() && tx.signers.is_empty();
            if !bare || !quote.deposit.is_zero() || !quote.release.is_zero() {
                return Err(Error::Module("free evidence carries nothing else".into()));
            }
            self.free_work(std::mem::take(&mut units))?;
        } else if tx.fee.micro() < bhram_core::params::MIN_FEE_MICRO {
            return Err(Error::Core(CoreError::Rule("fee is below the minimum")));
        }
        let value_in = spent
            .iter()
            .try_fold(quote.release.micro(), |s, n| add(s, n.value.micro()))?;
        if value_in != add(tx.total_out()?.micro(), quote.deposit.micro())? {
            return Err(Error::Unbalanced);
        }
        let foreign = !(quote.import.is_zero() && quote.export.is_zero());
        if foreign && self.genesis.zone.is_none() {
            return Err(Error::Module("only a zone imports or exports".into()));
        }
        if quote.release.micro() > add(free, quote.import.micro())? {
            return Err(Error::Module("not enough in the module's bucket".into()));
        }
        self.work(units)?;
        tx.check_signatures()?;

        let zone = self.genesis.zone.is_some();
        // Above the day's rate an exit is still taken, and paid later.
        let can_wait = tx.inputs.is_empty()
            && quote.deposit.is_zero()
            && tx.outputs.iter().all(|o| o.lock.is_none());
        let (later, created) = self.with_module(id, signers, spent, |cx| {
            let come = add(quote.deposit.micro(), quote.import.micro())?;
            cx.mine.came(come)?;
            let t = &mut cx.ledger.totals;
            t.issued = add(t.issued, quote.import.micro())?;
            module.apply(cx, tx, *kind, body)?;
            if !quote.export.is_zero() {
                cx.mine.leave(quote.export.micro(), zone)?;
                let t = &mut cx.ledger.totals;
                t.issued = sub(t.issued, quote.export.micro(), "export")?;
            }
            let release = quote.release.micro();
            let now = zone || (cx.mine.due.sum == 0 && release <= cx.mine.meter.room());
            if now || tx.outputs.is_empty() {
                cx.mine.leave(release, zone)?;
                return Ok(false);
            }
            if !can_wait || release > cx.mine.free() {
                return Err(Error::ExitRate);
            }
            cx.mine.leave(tx.fee.micro(), zone)?;
            for o in &tx.outputs {
                cx.mine.due.add(o.owner, o.value.micro())?;
            }
            Ok(true)
        })?;
        Ok(Moved {
            released: if later {
                tx.fee.micro()
            } else {
                quote.release.micro()
            },
            kept: quote.deposit.micro(),
            created,
            later,
        })
    }

    /// Try something with a module on a copy of the ledger, as in the
    /// next block, and forget the copy. For wallets that show what a
    /// transaction would do before it is signed: `signers` are believed,
    /// `spent` notes are not taken, and no other rule is checked.
    pub fn try_module<R>(
        &self,
        id: ModuleId,
        signers: Vec<OwnerCommit>,
        spent: &[Note],
        deposit: Amount,
        time_ms: u64,
        f: impl FnOnce(&mut Cx<'_>) -> Result<R>,
    ) -> Result<R> {
        let mut l = self.clone();
        l.height = add(l.height, 1)?;
        l.time_ms = l.time_ms.max(time_ms);
        l.new_block_limits();
        l.roll_meters();
        let (r, _) = l.with_module(id, &Signers::new(signers), spent, |cx| {
            cx.mine.came(deposit.micro())?;
            f(cx)
        })?;
        Ok(r)
    }

    /// See [`Module::keeps_proof`].
    pub fn keeps_proof(&self, tx: &Tx) -> bool {
        let bhram_core::Payload::Module { kind, .. } = &tx.payload else {
            return false;
        };
        let m = self.running.iter().find(|m| m.kinds().contains(kind));
        m.is_some_and(|m| m.keeps_proof(*kind))
    }

    pub(crate) fn modules_on_block(&mut self) -> Result<Vec<Note>> {
        self.each_module(|m, cx| m.on_block(cx))
    }
    pub(crate) fn modules_on_epoch(&mut self) -> Result<Vec<Note>> {
        self.each_module(|m, cx| m.on_epoch(cx))
    }
    /// A module that fails here leaves no trace and stands still, and the
    /// block goes on.
    fn each_module(
        &mut self,
        work: impl Fn(&dyn Module, &mut Cx<'_>) -> Result<()>,
    ) -> Result<Vec<Note>> {
        let mut notes = Vec::new();
        for m in self.running.clone().iter() {
            let id = m.id();
            if !self.works(id) {
                continue;
            }
            let mut trial = self.clone();
            match trial.with_module(id, &Signers::default(), &[], |cx| work(m.as_ref(), cx)) {
                Ok((_, made)) => {
                    *self = trial;
                    notes.extend(made);
                }
                Err(_) => self.module_failed(id, crate::rules::Why::Failed)?,
            }
        }
        Ok(notes)
    }
    /// A new day begins for the exits of every module.
    pub(crate) fn roll_meters(&mut self) {
        let now = self.time_ms;
        for m in self.modules.values_mut() {
            m.meter = m.meter.at(now, m.bucket);
        }
    }
    /// Pay what waits, as far as today's rate goes. A payment larger than
    /// that is paid in parts, so every one comes to an end.
    pub(crate) fn pay_due(&mut self) -> Result<Vec<Note>> {
        let mut notes = Vec::new();
        let ids: Vec<ModuleId> = self.modules.keys().copied().collect();
        for id in ids {
            for _ in 0..MAX_DUE_PER_BLOCK {
                let Some(m) = self.modules.get_mut(&id) else {
                    break;
                };
                let key = Due::key(m.due.first);
                let Some(p) = m.due.list.get(&key).copied() else {
                    break;
                };
                let part = p.amount.min(m.meter.room());
                if part == 0 {
                    break;
                }
                m.due.sum = sub(m.due.sum, part, "waiting payments")?;
                m.leave(part, false)?;
                if part == p.amount {
                    m.due.list.remove(&key);
                    m.due.first = add(m.due.first, 1)?;
                } else {
                    let amount = sub(p.amount, part, "waiting payments")?;
                    m.due.list.insert(key, Payable { amount, ..p });
                }
                notes.push(self.module_note(id, p.to, Amount::from_micro(part)?)?);
            }
        }
        Ok(notes)
    }
    /// A module that stands still is left out: its records may be what is
    /// wrong with it. Its bucket still counts in the supply.
    pub(crate) fn audit_modules(&self) -> Result<()> {
        for m in self.running.iter() {
            let s = self
                .modules
                .get(&m.id())
                .ok_or(Error::Supply("module state missing"))?;
            if self.stop_of(m.id()).is_none()
                && held_and_waiting(m.as_ref(), s)? != u128::from(s.bucket)
            {
                return Err(Error::Supply("a module's records do not match its bucket"));
            }
        }
        Ok(())
    }
    /// Payments of a module that wait for a later day, in their order.
    pub fn waiting(&self, id: ModuleId) -> Vec<Payable> {
        self.modules
            .get(&id)
            .map_or(Vec::new(), |m| m.due.iter().collect())
    }
    /// The module's day: what it had, what left, and so what still can.
    pub fn exit_meter(&self, id: ModuleId) -> Option<Meter> {
        self.modules.get(&id).map(|m| m.meter)
    }
    pub fn module_store(&self, id: ModuleId) -> Option<&Store> {
        self.modules.get(&id).map(|m| &m.store)
    }
    /// A module's bucket and records, for reading from outside.
    pub fn module(&self, id: ModuleId) -> Option<(u64, &Store)> {
        self.modules.get(&id).map(|m| (m.bucket, &m.store))
    }
}
