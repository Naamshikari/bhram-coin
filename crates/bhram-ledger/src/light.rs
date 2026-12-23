//! What a wallet needs to check a node's answers for itself, without a
//! ledger: a final header (`ValidatorSet::verify_commit`) and a note
//! under its state root.

use crate::duty::EpochRecord;
use crate::error::{Error, Result};
use crate::module::{Blob, ModuleId, MAX_VALUE_BYTES};
use crate::paid::{claim, only_pays};
use crate::state::{
    module_leaf, EPOCHS_SECTION, MODULES_SECTION, MODULES_TREE, NOTES_SECTION, STATE_TREE,
    VOTERS_SECTION,
};
use crate::table::EntryProof;
use crate::validators::ValidatorSet;
use bhram_core::encoding::{put_bytes, put_length, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_root, merkle_root_from_path};
use bhram_core::{BlockHash, BlockHeader, Commit, CoreError, Decode, Encode, GenesisHash};
use bhram_core::params::MAX_TX_INPUTS;
use bhram_core::{Hash32, Note, NoteId, OwnerCommit, Payload, PublicKeys, Reader, Tx};
use bhram_vote::count::Count;
use bhram_vote::list::MemberList;
use bhram_vote::eras::MarkProof;
use bhram_vote::types::{Bars, Epoch, Mark, State, MAX_MEMBERS};
use std::collections::{BTreeMap, BTreeSet};

/// Proof that a note exists and is unspent in one exact state. Spent
/// notes are removed from the state, so there is nothing to prove for
/// them; the answer is as old as the header it is checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteProof {
    pub note: Note,
    pub(crate) entry: EntryProof,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}

impl NoteProof {
    /// `state_root` must come from a header whose commit was verified.
    pub fn verify(&self, state_root: &Hash32) -> Result<&Note> {
        let bytes = self.note.to_bytes();
        // A stored note is its encoding without the leading id.
        let value = bytes.get(32..).ok_or(Error::Overflow)?;
        let table = self.entry.root(&self.note.id.0, value)?;
        let root = merkle_root_from_path(
            STATE_TREE,
            self.sections,
            NOTES_SECTION as u64,
            &table.0,
            &self.path,
        )?;
        if root == *state_root {
            Ok(&self.note)
        } else {
            Err(Error::StateRootMismatch)
        }
    }
}
impl Encode for NoteProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.note.encode(o);
        self.entry.encode(o);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for NoteProof {
    const MAX_BYTES: usize = Note::MAX_BYTES + EntryProof::MAX_BYTES + 12 + 16 * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            note: Decode::decode(r)?,
            entry: Decode::decode(r)?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}

/// Proof that a module's table has a record in one exact state. With
/// `ValidatorSet::verify_commit` for the header this works offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleProof {
    pub module: ModuleId,
    pub key: Hash32,
    pub value: Vec<u8>,
    /// Everything the module held in that state.
    pub bucket: u64,
    pub(crate) entry: EntryProof,
    pub(crate) modules: u64,
    pub(crate) index: u64,
    pub(crate) among_modules: Vec<Hash32>,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}

impl ModuleProof {
    /// `state_root` must come from a header whose commit was verified.
    /// Returns the record's bytes.
    pub fn verify(&self, state_root: &Hash32) -> Result<&[u8]> {
        let stored = Blob::bytes_of(&self.value);
        let table = self.entry.root(&self.key.0, &stored)?;
        let all = merkle_root_from_path(
            MODULES_TREE,
            self.modules,
            self.index,
            &module_leaf(self.module, self.bucket, &table),
            &self.among_modules,
        )?;
        let root = merkle_root_from_path(
            STATE_TREE,
            self.sections,
            MODULES_SECTION as u64,
            &all.0,
            &self.path,
        )?;
        if root == *state_root {
            Ok(&self.value)
        } else {
            Err(Error::StateRootMismatch)
        }
    }
}
impl Encode for ModuleProof {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(self.module as u8);
        self.key.encode(o);
        put_bytes(o, &self.value);
        self.bucket.encode(o);
        self.entry.encode(o);
        self.modules.encode(o);
        self.index.encode(o);
        put_list(o, &self.among_modules);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for ModuleProof {
    const MAX_BYTES: usize = 128 + MAX_VALUE_BYTES + EntryProof::MAX_BYTES + 32 * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            module: ModuleId::from_u8(r.u8()?).ok_or(CoreError::Invalid("module"))?,
            key: Decode::decode(r)?,
            value: r.bytes(MAX_VALUE_BYTES, "module value")?,
            bucket: r.u64()?,
            entry: Decode::decode(r)?,
            modules: r.u64()?,
            index: r.u64()?,
            among_modules: r.list(16, "path")?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}

/// Proof that a record booked a payment, from the `RecordNote::body` of a
/// final block alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookedProof {
    /// As the record has it: without signatures if it only pays.
    pub tx: Tx,
    pub(crate) record: Hash32,
    pub(crate) payments: u64,
    pub(crate) index: u64,
    pub(crate) path: Vec<Hash32>,
}
impl BookedProof {
    pub fn verify(&self, body: &Hash32) -> Result<&Tx> {
        let leaf = self.tx.full_hash();
        let all = merkle_root_from_path(PAYMENTS_TREE, self.payments, self.index, &leaf, &self.path)?;
        if body_hash(&self.record, &all) == *body {
            Ok(&self.tx)
        } else {
            Err(Error::StateRootMismatch)
        }
    }
}
impl Encode for BookedProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.tx.encode(o);
        self.record.encode(o);
        self.payments.encode(o);
        self.index.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for BookedProof {
    const MAX_BYTES: usize = Tx::MAX_BYTES + 52 + 32 * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            tx: Decode::decode(r)?,
            record: Decode::decode(r)?,
            payments: r.u64()?,
            index: r.u64()?,
            path: r.list(32, "path")?,
        })
    }
}

