//! Payments that are final by votes, and the record that closes a vote
//! epoch. See docs/VOTE-NODE.md, sections 3 and 6.
//!
//! `bhram-vote` decides *that* a payment happened; this file decides what
//! it does to the books. A final payment is always booked: if what it was
//! to do besides paying has become impossible, its value less the fee goes
//! back to its owner, never nowhere.

use crate::error::{Error, Result};
use crate::light::{body_hash, BookedProof, NoteMark, PaidProof, VoterSheet, PAYMENTS_TREE};
use crate::params::MAX_VALIDATORS;
use crate::state::{add, sub, Ledger, TxReceipt, VOTERS_SECTION};
use crate::validators::{Member, ValidatorSet};
use bhram_core::encoding::put_list;
use bhram_core::hash::tagged_hash;
use bhram_core::merkle::{merkle_path, merkle_root};
use bhram_core::{
    Amount, CoreError, Decode, Encode, Hash32, Note, NoteId, OwnerCommit, Payload, PublicKeys,
    Reader, RecordNote, Tx, TxHash, TxKind, Unlock,
};
use bhram_script::{check_spends, BlockContext};
use bhram_vote::count::{Count, Evidence, Opened};
use bhram_vote::list::{Change, Member as Seat, MemberList};
use bhram_vote::records::{CloseError, Closing, Judged, Orders, Records, Report};
use bhram_vote::types::{Bars, Epoch, Era, Payment, PaymentId, Slip, Spend, Times};
use bhram_vote::vote::SignedVote;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Index of the note that brings the value back when an action failed.
/// No transaction has so many outputs.
pub const RETURNED: u32 = u32::MAX;
/// A report left out of its record is still paid so many epochs later.
pub const LATE_EPOCHS: u64 = 3;
/// Of these per block; neither costs a fee.
pub const MAX_LATE_PER_BLOCK: u32 = 16;
/// Transactions of one record, so that everybody can keep up.
pub const MAX_RECORD_BYTES: usize = 16 * 1024 * 1024;

/// Why a transaction is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    /// It stands in a block of its own right: every rule of this moment.
    Block,
    /// It was final before this block. A lock or a recovery that began
    /// later does not undo it, and who may spend was checked by all who
    /// voted for it.
    Votes,
}

/// A transaction that is voted on, as the vote sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voted {
    pub spends: Vec<Spend>,
    /// Who holds the rights of the notes' owner now.
    pub owner: OwnerCommit,
    /// No bar holds it back: signed by the backup key, or the owner's word
    /// against a recovery. A thief with the everyday key gains nothing by
    /// that word: he could stop the recovery anyway.
    pub by_backup: bool,
}

/// What travels beside a block and is not in it.
#[derive(Clone, Default)]
pub struct Beside {
    /// Counts of the voted transactions in the block.
    pub counts: Vec<Opened>,
    /// For a record: counts of payments that reports build on, parents
    /// first. Not those above: a payment is booked once.
    pub parents: Vec<Opened>,
    /// For a record: the reports, by vote key.
    pub reports: Vec<Report>,
    /// For a record: every payment named in the reports or the counts.
    pub payments: BTreeMap<PaymentId, Arc<Tx>>,
    /// Of these the signatures were checked here before.
    pub checked: BTreeSet<PaymentId>,
    /// For a record that is final: all one needs.
    pub body: Option<Arc<RecordBody>>,
}

