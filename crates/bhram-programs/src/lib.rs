//! BHRAM Script programs on the ledger.
//!
//! A program can only do what its [`bhram_vm::Outcome`] says: pay, mint
//! or burn its own asset, change its own data. This module turns that
//! into records and notes, and counts every asset again while doing so.
//! Whatever goes wrong refuses the transaction as a whole.
//!
//! Written meaning: section 8 of `docs/BHRAM-SCRIPT.md`.
#![forbid(unsafe_code)]

pub mod body;
pub mod preview;
pub mod store;

pub use body::*;
pub use preview::{preview, NetChange, Preview};
pub use store::*;

use bhram_core::{Amount, Decode, Encode, Hash32, OwnerCommit, Payload, Tx};
use bhram_ledger::module::{Cx, Module, ModuleId, Quote, Store, View};
use bhram_ledger::{Error, Result};
use bhram_vm::{fees, Asset, Entry, Env, Field, Instance, Outcome, Package, Storage, Type, Value};
use std::collections::{btree_map, BTreeMap, BTreeSet};

/// 2: a contract can end with map entries, loading is priced by cells,
/// and what a package may contain is stricter.
/// 3: the same, and a refused run pays its fee.
/// Both: a program can pay into another contract (`Op::PayInto`).
pub const MODULE_VERSION: u16 = if REFUSED_RUNS_PAY { 3 } else { 2 };

/// THE OWNER'S DECISION, open since 23 Dec 2026. `false`: a call that the
/// program refuses costs nothing, so somebody with many keys can keep
/// proposers busy for nothing. `true`: it pays its fee and does nothing
/// else. Changing this word is all there is to do in the code.
pub const REFUSED_RUNS_PAY: bool = false;

/// Contracts every network has from its first block, because every wallet
/// uses them: the safe with a pocket and an heir, the plain vault with two
/// keys, and money armed for one shop (`crates/bhram-slip/contracts`). The compiled packages themselves, not their source: a later
/// compiler may write other bytes, and the network's rules must not change
/// with it. A test compares them with the source.
pub const POCKET: &[u8] = include_bytes!("../packages/pocket.core");
pub const SAVINGS: &[u8] = include_bytes!("../packages/savings.core");
pub const ARMED: &[u8] = include_bytes!("../packages/armed.core");
pub const BUILT_IN: [&[u8]; 3] = [POCKET, SAVINGS, ARMED];

/// Work one transaction and one block may ask for. The ledger's limit
/// for all modules is 300; programs leave half to the others.
pub const MAX_UNITS_PER_TX: u32 = 60;
pub const MAX_UNITS_PER_BLOCK: u32 = 150;

/// A run states a time limit at most this far ahead, so an old signed
/// transaction cannot turn up later.
pub const MAX_AHEAD_MS: u64 = 7 * bhram_vm::DAY_MS;
/// An announced upgrade lapses this long after its delay.
pub const ACTIVATION_WINDOW_MS: u64 = 30 * bhram_vm::DAY_MS;

/// Removing one entry and paying its money back.
const CLEAR_COST: u64 = 8_000;
/// The action through which a contract takes payments of other contracts.
pub const DOOR: &str = "deposit";

pub struct Programs;

fn no<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::Module(why.into()))
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(Error::Overflow)
}
/// Fee and work of a run, known before it is signed. The fee is the
/// smallest one accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    pub cost: u64,
    pub units: u32,
    pub fee: u64,
}
pub fn price(store: &Store, run: &Run) -> Result<Price> {
    let mut cost = fees::run_cost(run.notes.len());
    let mut assets = 0u64;
    for s in &run.steps {
        let (package, action, args) = match s {
            Step::Create { package, args, .. } => (package, None, args),
            Step::Call {
                package,
                action,
                args,
                ..
            } => (package, Some(*action), args),
            Step::Send { .. } => {
                cost = cost.saturating_add(fees::COST_PER_NOTE);
                continue;
            }
            Step::Clear { entries, .. } => {
                let n = u64::try_from(entries.len()).map_err(|_| Error::Overflow)?;
                cost = cost
                    .saturating_add(fees::COST_PER_STEP)
                    .saturating_add(n.saturating_mul(CLEAR_COST));
                continue;
            }
        };
        let info: Info = store
            .read(&info_key(package))?
            .ok_or(Error::UnknownRecord)?;
        let own = match action {
            None => {
                assets = assets.saturating_add(info.own.into());
                info.create_cost
            }
            Some(a) => *info
                .action_costs
                .get(usize::from(a))
                .ok_or(Error::UnknownRecord)?,
        };
        cost = cost.saturating_add(own).saturating_add(fees::step_cost(
            info.bytes.into(),
            info.load,
            args.len(),
        ));
    }
    Ok(Price {
        cost,
        units: units(cost),
        fee: fees::run(cost, assets),
    })
}
/// Fee for the notes a run leaves behind, at the ledger's price of a byte.
/// A program decides while it runs whom it pays, so this is known only
/// afterwards; [`preview`](preview()) tells it before anybody signs.
fn notes_fee(made: u32, spent: usize) -> u64 {
    let left = u64::from(made).saturating_sub(spent as u64);
    left.saturating_sub(FREE_NOTES)
        .saturating_mul(NOTE_BYTES)
        .saturating_mul(bhram_core::params::STATE_BYTE_MICRO)
}
/// An [`AssetNote`] with its key; a little more than a plain BHRAM note.
const NOTE_BYTES: u64 = 105;
/// So many more than it spends are in the price of every run.
pub const FREE_NOTES: u64 = 4;

