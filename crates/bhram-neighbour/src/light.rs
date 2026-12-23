//! What a phone needs to check a count itself: the record it trusts, the
//! member lists that follow from it, and the marks of the spent notes.
//!
//! The rules P1 to P3 are those of `bhram_vote::count::payee_accepts`,
//! which needs all records. This is the same for somebody who has only
//! pages of them.

use bhram_core::encoding::put_list;
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, GenesisHash, Hash32, OwnerCommit, PublicKeys, Reader};
use bhram_vote::count::Count;
use bhram_vote::eras::MarkProof;
use bhram_vote::list::MemberList;
use bhram_vote::records::{Records, Rule};
use bhram_vote::types::{Bars, Epoch, Mark, NoteKey, Slip, Spend, State, Times, MAX_NOTES};
use std::collections::{BTreeMap, BTreeSet};

const HOUR: u64 = 60 * 60 * 1_000;
/// Seven days in which a member who left can still be punished, less four
/// to show the false votes, less two clocks of twelve hours.
pub const MAX_LIST_AGE_MS: u64 = 48 * HOUR;
/// A4: clocks are less wrong than this.
pub const CLOCK_MS: u64 = 12 * HOUR;
/// Pages a phone keeps: C3 looks two records back.
const KEPT: usize = 3;

/// What a phone has to know of one record. The block with the record must
/// name the hash of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Page {
    pub number: Epoch,
    pub time: u64,
    /// Id of the record; the marks are proved against it.
    pub record: Hash32,
    /// Root of the list whose members vote on the block with this record.
    pub voters: Hash32,
    /// Roots of the lists of the next two epochs.
    pub lists: [Hash32; 2],
    pub bars: Bars,
}
impl Page {
    /// The page of the newest record.
    pub fn newest(records: &Records, voters: &MemberList) -> Option<Self> {
        let n = records.newest();
        let root = |e: Epoch| records.list(e).map(|l| l.root());
        Some(Self {
            number: n,
            time: records.time(),
            record: records.id(),
            voters: voters.root(),
            lists: [root(n.checked_add(1)?)?, root(n.checked_add(2)?)?],
            bars: records.bars(n)?.as_ref().clone(),
        })
    }
    pub fn digest(&self, genesis: &GenesisHash) -> Hash32 {
        Hash32(tagged_hash("vote-page", &[&genesis.0, &self.to_bytes()]))
    }
}
impl Encode for Page {
    fn encode(&self, o: &mut Vec<u8>) {
        self.number.encode(o);
        self.time.encode(o);
        let [next, after] = &self.lists;
        for h in [&self.record, &self.voters, next, after] {
            h.encode(o);
        }
        self.bars.encode(o);
    }
}
impl Decode for Page {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            number: r.u64()?,
            time: r.u64()?,
            record: Decode::decode(r)?,
            voters: Decode::decode(r)?,
            lists: [Decode::decode(r)?, Decode::decode(r)?],
            bars: Decode::decode(r)?,
        })
    }
}

/// A page with everything needed to believe it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ProvenPage {
    pub page: Page,
    pub voters: MemberList,
    pub lists: [MemberList; 2],
    /// The final block, read by [`Blocks`].
    pub certificate: Vec<u8>,
}
/// Largest certificate: votes of 100 members and a block header.
const MAX_CERTIFICATE: usize = 512 * 1024;
impl Encode for ProvenPage {
    fn encode(&self, o: &mut Vec<u8>) {
        self.page.encode(o);
        self.voters.encode(o);
        for l in &self.lists {
            l.encode(o);
        }
        bhram_core::encoding::put_bytes(o, &self.certificate);
    }
}
impl Decode for ProvenPage {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            page: Decode::decode(r)?,
            voters: Decode::decode(r)?,
            lists: [Decode::decode(r)?, Decode::decode(r)?],
            certificate: r.bytes(MAX_CERTIFICATE, "certificate")?,
        })
    }
}