/// What follows from the reports of an epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordBody {
    pub closing: Closing,
    /// Payments booked by it, parents first. Those that only pay come
    /// without signatures: a quorum has checked them.
    pub payments: Vec<Tx>,
}
impl RecordBody {
    pub fn hash(&self) -> Hash32 {
        body_hash(&self.closing.id(), &self.payments_root())
    }
    fn leaves(&self) -> Vec<[u8; 32]> {
        self.payments.iter().map(Tx::full_hash).collect()
    }
    fn payments_root(&self) -> Hash32 {
        merkle_root(PAYMENTS_TREE, &self.leaves())
    }
    /// For a wallet that has only the block.
    pub fn prove(&self, id: &TxHash) -> Option<BookedProof> {
        let at = self.payments.iter().position(|t| t.hash() == *id)?;
        Some(BookedProof {
            tx: self.payments.get(at)?.clone(),
            record: self.closing.id(),
            payments: self.payments.len() as u64,
            index: at as u64,
            path: merkle_path(&self.leaves(), at).ok()?,
        })
    }
}
impl Encode for RecordBody {
    fn encode(&self, o: &mut Vec<u8>) {
        self.closing.encode(o);
        put_list(o, &self.payments);
    }
}
impl Decode for RecordBody {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            closing: Decode::decode(r)?,
            payments: r.list(MAX_RECORD_BYTES / 64, "payments")?,
        })
    }
}

/// What reporters of a closed epoch get, for those who come late.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PayOpen {
    pub each: u64,
    pub paid: BTreeSet<OwnerCommit>,
}
impl Encode for PayOpen {
    fn encode(&self, o: &mut Vec<u8>) {
        self.each.encode(o);
        put_list(o, &self.paid.iter().copied().collect::<Vec<_>>());
    }
}
impl Decode for PayOpen {
    const MAX_BYTES: usize = 12 + 32 * MAX_VALIDATORS;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            each: r.u64()?,
            paid: r.list(MAX_VALIDATORS, "paid members")?.into_iter().collect(),
        })
    }
}

/// Every time of the vote in the ratio of docs/CHRONOFOLD-VOTE.md, section
/// 11, to the length of an epoch, so a test runs the same rules faster.
pub fn times(epoch_ms: u64) -> Times {
    let real = Times::default();
    let scaled = |ms: u64| (ms / real.epoch_ms).saturating_mul(epoch_ms);
    Times {
        epoch_ms,
        day_ms: scaled(real.day_ms),
        week_ms: scaled(real.week_ms),
        ..real
    }
}

/// E3, the claim that a payment makes for each of its notes: what is true
/// now was so in all eras before this one. It follows from the last epoch,
/// so the id covers it and nobody has to write it. A payment lives one era
/// at most: the claim then speaks of closed eras only, and reaches far
/// enough for every record that can permit the payment (E4).
pub(crate) fn claim(last: Epoch, era_records: u64) -> Era {
    last.checked_div(era_records).unwrap_or(0).saturating_sub(1)
}

/// Does it only move money? Its outputs can then be spent on before any
/// block. Those of any other exist once a block has carried it out.
pub fn only_pays(tx: &Tx) -> bool {
    matches!(tx.kind(), TxKind::Transfer | TxKind::BackupTransfer)
}
/// What a payment costs a record: itself, and its marks in the closing.
pub fn record_bytes(tx: &Tx) -> usize {
    let marks = 100usize.saturating_mul(tx.inputs.len());
    bare(tx).to_bytes().len().saturating_add(marks).saturating_add(150)
}
/// A payment as a record's body has it.
fn bare(tx: &Tx) -> Tx {
    let mut tx = tx.clone();
    if only_pays(&tx) {
        tx.signers.clear();
    }
    tx
}

