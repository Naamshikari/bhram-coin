//! A zone as those see it who keep all of it: witnesses, wallets of its
//! users, helpers. Built only from what stands on the main network, so
//! nobody has to be asked, and every step is compared with the root all
//! members agreed on, so nobody can lie.
use crate::rules::{again, Fault};
use crate::*;
use bhram_core::encoding::put_list;
use bhram_core::params::{MAX_MODULE_PROOF_BYTES, MIN_FEE_MICRO};
use bhram_core::{
    Amount, Block, CoreError, Decode, Encode, Hash32, ModuleProof, Note, NoteId, OwnerCommit,
    Payload, Reader, Tx, TxHash, TxOut,
};
use bhram_ledger::module::View;
use bhram_ledger::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct Book {
    pub zone: Hash32,
    tree: Tree,
    steps: u64,
    /// Items taken in so far.
    taken: u64,
    /// Payments at the door.
    asked: BTreeMap<Hash32, Tx>,
}

/// A step ready to be signed by its author and sent.
#[derive(Debug, Clone)]
pub struct Made {
    pub step: Step,
    pub tx: Tx,
    /// Payments left out, with the reason. `None`: no more room.
    pub left_out: Vec<(TxHash, Option<Error>)>,
}

/// Room for the tree when payments are packed; a step that comes out too
/// large loses payments from its end.
const TREE_ROOM: usize = 32 * 1024;

fn wrong<T>(why: &str) -> Result<T> {
    Err(Error::Module(why.into()))
}
/// A main transaction's step with its data, if it is one.
pub(crate) fn step_of(tx: &Tx) -> Result<Option<(Step, StepData)>> {
    let Payload::Module { kind: STEP, body } = &tx.payload else {
        return Ok(None);
    };
    let ModuleProof::Raw(bytes) = &tx.proof else {
        return wrong("this step's data was thrown away");
    };
    Ok(Some((
        Step::from_bytes(body)?,
        StepData::from_bytes(bytes)?,
    )))
}

