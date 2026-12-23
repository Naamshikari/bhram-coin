//! On the main network: reserves, the door of every zone, and its steps.
use crate::*;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{Amount, Decode, Encode, Hash32, ModuleProof, OwnerCommit, Tx};
use bhram_ledger::module::*;
use bhram_ledger::{Error, Result};

pub struct MainSide;

/// Where records are in the table, for `Ledger::prove_module`.
pub mod keys {
    use bhram_core::hash::tagged_hash;
    use bhram_core::Hash32;
    pub fn zone(id: &Hash32) -> Hash32 {
        Hash32(tagged_hash("zone", &[&id.0]))
    }
    pub fn item(zone: &Hash32, n: u64) -> Hash32 {
        Hash32(tagged_hash("zone-item", &[&zone.0, &n.to_le_bytes()]))
    }
    /// The limit shared by all zones.
    pub fn room() -> Hash32 {
        Hash32(tagged_hash("zone-room", &[]))
    }
}

/// One hybrid signature check, in milliseconds, rounded up.
const SIG_UNITS: u32 = 1;

fn refuse<T>(why: &str) -> Result<T> {
    Err(Error::Module(why.into()))
}
fn units(sigs: usize) -> u32 {
    u32::try_from(sigs)
        .unwrap_or(u32::MAX)
        .saturating_mul(SIG_UNITS)
}
fn less(from: u64, n: u64) -> Result<u64> {
    from.checked_sub(n)
        .ok_or_else(|| Error::Module("more than the zone's reserve".into()))
}
fn more(to: u64, n: u64) -> Result<u64> {
    to.checked_add(n).ok_or(Error::Overflow)
}

/// How a zone is doing, for wallets and the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub reserve: u64,
    pub steps: u64,
    /// Items at the door.
    pub waiting: u64,
    /// Witnesses with a full bond now.
    pub witnesses: usize,
    /// Its witnesses are late or gone: anybody may make its steps.
    pub open_to_all: bool,
    /// Whose turn it is now, by the key he signs with.
    pub turn: Option<OwnerCommit>,
}