impl Ledger {
    /// What the record of `body`, one of the last three, says about a note.
    pub fn prove_mark(&self, body: &RecordBody, note: &NoteId) -> Option<NoteMark> {
        let (record, key) = (body.closing.number(), (*note).into());
        Some(NoteMark {
            note: *note,
            mark: self.records.mark(record, &key),
            record: body.closing.id(),
            proof: self.records.prove(record, &key)?,
            payments: body.payments_root(),
        })
    }
    pub(crate) fn voter_sheet(&self) -> Option<VoterSheet> {
        let (r, n) = (&self.records, self.records.newest());
        Some(VoterSheet {
            record: n,
            id: r.id(),
            day_ms: r.times().day_ms,
            era_records: r.times().era_records,
            first: r.list(n.checked_add(1)?)?.as_ref().clone(),
            second: r.list(n.checked_add(2)?)?.as_ref().clone(),
            bars: r.bars(n).map(|b| b.as_ref().clone()).unwrap_or_default(),
        })
    }
    /// For a wallet: that `count` makes `tx` final, against the state root
    /// of the last block.
    pub fn prove_paid(&self, tx: &Tx, count: Count) -> Option<PaidProof> {
        let (path, sections) = self.section_path(VOTERS_SECTION)?;
        let record = self.records.newest();
        let mut marks = Vec::with_capacity(tx.inputs.len());
        for i in &tx.inputs {
            let key = i.note.into();
            marks.push((self.records.mark(record, &key), self.records.prove(record, &key)?));
        }
        let voters = count.votes.iter().map(|v| self.vote_keys(&v.vote.member));
        Some(PaidProof {
            tx: tx.clone(),
            keys: voters.collect::<Option<_>>()?,
            count,
            sheet: self.voter_sheet()?,
            sections,
            path,
            marks,
            payer: tx.inputs.first().and_then(|i| self.prove_note(&i.note)),
        })
    }
    /// The last block with a record: it opened the epoch now running.
    pub fn record_height(&self) -> Option<u64> {
        (self.records.newest() > 0).then_some(self.epoch_first)
    }
    pub fn records(&self) -> &Arc<Records> {
        &self.records
    }
    /// The epoch being voted in, as far as this ledger knows.
    pub fn vote_epoch(&self) -> Epoch {
        self.records.newest().saturating_add(1)
    }
    /// The hash of the rules in force: zero for those of the genesis file.
    pub fn rules(&self) -> Hash32 {
        Hash32::default()
    }

    /// How often this note was held and set free again; a payment of it
    /// names that. The records know it for two eras, after that this
    /// ledger does.
    pub fn note_version(&self, id: &NoteId) -> u32 {
        let known = self.records.current(&(*id).into()).map(|m| m.version);
        known.unwrap_or_else(|| self.freed.get(id).copied().unwrap_or(0))
    }

    /// Is this for the vote? `Ok(None)`: it belongs into a block as it is,
    /// because it spends nothing, or a note that two may open. `find` knows
    /// the notes; one that it does not know is an error, for nobody can
    /// say yet.
    pub fn voted(&self, tx: &Tx, find: impl Fn(&NoteId) -> Option<Note>) -> Result<Option<Voted>> {
        Ok(self.voted_notes(tx, find)?.map(|(v, _)| v))
    }
    fn voted_notes(
        &self,
        tx: &Tx,
        find: impl Fn(&NoteId) -> Option<Note>,
    ) -> Result<Option<(Voted, Vec<Note>)>> {
        let mut notes = Vec::with_capacity(tx.inputs.len());
        for i in &tx.inputs {
            notes.push(find(&i.note).ok_or(Error::UnknownNote(i.note))?);
        }
        let plain = |(n, i): (&Note, &bhram_core::TxIn)| n.lock.is_none() && i.unlock == Unlock::Key;
        let Some(first) = notes.first() else {
            return Ok(None);
        };
        if !notes.iter().zip(&tx.inputs).all(plain) {
            return Ok(None);
        }
        let owner = self.heir(&first.owner);
        if notes.iter().any(|n| self.heir(&n.owner) != owner) {
            return Err(Error::Votes("money of two owners in one payment"));
        }
        if tx.last_epoch == 0 || tx.valid_until != 0 {
            return Err(Error::Votes("a payment names its last epoch, and no block"));
        }
        let mut spends: Vec<Spend> = tx
            .inputs
            .iter()
            .enumerate()
            .map(|(at, i)| Spend {
                note: i.note.into(),
                version: tx.version(at),
            })
            .collect();
        spends.sort_unstable();
        let by_backup = matches!(
            tx.payload,
            Payload::BackupTransfer(_) | Payload::Recover(_) | Payload::CancelRecovery { .. }
        );
        Ok(Some((
            Voted {
                spends,
                owner,
                by_backup,
            },
            notes,
        )))
    }

