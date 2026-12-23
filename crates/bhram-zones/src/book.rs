//! A zone as those see it who keep all of it: witnesses, wallets of its
//! users, watchers. Built only from what stands on the main network, so
//! nobody has to be asked and nobody can lie.
use crate::rules::Fault;
use crate::*;
use bhram_core::params::MAX_MODULE_PROOF_BYTES;
use bhram_core::{Amount, Decode, Encode, Hash32, ModuleProof, Note, NoteId, OwnerCommit};
use bhram_core::{Payload, Tx, TxHash};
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

/// A step ready to be signed and sent: `payload` and `proof` of a main
/// network transaction that must pay at least `least_fee` and may give
/// the rest of `step.fees` to its author.
#[derive(Debug, Clone)]
pub struct Made {
    pub step: Step,
    pub payload: Payload,
    pub proof: ModuleProof,
    pub least_fee: u64,
    /// Payments left out, with the reason. `None`: no more room.
    pub left_out: Vec<(TxHash, Option<Error>)>,
}

/// Room for the tree when payments are packed; a step that comes out too
/// large loses payments from its end.
const TREE_ROOM: usize = 32 * 1024;

impl Book {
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
    /// All notes of one owner. Linear.
    pub fn notes_of(&self, who: &OwnerCommit) -> Vec<Note> {
        let all = self.tree.notes().into_iter();
        all.filter(|n| n.owner == *who).cloned().collect()
    }

    /// Follow one transaction of a **final** main block. `v` is the main
    /// network as it was before that block, with the block's height and
    /// time (`Ledger::try_module` gives that). Says what a step of this
    /// zone did. An error means that this book is wrong or incomplete:
    /// throw it away and read the zone again from its opening.
    pub fn follow(&mut self, v: &View<'_>, tx: &Tx) -> Result<Option<Outcome>> {
        let Payload::Module { kind, body } = &tx.payload else {
            return Ok(None);
        };
        match *kind {
            ASK => {
                let a = Ask::from_bytes(body)?;
                if a.zone == self.zone {
                    self.asked.insert(full_digest(&a.tx), a.tx);
                }
                Ok(None)
            }
            STEP => {
                let s = Step::from_bytes(body)?;
                if s.zone != self.zone {
                    return Ok(None);
                }
                let ModuleProof::Raw(bytes) = &tx.proof else {
                    return Err(Error::Module("this step's data was thrown away".into()));
                };
                let d = StepData::from_bytes(bytes)?;
                if s.number != self.steps || d.tree.root() != self.tree.root() {
                    return Err(Error::Module("this book missed a step".into()));
                }
                let first = self.taken;
                let mut items = Vec::new();
                for n in (first..).take(s.taken as usize) {
                    let i = MainSide::item(v.store(), &self.zone, n)?;
                    items.push(i.ok_or(Error::UnknownRecord)?);
                }
                let heir = |who: &OwnerCommit| v.heir(who);
                let done =
                    self.rules(v, &heir)
                        .run(&self.tree, first, &items, &d.asked, &d.txs, true)?;
                if done.tree.root() != s.root {
                    return Err(Error::Module("this book went wrong".into()));
                }
                for i in &items {
                    if let What::Asked(h) = i.what {
                        self.asked.remove(&h);
                    }
                }
                self.tree = done.tree.clone();
                self.taken = first.saturating_add(items.len() as u64);
                self.steps = self.steps.saturating_add(1);
                Ok(Some(done))
            }
            _ => Ok(None),
        }
    }

