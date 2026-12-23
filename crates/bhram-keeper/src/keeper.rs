//! Fills the shelf, answers neighbours, and says what may be dropped.

use crate::press::Press;
use crate::shelf::{bit, columns_in, Head, Place, Result, Shelf};
use crate::talk::{Kept, Part, Peer, Question, Shown};
use bhram_core::hash::tagged_hash;
use bhram_core::{Block, BlockHeader, Decode, Encode, Hash32};
use bhram_ledger::duty::{self, EpochRecord, Lane, Record};
use bhram_ledger::Ledger;
use bhram_pieces::code::{combine, weights};
use bhram_pieces::{cut, part_top, CellProof, Seal, Uncut, COLUMNS, DATA, PART_BYTES};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Blocks of an epoch are dropped only after this many of its columns were
/// shown by neighbours, twice what restores it ...
pub const CONFIRM_COLUMNS: u32 = 64;
/// ... and by at least this many of them.
pub const CONFIRM_PEERS: usize = 3;

/// Columns kept by a node nobody asked to keep any for a stake.
const VOLUNTEER: usize = 4;
/// Neighbours asked to look among theirs, and asked by one who looks.
const PASS: usize = 8;
/// Bytes of history worked through in one [`Keeper::step`]; one epoch is
/// always finished.
const STEP_BYTES: u64 = 256 << 20;
/// Bytes combined at once, for each of 96 columns.
const WINDOW: usize = 64 << 10;
/// Bytes given to neighbours in ten minutes, all together.
const GIVEN: u64 = 1 << 30;
const GIVEN_IN: Duration = Duration::from_secs(600);
/// Largest epoch given back as blocks in memory.
const MAX_IN_MEMORY: u64 = 256 << 20;

/// The node's own blocks.
pub trait Blocks: Sync {
    fn block(&self, height: u64) -> Option<Block>;
}
/// The node's neighbours. `ask` may block.
pub trait Peers: Sync {
    fn list(&self) -> Vec<Peer>;
    fn ask(&self, peer: &Peer, question: &[u8]) -> Option<Vec<u8>>;
    /// It sent something false.
    fn blame(&self, peer: &Peer);
}

/// What a step found and did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    /// Columns made or fetched.
    pub gained: u32,
    /// Columns still missing that this node should keep.
    pub missing: u32,
    /// Blocks below this height may be dropped.
    pub droppable: u64,
    /// The step stopped early; call again soon.
    pub more: bool,
}

pub struct Keeper {
    shelf: Shelf,
    /// Stands in for a stake while there is none.
    volunteer: Hash32,
    /// Makes the cells asked for unpredictable to those asked.
    salt: [u8; 32],
    /// One hand on the shelf at a time.
    hand: Mutex<()>,
    given: Mutex<(Instant, u64)>,
}

/// One lane of one epoch.
#[derive(Clone, Copy)]
struct Run<'a> {
    e: &'a EpochRecord,
    lane: Lane,
}
impl Run<'_> {
    fn seal(&self) -> &Seal {
        &self.e.lane(self.lane).seal
    }
    fn epoch(&self) -> u64 {
        self.e.first_height
    }
    fn place(&self, column: u8) -> Place {
        Place {
            lane: self.lane,
            epoch: self.epoch(),
            column,
        }
    }
    fn parts(&self) -> u32 {
        u32::try_from(self.seal().len.div_ceil(PART_BYTES as u64)).unwrap_or(u32::MAX)
    }
    /// Bytes in part `n`.
    fn size(&self, n: u32) -> u64 {
        let before = u64::from(n).saturating_mul(PART_BYTES as u64);
        let left = self.seal().len.saturating_sub(before);
        left.min(PART_BYTES as u64)
    }
}

impl Keeper {
    /// `me` names this node, `secret` is known to nobody else.
    pub fn new(shelf: Shelf, me: &Peer, secret: &[u8; 32]) -> Self {
        Self {
            shelf,
            volunteer: Hash32(tagged_hash("keeper-volunteer", &[me])),
            salt: tagged_hash("keeper-salt", &[secret]),
            hand: Mutex::new(()),
            given: Mutex::new((Instant::now(), 0)),
        }
    }