    /// M1, first half: the owner signed, the notes exist, the money adds
    /// up. Whether an action besides will succeed is not asked: only a
    /// block can tell. `made` knows the outputs of payments that are final
    /// and in no block yet, and who made them. `checked`: the signatures
    /// were seen to be good before.
    pub fn check_payment(
        &self,
        tx: &Tx,
        made: &impl Fn(&NoteId) -> Option<(PaymentId, Note)>,
        checked: bool,
    ) -> Result<Arc<Slip>> {
        tx.check_shape(&self.genesis_hash)?;
        let find = |id: &NoteId| self.note(id).or_else(|| made(id).map(|m| m.1));
        let (v, notes) = self
            .voted_notes(tx, find)?
            .ok_or(Error::Votes("this goes into a block, not to the vote"))?;
        if matches!(tx.payload, Payload::BackupTransfer(_)) && !self.locked() {
            return Err(Error::Emergency("backup payments need the lock"));
        }
        if matches!(tx.payload, Payload::CancelRecovery { .. }) && self.locked() {
            return Err(Error::Emergency("only backup keys count now"));
        }
        // E3: every claim has to be true. All of a note's past before the
        // era of the payment's end is what this ledger has of it now: it
        // is not spent, and its version is this one.
        for (at, i) in tx.inputs.iter().enumerate() {
            let known = self.records.current(&i.note.into()).is_some();
            if !known && tx.version(at) != self.freed.get(&i.note).copied().unwrap_or(0) {
                return Err(Error::Votes("another version of this note"));
            }
        }
        if !checked {
            tx.check_signatures()?;
            let now = BlockContext {
                height: self.height,
                time_ms: self.time_ms,
            };
            check_spends(tx, &notes, &now, |who| self.heir(who))?;
        }
        let have = Amount::sum(notes.iter().map(|n| n.value))?;
        let pays = tx.total_out()?;
        if have < tx.fee || (only_pays(tx) && have != pays) {
            return Err(Error::Unbalanced);
        }
        let parents: BTreeSet<PaymentId> = tx
            .inputs
            .iter()
            .filter(|i| self.note(&i.note).is_none())
            .filter_map(|i| made(&i.note).map(|m| m.0))
            .collect();
        self.slip(tx, &v, parents.into_iter().collect())
    }
    fn slip(&self, tx: &Tx, v: &Voted, parents: Vec<PaymentId>) -> Result<Arc<Slip>> {
        let owners = vec![v.owner; v.spends.len()];
        let payment = Payment {
            rules: tx.rules,
            last: tx.last_epoch,
            until: vec![claim(tx.last_epoch, self.records.times().era_records); v.spends.len()],
            // Proofs of the private pool are checked before a block yet.
            proof_later: false,
            spends: v.spends.clone(),
            parents,
        };
        Slip::checked(tx.hash().into(), payment, &owners, v.by_backup)
            .map(Arc::new)
            .map_err(|_| Error::Votes("not a payment"))
    }

    /// Would this voted transaction do in a block now what it says? For
    /// wallets: a payment whose action fails only brings the value back.
    pub(crate) fn try_voted(&self, tx: &Tx) -> Result<()> {
        self.check_lock(tx)?;
        if tx.last_epoch < self.vote_epoch() {
            return Err(Error::Expired);
        }
        self.check_payment(tx, &|_| None, false)?;
        let mut l = self.clone();
        l.seed.get_or_insert(l.tip);
        l.height = add(l.height, 1)?;
        l.new_block_limits();
        l.apply_by(tx, By::Votes).map(|_| ())
    }

    /// A voted transaction in a block. `count`: for a block that is only
    /// proposed. Without one, a quorum has looked at it already.
    pub(crate) fn apply_voted(&mut self, tx: &Tx, count: Option<&Opened>) -> Result<TxReceipt> {
        let slip = self.check_payment(tx, &|_| None, count.is_none())?;
        let r = Arc::make_mut(&mut self.records);
        match count {
            Some(c) if c.slip().id() == slip.id() => r.book(c),
            Some(_) => return Err(Error::Votes("the count of another payment")),
            None => r.book_final(&slip),
        }
        .map_err(|e| Error::Record(format!("{e:?}")))?;
        self.records_root = self.records.root();
        self.book(tx, true)
    }