fn units(cost: u64) -> u32 {
    u32::try_from(cost.div_ceil(fees::COST_PER_UNIT)).unwrap_or(u32::MAX)
}

fn used(store: &Store, height: u64) -> Result<u32> {
    let u: Option<Usage> = store.read(&usage_key())?;
    Ok(u.filter(|u| u.height == height).map_or(0, |u| u.units))
}
fn reserve(store: &Store, height: u64, units: u32) -> Result<u32> {
    if units > MAX_UNITS_PER_TX {
        return no("this needs more work than one transaction may ask for");
    }
    let sum = used(store, height)?.saturating_add(units);
    if sum > MAX_UNITS_PER_BLOCK {
        return Err(Error::BlockFull("program work"));
    }
    Ok(sum)
}
/// Count work of this block.
fn used_up(cx: &mut Cx<'_>, units: u32) -> Result<()> {
    let height = cx.height();
    let units = reserve(cx.store(), height, units)?;
    cx.store_mut().write(
        usage_key(),
        &Usage {
            tag: (),
            height,
            units,
        },
    )
}
/// Refused after the work. A fault of our own books is not the caller's.
fn worked(e: Error) -> Error {
    match e {
        Error::Supply(_) => e,
        e => Error::AfterWork(Box::new(e)),
    }
}
fn publish_units(bytes: usize) -> u32 {
    units(fees::publish_cost(bytes)).saturating_add(1)
}

impl Module for Programs {
    fn id(&self) -> ModuleId {
        ModuleId::Programs
    }
    fn version(&self) -> u16 {
        MODULE_VERSION
    }
    fn kinds(&self) -> &[u8] {
        &[PUBLISH, RUN, UPGRADE]
    }
    /// The hashes of the built-in contracts, so that the genesis file names
    /// them and a program with others refuses the network.
    fn params(&self) -> Vec<u8> {
        BUILT_IN.iter().flat_map(|b| Package::hash(b)).collect()
    }
    /// They are there before the first transaction, also on a network that
    /// gets this module later.
    fn on_block(&self, cx: &mut Cx<'_>) -> Result<()> {
        for b in BUILT_IN {
            if !cx.store().contains(&package_key(&Hash32(Package::hash(b)))) {
                publish(cx, b)?;
            }
        }
        Ok(())
    }

    fn quote(&self, view: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<Quote> {
        // A spent note is what makes a transaction unrepeatable.
        if tx.inputs.is_empty() {
            return no("a program transaction spends at least one BHRAM note");
        }
        let (units, fee, deposit) = match kind {
            PUBLISH => (
                publish_units(body.len()),
                fees::publish(body.len()),
                Amount::ZERO,
            ),
            RUN => {
                let run = Run::from_bytes(body)?;
                let p = price(view.store(), &run)?;
                (p.units, p.fee, run.deposit)
            }
            _ => (1, fees::MIN_FEE, Amount::ZERO),
        };
        if tx.fee.micro() < fee {
            return no(format!("the fee must be at least {fee} micro-BHRAM"));
        }
        reserve(view.store(), view.height(), units)?;
        Ok(Quote {
            verify_units: units,
            deposit,
            ..Quote::default()
        })
    }

    fn refused_pays(&self, kind: u8) -> bool {
        REFUSED_RUNS_PAY && kind != UPGRADE
    }
    fn refused(&self, cx: &mut Cx<'_>, _tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
        let units = match kind {
            RUN => price(cx.store(), &Run::from_bytes(body)?)?.units,
            _ => publish_units(body.len()),
        };
        used_up(cx, units)
    }

    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
        let units = match kind {
            PUBLISH => {
                // Two people publish the same: no fault of the second.
                let hash = Hash32(Package::hash(body));
                if cx.store().contains(&package_key(&hash)) {
                    return no("this package is already published");
                }
                publish(cx, body).map_err(worked)?;
                publish_units(body.len())
            }
            RUN => {
                let run = Run::from_bytes(body)?;
                let p = price(cx.store(), &run)?;
                // Too late, not signed, a note that is gone: seen at once.
                let ready = Runner::new(cx, tx, &run)?;
                let made = ready.go(&run).map_err(worked)?;
                let least = p.fee.saturating_add(notes_fee(made, run.notes.len()));
                if tx.fee.micro() < least {
                    return Err(worked(Error::FeeTooSmall { least }));
                }
                p.units
            }
            UPGRADE => {
                upgrade(cx, &Upgrade::from_bytes(body)?)?;
                1
            }
            _ => return no("unknown kind"),
        };
        used_up(cx, units)
    }