/// How the network's blocks are signed.
pub trait Blocks {
    /// The members whose good signatures stand under one block, in one
    /// round, and that block names `page`. `None`: it is not such a block.
    fn signers(
        &self,
        page: &Hash32,
        certificate: &[u8],
        keys: &BTreeMap<OwnerCommit, PublicKeys>,
    ) -> Option<BTreeSet<OwnerCommit>>;
}

/// What a record says about one note, with the way to the record's id.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shown {
    pub note: NoteKey,
    /// `None`: the record does not know the note.
    pub mark: Option<Mark>,
    pub proof: MarkProof,
}
impl Shown {
    /// For all notes of a payment, by the newest record.
    pub fn all(records: &Records, slip: &Slip) -> Option<Vec<Self>> {
        let n = records.newest();
        let one = |s: &Spend| {
            Some(Self {
                note: s.note,
                mark: records.mark(n, &s.note),
                proof: records.prove(n, &s.note)?,
            })
        };
        slip.payment().spends.iter().map(one).collect()
    }
}
impl Encode for Shown {
    fn encode(&self, o: &mut Vec<u8>) {
        self.note.encode(o);
        bhram_core::encoding::put_option(o, &self.mark);
        self.proof.encode(o);
    }
}
impl Decode for Shown {
    const MAX_BYTES: usize = usize::MAX;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            note: Decode::decode(r)?,
            mark: r.option()?,
            proof: Decode::decode(r)?,
        })
    }
}

/// Everything a door answers. Nothing in it is believed unchecked.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Answer {
    pub page: Option<ProvenPage>,
    /// Keys of members the phone may not have.
    pub keys: Vec<PublicKeys>,
    pub count: Option<Count>,
    /// By the record of `page`, or of the page the phone has already.
    pub marks: Vec<Shown>,
    /// "I keep the count for you" (P4). The door's word, not a proof.
    pub kept: bool,
}
const MAX_KEYS: usize = 3 * bhram_vote::types::MAX_MEMBERS;
impl Encode for Answer {
    fn encode(&self, o: &mut Vec<u8>) {
        bhram_core::encoding::put_option(o, &self.page);
        put_list(o, &self.keys);
        bhram_core::encoding::put_option(o, &self.count);
        put_list(o, &self.marks);
        o.push(u8::from(self.kept));
    }
}
impl Decode for Answer {
    const MAX_BYTES: usize = crate::envelope::LARGEST;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            page: r.option()?,
            keys: r.list(MAX_KEYS, "keys")?,
            count: r.option()?,
            marks: r.list(MAX_NOTES, "marks")?,
            kept: r.bool()?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum No {
    /// Not online and no good neighbour for two days, or the phone's
    /// clock is wrong. No count can be checked.
    TooOld,
    /// The page is not what enough members signed.
    Page,
    /// The page the count needs is missing.
    NeedPage,
    /// Not enough good, fresh votes for this payment.
    Votes,
    /// The marks do not belong to the record.
    Marks,
    /// Shown by a true record: the note is spent or held for another
    /// payment, or its owner may not pay now. The payer has cheated or
    /// was cheated; more counts do not help.
    Forbidden,
    /// The payment had run out in that epoch.
    RanOut,
}

#[derive(Clone, Debug)]
struct Known {
    page: Page,
    lists: [MemberList; 2],
}
/// The network as an offline phone knows it.
#[derive(Clone, Debug)]
pub struct Light {
    genesis: GenesisHash,
    times: Times,
    /// Never empty.
    pages: BTreeMap<Epoch, Known>,
    keys: BTreeMap<OwnerCommit, PublicKeys>,
}
impl Light {
    /// `page` and `lists` were checked by the wallet itself while it was
    /// online, or follow from the genesis file.
    pub fn new(
        genesis: GenesisHash,
        times: Times,
        page: Page,
        lists: [MemberList; 2],
        keys: impl IntoIterator<Item = PublicKeys>,
    ) -> Self {
        Self {
            genesis,
            times,
            pages: BTreeMap::from([(page.number, Known { page, lists })]),
            keys: keys.into_iter().map(|k| (k.commit(), k)).collect(),
        }
    }
    fn newest(&self) -> Option<&Known> {
        self.pages.values().next_back()
    }
    /// Newest record it has checked. The door sends what is newer.
    pub fn record(&self) -> Epoch {
        self.newest().map_or(0, |k| k.page.number)
    }
    /// The epoch by this phone's clock. Good enough to choose the last
    /// epoch of a payment; no rule rests on it.
    pub fn epoch(&self, now: u64) -> Epoch {
        self.newest().map_or(1, |k| {
            let since = now.saturating_sub(k.page.time) / self.times.epoch_ms.max(1);
            k.page.number.saturating_add(1).saturating_add(since)
        })
    }
    /// May this phone judge counts at all? See [`No::TooOld`].
    pub fn is_fresh(&self, now: u64) -> bool {
        self.newest().is_some_and(|k| fresh(&k.page, now))
    }
    /// Is this member in a list that counts now? For the keys of doors.
    pub fn member(&self, key: &OwnerCommit) -> Option<&PublicKeys> {
        let known = self.newest()?;
        let seated = known.lists.iter().any(|l| l.has(key));
        self.keys.get(key).filter(|_| seated)
    }