    /// The books after a payment that is final. An error means that there
    /// is no room for its action in this block, or that no honest quorum
    /// can have voted for it: the block is refused. A record has no limit
    /// on actions, but each member votes for few of them, see
    /// `bhram_consensus::votes::MAX_ECHOED`.
    fn book(&mut self, tx: &Tx, in_block: bool) -> Result<TxReceipt> {
        if only_pays(tx) {
            let spent = self.consume(tx, By::Votes)?;
            return self.pay_out(tx, spent);
        }
        let limits = self.clone();
        let mut l = self.clone();
        if !in_block {
            l.new_block_limits();
        }
        let receipt = match l.apply_by(tx, By::Votes) {
            Ok(r) => r,
            Err(e @ Error::BlockFull(_)) if in_block => return Err(e),
            Err(why) => {
                // The work was done all the same, and its fee is paid.
                let units = l.verify_units;
                l = self.clone();
                l.verify_units = units;
                l.give_back(tx, why)?
            }
        };
        if !in_block {
            l.take_limits(&limits);
        }
        *self = l;
        Ok(receipt)
    }
    fn take_limits(&mut self, of: &Ledger) {
        (self.faucet_block, self.evidence_block) = (of.faucet_block, of.evidence_block);
        (self.module_notes, self.free_module_txs) = (of.module_notes, of.free_module_txs);
        (self.verify_units, self.chains_block) = (of.verify_units, of.chains_block);
        (self.emergency_block, self.late_block) = (of.emergency_block, of.late_block);
    }
    fn pay_out(&mut self, tx: &Tx, spent: Vec<Note>) -> Result<TxReceipt> {
        let have = Amount::sum(spent.iter().map(|n| n.value))?;
        if have != tx.total_out()? {
            return Err(Error::Unbalanced);
        }
        let mut created = Vec::with_capacity(tx.outputs.len());
        for n in tx.output_notes() {
            created.push(self.create_note(n.id, n.value, n.owner, n.lock)?);
        }
        self.totals.fees = add(self.totals.fees, tx.fee.micro())?;
        Ok(TxReceipt {
            hash: tx.hash(),
            spent,
            created,
            returned: None,
        })
    }
    /// The notes are spent, the fee is paid, the rest goes back.
    fn give_back(&mut self, tx: &Tx, why: Error) -> Result<TxReceipt> {
        let spent = self.consume(tx, By::Votes)?;
        let owner = spent.first().map(|n| n.owner).unwrap_or_default();
        let have = Amount::sum(spent.iter().map(|n| n.value))?;
        let rest = sub(have.micro(), tx.fee.micro(), "fee")?;
        let hash = tx.hash();
        let mut created = Vec::new();
        if rest > 0 {
            let id = NoteId::from_tx(&hash, RETURNED);
            created.push(self.create_note(id, Amount::from_micro(rest)?, owner, None)?);
        }
        self.totals.fees = add(self.totals.fees, tx.fee.micro())?;
        Ok(TxReceipt {
            hash,
            spent,
            created,
            returned: Some(why),
        })
    }

    // ---- the record ----