    /// Recount every record. Besides the bucket, every asset's supply
    /// must be exactly what lies in contracts and notes.
    fn held(&self, store: &Store) -> Result<u128> {
        let mut native = 0u128;
        let mut supply: BTreeMap<Hash32, u128> = BTreeMap::new();
        let mut found: BTreeMap<Hash32, u128> = BTreeMap::new();
        let mut entries: BTreeMap<Hash32, u64> = BTreeMap::new();
        let mut stated: BTreeMap<Hash32, u64> = BTreeMap::new();
        // Many contracts share few packages; only their coins matter.
        let mut packages: BTreeMap<Hash32, Vec<Field>> = BTreeMap::new();
        for (k, b) in store.iter() {
            match b.first() {
                Some(&tag::INSTANCE) => {
                    let c = Contract::from_bytes(b)?;
                    native += u128::from(c.deposit);
                    let p = match packages.entry(c.package) {
                        btree_map::Entry::Vacant(e) => {
                            e.insert(load(store, &c.package)?.holds)
                        }
                        btree_map::Entry::Occupied(e) => e.into_mut(),
                    };
                    for (asset, n) in held_by(p, &c)? {
                        if asset == NATIVE {
                            native += u128::from(n);
                        } else {
                            *found.entry(asset).or_default() += u128::from(n);
                        }
                    }
                    stated.insert(*k, c.entries);
                }
                Some(&tag::ENTRY) => {
                    let e = MapEntry::from_bytes(b)?;
                    native += u128::from(e.deposit);
                    *entries.entry(e.instance).or_default() += 1;
                }
                Some(&tag::ASSET) => {
                    let a = AssetRecord::from_bytes(b)?;
                    if a.supply > a.cap {
                        return Err(Error::Supply("an asset is above its cap"));
                    }
                    supply.insert(*k, u128::from(a.supply));
                }
                Some(&tag::NOTE) => {
                    let n = AssetNote::from_bytes(b)?;
                    *found.entry(n.asset).or_default() += u128::from(n.units);
                }
                Some(&tag::PACKAGE | &tag::INFO | &tag::USAGE) => {}
                _ => return Err(Error::Supply("unknown program record")),
            }
        }
        stated.retain(|_, n| *n != 0);
        if stated != entries {
            return Err(Error::Supply("map entries do not match their contracts"));
        }
        let mut by_key: BTreeMap<Hash32, u128> =
            found.iter().map(|(a, n)| (asset_key(a), *n)).collect();
        by_key.retain(|_, n| *n != 0);
        supply.retain(|_, n| *n != 0);
        if by_key != supply {
            return Err(Error::Supply("a custom asset does not add up"));
        }
        Ok(native)
    }
}

/// What a contract holds, by asset id.
fn held_by(holds: &[Field], c: &Contract) -> Result<Vec<(Hash32, u64)>> {
    if holds.len() != c.holds.len() {
        return Err(Error::Supply("contract does not fit its package"));
    }
    holds
        .iter()
        .zip(&c.holds)
        .filter_map(|(f, n)| match f.ty {
            Type::Coin(a) => Some((a, *n)),
            _ => None,
        })
        .map(|(a, n)| {
            let id = c.assets.get(usize::from(a));
            Ok((*id.ok_or(Error::Supply("unknown asset"))?, n))
        })
        .collect()
}

/// Stored packages were verified when they were published.
fn load(store: &Store, hash: &Hash32) -> Result<Package> {
    let b = store
        .get(&package_key(hash))
        .and_then(<[u8]>::split_first)
        .ok_or(Error::UnknownRecord)?
        .1;
    Package::from_bytes(b).map_err(Error::Core)
}

fn publish(cx: &mut Cx<'_>, bytes: &[u8]) -> Result<()> {
    let p = Package::from_bytes(bytes)?;
    // One encoding only; the decoder promises it, and it costs little to
    // be sure before the hash becomes an identity.
    if p.to_bytes() != bytes {
        return no("the package is not in its one encoding");
    }
    // The verdict is kept for good: a published package runs without being
    // checked again. It is found by the hash of all its bytes, and `verify`
    // looks at nothing else. It does depend on the rules of `verify`: who
    // changes them raises the module's version and has to go through the
    // packages already published.
    bhram_vm::verify(&p).map_err(|e| Error::Module(format!("the package is refused: {e}")))?;
    let hash = Hash32(Package::hash(bytes));
    let info = Info {
        tag: (),
        bytes: u32::try_from(bytes.len()).map_err(|_| Error::Overflow)?,
        state_bytes: u32::try_from(fees::state_bytes(&p)).map_err(|_| Error::Overflow)?,
        own: u8::try_from(fees::own_assets(&p)).map_err(|_| Error::Overflow)?,
        load: fees::load_cost(&p),
        create_cost: fees::call_cost(&p, &p.create),
        action_costs: p.actions.iter().map(|a| fees::call_cost(&p, a)).collect(),
    };
    let mut record = vec![tag::PACKAGE];
    record.extend_from_slice(bytes);
    cx.store_mut().put(package_key(&hash), record)?;
    cx.store_mut().write(info_key(&hash), &info)
}