    /// Takes a newer record. The time in it is the age of its lists.
    pub fn learn(
        &mut self,
        blocks: &impl Blocks,
        p: &ProvenPage,
        keys: &[PublicKeys],
        now: u64,
    ) -> Result<(), No> {
        let last = self.newest().ok_or(No::TooOld)?;
        if self
            .pages
            .get(&p.page.number)
            .is_some_and(|k| k.page == p.page)
        {
            return Ok(());
        }
        if !fresh(&last.page, now) {
            return Err(No::TooOld);
        }
        let [next, after] = &p.lists;
        let fits = p.page.number > last.page.number
            && p.page.time >= last.page.time
            && p.page.time <= now.saturating_add(CLOCK_MS)
            && p.page.voters == p.voters.root()
            && p.page.lists == [next.root(), after.root()];
        if !fits {
            return Err(No::Page);
        }
        let mut all = self.keys.clone();
        all.extend(keys.iter().map(|k| (k.commit(), k.clone())));
        let signers = blocks
            .signers(&p.page.digest(&self.genesis), &p.certificate, &all)
            .ok_or(No::Page)?;
        // The first says that the block is final if the page is true, the
        // second that the page is true: honest members of a list we trust
        // signed it.
        let enough = |l: &MemberList| l.is_quorum(l.weigh(&signers));
        if !enough(&p.voters) || !last.lists.iter().any(enough) {
            return Err(No::Page);
        }
        self.pages.insert(
            p.page.number,
            Known {
                page: p.page.clone(),
                lists: p.lists.clone(),
            },
        );
        while self.pages.len() > KEPT {
            self.pages.pop_first();
        }
        all.retain(|c, _| {
            self.pages
                .values()
                .any(|k| k.lists.iter().any(|l| l.has(c)))
        });
        self.keys = all;
        Ok(())
    }