    /// Works out the record of the present vote epoch. The same input gives
    /// the same record everywhere; the error names what the maker of the
    /// block has to leave out or to get.
    pub fn plan_record(
        &self,
        b: &Beside,
    ) -> std::result::Result<(RecordNote, RecordBody), CloseError> {
        // What each payment is, by the rules. One can stand on another
        // that is named too, in any order.
        let mut good: BTreeMap<PaymentId, Arc<Slip>> = BTreeMap::new();
        let mut made: BTreeMap<NoteId, (PaymentId, Note)> = BTreeMap::new();
        let mut open: Vec<(&PaymentId, &Arc<Tx>)> = b.payments.iter().collect();
        loop {
            let before = open.len();
            open.retain(|(id, tx)| {
                let known = |n: &NoteId| made.get(n).cloned();
                match self.check_payment(tx, &known, b.checked.contains(id)) {
                    Err(Error::UnknownNote(_)) => true,
                    Err(_) => false,
                    Ok(slip) if slip.id() == **id => {
                        if only_pays(tx) {
                            for n in tx.output_notes() {
                                made.insert(n.id, (**id, n));
                            }
                        }
                        good.insert(**id, slip);
                        false
                    }
                    Ok(_) => false,
                }
            });
            if open.len() == before {
                break;
            }
        }
        let judged = |id: &PaymentId| {
            b.payments.contains_key(id).then(|| match good.get(id) {
                Some(s) => Judged::Good(s.clone()),
                None => Judged::Bad,
            })
        };
        let orders = self.orders().map_err(|_| CloseError::Stale)?;
        let closing = self.records.plan(&b.reports, &b.parents, judged, &orders)?;

        let mut after = self.records.as_ref().clone();
        let record = after.apply(closing.clone())?;
        let mut left: Vec<&Arc<Tx>> = record
            .spent
            .iter()
            .filter(|id| !self.records.is_spent_by(id))
            .filter_map(|id| b.payments.get(id))
            .collect();
        // Parents first; within that by id.
        let mut payments = Vec::with_capacity(left.len());
        let mut there: BTreeSet<NoteId> = BTreeSet::new();
        while !left.is_empty() {
            let before = left.len();
            left.retain(|tx| {
                let ready = |i: &bhram_core::TxIn| {
                    there.contains(&i.note) || self.notes.contains(&i.note)
                };
                if !tx.inputs.iter().all(ready) {
                    return true;
                }
                there.extend(tx.output_notes().iter().map(|n| n.id));
                payments.push(bare(tx));
                false
            });
            if left.len() == before {
                return Err(CloseError::Stale);
            }
        }
        let body = RecordBody { closing, payments };
        let mut signed: Vec<(OwnerCommit, [u8; 32])> = b
            .reports
            .iter()
            .map(|r| {
                let bytes = r.vote().signed().to_bytes();
                (r.member(), tagged_hash("record-report", &[&bytes]))
            })
            .collect();
        signed.sort_unstable();
        let leaves: Vec<[u8; 32]> = signed.iter().map(|s| s.1).collect();
        let note = RecordNote {
            epoch: self.vote_epoch(),
            reporters: signed.iter().map(|s| s.0).collect(),
            reports: merkle_root("record-reports", &leaves),
            body: body.hash(),
        };
        Ok((note, body))
    }

    /// Books the payments of a record and moves to the next vote epoch.
    pub(crate) fn apply_record(
        &mut self,
        note: &RecordNote,
        body: &RecordBody,
        next: &MemberList,
    ) -> Result<Vec<TxReceipt>> {
        if note.epoch != self.vote_epoch() || body.hash() != note.body {
            return Err(Error::Block("not the body of this record"));
        }
        let list = self
            .records
            .list(note.epoch)
            .cloned()
            .ok_or(Error::Block("record without a list"))?;
        let ascending = note.reporters.windows(2).all(|w| matches!(w, [a, b] if a < b));
        if !ascending || !list.is_quorum(list.weigh(&note.reporters)) {
            return Err(Error::Block("the reports are no quorum"));
        }
        let mut receipts = Vec::with_capacity(body.payments.len());
        for tx in &body.payments {
            receipts.push(self.book(tx, false)?);
        }
        let record = Arc::make_mut(&mut self.records)
            .apply(body.closing.clone())
            .map_err(|e| Error::Record(format!("{e:?}")))?;
        for n in &record.freed {
            let note = NoteId(n.0 .0);
            if self.notes.contains(&note) {
                let version = self.records.current(n).map_or(0, |m| m.version);
                self.freed.insert(note, version);
            }
        }
        if self.records.list(note.epoch.saturating_add(2)).map(AsRef::as_ref) != Some(next) {
            return Err(Error::Block("the record names other members"));
        }
        self.records_root = self.records.root();
        Ok(receipts)
    }