fn upgrade(cx: &mut Cx<'_>, u: &Upgrade) -> Result<()> {
    let now = cx.time_ms();
    let mut c: Contract = cx.store().read(&u.instance)?.ok_or(Error::UnknownRecord)?;
    if c.mode != MODE_PUBLIC {
        return no("this contract has ended");
    }
    let old = load(cx.store(), &c.package)?;
    let Some(path) = &old.upgrade else {
        return no("this contract can never change");
    };
    match u.change {
        Change::Announce(_) | Change::Withdraw => {
            let terms = old.decode_values(&old.terms, &c.terms)?;
            let Some(Value::Key(by)) = terms.get(usize::from(path.by)) else {
                return no("no upgrade key");
            };
            if !cx.signed_by(&OwnerCommit(*by)) {
                return Err(Error::NotOwner);
            }
        }
        Change::Activate => {}
    }
    match u.change {
        Change::Announce(package) => {
            if !c.pending.is_empty() {
                return no("another change is already announced");
            }
            let new = load(cx.store(), &package)?;
            if !same_shape(&old, &new) {
                return no("the new package has other data, assets or upgrade rules");
            }
            c.pending = vec![Pending {
                package,
                at_ms: now,
            }];
        }
        Change::Withdraw => {
            if c.pending.pop().is_none() {
                return no("nothing is announced");
            }
        }
        Change::Activate => {
            let Some(p) = c.pending.pop() else {
                return no("nothing is announced");
            };
            let from = add(p.at_ms, path.delay_ms)?;
            if now < from {
                return no("the waiting time is not over");
            }
            if now >= add(from, ACTIVATION_WINDOW_MS)? {
                return no("the announcement has lapsed; withdraw it and announce again");
            }
            c.package = p.package;
            c.seq = add(c.seq, 1)?;
        }
    }
    cx.store_mut().write(u.instance, &c)
}
/// Everything but the code.
fn same_shape(a: &Package, b: &Package) -> bool {
    a.assets == b.assets
        && a.enums == b.enums
        && a.structs == b.structs
        && a.terms == b.terms
        && a.state == b.state
        && a.maps == b.maps
        && a.holds == b.holds
        && a.upgrade == b.upgrade
}

/// Map entries of one contract, for the interpreter.
struct Entries<'a> {
    store: &'a Store,
    instance: Hash32,
}
impl Storage for Entries<'_> {
    fn get(&self, map: u8, key: &[u8]) -> Option<Vec<u8>> {
        let e: Option<MapEntry> = self
            .store
            .read(&entry_key(&self.instance, map, key))
            .ok()
            .flatten();
        e.map(|e| e.value)
    }
}

/// One contract a step is about.
struct Loaded {
    id: Hash32,
    package: Package,
    contract: Contract,
}

/// A run in progress.
struct Runner<'c, 'l> {
    cx: &'c mut Cx<'l>,
    tx: [u8; 32],
    owner: OwnerCommit,
    /// Assets not placed anywhere at this moment.
    purse: BTreeMap<Hash32, u64>,
    /// What each account got minus what it gave.
    net: BTreeMap<(OwnerCommit, Hash32), i128>,
    /// Counted at every change of a record: units added to contracts,
    /// deposits and notes; and the change of each supply.
    placed: BTreeMap<Hash32, i128>,
    supply: BTreeMap<Hash32, i128>,
    bucket: u64,
    next_note: u32,
    /// Notes made, of BHRAM too.
    made: u32,
}

impl<'c, 'l> Runner<'c, 'l> {
    fn new(cx: &'c mut Cx<'l>, tx: &Tx, run: &Run) -> Result<Self> {
        if run.version != RUN_VERSION {
            return no("unknown version of a run");
        }
        let now = cx.time_ms();
        if now >= run.before_ms {
            return Err(Error::Expired);
        }
        if run.before_ms > add(now, MAX_AHEAD_MS)? {
            return no("the time limit is more than 7 days ahead");
        }
        if run.steps.is_empty() && run.notes.is_empty() {
            return no("nothing to do");
        }
        if !cx.signed_by(&run.owner) {
            return Err(Error::NotOwner);
        }
        let bucket = cx
            .bucket()
            .checked_sub(run.deposit.micro())
            .ok_or(Error::Overflow)?;
        let mut r = Self {
            tx: tx.hash().0,
            owner: run.owner,
            purse: BTreeMap::new(),
            net: BTreeMap::new(),
            placed: BTreeMap::new(),
            supply: BTreeMap::new(),
            bucket,
            next_note: 0,
            made: 0,
            cx,
        };
        for n in r.cx.spent().to_vec() {
            r.flow(n.owner, NATIVE, -i128::from(n.value.micro()));
        }
        for o in &tx.outputs {
            // Money behind a lock is not received yet.
            if o.lock.is_none() {
                r.flow(o.owner, NATIVE, i128::from(o.value.micro()));
            }
        }
        r.fill(NATIVE, run.deposit.micro())?;
        for id in &run.notes {
            let n: AssetNote = r.cx.store().read(id)?.ok_or(Error::UnknownRecord)?;
            if !r.cx.signed_by(&n.owner) {
                return Err(Error::NotOwner);
            }
            r.cx.store_mut().delete(id);
            r.place(n.asset, -i128::from(n.units));
            r.flow(n.owner, n.asset, -i128::from(n.units));
            r.fill(n.asset, n.units)?;
        }
        Ok(r)
    }

    /// Counted by person: an account whose rights moved to a new key by
    /// a recovery is that new key.
    fn flow(&mut self, who: OwnerCommit, asset: Hash32, n: i128) {
        let who = self.cx.heir(&who);
        *self.net.entry((who, asset)).or_default() += n;
    }
    fn place(&mut self, asset: Hash32, n: i128) {
        *self.placed.entry(asset).or_default() += n;
    }
    fn fill(&mut self, asset: Hash32, n: u64) -> Result<()> {
        let p = self.purse.entry(asset).or_default();
        *p = add(*p, n)?;
        Ok(())
    }
    fn draw(&mut self, asset: Hash32, n: u64) -> Result<()> {
        let left = self.purse.get(&asset).copied().unwrap_or(0);
        let Some(left) = left.checked_sub(n) else {
            return no("not enough in the transaction's purse");
        };
        self.purse.insert(asset, left);
        Ok(())
    }