    /// Keep pieces for these stakes from now on, also after a restart.
    pub fn keep_for(&self, stakes: &[Hash32]) -> Result<()> {
        let known = self.shelf.members()?;
        let mut new = stakes.to_vec();
        new.retain(|s| !known.contains(s));
        if new.is_empty() {
            return Ok(());
        }
        self.shelf.set_members(&new, &[])
    }

    // ---- the round ----

    /// Bring the shelf in line with the ledger: make or fetch what should
    /// be kept, drop what need not, and, for blocks below `drop_below`,
    /// find out whether they may go. Slow; call it off the voting thread.
    pub fn step(
        &self,
        l: &Ledger,
        blocks: &dyn Blocks,
        peers: &dyn Peers,
        drop_below: u64,
    ) -> Result<Report> {
        let _hand = self.hand.lock().unwrap_or_else(PoisonError::into_inner);
        let mut members: Vec<(Hash32, usize)> = Vec::new();
        for m in self.shelf.members()? {
            match l.duty_load(&m) {
                Some(n) => members.push((m, n)),
                None => self.shelf.set_members(&[], &[m])?,
            }
        }
        if members.is_empty() {
            members.push((self.volunteer, VOLUNTEER));
        }
        let oldest = l.proofs_kept_from();
        self.shelf.remove_before(Lane::Proofs, oldest)?;

        let mut report = Report {
            droppable: 1,
            ..Report::default()
        };
        let mut done = 0u64;
        // Every epoch so far is kept, confirmed and old enough.
        let mut free = true;
        let mut next = 1;
        while let Some(e) = l.epoch_of(next) {
            if done > STEP_BYTES {
                report.more = true;
                break;
            }
            next = e.first_height.saturating_add(e.blocks);
            let wanted = members
                .iter()
                .flat_map(|(id, n)| e.columns_of(id, *n))
                .fold(0u128, |all, c| all | bit(c));
            let runs: Vec<Run<'_>> = Lane::ALL
                .into_iter()
                .map(|lane| Run { e: &e, lane })
                .filter(|r| r.seal().len > 0)
                .filter(|r| r.lane == Lane::Records || e.first_height >= oldest)
                .collect();
            let mut missing = 0;
            for run in &runs {
                let have = self.shelf.mask(run.lane, run.epoch())?;
                self.shelf.remove(run.lane, run.epoch(), have & !wanted)?;
                let lack = wanted & !have;
                if lack == 0 {
                    continue;
                }
                done = done.saturating_add(run.seal().len.saturating_mul(DATA as u64));
                self.get(run, lack, blocks, peers)?;
                let still = lack & !self.shelf.mask(run.lane, run.epoch())?;
                report.gained += (lack & !still).count_ones();
                missing += still.count_ones();
            }
            report.missing += missing;
            free = free && missing == 0 && next <= drop_below;
            if free && !self.shelf.confirmed(e.first_height)? {
                free = self.keep_last_header(&e, blocks)? && self.confirm(l, &runs, peers)?;
                if free {
                    self.shelf.confirm(e.first_height)?;
                }
            }
            if free {
                report.droppable = next;
            }
        }
        Ok(report)
    }

