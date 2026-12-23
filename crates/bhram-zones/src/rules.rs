//! What a step does, as a pure function of the old tree, the items it
//! takes and its payments. The author, every member and every wallet
//! that follows the zone run exactly this.
use crate::{Exit, StepData, Taken, Tree, TreeError, ITEM_FEE, LEAVE, MIN_ENTRY};
use bhram_core::hash::tagged_hash;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{
    Amount, CoreError, Decode, Encode, GenesisHash, Hash32, ModuleProof, Note, NoteId, OwnerCommit,
    Payload, Tx,
};
use bhram_ledger::module::View;
use bhram_ledger::{Error, Result};
use bhram_script::{check_spends, BlockContext};
use std::cell::RefCell;
use std::collections::BTreeSet;

/// Payments of a zone name this as their network, so none is valid
/// anywhere else.
pub fn network_of(main: &GenesisHash, zone: &Hash32) -> GenesisHash {
    GenesisHash(tagged_hash("zone-network", &[&main.0, &zone.0]))
}
/// A payment with its signatures. The id does not cover them, and a
/// copy with broken ones must not count as the one that was brought.
pub fn full_digest(tx: &Tx) -> Hash32 {
    Hash32(tagged_hash("zone-asked", &[&tx.to_bytes()]))
}
/// The note that `amount` at the door as item `n` becomes inside the
/// zone: less what it brings for the step.
pub fn entry_note(zone: &Hash32, n: u64, to: OwnerCommit, amount: Amount) -> Result<Note> {
    let id = tagged_hash("zone-entry-note", &[&zone.0, &n.to_le_bytes()]);
    let left = amount.micro().checked_sub(ITEM_FEE);
    Ok(Note {
        id: NoteId(id),
        value: Amount::from_micro(left.ok_or(Error::Overflow)?)?,
        owner: to,
        lock: None,
    })
}

/// Where and when a step happens.
pub struct Rules<'a> {
    pub zone: Hash32,
    pub main: GenesisHash,
    /// Of the main block that carries it: the only clock.
    pub height: u64,
    pub time_ms: u64,
    /// Who holds an owner's rights now, see `Ledger::heir`: a wallet
    /// recovered on the main network is recovered in its zones.
    pub heir: &'a dyn Fn(&OwnerCommit) -> OwnerCommit,
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub tree: Tree,
    pub fees: u64,
    pub exits: Vec<Exit>,
}

/// The two ways a payment can fail. Only the second one is the
/// payment's own fault.
pub(crate) enum Fault {
    NotOpened,
    Payment(Error),
}
impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        Fault::Payment(e)
    }
}
impl From<CoreError> for Fault {
    fn from(e: CoreError) -> Self {
        Fault::Payment(e.into())
    }
}
fn no<T>(why: &str) -> std::result::Result<T, Fault> {
    Err(Fault::Payment(Error::Module(why.into())))
}
impl Fault {
    fn from_tree(e: TreeError, id: &NoteId) -> Self {
        match e {
            TreeError::NotOpened => Fault::NotOpened,
            TreeError::Unknown => Fault::Payment(Error::UnknownNote(*id)),
            TreeError::Taken => Fault::Payment(Error::Module("note number taken".into())),
        }
    }
    pub(crate) fn error(self) -> Error {
        match self {
            Fault::NotOpened => Error::Module("the step hides a part of the tree it needs".into()),
            Fault::Payment(e) => e,
        }
    }
}