    /// Money that leaves a program or the purse for good. BHRAM becomes
    /// an ordinary note of the ledger.
    fn pay_out(&mut self, asset: Hash32, n: u64, to: OwnerCommit) -> Result<()> {
        if n == 0 {
            return Ok(());
        }
        if to.is_zero() {
            return no("a payment to nobody");
        }
        self.flow(to, asset, i128::from(n));
        self.made = self.made.checked_add(1).ok_or(Error::Overflow)?;
        if asset == NATIVE {
            self.cx.pay(to, Amount::from_micro(n)?)?;
            return Ok(());
        }
        let id = note_id(&to, &self.tx, self.next_note);
        self.next_note = self.next_note.checked_add(1).ok_or(Error::Overflow)?;
        if self.cx.store().contains(&id) {
            return Err(Error::Supply("asset note exists"));
        }
        self.place(asset, i128::from(n));
        self.cx.store_mut().write(
            id,
            &AssetNote {
                tag: (),
                asset,
                units: n,
                owner: to,
            },
        )
    }
    /// A payment by a program or a refund: to the owner of the run it
    /// goes through the purse.
    fn give(&mut self, asset: Hash32, n: u64, to: OwnerCommit) -> Result<()> {
        if self.cx.heir(&to) == self.cx.heir(&self.owner) {
            self.fill(asset, n)
        } else {
            self.pay_out(asset, n, to)
        }
    }

    /// Returns how many notes it made.
    fn go(mut self, run: &Run) -> Result<u32> {
        self.steps(run)?;
        self.guarantees(run)?;
        self.count()?;
        Ok(self.made)
    }
    /// Everything but the guarantees and the count.
    fn steps(&mut self, run: &Run) -> Result<()> {
        for (i, s) in run.steps.iter().enumerate() {
            let i = u32::try_from(i).map_err(|_| Error::Overflow)?;
            match s {
                Step::Create {
                    package,
                    assets,
                    lend,
                    args,
                } => self.create(i, package, assets, lend, args)?,
                Step::Call {
                    instance,
                    package,
                    action,
                    seq,
                    lend,
                    args,
                } => {
                    let c: Contract = self
                        .cx
                        .store()
                        .read(instance)?
                        .ok_or(Error::UnknownRecord)?;
                    if c.mode == MODE_ENDED {
                        return no("this contract has ended");
                    }
                    if c.package != *package {
                        return no("this contract runs other code than the call was signed for");
                    }
                    if seq.is_some_and(|s| s != c.seq) {
                        return no("the contract changed in the meantime");
                    }
                    if (c.version, c.mode) != (CONTRACT_VERSION, MODE_PUBLIC) {
                        return no("unknown kind of contract");
                    }
                    if commitment(&c.terms, &c.state) != c.commitment {
                        return Err(Error::Supply("contract data and commitment differ"));
                    }
                    let p = load(self.cx.store(), package)?;
                    let at = Loaded {
                        id: *instance,
                        package: p,
                        contract: c,
                    };
                    self.call(at, *action, lend, args)?;
                }
                Step::Send { asset, units, to } => {
                    if *units == 0 {
                        return no("an empty payment");
                    }
                    self.draw(*asset, *units)?;
                    self.pay_out(*asset, *units, *to)?;
                }
                Step::Clear { instance, entries } => self.clear(instance, entries)?,
            }
        }
        // What is left belongs to the owner.
        for (asset, n) in std::mem::take(&mut self.purse) {
            self.pay_out(asset, n, self.owner)?;
        }
        Ok(())
    }

    fn lent(&self, lend: &[OwnerCommit]) -> Result<Vec<[u8; 32]>> {
        for k in lend {
            if !self.cx.signed_by(k) {
                return Err(Error::NotOwner);
            }
        }
        Ok(lend.iter().map(|k| k.0).collect())
    }
    /// Take the coins among the arguments out of the purse.
    fn attach(&mut self, ids: &[Hash32], args: &[Value]) -> Result<()> {
        for a in args {
            if let Value::Coin { asset, amount } = a {
                let id = *ids.get(usize::from(*asset)).ok_or(Error::UnknownRecord)?;
                self.draw(id, *amount)?;
            }
        }
        Ok(())
    }
    /// Supply of the package's own assets; 0 for others, which a program
    /// cannot ask about.
    fn supplies(&self, p: &Package, ids: &[Hash32]) -> Result<Vec<u64>> {
        p.assets
            .iter()
            .zip(ids)
            .map(|(a, id)| match a {
                Asset::Own { .. } => {
                    let a: AssetRecord = self
                        .cx
                        .store()
                        .read(&asset_key(id))?
                        .ok_or(Error::UnknownRecord)?;
                    Ok(a.supply)
                }
                _ => Ok(0),
            })
            .collect()
    }