/// What a record says about a note, from the `RecordNote::body` of a final
/// block alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteMark {
    pub note: NoteId,
    /// `None`: it has never been held, or not for two eras.
    pub(crate) mark: Option<Mark>,
    pub(crate) record: Hash32,
    pub(crate) proof: MarkProof,
    pub(crate) payments: Hash32,
}
impl NoteMark {
    /// Does this record leave the note to nobody? Then no payment whose
    /// last epoch it closed, or one before, can still be booked for it: a
    /// count would have shown up in the reports.
    pub fn is_free(&self, body: &Hash32) -> Result<bool> {
        if body_hash(&self.record, &self.payments) != *body
            || !self.proof.verify(&self.record, &self.note.into(), self.mark.as_ref())
        {
            return Err(Error::StateRootMismatch);
        }
        Ok(self.mark.as_ref().is_none_or(|m| m.state == State::Nothing))
    }
}
impl Encode for NoteMark {
    fn encode(&self, o: &mut Vec<u8>) {
        self.note.encode(o);
        put_option(o, &self.mark);
        self.record.encode(o);
        self.proof.encode(o);
        self.payments.encode(o);
    }
}
impl Decode for NoteMark {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            note: Decode::decode(r)?,
            mark: r.option()?,
            record: Decode::decode(r)?,
            proof: Decode::decode(r)?,
            payments: Decode::decode(r)?,
        })
    }
}

/// Who votes in the two epochs after the newest record, and what that
/// record forbids: a section of the state, so that a wallet can count
/// votes itself from any final block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VoterSheet {
    /// The newest record and its id.
    pub record: Epoch,
    pub id: Hash32,
    /// How far a vote's time may be from the payee's clock (P3).
    pub day_ms: u64,
    pub era_records: u64,
    /// Members of the first and of the second epoch after it.
    pub first: MemberList,
    pub second: MemberList,
    pub bars: Bars,
}
impl VoterSheet {
    pub fn leaf(&self) -> [u8; 32] {
        tagged_hash("state-voters", &[&self.to_bytes()])
    }
}
impl Encode for VoterSheet {
    fn encode(&self, o: &mut Vec<u8>) {
        self.record.encode(o);
        self.id.encode(o);
        self.day_ms.encode(o);
        self.era_records.encode(o);
        self.first.encode(o);
        self.second.encode(o);
        self.bars.encode(o);
    }
}
impl Decode for VoterSheet {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            record: r.u64()?,
            id: Decode::decode(r)?,
            day_ms: r.u64()?,
            era_records: r.u64()?,
            first: Decode::decode(r)?,
            second: Decode::decode(r)?,
            bars: Decode::decode(r)?,
        })
    }
}