    /// What the next record changes besides payments.
    fn orders(&self) -> Result<Orders> {
        let next = self.vote_epoch().saturating_add(1);
        let now = self.records.list(next).ok_or(Error::Block("no list"))?;
        let due = self.due_list()?;
        let mut changes = Vec::new();
        for m in now.members() {
            match due.members().iter().find(|d| d.bond == m.bond) {
                Some(d) if d.vote_key == m.vote_key && d.weight != m.weight => {
                    changes.push(Change::Weight {
                        bond: m.bond,
                        weight: d.weight,
                    });
                }
                Some(d) if d.vote_key == m.vote_key => {}
                _ => changes.push(Change::Leave { bond: m.bond }),
            }
        }
        // A new key is a new member (M4); its owner signed `RotateKey`.
        for d in due.members() {
            if !now.members().iter().any(|m| m.bond == d.bond && m.vote_key == d.vote_key) {
                changes.push(Change::Join(*d));
            }
        }
        let owners: BTreeSet<OwnerCommit> = self.recoveries.iter().map(|(o, _)| *o).collect();
        Ok(Orders {
            changes,
            rules: None,
            bars: Some(Bars {
                owners,
                all: self.locked(),
            }),
        })
    }

    /// The list of the epoch after the next: every bond, weighed as it is
    /// now.
    pub(crate) fn due_list(&self) -> Result<MemberList> {
        let next = self.vote_epoch().saturating_add(1);
        let now = self.records.list(next).ok_or(Error::Block("no list"))?;
        let mut seats = Vec::new();
        for (name, weight) in self.weights()? {
            let v = self.validators.get(&name).ok_or(Error::UnknownValidator)?;
            let key = self.key_due(v).commit();
            if self.may_sit(&key) {
                seats.push(Seat {
                    bond: name,
                    vote_key: key,
                    weight,
                });
            }
        }
        if seats.is_empty() {
            // Nobody eligible: rather those who sit than nobody for ever.
            return Ok(now.as_ref().clone());
        }
        MemberList::new(seats).map_err(|_| Error::Block("member list"))
    }

    /// A key that had a seat and lost it never votes again: nobody can say
    /// what its owner still has on disk.
    pub(crate) fn may_sit(&self, key: &OwnerCommit) -> bool {
        let next = self.records.list(self.vote_epoch().saturating_add(1));
        next.is_some_and(|l| l.has(key)) || !self.records.key_was_used(key)
    }

    /// Who votes on blocks: the member list of the present vote epoch.
    pub(crate) fn block_voters(&self) -> Result<ValidatorSet> {
        let list = self
            .records
            .list(self.vote_epoch())
            .ok_or(Error::Block("no list"))?;
        let mut members = Vec::with_capacity(list.members().len());
        for m in list.members() {
            members.push(Member {
                id: m.vote_key,
                keys: self.vote_keys(&m.vote_key).ok_or(Error::UnknownValidator)?,
                weight: m.weight,
            });
        }
        ValidatorSet::new(members, self.mix)
    }
    /// The public keys behind any vote key that can still matter.
    pub fn vote_keys(&self, key: &OwnerCommit) -> Option<PublicKeys> {
        let v = self.validators.get(self.key_owner.get(key)?)?;
        let next = v.next_keys.iter().map(|(k, _)| k);
        let old = v.old_keys.iter().map(|(_, k)| k);
        std::iter::once(&v.keys)
            .chain(next)
            .chain(old)
            .find(|k| k.commit() == *key)
            .cloned()
    }

    // ---- what follows from votes and reports ----