    fn rules<'a>(
        &self,
        v: &View<'_>,
        heir: &'a dyn Fn(&OwnerCommit) -> OwnerCommit,
    ) -> Rules<'a> {
        Rules {
            zone: self.zone,
            main: v.genesis_hash(),
            height: v.height(),
            time_ms: v.time_ms(),
            heir,
        }
    }

    /// Would this payment go through now, on top of `before`? For wallets
    /// before they send, and for witnesses who collect.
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
    /// order. `None` if there is nothing to do.
    pub fn make(&self, v: &View<'_>, take: u32, txs: &[Tx]) -> Result<Option<Made>> {
        let z = MainSide::zone(v.store(), &self.zone)?;
        if z.steps != self.steps || z.root != self.tree.root() {
            return Err(Error::Module("this book is behind the main network".into()));
        }
        let heir = |who: &OwnerCommit| v.heir(who);
        let rules = self.rules(v, &heir);
        let mut items = MainSide::next_items(v, &self.zone, take)?;
        let mut asked = Vec::new();
        let mut room = MAX_MODULE_PROOF_BYTES - TREE_ROOM;
        for (at, i) in items.iter().enumerate() {
            if let What::Asked(h) = i.what {
                let missing = || Error::Module("a payment at the door is not in this book".into());
                let tx = self.asked.get(&h).ok_or_else(missing)?;
                let left = room.checked_sub(tx.to_bytes().len());
                // The first one always goes: `MAX_ASK_BYTES`.
                match left {
                    None if at > 0 => {
                        items.truncate(at);
                        break;
                    }
                    _ => room = left.unwrap_or(0),
                }
                asked.push(tx.clone());
            }
        }

        // Which payments are good, and fit?
        let mut left_out = Vec::new();
        let mut good: Vec<Tx> = Vec::new();
        let mut tree = rules
            .run(&self.tree, self.taken, &items, &asked, &[], true)?
            .tree;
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
                    room -= size;
                    good.push(tx.clone());
                }
                Err(e) => left_out.push((tx.hash(), Some(e))),
            }
        }

        loop {
            if items.is_empty() && good.is_empty() {
                return Ok(None);
            }
            let data = StepData {
                tree: self.tree.opened(&self.touched(&items, &asked, &good)),
                asked: asked.clone(),
                txs: good.clone(),
            };
            let bytes = data.to_bytes();
            if bytes.len() > MAX_MODULE_PROOF_BYTES {
                // The tree took more room than expected.
                if let Some(tx) = good.pop() {
                    left_out.push((tx.hash(), None));
                } else if items.len() > 1 {
                    if let Some(Item {
                        what: What::Asked(_),
                        ..
                    }) = items.pop()
                    {
                        asked.pop();
                    }
                } else {
                    return Err(Error::Module("one item does not fit into a step".into()));
                }
                continue;
            }
            // Exactly what every member will do.
            let done = rules.run(&data.tree, self.taken, &items, &asked, &good, true)?;
            let payments = (asked.len() + good.len()).max(1) as u64;
            let proof = ModuleProof::Raw(bytes);
            let step = Step {
                zone: self.zone,
                number: self.steps,
                taken: u32::try_from(items.len()).map_err(|_| Error::Overflow)?,
                fees: Amount::from_micro(done.fees)?,
                root: done.tree.root(),
                data: proof.commitment().ok_or(Error::Overflow)?,
            };
            return Ok(Some(Made {
                payload: Payload::Module {
                    kind: STEP,
                    body: step.to_bytes(),
                },
                step,
                proof,
                least_fee: payments.saturating_mul(bhram_core::params::MIN_FEE_MICRO),
                left_out,
            }));
        }
    }

    /// Every note number the step looks for, takes out or puts in.
    fn touched(&self, items: &[Item], asked: &[Tx], txs: &[Tx]) -> BTreeSet<NoteId> {
        let mut keys = BTreeSet::new();
        for (n, i) in (self.taken..).zip(items) {
            if let What::Coins { to, amount } = i.what {
                keys.insert(entry_note(&self.zone, n, to, amount).id);
            }
        }
        for tx in asked.iter().chain(txs) {
            keys.extend(tx.inputs.iter().map(|i| i.note));
            keys.extend(tx.output_notes().iter().map(|n| n.id));
        }
        keys
    }
}
