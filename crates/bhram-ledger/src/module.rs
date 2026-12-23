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
//! the whole transaction (or, from `on_block` and `on_epoch`, the whole
//! block) and leaves no trace.
//!
//! A module transaction may come without any signature, paid from the
//! bucket. Nothing then ties its contents to its author except the
//! module's own proof, so that proof must cover the outputs, the fee,
//! `valid_until_ms` and the genesis hash, and `apply` must record something
//! that makes a second copy fail (a nullifier, a claim number). The
//! ledger cannot check this for a module. Notes spent as inputs are the
//! exception: they need their owners' signatures here as everywhere.
//!
//! The list of modules with their versions is part of the genesis file:
//! a node that lacks one, or has another version, is on another chain
//! and refuses to start.

use crate::error::{Error, Result};
use crate::state::{add, sub, Ledger, Signers};
use crate::table::Table;
use bhram_pieces::check::Trace;
use bhram_core::encoding::put_bytes;
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, Decode, Encode, GenesisHash, Hash32, Note, NoteId};
use bhram_core::{OwnerCommit, PublicKeys, Reader, Tx};
use std::fmt;

/// Work units for expensive proofs one block may ask for. One unit is
/// about a millisecond on an ordinary computer; a STARK proof should
/// state what it really costs.
pub const MAX_VERIFY_UNITS: u32 = 300;
/// Module transactions that carry evidence are free, so few per block.
pub const MAX_FREE_MODULE_TXS: u32 = 4;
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
}
impl ModuleId {
    pub fn from_u8(n: u8) -> Option<Self> {
        [
            Self::PrivatePool,
            Self::Offline,
            Self::Zones,
            Self::Programs,
            Self::Island,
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

    /// Must a transaction of this kind pay its fee even if `apply` ends
    /// with [`Error::AfterWork`]? Then it goes into the block, does
    /// nothing else, and all its notes go back to their owners less the
    /// fee. Otherwise it is refused like any other, for nothing.
    fn refused_pays(&self, _kind: u8) -> bool {
        false
    }
    /// After such a refusal, on the state without it: for counting work.
    fn refused(&self, _cx: &mut Cx<'_>, _tx: &Tx, _kind: u8, _body: &[u8]) -> Result<()> {
        Ok(())
    }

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

#[derive(Clone)]
pub(crate) struct ModuleState {
    pub bucket: u64,
    pub store: Store,
}
impl ModuleState {
    pub fn new() -> Self {
        Self {
            bucket: 0,
            store: Store(Table::new()),
        }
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
    pub fn bucket(&self) -> u64 {
        self.mine.bucket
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
    pub fn bucket(&self) -> u64 {
        self.mine.bucket
    }
    pub fn store(&self) -> &Store {
        &self.mine.store
    }
    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.mine.store
    }

    fn take(&mut self, amount: Amount) -> Result<()> {
        self.mine.bucket = self
            .mine
            .bucket
            .checked_sub(amount.micro())
            .ok_or_else(|| Error::Module("not enough in the module's bucket".into()))?;
        Ok(())
    }
    /// From the bucket to a new note.
    pub fn pay(&mut self, owner: OwnerCommit, amount: Amount) -> Result<Note> {
        if amount.is_zero() || owner.is_zero() {
            return Err(Error::Module("empty payment".into()));
        }
        self.take(amount)?;
        let l = &mut *self.ledger;
        l.module_notes = l.module_notes.checked_add(1).ok_or(Error::Overflow)?;
        let id = NoteId(tagged_hash(
            "module-note",
            &[
                &l.genesis_hash.0,
                &[self.id as u8],
                &l.height.to_le_bytes(),
                &l.module_notes.to_le_bytes(),
            ],
        ));
        let note = l.create_note(id, amount, owner, None)?;
        self.created.push(note.clone());
        Ok(note)
    }
    /// From the bucket out of existence.
    pub fn burn(&mut self, amount: Amount) -> Result<()> {
        self.take(amount)?;
        let t = &mut self.ledger.totals;
        t.burned = add(t.burned, amount.micro())?;
        Ok(())
    }
    pub fn to_insurance(&mut self, amount: Amount) -> Result<()> {
        self.take(amount)?;
        let t = &mut self.ledger.totals;
        t.insurance = add(t.insurance, amount.micro())?;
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
        self.mine.bucket = add(self.mine.bucket, amount.micro())?;
        Ok(())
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
        let from = self.id;
        let before = self.ledger.clone();
        self.take(amount)?;
        let done = self.ledger.with_module(to, &Signers::default(), &[], |cx| {
            cx.mine.bucket = add(cx.mine.bucket, amount.micro())?;
            module.receive(cx, from, amount, data)
        });
        match done {
            Ok((_, made)) => {
                self.created.extend(made);
                Ok(())
            }
            Err(e) => {
                *self.ledger = before;
                self.mine.bucket = add(self.mine.bucket, amount.micro())?;
                Err(e)
            }
        }
    }
    /// Burn everything a validator has at stake and ban it for good, as
    /// for a double vote on this chain. The module must have proof.
    pub fn slash(&mut self, name: &OwnerCommit) -> Result<()> {
        self.ledger.slash(name)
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
        })
    }
}

impl Ledger {
    /// Run `f` with the module's own state taken out, so the module and
    /// the rest of the ledger can be changed at the same time.
    fn with_module<R>(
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

    /// A module transaction, up to but without the outputs. Returns what
    /// it released to them, what it kept, and the notes the module made.
    pub(crate) fn module_tx(
        &mut self,
        tx: &Tx,
        signers: &Signers,
        spent: &[Note],
    ) -> Result<(u64, u64, Vec<Note>)> {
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

        // No work for those who do not pay, balance or fit.
        if quote.evidence && tx.fee.is_zero() {
            let bare = tx.inputs.is_empty() && tx.outputs.is_empty() && tx.signers.is_empty();
            if !bare || !quote.deposit.is_zero() || !quote.release.is_zero() {
                return Err(Error::Module("free evidence carries nothing else".into()));
            }
            self.free_module_txs = self.free_module_txs.saturating_add(1);
            if self.free_module_txs > MAX_FREE_MODULE_TXS {
                return Err(Error::BlockFull("evidence"));
            }
        } else if tx.fee.micro() < bhram_core::params::MIN_FEE_MICRO {
            return Err(Error::Core(CoreError::Rule("fee is below the minimum")));
        }
        let value_in = spent
            .iter()
            .try_fold(quote.release.micro(), |s, n| add(s, n.value.micro()))?;
        if value_in != add(tx.total_out()?.micro(), quote.deposit.micro())? {
            return Err(Error::Unbalanced);
        }
        if module.refused_pays(*kind) {
            // Asked before the work: a lock keeps its note whole.
            let mut free = spent.iter().filter(|n| n.lock.is_none());
            let free = free.try_fold(0u64, |s, n| add(s, n.value.micro()))?;
            if free < tx.fee.micro() {
                return Err(Error::Module("the fee needs notes without a lock".into()));
            }
        }
        let foreign = !(quote.import.is_zero() && quote.export.is_zero());
        if foreign && self.genesis.zone.is_none() {
            return Err(Error::Module("only a zone imports or exports".into()));
        }
        if quote.release.micro() > add(mine.bucket, quote.import.micro())? {
            return Err(Error::Module("not enough in the module's bucket".into()));
        }
        self.verify_units = self.verify_units.saturating_add(quote.verify_units);
        if self.verify_units > MAX_VERIFY_UNITS {
            return Err(Error::BlockFull("proof work"));
        }
        tx.check_signatures()?;

        let (_, created) = self.with_module(id, signers, spent, |cx| {
            let come = add(quote.deposit.micro(), quote.import.micro())?;
            cx.mine.bucket = add(cx.mine.bucket, come)?;
            let t = &mut cx.ledger.totals;
            t.issued = add(t.issued, quote.import.micro())?;
            module.apply(cx, tx, *kind, body)?;
            cx.mine.bucket = sub(cx.mine.bucket, quote.export.micro(), "module export")?;
            let t = &mut cx.ledger.totals;
            t.issued = sub(t.issued, quote.export.micro(), "export")?;
            cx.mine.bucket = sub(cx.mine.bucket, quote.release.micro(), "module release")?;
            Ok(())
        })?;
        Ok((quote.release.micro(), quote.deposit.micro(), created))
    }

    fn module_of(&self, tx: &Tx) -> Option<(std::sync::Arc<dyn Module>, u8)> {
        let bhram_core::Payload::Module { kind, .. } = &tx.payload else {
            return None;
        };
        let m = self.running.iter().find(|m| m.kinds().contains(kind))?;
        Some((m.clone(), *kind))
    }
    pub(crate) fn refusal_pays(&self, tx: &Tx) -> bool {
        self.module_of(tx).is_some_and(|(m, k)| m.refused_pays(k))
    }
    pub(crate) fn module_refused(
        &mut self,
        tx: &Tx,
        signers: &Signers,
        spent: &[Note],
    ) -> Result<Vec<Note>> {
        let (Some((m, kind)), bhram_core::Payload::Module { body, .. }) =
            (self.module_of(tx), &tx.payload)
        else {
            return Ok(Vec::new());
        };
        let done = self.with_module(m.id(), signers, spent, |cx| m.refused(cx, tx, kind, body))?;
        Ok(done.1)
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
        let (r, _) = l.with_module(id, &Signers::new(signers), spent, |cx| {
            cx.mine.bucket = add(cx.mine.bucket, deposit.micro())?;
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
        let mut notes = Vec::new();
        for m in self.running.clone().iter() {
            let (_, made) = self.with_module(m.id(), &Signers::default(), &[], |cx| m.on_block(cx))?;
            notes.extend(made);
        }
        Ok(notes)
    }
    pub(crate) fn modules_on_epoch(&mut self) -> Result<Vec<Note>> {
        let mut notes = Vec::new();
        for m in self.running.clone().iter() {
            let (_, made) = self.with_module(m.id(), &Signers::default(), &[], |cx| m.on_epoch(cx))?;
            notes.extend(made);
        }
        Ok(notes)
    }
    pub(crate) fn audit_modules(&self) -> Result<()> {
        for m in self.running.iter() {
            let s = self
                .modules
                .get(&m.id())
                .ok_or(Error::Supply("module state missing"))?;
            if m.held(&s.store)? != u128::from(s.bucket) {
                return Err(Error::Supply("a module's records do not match its bucket"));
            }
        }
        Ok(())
    }
    pub fn module_store(&self, id: ModuleId) -> Option<&Store> {
        self.modules.get(&id).map(|m| &m.store)
    }
    /// A module's bucket and records, for reading from outside.
    pub fn module(&self, id: ModuleId) -> Option<(u64, &Store)> {
        self.modules.get(&id).map(|m| (m.bucket, &m.store))
    }
}