impl Book {
    /// Of a zone that was opened just now.
    pub fn new(zone: Hash32) -> Self {
        Self {
            zone,
            tree: Tree::new(),
            steps: 0,
            taken: 0,
            asked: BTreeMap::new(),
        }
    }
    pub fn tree(&self) -> &Tree {
        &self.tree
    }
    pub fn steps(&self) -> u64 {
        self.steps
    }
    /// All notes of one owner. Linear.
    pub fn notes_of(&self, who: &OwnerCommit) -> Vec<Note> {
        let all = self.tree.notes().into_iter();
        all.filter(|n| n.owner == *who).cloned().collect()
    }
    /// Is this what the main network has? A copy of a book from a stranger
    /// is as good as an own one if it is.
    pub fn fits(&self, v: &View<'_>) -> Result<bool> {
        let z = MainSide::zone(v.store(), &self.zone)?;
        if z.steps != self.steps || z.taken != self.taken || z.root != self.tree.root() {
            return Ok(false);
        }
        for n in z.taken..z.came {
            let i = MainSide::item(v.store(), &self.zone, n)?.ok_or(Error::UnknownRecord)?;
            if matches!(i.what, What::Asked(h) if !self.asked.contains_key(&h)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Follow one final block, in their order from the one that opened the
    /// zone. An error means that this book is wrong or incomplete: throw it
    /// away and take a copy or read the zone again from its opening.
    pub fn follow(&mut self, block: &Block) -> Result<()> {
        block.txs.iter().try_for_each(|tx| self.follow_tx(tx))
    }
    fn follow_tx(&mut self, tx: &Tx) -> Result<()> {
        if let Payload::Module { kind: ASK, body } = &tx.payload {
            let a = Ask::from_bytes(body)?;
            if a.zone == self.zone {
                self.asked.insert(full_digest(&a.tx), a.tx);
            }
            return Ok(());
        }
        let mine = matches!(&tx.payload, Payload::Module { kind: STEP, body } if body.starts_with(&self.zone.0));
        if !mine {
            return Ok(());
        }
        let Some((s, d)) = step_of(tx)? else {
            return Ok(());
        };
        if s.number != self.steps || d.tree.root() != self.tree.root() {
            return wrong("this book missed a step");
        }
        let tree = again(&self.tree, &self.zone, self.taken, &d)?;
        if tree.root() != s.root {
            return wrong("this book went wrong");
        }
        for tx in d.taken.iter().filter_map(Taken::tx) {
            self.asked.remove(&full_digest(tx));
        }
        self.tree = tree;
        self.taken = self.taken.saturating_add(d.taken.len() as u64);
        self.steps = self.steps.saturating_add(1);
        Ok(())
    }

    fn rules<'a>(&self, v: &View<'_>, heir: &'a dyn Fn(&OwnerCommit) -> OwnerCommit) -> Rules<'a> {
        Rules::at(v, self.zone, heir)
    }

    /// Would this payment go through now, on top of `before`? For wallets
    /// before they send.
    pub fn check(&self, v: &View<'_>, before: &[Tx], tx: &Tx) -> Result<()> {
        let heir = |who: &OwnerCommit| v.heir(who);
        let rules = self.rules(v, &heir);
        let mut tree = self.tree.clone();
        for t in before {
            tree = rules.pay(&tree, t).map_err(Fault::error)?.0;
        }
        rules.pay(&tree, tx).map_err(Fault::error)?;
        tx.check_signatures()?;
        Ok(())
    }

    /// Make the next step for the block `v` stands at: up to `take` items
    /// from the door, then as many of `txs` as are good and fit, in this
    /// order. `author` signs the result; what is left of the fees goes to
    /// `payee`. `None` if there is nothing to do.
    pub fn make(
        &self,
        v: &View<'_>,
        author: OwnerCommit,
        payee: OwnerCommit,
        take: u32,
        txs: &[Tx],
    ) -> Result<Option<Made>> {
        if !self.fits(v)? {
            return wrong("this book is not where the main network is");
        }
        let heir = |who: &OwnerCommit| v.heir(who);
        let rules = self.rules(v, &heir);
        let mut tree = self.tree.clone();
        let mut room = MAX_MODULE_PROOF_BYTES - TREE_ROOM;
        let mut taken = Vec::new();
        for (n, i) in (self.taken..).zip(MainSide::next_items(v, &self.zone, take)?) {
            let item = match i.what {
                What::Coins { to, amount } => {
                    let note = entry_note(&self.zone, n, to, amount)?;
                    if tree.insert(note).is_err() {
                        return wrong("note number taken");
                    }
                    Taken::Coins { to, amount }
                }
                What::Asked(h) => {
                    let tx = self.asked.get(&h).ok_or(Error::UnknownRecord)?;
                    let size = tx.to_bytes().len();
                    // The first one always goes: `MAX_ASK_BYTES`.
                    if size > room && !taken.is_empty() {
                        break;
                    }
                    room = room.saturating_sub(size);
                    match rules.pay(&tree, tx) {
                        Ok((next, _)) => {
                            tree = next;
                            Taken::Done(tx.clone())
                        }
                        Err(_) => Taken::Refused(tx.clone()),
                    }
                }
            };
            taken.push(item);
        }

        // Which payments are good, and fit?
        let mut left_out = Vec::new();
        let mut good: Vec<Tx> = Vec::new();
        for tx in txs {
            let size = tx.to_bytes().len();
            if size > room {
                left_out.push((tx.hash(), None));
                continue;
            }
            let tried = rules
                .pay(&tree, tx)
                .map_err(Fault::error)
                .and_then(|done| tx.check_signatures().map(|()| done).map_err(Error::from));
            match tried {
                Ok((next, _)) => {
                    tree = next;
                    room = room.saturating_sub(size);
                    good.push(tx.clone());
                }
                Err(e) => left_out.push((tx.hash(), Some(e))),
            }
        }

        let mut data = StepData {
            tree: Tree::new(),
            taken,
            txs: good,
        };
        loop {
            let all = data.taken.len().saturating_add(data.txs.len());
            if all == 0 {
                return Ok(None);
            }
            data.tree = self.tree.opened(&self.touched(&data)?);
            let bytes = data.to_bytes();
            if bytes.len() > MAX_MODULE_PROOF_BYTES {
                // The tree took more room than expected.
                if let Some(tx) = data.txs.pop() {
                    left_out.push((tx.hash(), None));
                } else if data.taken.len() > 1 {
                    data.taken.pop();
                } else {
                    return wrong("one item does not fit into a step");
                }
                continue;
            }
            // Exactly what every member will do.
            let done = rules.run(&data, self.taken, true)?;
            let proof = ModuleProof::Raw(bytes);
            let step = Step {
                zone: self.zone,
                number: self.steps,
                author,
                fees: Amount::from_micro(done.fees)?,
                root: done.tree.root(),
                data: proof.commitment().ok_or(Error::Overflow)?,
            };
            let fee = (all as u64).saturating_mul(MIN_FEE_MICRO);
            let tip = done.fees.checked_sub(fee).ok_or(Error::Overflow)?;
            let mut outputs = Vec::new();
            if tip > 0 {
                outputs.push(TxOut {
                    value: Amount::from_micro(tip)?,
                    owner: payee,
                    lock: None,
                });
            }
            let body = step.to_bytes();
            let payload = Payload::Module { kind: STEP, body };
            let fee = Amount::from_micro(fee)?;
            let mut tx = Tx::new(v.genesis_hash(), payload, vec![], outputs, fee, 0);
            tx.proof = proof;
            return Ok(Some(Made { step, tx, left_out }));
        }
    }

    /// Every note number the step looks for, takes out or puts in.
    fn touched(&self, d: &StepData) -> Result<BTreeSet<NoteId>> {
        let mut keys = BTreeSet::new();
        for (n, i) in (self.taken..).zip(&d.taken) {
            if let Taken::Coins { to, amount } = i {
                keys.insert(entry_note(&self.zone, n, *to, *amount)?.id);
            }
        }
        for tx in d.taken.iter().filter_map(Taken::tx).chain(&d.txs) {
            keys.extend(touches(tx));
        }
        Ok(keys)
    }
}
/// The note numbers one payment needs opened.
pub(crate) fn touches(tx: &Tx) -> Vec<NoteId> {
    let ins = tx.inputs.iter().map(|i| i.note);
    ins.chain(tx.output_notes().iter().map(|n| n.id)).collect()
}

/// For the own disk, or for others: whoever gets it asks [`Book::fits`].
impl Encode for Book {
    fn encode(&self, o: &mut Vec<u8>) {
        self.zone.encode(o);
        self.steps.encode(o);
        self.taken.encode(o);
        self.tree.encode(o);
        let asked: Vec<Tx> = self.asked.values().cloned().collect();
        put_list(o, &asked);
    }
}
impl Decode for Book {
    /// A few million notes.
    const MAX_BYTES: usize = 1 << 30;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            zone: Decode::decode(r)?,
            steps: r.u64()?,
            taken: r.u64()?,
            tree: Decode::decode(r)?,
            asked: r
                .list::<Tx>(1 << 20, "payments at the door")?
                .into_iter()
                .map(|t| (full_digest(&t), t))
                .collect(),
        })
    }
}