/// All a wallet needs to see for itself that a payment is final by votes,
/// from the state root of a final block: rules P1 to P3 of
/// docs/CHRONOFOLD-VOTE.md. The node that hands it out is not believed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaidProof {
    /// With its signatures.
    pub tx: Tx,
    pub count: Count,
    pub(crate) sheet: VoterSheet,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
    /// Of those who voted. Each hashes to the vote key in the list.
    pub(crate) keys: Vec<PublicKeys>,
    /// What the newest record says about each spent note.
    pub(crate) marks: Vec<(Option<Mark>, MarkProof)>,
    /// The first spent note, if it was there in that block: it says who
    /// pays.
    pub(crate) payer: Option<NoteProof>,
}
/// What [`PaidProof::verify`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paid {
    pub epoch: Epoch,
    /// `None`: it spends a note that is in no block yet.
    pub payer: Option<OwnerCommit>,
}
impl PaidProof {
    /// `state_root` must come from a header whose commit was verified,
    /// `now` is the clock of whoever asks.
    pub fn verify(&self, genesis: &GenesisHash, state_root: &Hash32, now: u64) -> Result<Paid> {
        let (tx, s) = (&self.tx, &self.sheet);
        tx.check_shape(genesis)?;
        tx.check_signatures()?;
        if !only_pays(tx) {
            return Err(Error::Votes("only a block can tell what this did"));
        }
        let root = merkle_root_from_path(
            STATE_TREE,
            self.sections,
            VOTERS_SECTION as u64,
            &s.leaf(),
            &self.path,
        )?;
        if root != *state_root {
            return Err(Error::StateRootMismatch);
        }
        // P1. With the record before the epoch: C1. Without it C3, which
        // needs the members of the epoch before as well.
        let e = self.count.epoch;
        let (list, before) = match e.checked_sub(s.record) {
            Some(1) => (&s.first, None),
            Some(2) => (&s.second, Some(&s.first)),
            _ => return Err(Error::Votes("votes of another time")),
        };
        if tx.last_epoch < e {
            return Err(Error::Expired);
        }
        self.permitted()?;
        self.quorum(genesis, list, before, now)?;
        let payer = match &self.payer {
            None => None,
            Some(p) => {
                let n = p.verify(state_root)?;
                if tx.inputs.first().map(|i| i.note) != Some(n.id) {
                    return Err(Error::Votes("the proof of another note"));
                }
                Some(n.owner)
            }
        };
        Ok(Paid { epoch: e, payer })
    }
    /// Does the newest record allow it?
    fn permitted(&self) -> Result<()> {
        const NO: Error = Error::Votes("the record does not permit this payment");
        let (tx, s) = (&self.tx, &self.sheet);
        let backup = matches!(tx.payload, Payload::BackupTransfer(_));
        let barred = |k: &OwnerCommit| s.bars.owners.contains(k);
        if !backup && (s.bars.all || tx.signer_commits().iter().any(barred)) {
            return Err(NO);
        }
        if tx.inputs.is_empty() || self.marks.len() != tx.inputs.len() {
            return Err(NO);
        }
        let id = tx.hash().into();
        for (at, (i, (mark, proof))) in tx.inputs.iter().zip(&self.marks).enumerate() {
            // E4: one it does not know is as the payment claims, if the
            // claim reaches far enough. Whether it is true the voters saw.
            let reach = proof.era().saturating_sub(1);
            let free = match mark {
                Some(m) => m.permits(&id, tx.version(at)),
                None => claim(tx.last_epoch, s.era_records) >= reach,
            };
            if !free || !proof.verify(&s.id, &i.note.into(), mark.as_ref()) {
                return Err(NO);
            }
        }
        Ok(())
    }
    fn quorum(
        &self,
        genesis: &GenesisHash,
        list: &MemberList,
        before: Option<&MemberList>,
        now: u64,
    ) -> Result<()> {
        let id = self.tx.hash().into();
        let mine = self.count.payments.iter().find(|p| p.payment == id);
        let openings = &mine.ok_or(Error::Votes("votes for another payment"))?.openings;
        let keys: BTreeMap<OwnerCommit, &PublicKeys> =
            self.keys.iter().map(|k| (k.commit(), k)).collect();
        let mut seen = BTreeSet::new();
        for (at, o) in openings {
            let v = usize::try_from(*at).ok().and_then(|at| self.count.votes.get(at));
            let v = v.ok_or(Error::Votes("a vote that is not there"))?;
            let m = v.vote.member;
            let seat = list.has(&m) || before.is_some_and(|l| l.has(&m));
            // Neither weighs anything; the others have to be enough.
            if !seat || v.vote.time.abs_diff(now) > self.sheet.day_ms {
                continue;
            }
            if v.vote.epoch != self.count.epoch || !seen.insert(m) {
                return Err(Error::Votes("a vote of another epoch, or twice"));
            }
            o.check(&v.vote, &id)?;
            let k = keys.get(&m).ok_or(Error::Votes("a vote without its key"))?;
            v.check(genesis, k)?;
        }
        let enough = |l: &MemberList| l.is_quorum(l.weigh(&seen));
        if enough(list) && before.is_none_or(enough) {
            Ok(())
        } else {
            Err(Error::Votes("not enough votes"))
        }
    }
}
impl Encode for PaidProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.tx.encode(o);
        self.count.encode(o);
        self.sheet.encode(o);
        self.sections.encode(o);
        put_list(o, &self.path);
        put_list(o, &self.keys);
        put_length(o, self.marks.len());
        for (m, p) in &self.marks {
            put_option(o, m);
            p.encode(o);
        }
        put_option(o, &self.payer);
    }
}
impl Decode for PaidProof {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            tx: Decode::decode(r)?,
            count: Decode::decode(r)?,
            sheet: Decode::decode(r)?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
            keys: r.list(2 * MAX_MEMBERS, "keys")?,
            marks: {
                let mut marks = Vec::new();
                for _ in 0..r.length(MAX_TX_INPUTS, "marks")? {
                    marks.push((r.option()?, Decode::decode(r)?));
                }
                marks
            },
            payer: r.option()?,
        })
    }
}