impl MainSide {
    pub fn find(s: &Store, id: &Hash32) -> Result<Option<Zone>> {
        Ok(match s.read(&keys::zone(id))? {
            Some(Record::Zone(z)) => Some(z),
            _ => None,
        })
    }
    pub fn zone(s: &Store, id: &Hash32) -> Result<Zone> {
        Self::find(s, id)?.ok_or(Error::UnknownRecord)
    }
    pub fn item(s: &Store, id: &Hash32, n: u64) -> Result<Option<Item>> {
        Ok(match s.read(&keys::item(id, n))? {
            Some(Record::Item(i)) => Some(i),
            _ => None,
        })
    }
    /// All zones. Linear in everything that waits: not for every block.
    pub fn zones(s: &Store) -> Result<Vec<(Hash32, Zone)>> {
        let mut out = Vec::new();
        for (_, bytes) in s.iter() {
            if let Record::Zone(z) = Record::from_bytes(bytes)? {
                out.push((z.id, z));
            }
        }
        Ok(out)
    }
    /// The next `n` items a step takes, or fewer if fewer may be taken in
    /// this block.
    pub fn next_items(v: &View<'_>, id: &Hash32, n: u32) -> Result<Vec<Item>> {
        let z = Self::zone(v.store(), id)?;
        let mut out = Vec::new();
        for k in (z.taken..z.came).take(n.min(MAX_TAKEN) as usize) {
            let i = Self::item(v.store(), id, k)?.ok_or(Error::UnknownRecord)?;
            if i.height >= v.height() {
                break;
            }
            out.push(i);
        }
        Ok(out)
    }
    /// The first waiting item is overdue.
    pub fn late(v: &View<'_>, id: &Hash32, z: &Zone) -> Result<bool> {
        Ok(Self::item(v.store(), id, z.taken)?.is_some_and(|i| v.epoch() >= i.due))
    }
    /// The keys of the witnesses who still have a full bond.
    fn serving(v: &View<'_>, z: &Zone) -> Vec<OwnerCommit> {
        z.witnesses
            .iter()
            .filter_map(|w| v.bonded(w))
            .filter(|b| !b.banned && b.bond >= v.min_bond())
            .map(|b| b.keys.commit())
            .collect()
    }
    /// Whose turn it is in this block. `None`: no witness is left.
    pub fn turn(v: &View<'_>, z: &Zone) -> Option<OwnerCommit> {
        let who = Self::serving(v, z);
        let n = (v.height() / TURN_BLOCKS).checked_rem(who.len() as u64)?;
        who.get(usize::try_from(n).ok()?).copied()
    }
    pub fn status(v: &View<'_>, id: &Hash32) -> Result<Status> {
        let z = Self::zone(v.store(), id)?;
        let turn = Self::turn(v, &z);
        Ok(Status {
            reserve: z.reserve,
            steps: z.steps,
            waiting: z.came.saturating_sub(z.taken),
            witnesses: Self::serving(v, &z).len(),
            open_to_all: turn.is_none() || Self::late(v, id, &z)?,
            turn,
        })
    }
    /// May the author make this step? The witness whose turn it is; anybody,
    /// once something is overdue or no witness is left. While something is
    /// overdue every step must take at least the first item, so whoever
    /// steps, the queue moves.
    fn check_author(v: &View<'_>, z: &Zone, s: &Step, takes: bool) -> Result<bool> {
        if Self::late(v, &s.zone, z)? {
            if !takes {
                return refuse("something is overdue at the zone's door");
            }
            return Ok(true);
        }
        match Self::turn(v, z) {
            Some(w) if w != s.author => refuse("another witness has the turn"),
            Some(_) => Ok(false),
            None => Ok(true),
        }
    }
    /// Bytes zones may use in this block.
    pub fn room(v: &View<'_>) -> Result<u64> {
        Ok(match v.store().read(&keys::room())? {
            Some(Record::Room { left, time_ms }) => {
                let ms = v.time_ms().saturating_sub(time_ms);
                let new = ms.saturating_mul(ZONE_BYTES_PER_SEC) / 1_000;
                left.saturating_add(new).min(MAX_ROOM)
            }
            _ => MAX_ROOM,
        })
    }

    fn quote_step(v: &View<'_>, tx: &Tx, body: &[u8]) -> Result<Quote> {
        let s = Step::from_bytes(body)?;
        let z = Self::zone(v.store(), &s.zone)?;
        if s.number != z.steps {
            return refuse("not the zone's next step");
        }
        if tx.signer_keys(&s.author).is_none() || tx.signers.len() != 1 {
            return refuse("a step has the signature of its author and no other");
        }
        if !tx.inputs.is_empty() {
            return refuse("a step pays from its fees");
        }
        if tx.proof.commitment() != Some(s.data) {
            return refuse("other data than the step names");
        }
        let d = data_of(tx)?;
        let late = Self::check_author(v, &z, &s, !d.taken.is_empty())?;
        let all = d.taken.len().saturating_add(d.txs.len());
        if all == 0 {
            return refuse("an empty step");
        }
        // Every member checks a payment here as he would outside a zone,
        // so it costs the main network's fee here too.
        if tx.fee.micro() < (all as u64).saturating_mul(MIN_FEE_MICRO) {
            return refuse("less than the least fee for everything in the step");
        }
        let need = size(tx).saturating_add(if late { 0 } else { LATE_ROOM });
        if need > Self::room(v)? {
            return Err(Error::BlockFull("steps of zones"));
        }
        let sigs = d.txs.iter().map(|t| t.signers.len()).sum::<usize>();
        Ok(Quote {
            verify_units: units(sigs.saturating_add(1)),
            release: s.fees,
            ..Quote::default()
        })
    }