    /// The header of an epoch's last block is in the next epoch's record;
    /// kept here so that one epoch is enough to give its blocks back.
    fn keep_last_header(&self, e: &EpochRecord, blocks: &dyn Blocks) -> Result<bool> {
        if self.shelf.last(e.first_height)?.is_some() {
            return Ok(true);
        }
        let last = e.first_height.saturating_add(e.blocks).saturating_sub(1);
        match blocks.block(last) {
            Some(b) => {
                self.shelf.set_last(e.first_height, &b.header)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Have neighbours shown enough of every lane of this epoch? One cell
    /// of each column, which they cannot guess beforehand.
    fn confirm(&self, l: &Ledger, runs: &[Run<'_>], peers: &dyn Peers) -> Result<bool> {
        for run in runs {
            let (mut shown, mut by) = (0u128, 0usize);
            for (peer, kept) in who_has(run.epoch(), peers) {
                if shown.count_ones() >= CONFIRM_COLUMNS && by >= CONFIRM_PEERS {
                    break;
                }
                // New ones first; one it shares with others still makes it
                // one more keeper.
                let all = kept.of(run.lane);
                let new = all & !shown;
                let asked: Vec<u8> = columns_in(if new == 0 { all } else { new })
                    .take(DATA)
                    .collect();
                if asked.is_empty() {
                    continue;
                }
                let h = tagged_hash(
                    "keeper-cell",
                    &[
                        &self.salt,
                        &peer,
                        &l.height().to_le_bytes(),
                        &run.epoch().to_le_bytes(),
                        &[run.lane as u8],
                    ],
                );
                let number = h.first_chunk::<8>().map_or(0, |b| u64::from_le_bytes(*b));
                let cell = number.checked_rem(run.seal().cells()).unwrap_or(0);
                let columns = asked.iter().fold(0u128, |all, c| all | bit(*c));
                let q = Question::Show {
                    lane: run.lane,
                    epoch: run.epoch(),
                    columns,
                    cell,
                };
                let Some(Shown(cells)) = ask(peers, &peer, &q) else {
                    continue;
                };
                let mut pairs = cells.iter().zip(&asked);
                if cells.len() == asked.len()
                    && pairs.all(|(p, c)| p.verify(run.seal(), *c, cell).is_ok())
                {
                    shown |= columns;
                    by += 1;
                } else {
                    peers.blame(&peer);
                }
            }
            if shown.count_ones() < CONFIRM_COLUMNS || by < CONFIRM_PEERS {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // ---- getting columns ----

    /// From the own blocks, else whole from a neighbour, else from any 32
    /// others. What could not be had stays missing.
    fn get(&self, run: &Run<'_>, lack: u128, own: &dyn Blocks, peers: &dyn Peers) -> Result<()> {
        if self.cut(run, lack, own)? {
            return Ok(());
        }
        let near = who_has(run.epoch(), peers);
        let mut left = 0u128;
        for c in columns_in(lack) {
            if !self.fetch(run, c, &near, peers)? {
                left |= bit(c);
            }
        }
        if left != 0 && self.gather(run, &near, peers)? {
            self.rebuild(run, left & !self.shelf.mask(run.lane, run.epoch())?)?;
        }
        Ok(())
    }

    /// Cut the epoch's blocks. `false` if one of them, or one of its raw
    /// proofs, is not here any more.
    fn cut(&self, run: &Run<'_>, wanted: u128, own: &dyn Blocks) -> Result<bool> {
        let first = run.epoch();
        let mut before: Option<BlockHeader> = match first.saturating_sub(1) {
            0 => None,
            h => match own.block(h) {
                Some(b) => Some(b.header),
                None => return Ok(false),
            },
        };
        let mut press = Press::new(&self.shelf, run.lane, first, wanted);
        for h in first..first.saturating_add(run.e.blocks) {
            let Some(b) = own.block(h) else {
                self.shelf.remove(run.lane, first, wanted)?;
                return Ok(false);
            };
            let header = before.replace(b.header.clone());
            if let Some(item) = duty::item(run.lane, header, &b) {
                press.push(&cut(&item))?;
            }
        }
        press.finish(run.seal())
    }

    /// One whole column from somebody who keeps it, or through somebody
    /// whose neighbour does.
    fn fetch(
        &self,
        run: &Run<'_>,
        column: u8,
        near: &[(Peer, Kept)],
        peers: &dyn Peers,
    ) -> Result<bool> {
        let keeps = |p: &&(Peer, Kept)| p.1.of(run.lane) & bit(column) != 0;
        let direct = near.iter().filter(keeps).map(|p| (p.0, false));
        let others = near.iter().filter(|p| !keeps(p));
        let through = others.take(PASS).map(|p| (p.0, true));
        for (peer, pass) in direct.chain(through) {
            if self.pull(run, column, &peer, pass, peers)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn pull(
        &self,
        run: &Run<'_>,
        column: u8,
        peer: &Peer,
        pass: bool,
        peers: &dyn Peers,
    ) -> Result<bool> {
        let place = run.place(column);
        let mut head = Head {
            tops: Vec::new(),
            beside: Vec::new(),
        };
        let mut silent = false;
        for part in 0..run.parts() {
            let q = Question::Part {
                lane: run.lane,
                epoch: run.epoch(),
                column,
                part,
                pass,
            };
            let Some(Part { bytes, beside }) = ask(peers, peer, &q) else {
                silent = true;
                break;
            };
            if bytes.len() as u64 != run.size(part) {
                break;
            }
            head.tops.push(part_top(&bytes));
            head.beside = beside;
            self.shelf.write(&[(place, part, bytes)])?;
        }
        let good = run
            .seal()
            .check_parts(column, &head.tops, &head.beside)
            .is_ok();
        if good {
            self.shelf.finish(&[(place, head)])?;
            return Ok(true);
        }
        self.shelf.remove(run.lane, run.epoch(), bit(column))?;
        // Who only passed it on could not check it.
        if !silent && !pass {
            peers.blame(peer);
        }
        Ok(false)
    }
    /// At least 32 columns on the shelf; the surplus goes in the next step.
    fn gather(&self, run: &Run<'_>, near: &[(Peer, Kept)], peers: &dyn Peers) -> Result<bool> {
        let mut have = self.shelf.mask(run.lane, run.epoch())?;
        let seen = near.iter().fold(0u128, |all, (_, k)| all | k.of(run.lane));
        // Those seen nearby first, then those somebody may find.
        for c in columns_in(seen).chain(columns_in(!seen)) {
            if have.count_ones() as usize >= DATA {
                break;
            }
            if have & bit(c) == 0 && self.fetch(run, c, near, peers)? {
                have |= bit(c);
            }
        }
        Ok(have.count_ones() as usize >= DATA)
    }

    /// The columns `to` worked out from any 32 on the shelf, a window of
    /// strips at a time. `each` says whether to go on.
    fn windows(
        &self,
        run: &Run<'_>,
        to: std::ops::Range<u8>,
        mut each: impl FnMut(Vec<Vec<u8>>) -> Result<bool>,
    ) -> Result<bool> {
        let have = self.shelf.mask(run.lane, run.epoch())?;
        let from: Vec<u8> = columns_in(have).take(DATA).collect();
        let table: Option<Vec<Vec<u8>>> = to.map(|c| weights(&from, c)).collect();
        let Some(table) = table.filter(|_| from.len() == DATA) else {
            return Ok(false);
        };
        for n in 0..run.parts() {
            let mut parts = Vec::with_capacity(DATA);
            for c in &from {
                match self.shelf.part(&run.place(*c), n)? {
                    Some(p) if p.len() as u64 == run.size(n) => parts.push(p),
                    _ => return Ok(false),
                }
            }
            let size = parts.first().map_or(0, Vec::len);
            for at in (0..size).step_by(WINDOW) {
                let end = at.saturating_add(WINDOW).min(size);
                let inputs: Vec<&[u8]> = parts.iter().filter_map(|p| p.get(at..end)).collect();
                let strips: Option<Vec<_>> = table.iter().map(|w| combine(w, &inputs)).collect();
                let Some(strips) = strips else {
                    return Ok(false);
                };
                if !each(strips)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
    fn rebuild(&self, run: &Run<'_>, wanted: u128) -> Result<bool> {
        let mut press = Press::new(&self.shelf, run.lane, run.epoch(), wanted);
        if self.windows(run, 0..COLUMNS as u8, |strips| press.push(&strips))? {
            return press.finish(run.seal());
        }
        self.shelf.remove(run.lane, run.epoch(), wanted)?;
        Ok(false)
    }

    // ---- using them ----

    /// Prove the cell a duty question asks for, cutting or fetching its
    /// column first if need be. `None` also while a step is at work and the
    /// column is not there yet.
    pub fn prove(
        &self,
        q: &duty::Question,
        blocks: &dyn Blocks,
        peers: &dyn Peers,
    ) -> Option<CellProof> {
        let run = Run {
            e: &q.record,
            lane: q.lane,
        };
        let place = run.place(q.column);
        if let Some(p) = self.cell(&place, q.cell).ok()? {
            return Some(p);
        }
        let _hand = self.hand.try_lock().ok()?;
        self.get(&run, bit(q.column), blocks, peers).ok()?;
        self.cell(&place, q.cell).ok()?
    }
    fn cell(&self, place: &Place, cell: u64) -> Result<Option<CellProof>> {
        let Some(head) = self.shelf.head(place)? else {
            return Ok(None);
        };
        let n = u32::try_from(CellProof::part_of(cell)).unwrap_or(u32::MAX);
        let part = self.shelf.part(place, n)?;
        Ok(part.and_then(|p| CellProof::from_part(&p, &head.tops, &head.beside, cell).ok()))
    }

    /// The blocks of a closed epoch, put together from any 32 columns; raw
    /// proofs stand as their hashes. `None` if too few columns can be had
    /// or the epoch is too large to be held in memory.
    pub fn blocks(&self, e: &EpochRecord, peers: &dyn Peers) -> Result<Option<Vec<Block>>> {
        let run = Run {
            e,
            lane: Lane::Records,
        };
        if run.seal().len.saturating_mul(DATA as u64) > MAX_IN_MEMORY {
            return Ok(None);
        }
        let _hand = self.hand.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.gather(&run, &who_has(run.epoch(), peers), peers)? {
            return Ok(None);
        }
        let mut uncut = Uncut::default();
        let mut records: Vec<Record> = Vec::new();
        let whole = self.windows(&run, 0..DATA as u8, |strips| {
            let Ok(items) = uncut.push(&strips) else {
                return Ok(false);
            };
            for i in items {
                records.push(Record::from_bytes(&i)?);
            }
            Ok(true)
        })?;
        if !whole || uncut.finish().is_err() {
            return Ok(None);
        }
        let mut headers: Vec<Option<BlockHeader>> = records
            .iter()
            .skip(1)
            .map(|r| r.header_before.clone())
            .collect();
        headers.push(self.shelf.last(e.first_height)?);
        let pairs = records.into_iter().zip(headers);
        Ok(pairs.map(|(r, h)| r.block(h?).ok()).collect())
    }

    // ---- answering ----

    /// Answer a neighbour. `None`: not a question about pieces, not kept
    /// here, or enough given for now.
    pub fn answer(&self, question: &[u8], peers: &dyn Peers) -> Option<Vec<u8>> {
        let q = Question::from_bytes(question).ok()?;
        if !self.may_give() {
            return None;
        }
        let a = match &q {
            Question::Have(epoch) => {
                let of = |lane| self.shelf.mask(lane, *epoch).ok();
                Kept([of(Lane::Records)?, of(Lane::Proofs)?]).to_bytes()
            }
            Question::Show {
                lane,
                epoch,
                columns,
                cell,
            } => {
                if columns.count_ones() as usize > DATA {
                    return None;
                }
                let one = |column| {
                    let place = Place {
                        lane: *lane,
                        epoch: *epoch,
                        column,
                    };
                    self.cell(&place, *cell).ok()?
                };
                Shown(columns_in(*columns).map(one).collect::<Option<_>>()?).to_bytes()
            }
            Question::Part {
                lane,
                epoch,
                column,
                part,
                pass,
            } => {
                let place = Place {
                    lane: *lane,
                    epoch: *epoch,
                    column: *column,
                };
                match self.shelf.head(&place).ok()? {
                    Some(head) => Part {
                        bytes: self.shelf.part(&place, *part).ok()??,
                        beside: head.beside,
                    }
                    .to_bytes(),
                    None if *pass => pass_on(&place, *part, peers)?,
                    None => return None,
                }
            }
        };
        let mut g = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        g.1 = g.1.saturating_add(a.len() as u64);
        Some(a)
    }
    fn may_give(&self) -> bool {
        let mut g = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        if g.0.elapsed() > GIVEN_IN {
            *g = (Instant::now(), 0);
        }
        g.1 < GIVEN
    }
}

/// Look for a part among the own neighbours, one step and no further.
fn pass_on(p: &Place, part: u32, peers: &dyn Peers) -> Option<Vec<u8>> {
    let q = Question::Part {
        lane: p.lane,
        epoch: p.epoch,
        column: p.column,
        part,
        pass: false,
    };
    who_has(p.epoch, peers)
        .into_iter()
        .filter(|(_, k)| k.of(p.lane) & bit(p.column) != 0)
        .take(PASS)
        .find_map(|(peer, _)| ask::<Part>(peers, &peer, &q))
        .map(|a| a.to_bytes())
}
fn who_has(epoch: u64, peers: &dyn Peers) -> Vec<(Peer, Kept)> {
    let q = Question::Have(epoch);
    let one = |p: Peer| Some((p, ask::<Kept>(peers, &p, &q)?));
    peers.list().into_iter().filter_map(one).collect()
}
fn ask<A: Decode>(peers: &dyn Peers, peer: &Peer, q: &Question) -> Option<A> {
    A::from_bytes(&peers.ask(peer, &q.to_bytes())?).ok()
}