    /// P1 to P3: is this payment final? `slip` was made by the wallet from
    /// the payment it has in hand and has checked, never from the answer.
    pub fn accept(
        &self,
        slip: &Slip,
        count: &Count,
        marks: &[Shown],
        now: u64,
    ) -> Result<Rule, No> {
        let e = count.epoch;
        let before = |n: u64| e.checked_sub(n).and_then(|r| self.pages.get(&r));
        // C1 with record e-1. Only without it C3 with record e-2.
        let (rule, known) = match (before(1), before(2)) {
            (Some(k), _) => (Rule::C1, k),
            (None, Some(k)) => (Rule::C3, k),
            (None, None) => return Err(No::NeedPage),
        };
        if !fresh(&known.page, now) {
            return Err(No::TooOld);
        }
        if e > slip.payment().last {
            return Err(No::RanOut);
        }
        permits(&known.page, slip, marks)?;
        let [next, after] = &known.lists;
        let lists: &[&MemberList] = match rule {
            Rule::C1 => &[next],
            Rule::C3 => &[next, after],
        };
        self.votes(slip, count, lists, now)?;
        Ok(rule)
    }
    /// Does the newest record this phone has say *spent by this payment*?
    /// Then it is final and booked, and no count is needed. For a payee
    /// who asks later.
    pub fn booked(&self, slip: &Slip, marks: &[Shown], now: u64) -> Result<bool, No> {
        let known = self.newest().ok_or(No::TooOld)?;
        if !fresh(&known.page, now) {
            return Err(No::TooOld);
        }
        let spent = State::Spent(slip.id());
        let mut spends = slip.payment().spends.iter();
        // All notes of a payment are spent together, so one is enough.
        Ok(spends.any(|s| {
            marks.iter().any(|m| {
                m.note == s.note
                    && m.mark.as_ref().is_some_and(|k| k.state == spent)
                    && m.proof.verify(&known.page.record, &m.note, m.mark.as_ref())
            })
        }))
    }
    /// Do good votes, fresh by P3, make a quorum of each list? Weights and
    /// paths first, signatures last.
    fn votes(&self, slip: &Slip, count: &Count, lists: &[&MemberList], now: u64) -> Result<(), No> {
        let id = slip.id();
        let counted = count.payments.iter().find(|p| p.payment == id);
        let mut votes = BTreeMap::new();
        for (at, opening) in &counted.ok_or(No::Votes)?.openings {
            let v = usize::try_from(*at).ok().and_then(|i| count.votes.get(i));
            let v = v.ok_or(No::Votes)?;
            let good = v.vote.epoch == count.epoch
                && v.vote.time.abs_diff(now) <= self.times.day_ms
                && lists.iter().any(|l| l.has(&v.vote.member))
                && opening.check(&v.vote, &id).is_ok();
            if good {
                votes.insert(v.vote.member, v);
            }
        }
        let enough = |who: &BTreeSet<OwnerCommit>| lists.iter().all(|l| l.is_quorum(l.weigh(who)));
        if !enough(&votes.keys().copied().collect()) {
            return Err(No::Votes);
        }
        let signed = votes.iter().filter(|(m, v)| {
            let keys = self.keys.get(*m);
            keys.is_some_and(|k| v.check(&self.genesis, k).is_ok())
        });
        if enough(&signed.map(|(m, _)| *m).collect()) {
            Ok(())
        } else {
            Err(No::Votes)
        }
    }
}

fn fresh(page: &Page, now: u64) -> bool {
    now.saturating_sub(page.time) <= MAX_LIST_AGE_MS && page.time <= now.saturating_add(CLOCK_MS)
}

/// "The record permits P", with E4 for notes it does not know.
fn permits(page: &Page, slip: &Slip, marks: &[Shown]) -> Result<(), No> {
    if !page.bars.permits(slip) {
        return Err(No::Forbidden);
    }
    for (s, until) in slip.payment().claims() {
        let shown = marks
            .iter()
            .find(|m| m.note == s.note)
            .filter(|m| m.proof.verify(&page.record, &m.note, m.mark.as_ref()))
            .ok_or(No::Marks)?;
        let free = match &shown.mark {
            Some(m) => m.permits(&slip.id(), s.version),
            None => {
                let known_until = until >= shown.proof.era().saturating_sub(1);
                let nothing = Mark {
                    version: if until == 0 { 0 } else { s.version },
                    state: State::Nothing,
                };
                known_until && nothing.permits(&slip.id(), s.version)
            }
        };
        if !free {
            return Err(No::Forbidden);
        }
    }
    Ok(())
}

/// For errors that a wallet passes on.
impl From<No> for CoreError {
    fn from(n: No) -> Self {
        Self::Rule(match n {
            No::TooOld => "this phone has not seen the network for two days",
            No::Page => "the members did not sign this record",
            No::NeedPage => "the record for this count is missing",
            No::Votes => "not enough votes",
            No::Marks => "the marks do not belong to the record",
            No::Forbidden => "the network does not permit this payment",
            No::RanOut => "the payment has run out",
        })
    }
}