    fn create(
        &mut self,
        step: u32,
        hash: &Hash32,
        given: &[Hash32],
        lend: &[OwnerCommit],
        args: &[u8],
    ) -> Result<()> {
        let p = load(self.cx.store(), hash)?;
        let info: Info = self
            .cx
            .store()
            .read(&info_key(hash))?
            .ok_or(Error::UnknownRecord)?;
        let id = instance_id(&self.tx, step);
        if self.cx.store().contains(&id) {
            return Err(Error::Supply("contract exists"));
        }
        // Give every asset of the package its id.
        let mut given = given.iter();
        let mut ids = Vec::new();
        for (i, a) in p.assets.iter().enumerate() {
            ids.push(match a {
                Asset::Native => NATIVE,
                Asset::Param { .. } => {
                    let Some(g) = given.next() else {
                        return no("an asset is missing");
                    };
                    if *g != NATIVE && !self.cx.store().contains(&asset_key(g)) {
                        return no("unknown asset");
                    }
                    *g
                }
                Asset::Own {
                    symbol,
                    decimals,
                    cap,
                } => {
                    let a = asset_id(&id, u8::try_from(i).map_err(|_| Error::Overflow)?);
                    self.cx.store_mut().write(
                        asset_key(&a),
                        &AssetRecord {
                            tag: (),
                            issuer: id,
                            symbol: symbol.clone().into_bytes(),
                            decimals: *decimals,
                            cap: *cap,
                            supply: 0,
                        },
                    )?;
                    a
                }
            });
        }
        if given.next().is_some() {
            return no("too many assets");
        }
        // Two names for one asset would let a program confuse them.
        if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
            return no("the same asset is given twice");
        }
        let signers = self.lent(lend)?;
        let args = p.decode_values(&p.create.params, args)?;
        self.attach(&ids, &args)?;
        let out = {
            let env = Env {
                now_ms: self.cx.time_ms(),
                id: id.0,
                signers: &signers,
                supply: &self.supplies(&p, &ids)?,
                storage: &bhram_vm::NoStorage,
            };
            bhram_vm::run(&p, Entry::Create, args, &env)
        }
        .map_err(|e| Error::Module(format!("create {e}")))?;
        let i = out
            .instance
            .as_ref()
            .ok_or(Error::Module("no contract".into()))?;
        let (terms, state) = (bytes(&i.terms), bytes(&i.state));
        let deposit = fees::contract_deposit(
            terms.len(),
            info.state_bytes.into(),
            p.holds.len(),
            ids.len(),
        );
        self.draw(NATIVE, deposit)?;
        self.place(NATIVE, i128::from(deposit));
        let contract = Contract {
            tag: (),
            version: CONTRACT_VERSION,
            mode: MODE_PUBLIC,
            package: *hash,
            assets: ids,
            commitment: commitment(&terms, &state),
            terms,
            state,
            holds: vec![0; p.holds.len()],
            seq: 0,
            entries: 0,
            deposit,
            payer: self.owner,
            pending: Vec::new(),
        };
        self.settle(
            Loaded {
                id,
                package: p,
                contract,
            },
            out,
        )
    }

    fn call(&mut self, at: Loaded, action: u8, lend: &[OwnerCommit], args: &[u8]) -> Result<()> {
        let p = &at.package;
        let f = p
            .actions
            .get(usize::from(action))
            .ok_or(Error::UnknownRecord)?;
        let signers = self.lent(lend)?;
        let args = p.decode_values(&f.params, args)?;
        self.attach(&at.contract.assets, &args)?;
        let before = Instance {
            terms: p.decode_values(&p.terms, &at.contract.terms)?,
            state: p.decode_values(&p.state, &at.contract.state)?,
            holds: at.contract.holds.clone(),
        };
        let out = {
            let env = Env {
                now_ms: self.cx.time_ms(),
                id: at.id.0,
                signers: &signers,
                supply: &self.supplies(p, &at.contract.assets)?,
                storage: &Entries {
                    store: self.cx.store(),
                    instance: at.id,
                },
            };
            bhram_vm::run(p, Entry::Action(action, &before), args, &env)
        }
        .map_err(|e| Error::Module(format!("{} {e}", f.name)))?;
        self.settle(at, out)
    }

    /// Turn an outcome into records.
    fn settle(&mut self, at: Loaded, out: Outcome) -> Result<()> {
        let Loaded {
            id,
            package: p,
            contract: mut c,
        } = at;
        for (asset, n) in held_by(&p.holds, &c)? {
            self.place(asset, -i128::from(n));
        }
        for ((a, asset), (minted, burned)) in p
            .assets
            .iter()
            .zip(&c.assets)
            .zip(out.minted.iter().zip(&out.burned))
        {
            self.change_supply(a, *asset, *minted, *burned)?;
        }
        let mut into = Vec::new();
        for x in &out.payments {
            let asset = *c
                .assets
                .get(usize::from(x.asset))
                .ok_or(Error::UnknownRecord)?;
            match x.into {
                None => self.give(asset, x.amount, OwnerCommit(x.to))?,
                Some(h) => into.push((asset, x.amount, OwnerCommit(x.to), Hash32(h))),
            }
        }
        let sizes = p.sizes();
        for ((map, key), value) in out.writes {
            let place = entry_key(&id, map, &key);
            let old: Option<MapEntry> = self.cx.store().read(&place)?;
            match (old, value) {
                (None, None) => {}
                (Some(e), None) => {
                    self.cx.store_mut().delete(&place);
                    c.entries = c.entries.checked_sub(1).ok_or(Error::Overflow)?;
                    self.place(NATIVE, -i128::from(e.deposit));
                    self.give(NATIVE, e.deposit, e.payer)?;
                }
                (Some(mut e), Some(v)) => {
                    e.value = v;
                    self.cx.store_mut().write(place, &e)?;
                }
                (None, Some(value)) => {
                    let def = p.maps.get(usize::from(map)).ok_or(Error::UnknownRecord)?;
                    let deposit = fees::entry_deposit(key.len(), sizes.measure(&def.value).bytes);
                    self.draw(NATIVE, deposit)?;
                    self.place(NATIVE, i128::from(deposit));
                    c.entries = add(c.entries, 1)?;
                    self.cx.store_mut().write(
                        place,
                        &MapEntry {
                            tag: (),
                            instance: id,
                            map,
                            key,
                            value,
                            deposit,
                            payer: self.owner,
                        },
                    )?;
                }
            }
        }
        match out.instance {
            Some(i) => {
                c.terms = bytes(&i.terms);
                c.state = bytes(&i.state);
                c.commitment = commitment(&c.terms, &c.state);
                c.holds = i.holds;
                c.seq = add(c.seq, 1)?;
                for (asset, n) in held_by(&p.holds, &c)? {
                    self.place(asset, i128::from(n));
                }
                self.cx.store_mut().write(id, &c)?;
            }
            None => {
                if c.entries != 0 {
                    // Refusing here would lock the money whenever an
                    // entry is left, or added by a stranger.
                    c.mode = MODE_ENDED;
                    c.holds.iter_mut().for_each(|n| *n = 0);
                    c.pending.clear();
                    c.seq = add(c.seq, 1)?;
                    self.cx.store_mut().write(id, &c)?;
                } else {
                    self.forget(&id, &c)?;
                }
            }
        }
        // Only now, when the payer's own record is written: the receiver
        // may be the payer.
        for (asset, n, to, into) in into {
            self.give_into(asset, n, to, into)?;
        }
        Ok(())
    }
    /// A payment into a contract. If it cannot go there, for whatever
    /// reason, it is an ordinary payment to `to`, so no receiver can hold
    /// up the payer, and the coins are never without an owner.
    fn give_into(&mut self, asset: Hash32, n: u64, to: OwnerCommit, into: Hash32) -> Result<()> {
        let Some((at, out)) = self.through_door(asset, n, &into) else {
            return self.give(asset, n, to);
        };
        self.settle(at, out)
    }
    /// What the contract's `deposit` would do with these coins. It has to
    /// take one coin and nothing else, need nobody's signature, cost no more
    /// than the payer's program paid for, and only keep the coins: no
    /// payments, no map entries, no minting. So settling it cannot fail,
    /// and payments never lead on from contract to contract.
    fn through_door(&self, asset: Hash32, n: u64, into: &Hash32) -> Option<(Loaded, Outcome)> {
        let store = self.cx.store();
        if store.get(into).and_then(|b| b.first()) != Some(&tag::INSTANCE) {
            return None;
        }
        let c: Contract = store.read(into).ok()??;
        if (c.version, c.mode) != (CONTRACT_VERSION, MODE_PUBLIC)
            || commitment(&c.terms, &c.state) != c.commitment
        {
            return None;
        }
        let info: Info = store.read(&info_key(&c.package)).ok()??;
        let p = load(store, &c.package).ok()?;
        let i = p.actions.iter().position(|f| f.name == DOOR)?;
        let f = p.actions.get(i)?;
        let [Field { ty: Type::Coin(a), .. }] = f.params.as_slice() else {
            return None;
        };
        if c.assets.get(usize::from(*a)) != Some(&asset) {
            return None;
        }
        let coin = Value::Coin { asset: *a, amount: n };
        let work = fees::step_cost(info.bytes.into(), info.load, coin.to_bytes().len());
        if work.saturating_add(*info.action_costs.get(i)?) > fees::DOOR_COST {
            return None;
        }
        let before = Instance {
            terms: p.decode_values(&p.terms, &c.terms).ok()?,
            state: p.decode_values(&p.state, &c.state).ok()?,
            holds: c.holds.clone(),
        };
        let env = Env {
            now_ms: self.cx.time_ms(),
            id: into.0,
            signers: &[],
            supply: &self.supplies(&p, &c.assets).ok()?,
            storage: &Entries { store, instance: *into },
        };
        let action = u8::try_from(i).ok()?;
        let out = bhram_vm::run(&p, Entry::Action(action, &before), vec![coin], &env).ok()?;
        let keeps = out.instance.is_some()
            && out.payments.is_empty()
            && out.writes.is_empty()
            && out.minted.iter().chain(&out.burned).all(|n| *n == 0);
        keeps.then_some((
            Loaded { id: *into, package: p, contract: c },
            out,
        ))
    }
    /// The record goes, its storage money goes back.
    fn forget(&mut self, id: &Hash32, c: &Contract) -> Result<()> {
        self.cx.store_mut().delete(id);
        self.place(NATIVE, -i128::from(c.deposit));
        self.give(NATIVE, c.deposit, c.payer)
    }
    fn clear(&mut self, id: &Hash32, entries: &[Hash32]) -> Result<()> {
        let mut c: Contract = self.cx.store().read(id)?.ok_or(Error::UnknownRecord)?;
        if c.mode != MODE_ENDED {
            return no("this contract has not ended");
        }
        if entries.is_empty() {
            return no("nothing to do");
        }
        for place in entries {
            // Another kind of record has another first byte.
            let kind = self.cx.store().get(place).and_then(|b| b.first());
            if kind != Some(&tag::ENTRY) {
                return Err(Error::UnknownRecord);
            }
            let e: MapEntry = self.cx.store().read(place)?.ok_or(Error::UnknownRecord)?;
            if e.instance != *id {
                return no("an entry of another contract");
            }
            self.cx.store_mut().delete(place);
            c.entries = c.entries.checked_sub(1).ok_or(Error::Overflow)?;
            self.place(NATIVE, -i128::from(e.deposit));
            self.give(NATIVE, e.deposit, e.payer)?;
        }
        if c.entries == 0 {
            return self.forget(id, &c);
        }
        self.cx.store_mut().write(*id, &c)
    }

    fn change_supply(&mut self, a: &Asset, id: Hash32, minted: u64, burned: u64) -> Result<()> {
        if minted == 0 && burned == 0 {
            return Ok(());
        }
        if minted != 0 && !matches!(a, Asset::Own { .. }) {
            return Err(Error::Supply("a program minted a foreign asset"));
        }
        if id == NATIVE {
            return self.cx.burn(Amount::from_micro(burned)?);
        }
        let mut r: AssetRecord = self
            .cx
            .store()
            .read(&asset_key(&id))?
            .ok_or(Error::UnknownRecord)?;
        r.supply = add(r.supply, minted)?
            .checked_sub(burned)
            .ok_or(Error::Overflow)?;
        if r.supply > r.cap {
            return no("above the asset's cap");
        }
        *self.supply.entry(id).or_default() += i128::from(minted) - i128::from(burned);
        self.cx.store_mut().write(asset_key(&id), &r)
    }

    /// Every account that ends with less of something must have said so.
    fn guarantees(&self, run: &Run) -> Result<()> {
        let mut said: BTreeMap<OwnerCommit, &Guarantee> = BTreeMap::new();
        for g in &run.guarantees {
            if !self.cx.signed_by(&g.account) {
                return no("a guarantee for somebody who did not sign");
            }
            for l in [&g.gives, &g.gets] {
                let sorted = l.windows(2).all(|w| match w {
                    [a, b] => a.asset < b.asset,
                    _ => true,
                });
                if !sorted {
                    return no("the limits of a guarantee must be in order, each asset once");
                }
            }
            if said.insert(self.cx.heir(&g.account), g).is_some() {
                return no("two guarantees for one account");
            }
        }
        for ((who, asset), n) in &self.net {
            if *n >= 0 {
                continue;
            }
            let most = said
                .get(who)
                .and_then(|g| g.gives.iter().find(|l| l.asset == *asset))
                .map_or(0, |l| i128::from(l.units));
            if -n > most {
                return no(format!(
                    "{} would give {} of {}, more than the {most} it agreed to",
                    bhram_core::Address(*who),
                    -n,
                    if *asset == NATIVE {
                        "BHRAM".into()
                    } else {
                        asset.to_string()
                    },
                ));
            }
        }
        for g in &run.guarantees {
            for l in &g.gets {
                let who = self.cx.heir(&g.account);
                let got = self.net.get(&(who, l.asset)).copied().unwrap_or(0);
                if got < i128::from(l.units) {
                    return no(format!(
                        "{} would receive {got} instead of at least {}",
                        bhram_core::Address(g.account),
                        l.units
                    ));
                }
            }
        }
        Ok(())
    }

    /// The books of this run, kept beside the program's own results.
    fn count(&self) -> Result<()> {
        let of = |m: &BTreeMap<Hash32, i128>, a: &Hash32| m.get(a).copied().unwrap_or(0);
        for a in self.placed.keys().chain(self.supply.keys()) {
            if *a != NATIVE && of(&self.placed, a) != of(&self.supply, a) {
                return Err(Error::Supply("a custom asset does not add up"));
            }
        }
        let bucket = i128::from(self.cx.bucket()) - i128::from(self.bucket);
        if of(&self.placed, &NATIVE) != bucket {
            return Err(Error::Supply("program money does not add up"));
        }
        Ok(())
    }
}

fn bytes(v: &[Value]) -> Vec<u8> {
    let mut o = Vec::new();
    v.iter().for_each(|x| x.encode(&mut o));
    o
}

/// Encode arguments for a step.
pub fn encode_args(v: &[Value]) -> Vec<u8> {
    bytes(v)
}
/// Shape of the arguments of `create` (`None`) or an action.
pub fn parameters(p: &Package, action: Option<u8>) -> Option<&[Field]> {
    match action {
        None => Some(&p.create.params),
        Some(a) => p.actions.get(usize::from(a)).map(|f| f.params.as_slice()),
    }
}
/// A program transaction, unsigned parts only.
pub fn payload<T: Encode>(kind: u8, body: &T) -> Payload {
    Payload::Module {
        kind,
        body: body.to_bytes(),
    }
}