impl<'a> Rules<'a> {
    /// In the block `v` stands at.
    pub fn at(v: &View<'_>, zone: Hash32, heir: &'a dyn Fn(&OwnerCommit) -> OwnerCommit) -> Self {
        Self {
            zone,
            main: v.genesis_hash(),
            height: v.height(),
            time_ms: v.time_ms(),
            heir,
        }
    }
    pub fn network(&self) -> GenesisHash {
        network_of(&self.main, &self.zone)
    }
    /// One payment on a copy of the tree. The caller answers for the
    /// signatures.
    pub(crate) fn pay(
        &self,
        tree: &Tree,
        tx: &Tx,
    ) -> std::result::Result<(Tree, Option<Exit>), Fault> {
        tx.check_shape(&self.network())?;
        if tx.valid_until != 0 && self.height > tx.valid_until {
            return Err(Error::Expired.into());
        }
        let exit = match &tx.payload {
            Payload::Transfer => None,
            Payload::Module { kind: LEAVE, body } => {
                let e = Exit::from_bytes(body)?;
                if e.to.is_zero() || e.amount.is_zero() || e.zone == Some(self.zone) {
                    return no("where to, or how much?");
                }
                if e.zone.is_some() && e.amount.micro() < MIN_ENTRY {
                    return no("too little for another zone's door");
                }
                if tx.inputs.is_empty() || tx.fee.micro() < MIN_FEE_MICRO {
                    return no("leaving spends notes and pays a fee");
                }
                if tx.proof != ModuleProof::None {
                    return no("a proof is not wanted");
                }
                Some(e)
            }
            _ => return no("not possible in a zone"),
        };
        let mut tree = tree.clone();
        let mut spent = Vec::new();
        for i in &tx.inputs {
            let n = tree.remove(&i.note);
            spent.push(n.map_err(|e| Fault::from_tree(e, &i.note))?);
        }
        let now = BlockContext {
            height: self.height,
            time_ms: self.time_ms,
        };
        // As on the main network: a signature nobody needs refuses the
        // payment, or whoever passes it on could add his own.
        let asked = RefCell::new(BTreeSet::new());
        let gate = check_spends(tx, &spent, &now, |who| {
            let heir = (self.heir)(who);
            asked.borrow_mut().insert(heir);
            heir
        });
        gate.map_err(Error::from)?;
        let asked = asked.into_inner();
        if tx.signer_commits().iter().any(|s| !asked.contains(s)) {
            return no("a signature nobody asked for");
        }
        let come = Amount::sum(spent.iter().map(|n| n.value))?;
        let left = exit.map_or(Amount::ZERO, |e| e.amount);
        if come != Amount::sum([tx.total_out()?, left])? {
            return Err(Error::Unbalanced.into());
        }
        for n in tx.output_notes() {
            let id = n.id;
            tree.insert(n).map_err(|e| Fault::from_tree(e, &id))?;
        }
        Ok((tree, exit))
    }

    /// The whole step: first the items from number `first` on, then the
    /// payments. The caller compares the items with those at the door.
    /// `checked`: the signatures of `txs` are known to be good. Those of
    /// brought payments were checked when they came to the door.
    pub fn run(&self, d: &StepData, first: u64, checked: bool) -> Result<Outcome> {
        let mut out = Outcome {
            tree: d.tree.clone(),
            fees: 0,
            exits: Vec::new(),
        };
        for (n, item) in (first..).zip(&d.taken) {
            out.fees = out.fees.checked_add(ITEM_FEE).ok_or(Error::Overflow)?;
            match item {
                Taken::Coins { to, amount } => {
                    enter(&mut out.tree, &self.zone, n, *to, *amount)?;
                }
                Taken::Done(tx) => {
                    let done = self.pay(&out.tree, tx).map_err(Fault::error)?;
                    out.take(tx, done)?;
                }
                Taken::Refused(tx) => match self.pay(&out.tree, tx) {
                    Err(Fault::Payment(_)) => {}
                    Err(hidden) => return Err(hidden.error()),
                    Ok(_) => return Err(Error::Module("a good payment is refused".into())),
                },
            }
        }
        for tx in &d.txs {
            // Everything cheap first.
            let done = self.pay(&out.tree, tx).map_err(Fault::error)?;
            if !checked {
                tx.check_signatures()?;
            }
            out.take(tx, done)?;
        }
        Ok(out)
    }
}

fn enter(tree: &mut Tree, zone: &Hash32, n: u64, to: OwnerCommit, amount: Amount) -> Result<()> {
    let note = entry_note(zone, n, to, amount)?;
    let id = note.id;
    let put = tree.insert(note);
    put.map_err(|e| Fault::from_tree(e, &id).error())
}

/// Do again what a final step did, on the whole tree. The members judged
/// it; here only the notes move, so nothing but the step is needed: no
/// ledger, no clock. The caller compares the root.
pub(crate) fn again(tree: &Tree, zone: &Hash32, first: u64, d: &StepData) -> Result<Tree> {
    let mut tree = tree.clone();
    let go = |tree: &mut Tree, tx: &Tx| -> Result<()> {
        for i in &tx.inputs {
            let n = tree.remove(&i.note);
            n.map_err(|e| Fault::from_tree(e, &i.note).error())?;
        }
        for n in tx.output_notes() {
            let id = n.id;
            let put = tree.insert(n);
            put.map_err(|e| Fault::from_tree(e, &id).error())?;
        }
        Ok(())
    };
    for (n, item) in (first..).zip(&d.taken) {
        match item {
            Taken::Coins { to, amount } => enter(&mut tree, zone, n, *to, *amount)?,
            Taken::Done(tx) => go(&mut tree, tx)?,
            Taken::Refused(_) => {}
        }
    }
    for tx in &d.txs {
        go(&mut tree, tx)?;
    }
    Ok(tree)
}

impl Outcome {
    fn take(&mut self, tx: &Tx, (tree, exit): (Tree, Option<Exit>)) -> Result<()> {
        self.tree = tree;
        self.fees = self
            .fees
            .checked_add(tx.fee.micro())
            .ok_or(Error::Overflow)?;
        self.exits.extend(exit);
        Ok(())
    }
}
