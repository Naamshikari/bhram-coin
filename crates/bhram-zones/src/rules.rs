//! What a step does, as a pure function of the old tree, the items it
//! takes and its payments. The author, every member and every wallet
//! that follows the zone run exactly this.
use crate::{Exit, Item, Tree, TreeError, What, LEAVE};
use bhram_core::hash::tagged_hash;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::{
    Amount, CoreError, Decode, Encode, GenesisHash, Hash32, ModuleProof, Note, NoteId, OwnerCommit,
    Payload, Tx,
};
use bhram_ledger::{Error, Result};
use bhram_script::{check_spends, BlockContext};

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
/// The note item `n` becomes inside the zone.
pub fn entry_note(zone: &Hash32, n: u64, to: OwnerCommit, amount: Amount) -> Note {
    let id = tagged_hash("zone-entry-note", &[&zone.0, &n.to_le_bytes()]);
    Note {
        id: NoteId(id),
        value: amount,
        owner: to,
        lock: None,
    }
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
    /// Asked payments that were not possible, by item number, and why.
    /// They are dealt with and nothing moved.
    pub refused: Vec<(u64, String)>,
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

impl Rules<'_> {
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
        check_spends(tx, &spent, &now, |who| (self.heir)(who)).map_err(Error::from)?;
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
    /// payments. `checked`: the signatures of `txs` are known to be good,
    /// because the block with them is final. Those of asked payments were
    /// checked when they came to the door.
    pub fn run(
        &self,
        tree: &Tree,
        first: u64,
        items: &[Item],
        asked: &[Tx],
        txs: &[Tx],
        checked: bool,
    ) -> Result<Outcome> {
        let mut out = Outcome {
            tree: tree.clone(),
            fees: 0,
            exits: Vec::new(),
            refused: Vec::new(),
        };
        let mut asked = asked.iter();
        for (n, item) in (first..).zip(items) {
            match item.what {
                What::Coins { to, amount } => {
                    let note = entry_note(&self.zone, n, to, amount);
                    let id = note.id;
                    out.tree
                        .insert(note)
                        .map_err(|e| Fault::from_tree(e, &id).error())?;
                }
                What::Asked(digest) => {
                    let tx = asked.next().filter(|t| full_digest(t) == digest);
                    let tx = tx.ok_or_else(|| {
                        Error::Module("a payment brought to the door is missing or changed".into())
                    })?;
                    match self.pay(&out.tree, tx) {
                        Ok(done) => out.take(tx, done)?,
                        Err(Fault::NotOpened) => return Err(Fault::NotOpened.error()),
                        Err(Fault::Payment(e)) => out.refused.push((n, e.to_string())),
                    }
                }
            }
        }
        if asked.next().is_some() {
            return Err(Error::Module("a payment nobody brought".into()));
        }
        for tx in txs {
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
