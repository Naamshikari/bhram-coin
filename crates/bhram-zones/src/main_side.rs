//! On the main network: reserves, the door of every zone, and its steps.
use crate::*;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{Decode, Encode, Hash32, ModuleProof, OwnerCommit, Tx};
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
    /// May the signers of a step make it? The witness whose turn it is;
    /// anybody, once something is overdue or no witness is left. While
    /// something is overdue every step must take at least the first item,
    /// so whoever steps, the queue moves.
    pub fn check_author(v: &View<'_>, z: &Zone, s: &Step, tx: &Tx) -> Result<()> {
        if Self::late(v, &s.zone, z)? {
            if s.taken == 0 {
                return refuse("something is overdue at the zone's door");
            }
            return Ok(());
        }
        match Self::turn(v, z) {
            Some(w) if tx.signer_keys(&w).is_none() => refuse("another witness has the turn"),
            _ => Ok(()),
        }
    }

    fn quote_step(v: &View<'_>, tx: &Tx, body: &[u8]) -> Result<Quote> {
        let s = Step::from_bytes(body)?;
        let z = Self::zone(v.store(), &s.zone)?;
        if s.number != z.steps {
            return refuse("not the zone's next step");
        }
        if tx.signers.is_empty() {
            return refuse("somebody must sign a step");
        }
        Self::check_author(v, &z, &s, tx)?;
        if tx.proof.commitment() != Some(s.data) {
            return refuse("other data than the step names");
        }
        let d = data_of(tx)?;
        if s.taken as usize != Self::next_items(v, &s.zone, s.taken)?.len() {
            return refuse("more items than are waiting");
        }
        let payments = d.asked.len().saturating_add(d.txs.len());
        if s.taken == 0 && payments == 0 {
            return refuse("an empty step");
        }
        // Every member checks a payment here as he would outside a zone,
        // so it costs the main network's fee here too.
        let least = (payments.max(1) as u64).saturating_mul(MIN_FEE_MICRO);
        if tx.fee.micro() < least {
            return refuse("less than the least fee for every payment in the step");
        }
        let sigs = d.txs.iter().map(|t| t.signers.len()).sum::<usize>();
        Ok(Quote {
            verify_units: units(sigs.saturating_add(tx.signers.len())),
            release: s.fees,
            ..Quote::default()
        })
    }

    fn step(cx: &mut Cx<'_>, tx: &Tx, body: &[u8]) -> Result<()> {
        let s = Step::from_bytes(body)?;
        let d = data_of(tx)?;
        let mut z = Self::zone(cx.store(), &s.zone)?;
        if d.tree.root() != z.root {
            return refuse("not the zone's tree");
        }
        let items = Self::next_items(&cx.view(), &s.zone, s.taken)?;
        let done = {
            let heir = |who: &OwnerCommit| cx.heir(who);
            Rules {
                zone: s.zone,
                main: cx.genesis_hash(),
                height: cx.height(),
                time_ms: cx.time_ms(),
                heir: &heir,
            }
            .run(&d.tree, z.taken, &items, &d.asked, &d.txs, false)?
        };
        if done.tree.root() != s.root || done.fees != s.fees.micro() {
            return refuse("the step does not lead there");
        }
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
            let next = e
                .zone
                .map(|to| Ok::<_, Error>((to, Self::find(cx.store(), &to)?)));
            match next.transpose()? {
                Some((to, Some(_))) => {
                    let what = What::Coins {
                        to: e.to,
                        amount: e.amount,
                    };
                    file(cx, &to, what)?;
                }
                _ => {
                    cx.pay(e.to, e.amount)?;
                }
            }
        }
        Ok(())
    }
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
/// Put something at a zone's door. Coins count into its reserve at once.
fn file(cx: &mut Cx<'_>, id: &Hash32, what: What) -> Result<()> {
    let mut z = MainSide::zone(cx.store(), id)?;
    if let What::Coins { amount, .. } = what {
        z.reserve = more(z.reserve, amount.micro())?;
    }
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
        2
    }
    fn kinds(&self) -> &[u8] {
        &[OPEN, ENTER, ASK, STEP]
    }
    fn takes_proof(&self, kind: u8) -> bool {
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
                    let b = cx.view().bonded(w).ok_or(Error::UnknownValidator)?;
                    witnesses.push(b.name);
                }
                witnesses.sort();
                let z = Zone {
                    witnesses,
                    root: Tree::new().root(),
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