    /// S6: two votes of one member that echo rivals.
    pub(crate) fn echo_evidence(&mut self, bytes: &[u8]) -> Result<()> {
        if self.evidence_block >= crate::params::MAX_EVIDENCE_PER_BLOCK {
            return Err(Error::BlockFull("evidence"));
        }
        self.evidence_block = self.evidence_block.saturating_add(1);
        let r = &mut Reader::new(bytes);
        let (e, txs) = (Evidence::decode(r)?, r.list::<Tx>(2, "payments")?);
        if r.remaining() != 0 {
            return Err(Error::Evidence("bytes left over"));
        }
        let key = e.member();
        let name = *self.key_owner.get(&key).ok_or(Error::UnknownValidator)?;
        let v = self.validators.get(&name).ok_or(Error::UnknownValidator)?;
        if v.banned {
            return Err(Error::ValidatorBanned);
        }
        let sits = self.next_set.get(&v.keys.commit()).is_some();
        if v.bond == 0 && v.unbonding.is_empty() && !sits {
            return Err(Error::Evidence("nothing left to take"));
        }
        let keys = self.vote_keys(&key).ok_or(Error::Evidence("key forgotten"))?;
        // The ids bind the notes. Whether the two payments are good does
        // not matter: an honest member never echoes two for one note.
        let plain = |tx: &Tx| {
            let mut spends: Vec<Spend> = tx
                .inputs
                .iter()
                .enumerate()
                .map(|(at, i)| Spend {
                    note: i.note.into(),
                    version: tx.version(at),
                })
                .collect();
            spends.sort_unstable();
            let v = Voted {
                spends,
                owner: OwnerCommit::default(),
                by_backup: false,
            };
            self.slip(tx, &v, Vec::new())
        };
        let mut slips = BTreeMap::new();
        for tx in &txs {
            let s = plain(tx)?;
            slips.insert(s.id(), s);
        }
        e.verify(&self.records, |id| slips.get(id).cloned(), &keys)?;
        self.slash(&name)
    }

    /// Pays a member whose report the maker of the record left out, so
    /// that leaving out earns nothing.
    pub(crate) fn late_report(&mut self, bytes: &[u8]) -> Result<Option<Note>> {
        if self.late_block >= MAX_LATE_PER_BLOCK {
            return Err(Error::BlockFull("late reports"));
        }
        self.late_block = self.late_block.saturating_add(1);
        let s = SignedVote::from_bytes(bytes)?;
        let (epoch, member) = (s.vote.epoch, s.vote.member);
        let refused = Error::Votes("this report is not paid for");
        let sat = self.records.list(epoch).is_some_and(|l| l.has(&member));
        let name = *self.key_owner.get(&member).ok_or(Error::UnknownValidator)?;
        let v = self.validators.get(&name).ok_or(Error::UnknownValidator)?;
        let mut open = self.pay_open.get(&epoch).cloned().ok_or(refused.clone())?;
        if !s.vote.report || !sat || v.banned || !open.paid.insert(name) {
            return Err(refused);
        }
        let keys = self.vote_keys(&member).ok_or(Error::UnknownValidator)?;
        s.check(&self.genesis_hash, &keys)?;
        let (owner, each) = (self.heir(&v.owner), open.each);
        self.pay_open.insert(epoch, open);
        if each == 0 {
            return Ok(None);
        }
        self.totals.issued = add(self.totals.issued, each)?;
        self.totals.minted = add(self.totals.minted, each)?;
        let id = NoteId(tagged_hash(
            "late-pay",
            &[&self.genesis_hash.0, &epoch.to_le_bytes(), &name.0],
        ));
        self.create_note(id, Amount::from_micro(each)?, owner, None).map(Some)
    }
}

/// Bytes of [`Payload::EchoEvidence`], with the payments it names.
pub fn evidence_bytes(e: &Evidence, payments: &[Tx]) -> Vec<u8> {
    let mut o = e.to_bytes();
    put_list(&mut o, payments);
    o
}

/// The voted transactions of a block by id, for whoever collects counts.
pub fn count_of<'a>(counts: &'a [Opened], tx: &TxHash) -> Option<&'a Opened> {
    counts.iter().find(|c| c.slip().id() == PaymentId::from(*tx))
}