    fn step(cx: &mut Cx<'_>, tx: &Tx, body: &[u8]) -> Result<()> {
        let s = Step::from_bytes(body)?;
        let d = data_of(tx)?;
        if !cx.signed(&s.author) {
            return refuse("a step has the signature of its author");
        }
        let mut z = Self::zone(cx.store(), &s.zone)?;
        if d.tree.root() != z.root {
            return refuse("not the zone's tree");
        }
        let n = u32::try_from(d.taken.len()).map_err(|_| Error::Overflow)?;
        let items = Self::next_items(&cx.view(), &s.zone, n)?;
        if items.len() != d.taken.len() || !items.iter().zip(&d.taken).all(|(i, t)| t.is(&i.what)) {
            return refuse("not what waits at the zone's door");
        }
        let done = {
            let heir = |who: &OwnerCommit| cx.heir(who);
            Rules::at(&cx.view(), s.zone, &heir).run(&d, z.taken, false)?
        };
        if done.tree.root() != s.root || done.fees != s.fees.micro() {
            return refuse("the step does not lead there");
        }
        let room = Record::Room {
            left: Self::room(&cx.view())?.saturating_sub(size(tx)),
            time_ms: cx.time_ms(),
        };
        cx.store_mut().write(keys::room(), &room)?;
        for n in (z.taken..).take(items.len()) {
            cx.store_mut().delete(&keys::item(&s.zone, n));
        }
        z.taken = more(z.taken, items.len() as u64)?;
        z.steps = more(z.steps, 1)?;
        z.root = s.root;
        let out = done.exits.iter().try_fold(done.fees, |sum, e| {
            sum.checked_add(e.amount.micro()).ok_or(Error::Overflow)
        })?;
        z.reserve = less(z.reserve, out)?;
        if done.tree.is_empty() && z.taken == z.came {
            // Everybody has left. Nothing can be behind this but a fault.
            if z.reserve != 0 {
                return refuse("coins of a zone are in no note");
            }
            cx.store_mut().delete(&keys::zone(&s.zone));
        } else {
            save(cx, &s.zone, z)?;
        }
        for e in done.exits {
            let there = match e.zone {
                Some(to) => Self::find(cx.store(), &to)?.map(|_| to),
                None => None,
            };
            if let Some(to) = there {
                let what = What::Coins {
                    to: e.to,
                    amount: e.amount,
                };
                file(cx, &to, what)?;
            } else {
                cx.pay(e.to, e.amount)?;
            }
        }
        Ok(())
    }
}
fn size(tx: &Tx) -> u64 {
    tx.to_bytes().len() as u64
}

fn data_of(tx: &Tx) -> Result<StepData> {
    match &tx.proof {
        ModuleProof::Raw(bytes) => Ok(StepData::from_bytes(bytes)?),
        _ => refuse("a step without its data"),
    }
}
fn save(cx: &mut Cx<'_>, id: &Hash32, z: Zone) -> Result<()> {
    cx.store_mut().write(keys::zone(id), &Record::Zone(z))
}
/// Put something at a zone's door. What it brings counts into the
/// zone's reserve at once.
fn file(cx: &mut Cx<'_>, id: &Hash32, what: What) -> Result<()> {
    let mut z = MainSide::zone(cx.store(), id)?;
    let brings = match what {
        What::Coins { amount, .. } => amount.micro(),
        What::Asked(_) => ITEM_FEE,
    };
    z.reserve = more(z.reserve, brings)?;
    let item = Item {
        what,
        height: cx.height(),
        due: more(cx.epoch(), DUE_EPOCHS)?,
    };
    let n = z.came;
    z.came = more(n, 1)?;
    cx.store_mut()
        .write(keys::item(id, n), &Record::Item(item))?;
    save(cx, id, z)
}

impl Module for MainSide {
    fn id(&self) -> ModuleId {
        ModuleId::Zones
    }
    fn version(&self) -> u16 {
        3
    }
    fn kinds(&self) -> &[u8] {
        &[OPEN, ENTER, ASK, STEP]
    }
    fn takes_proof(&self, kind: u8) -> bool {
        kind == STEP
    }
    fn keeps_proof(&self, kind: u8) -> bool {
        kind == STEP
    }