pub(crate) const PAYMENTS_TREE: &str = "record-payments";
pub(crate) fn body_hash(record: &Hash32, payments: &Hash32) -> Hash32 {
    Hash32(tagged_hash("record-body", &[&record.0, &payments.0]))
}

const HASHES_TREE: &str = "epoch-hashes";
pub(crate) fn hashes_root(hashes: &[Hash32]) -> Hash32 {
    let leaves: Vec<[u8; 32]> = hashes.iter().map(|h| h.0).collect();
    merkle_root(HASHES_TREE, &leaves)
}

/// Proof that a block of a closed epoch belongs to the chain, from any
/// later header alone: about 2 KB however old the block is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockProof {
    pub height: u64,
    pub hash: BlockHash,
    pub(crate) record: EpochRecord,
    pub(crate) inside: Vec<Hash32>,
    pub(crate) entry: EntryProof,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}
impl BlockProof {
    /// `state_root` must come from a header whose commit was verified.
    pub fn verify(&self, state_root: &Hash32) -> Result<BlockHash> {
        let e = &self.record;
        let at = self
            .height
            .checked_sub(e.first_height)
            .filter(|at| *at < e.blocks)
            .ok_or(Error::StateRootMismatch)?;
        let hashes = merkle_root_from_path(HASHES_TREE, e.blocks, at, &self.hash.0, &self.inside)?;
        let table = self.entry.root(&e.key().0, &e.to_bytes())?;
        let root = merkle_root_from_path(
            STATE_TREE,
            self.sections,
            EPOCHS_SECTION as u64,
            &table.0,
            &self.path,
        )?;
        if hashes == e.hashes && root == *state_root {
            Ok(self.hash)
        } else {
            Err(Error::StateRootMismatch)
        }
    }
}
impl Encode for BlockProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.height.encode(o);
        self.hash.encode(o);
        self.record.encode(o);
        put_list(o, &self.inside);
        self.entry.encode(o);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for BlockProof {
    const MAX_BYTES: usize = 56 + EpochRecord::MAX_BYTES + EntryProof::MAX_BYTES + (20 + 16) * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            height: r.u64()?,
            hash: Decode::decode(r)?,
            record: Decode::decode(r)?,
            inside: r.list(20, "path")?,
            entry: Decode::decode(r)?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}

/// Check a run of headers against one commit: `headers` in ascending
/// order without gaps, the last one certified by `commit` under `set`,
/// each named by the next one as its parent. `set` must be the set that
/// decided the last header.
///
/// Used for sync, for backup files and by wallets, so the rule exists
/// once. The hashes are compared first; signatures are checked last.
pub fn verify_headers(
    genesis: &GenesisHash,
    set: &ValidatorSet,
    commit: &Commit,
    headers: &[BlockHeader],
) -> Result<()> {
    let last = headers.last().ok_or(Error::Commit("no headers"))?;
    if commit.height != last.height || commit.block != last.hash() {
        return Err(Error::Commit("not for the last header"));
    }
    if headers.iter().any(|h| h.genesis != *genesis) {
        return Err(Error::Block("other network"));
    }
    let linked = headers.windows(2).all(|w| {
        matches!(w, [a, b] if a.height.checked_add(1) == Some(b.height) && b.parent == a.hash())
    });
    if !linked {
        return Err(Error::Block("headers are not a chain"));
    }
    set.verify_commit(genesis, commit)
}

/// The state root over a section with this root.
pub(crate) fn section_root(
    sections: u64,
    index: usize,
    section: &Hash32,
    path: &[Hash32],
) -> Result<Hash32> {
    Ok(merkle_root_from_path(
        STATE_TREE,
        sections,
        index as u64,
        &section.0,
        path,
    )?)
}