    fn quote(&self, v: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<Quote> {
        match kind {
            OPEN => {
                let o = Open::from_bytes(body)?;
                if o.witnesses.len() < MIN_WITNESSES
                    || !o.witnesses.windows(2).all(|w| matches!(w, [a, b] if a < b))
                {
                    return refuse("7 to 15 witnesses, each once");
                }
                if o.reserve.micro() < MIN_ENTRY || o.owner.is_zero() {
                    return refuse("reserve or its owner");
                }
                let mut names = Vec::new();
                for w in &o.witnesses {
                    if tx.signer_keys(w).is_none() {
                        return refuse("every witness must sign");
                    }
                    let b = v.bonded(w).ok_or(Error::UnknownValidator)?;
                    if b.keys.commit() != *w || b.banned || b.bond < v.min_bond() {
                        return refuse("a witness has no bond or another key");
                    }
                    names.push(b.name);
                }
                names.sort();
                names.dedup();
                if names.len() != o.witnesses.len() {
                    return refuse("7 to 15 witnesses, each once");
                }
                Ok(Quote {
                    verify_units: units(tx.signers.len()),
                    deposit: o.reserve,
                    ..Quote::default()
                })
            }
            ENTER => {
                let e = Enter::from_bytes(body)?;
                if e.amount.micro() < MIN_ENTRY || e.to.is_zero() {
                    return refuse("amount or receiver");
                }
                Self::zone(v.store(), &e.zone)?;
                Ok(Quote {
                    deposit: e.amount,
                    ..Quote::default()
                })
            }
            ASK => {
                let a = Ask::from_bytes(body)?;
                Self::zone(v.store(), &a.zone)?;
                if a.tx.to_bytes().len() > MAX_ASK_BYTES
                    || a.tx.inputs.len().saturating_add(a.tx.outputs.len()) > MAX_ASK_NOTES
                {
                    return refuse("too large to be brought to a zone's door");
                }
                a.tx.check_shape(&network_of(&v.genesis_hash(), &a.zone))?;
                Ok(Quote {
                    verify_units: units(a.tx.signers.len()),
                    deposit: Amount::from_micro(ITEM_FEE)?,
                    ..Quote::default()
                })
            }
            STEP => Self::quote_step(v, tx, body),
            _ => refuse("unknown kind"),
        }
    }

    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
        match kind {
            OPEN => {
                let o = Open::from_bytes(body)?;
                let id = Hash32(tx.hash().0);
                let mut witnesses = Vec::new();
                for w in &o.witnesses {
                    if !cx.signed(w) {
                        return refuse("every witness must sign");
                    }
                    let b = cx.view().bonded(w).ok_or(Error::UnknownValidator)?;
                    witnesses.push(b.name);
                }
                witnesses.sort();
                let z = Zone {
                    id,
                    witnesses,
                    root: Tree::new().root(),
                    opened: cx.height(),
                    steps: 0,
                    reserve: 0,
                    came: 0,
                    taken: 0,
                };
                save(cx, &id, z)?;
                let what = What::Coins {
                    to: o.owner,
                    amount: o.reserve,
                };
                file(cx, &id, what)
            }
            ENTER => {
                let e = Enter::from_bytes(body)?;
                let what = What::Coins {
                    to: e.to,
                    amount: e.amount,
                };
                file(cx, &e.zone, what)
            }
            ASK => {
                let a = Ask::from_bytes(body)?;
                a.tx.check_signatures()?;
                file(cx, &a.zone, What::Asked(full_digest(&a.tx)))
            }
            STEP => Self::step(cx, tx, body),
            _ => refuse("unknown kind"),
        }
    }

    fn held(&self, s: &Store) -> Result<u128> {
        let mut sum = 0u128;
        for (_, bytes) in s.iter() {
            if let Record::Zone(z) = Record::from_bytes(bytes)? {
                sum += u128::from(z.reserve);
            }
        }
        Ok(sum)
    }
}
