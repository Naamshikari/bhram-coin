//! Phones without internet, phones with it, members and a door, in one
//! program and on one simulated clock. Real signatures, real sealing, the
//! real vote engine. The radio is a list of what arrives and when.

use bhram_core::encoding::{put_bytes, put_list};
use bhram_core::{
    Decode, Encode, GenesisHash, Hash32, HybridSig, KeyPair, KeyRole, OwnerCommit, PublicKeys,
    Reader, SigPurpose,
};
use bhram_neighbour::envelope::{envelope, Call, Door, DoorKey, ReplyKey, What, SIZES};
use bhram_neighbour::light::{
    Answer, Blocks, Light, No, Page, ProvenPage, Shown, MAX_LIST_AGE_MS,
};
use bhram_neighbour::purchase::{
    last_epoch, Due, Entry, Instead, Purchase, Stage, HELPERS, WAIT_PUBLIC_MS,
};
use bhram_vote::counter::Counter;
use bhram_vote::list::{Member as Seat, MemberList};
use bhram_vote::member::Member;
use bhram_vote::records::{Judged, Orders, Records, Report, Rule};
use bhram_vote::types::{NoteKey, Payment, PaymentId, Slip, Spend, Times};
use bhram_vote::vote::VoteMsg;
use bhram_vote::wallet::{Purse, PurseError};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use zeroize::Zeroizing;

const G: GenesisHash = GenesisHash([9; 32]);
const RULES: Hash32 = Hash32([7; 32]);
const T0: u64 = 1_800_000_000_000;
const MIN: u64 = 60_000;

/// Small and good enough for a simulation.
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 32) % n
    }
    fn bytes<const N: usize>(&mut self) -> Zeroizing<[u8; N]> {
        let mut b = Zeroizing::new([0; N]);
        b.iter_mut().for_each(|x| *x = self.next() as u8);
        b
    }
}

/// A block's certificate as the simulation has it.
struct Votes;
struct BlockVote(OwnerCommit, HybridSig);
impl Encode for BlockVote {
    fn encode(&self, o: &mut Vec<u8>) {
        self.0.encode(o);
        self.1.encode(o);
    }
}
impl Decode for BlockVote {
    const MAX_BYTES: usize = 32 + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self(Decode::decode(r)?, Decode::decode(r)?))
    }
}
impl Blocks for Votes {
    fn signers(
        &self,
        page: &Hash32,
        certificate: &[u8],
        keys: &BTreeMap<OwnerCommit, PublicKeys>,
    ) -> Option<BTreeSet<OwnerCommit>> {
        let mut r = Reader::new(certificate);
        let votes: Vec<BlockVote> = r.list(300, "votes").ok()?;
        let good = |v: &BlockVote| {
            let k = keys.get(&v.0)?;
            k.verify(SigPurpose::Precommit, &page.0, &v.1).ok()?;
            Some(v.0)
        };
        Some(votes.iter().filter_map(good).collect())
    }
}
fn certify(page: &Page, who: &[&KeyPair]) -> Vec<u8> {
    let sign = |k: &&KeyPair| {
        let sig = k.sign(SigPurpose::Precommit, &page.digest(&G).0).unwrap();
        BlockVote(k.commit(), sig)
    };
    let mut out = Vec::new();
    put_list(&mut out, &who.iter().map(sign).collect::<Vec<_>>());
    out
}

fn pair(i: u8) -> KeyPair {
    KeyPair::from_seed(&[i; 32], KeyRole::Validator).unwrap()
}
fn seats(keys: &[KeyPair]) -> MemberList {
    let seat = |(i, k): (usize, &KeyPair)| Seat {
        bond: OwnerCommit([100 + i as u8; 32]),
        vote_key: k.commit(),
        weight: 1,
    };
    MemberList::new(keys.iter().enumerate().map(seat).collect()).unwrap()
}

/// The network with one door.
struct Net {
    keys: Vec<KeyPair>,
    members: Vec<Member>,
    records: Records,
    counter: Counter,
    slips: BTreeMap<PaymentId, Arc<Slip>>,
    page: ProvenPage,
    door_key: DoorKey,
    door: Door,
    now: u64,
    dice: Dice,
}
impl Net {
    fn new(seed: u64) -> Self {
        let keys: Vec<KeyPair> = (1..5).map(pair).collect();
        let list = seats(&keys);
        // Day and week short, so that a test sees them.
        let times = Times {
            week_ms: 60 * MIN,
            week_records: 3,
            ..Times::default()
        };
        let records = Records::genesis(G, times, list.clone(), RULES, T0);
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let door_key = DoorKey::new(&dice.bytes()).unwrap();
        let door = door_key.publish(&G, &keys[0], T0 + 72 * 60 * MIN).unwrap();
        let page = Page::newest(&records, &list).unwrap();
        let mut n = Self {
            members: keys.iter().map(|k| Member::new(k.commit())).collect(),
            page: ProvenPage {
                certificate: certify(&page, &keys.iter().collect::<Vec<_>>()),
                page,
                voters: list.clone(),
                lists: [list.clone(), list],
            },
            keys,
            records,
            counter: Counter::new(),
            slips: BTreeMap::new(),
            door_key,
            door,
            now: T0,
            dice,
        };
        n.turn();
        n
    }
    /// A phone that is online now.
    fn light(&self) -> Light {
        Light::new(
            G,
            *self.records.times(),
            self.page.page.clone(),
            self.page.lists.clone(),
            self.keys.iter().map(|k| k.public().clone()),
        )
    }
    fn send(&mut self, m: usize) {
        for b in self.members[m].take().written() {
            let v = b.sign(&G, &self.keys[m]).unwrap();
            let v = VoteMsg::from_bytes(&v.msg().to_bytes()).unwrap();
            let v = Arc::new(v.verify(&G, self.keys[m].public(), None).unwrap());
            let slips = &self.slips;
            self.counter
                .add(&self.records, v, &b.packets, |id| slips.contains_key(id))
                .unwrap();
        }
    }
    fn turn(&mut self) {
        let front = self.counter.front(&self.records);
        for m in 0..self.members.len() {
            self.members[m].turn(&self.records, self.now, front);
            self.send(m);
        }
    }
    /// The slip reaches these members.
    fn vote(&mut self, slip: &Arc<Slip>, who: &[usize]) {
        self.slips.insert(slip.id(), slip.clone());
        for m in who {
            // Refusals are the members' business.
            let _ = self.members[*m].slip(&self.records, slip.clone(), true, true);
            self.members[*m].vote(&self.records, self.now);
            self.send(*m);
        }
    }
    /// Ten minutes later: reports, record, block.
    fn close(&mut self) {
        self.now += 10 * MIN;
        self.turn();
        let e = self.records.newest() + 1;
        let streams = self.counter.streams(e).unwrap();
        let reports: Vec<Report> = self
            .counter
            .reports(e)
            .map(|v| streams.resolve(v.clone()).unwrap())
            .collect();
        let slips = &self.slips;
        let judged = |id: &PaymentId| slips.get(id).cloned().map(Judged::Good);
        let c = self
            .records
            .plan(&reports, &[], judged, &Orders::default())
            .unwrap();
        self.records.apply(c).unwrap();
        self.counter.forget(&self.records);
        for m in &mut self.members {
            m.retry(&self.records);
        }
        let n = self.records.newest();
        let list = |e| self.records.list(e).unwrap().as_ref().clone();
        let voters = list(n + 1);
        let page = Page::newest(&self.records, &voters).unwrap();
        self.page = ProvenPage {
            certificate: certify(&page, &self.keys.iter().take(3).collect::<Vec<_>>()),
            page,
            voters,
            lists: [list(n + 1), list(n + 2)],
        };
        self.turn();
    }
    /// The door: opens, puts to the vote, answers.
    fn answer(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let q = self.door_key.open(bytes).ok()?;
        let mut a = Answer {
            page: (q.known < self.records.newest()).then(|| self.page.clone()),
            ..Answer::default()
        };
        let id = match &q.what {
            What::Pay(b) => {
                let slip = Arc::new(Slip::from_bytes(b).ok()?);
                self.vote(&slip, &[0, 1, 2, 3]);
                Some(slip.id())
            }
            What::Ask(id) => Some(*id),
            What::Keep(_) => {
                a.kept = true;
                None
            }
            What::Page => None,
        };
        if let Some(slip) = id.and_then(|id| self.slips.get(&id)) {
            let done = self.counter.is_final(&self.records, slip);
            a.count = done.and_then(|(e, _)| {
                let one = std::slice::from_ref(slip);
                self.counter.count(&self.records, one, e).ok()
            });
            a.marks = Shown::all(&self.records, slip)?;
        }
        q.answer(&a, &self.dice.bytes::<32>()).ok()
    }
}

/// What a helper may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Neighbour {
    Good,
    Silent,
    /// Brings the envelope and never comes back.
    EatsAnswer,
    /// Comes back when nobody waits any more.
    Slow,
    /// Changes the answer on the way.
    Damages,
    /// Has a door's answer to some other envelope.
    Swaps,
}
const ALL: [Neighbour; 6] = [
    Neighbour::Good,
    Neighbour::Silent,
    Neighbour::EatsAnswer,
    Neighbour::Slow,
    Neighbour::Damages,
    Neighbour::Swaps,
];

struct Payee {
    light: Light,
    buy: Purchase,
}
impl Payee {
    /// Everything he does with an answer. True: final.
    fn take(&mut self, answer: &Answer, now: u64) -> Result<bool, No> {
        if let Some(p) = &answer.page {
            self.light.learn(&Votes, p, &answer.keys, now)?;
        }
        let slip = self.buy.slip().clone();
        let good = self.light.booked(&slip, &answer.marks, now)?
            || match &answer.count {
                None => false,
                Some(c) => self.light.accept(&slip, c, &answer.marks, now).is_ok(),
            };
        if good {
            self.buy.is_final();
        }
        Ok(good)
    }
}
fn slip_of(note: u8, to: u64, last: u64) -> Arc<Slip> {
    let p = Payment {
        rules: RULES,
        last,
        spends: vec![Spend {
            note: NoteKey(Hash32([note; 32])),
            version: 0,
        }],
        until: vec![0],
        proof_later: false,
        parents: vec![],
    };
    let id = bhram_core::hash::tagged_hash("test-payment", &[&p.to_bytes(), &to.to_le_bytes()]);
    Arc::new(Slip::checked(PaymentId(Hash32(id)), p, &[OwnerCommit([200; 32])], false).unwrap())
}
fn begin(net: &Net, note: u8) -> (Payee, Arc<Slip>) {
    let light = net.light();
    let slip = slip_of(note, 1, last_epoch(&light, net.now));
    let (buy, _) = Purchase::begin(slip.clone(), slip.to_bytes());
    (Payee { light, buy }, slip)
}
/// One round with up to three helpers. What the payee has at the end.
fn round(net: &mut Net, payee: &mut Payee, who: &[Neighbour], what: &What) -> bool {
    assert!(who.len() <= HELPERS);
    let mut good = false;
    for h in who {
        let (sent, key) = envelope(
            &net.door,
            what.clone(),
            payee.light.record(),
            &net.dice.bytes(),
        )
        .unwrap();
        assert!(SIZES.contains(&sent.len()));
        if *h == Neighbour::Silent {
            continue;
        }
        let answer = net.answer(&sent);
        let bytes = match h {
            Neighbour::EatsAnswer | Neighbour::Slow | Neighbour::Silent => continue,
            Neighbour::Good => answer,
            Neighbour::Damages => answer.map(|mut b| {
                let at = net.dice.below(b.len() as u64) as usize;
                b[at] ^= 1 << net.dice.below(8);
                b
            }),
            Neighbour::Swaps => {
                let (other, _) =
                    envelope(&net.door, what.clone(), 0, &net.dice.bytes()).unwrap();
                net.answer(&other)
            }
        };
        let opened = bytes.and_then(|b| key.open(&b).ok());
        assert!(opened.is_none() || *h == Neighbour::Good, "{h:?} got through");
        if let Some(a) = opened {
            good |= payee.take(&a, net.now).unwrap_or(false);
        }
    }
    good
}

#[test]
fn a_neighbour_makes_an_offline_payment_final() {
    let mut net = Net::new(1);
    let (mut payee, slip) = begin(&net, 1);
    net.door.check(&G, &payee.light, net.now).unwrap();
    let pay = What::Pay(payee.buy.papers().to_vec());
    assert_eq!(payee.buy.stage(0, WAIT_PUBLIC_MS), Stage::Sending);
    assert!(round(&mut net, &mut payee, &[Neighbour::Good], &pay));
    assert_eq!(payee.buy.stage(0, WAIT_PUBLIC_MS), Stage::Final);
    assert_eq!(payee.buy.note(), None);
    // The network agrees with what he worked out for himself.
    net.close();
    assert!(net.records.is_spent_by(&slip.id()));
}

#[test]
fn it_works_over_many_records_with_a_page_from_the_neighbour() {
    let mut net = Net::new(2);
    let mut old = net.light();
    for _ in 0..9 {
        net.close();
    }
    let (mut payee, _) = begin(&net, 2);
    payee.light = old.clone();
    let pay = What::Pay(payee.buy.papers().to_vec());
    assert!(round(&mut net, &mut payee, &[Neighbour::Good], &pay));
    assert_eq!(payee.light.record(), 9);

    // Two days without anybody: he believes nothing, and says so.
    let late = net.page.page.time + 1;
    old.learn(&Votes, &net.page, &[], late).unwrap();
    assert!(old.is_fresh(late + MAX_LIST_AGE_MS - 1));
    let later = late + MAX_LIST_AGE_MS;
    assert!(!old.is_fresh(later));
    net.close();
    assert_eq!(old.learn(&Votes, &net.page, &[], later), Err(No::TooOld));
}

#[test]
fn a_page_needs_the_members_the_phone_knows() {
    let mut net = Net::new(3);
    let light = net.light();
    net.close();
    let good = net.page.clone();
    let now = net.now;
    let learn = |p: &ProvenPage, keys: &[PublicKeys]| light.clone().learn(&Votes, p, keys, now);
    assert_eq!(learn(&good, &[]), Ok(()));
    // Two of four signed.
    let mut few = good.clone();
    few.certificate = certify(&few.page, &[&net.keys[0], &net.keys[1]]);
    assert_eq!(learn(&few, &[]), Err(No::Page));
    // A helper's own members, properly signed by all of them.
    let crooks: Vec<KeyPair> = (40..44).map(pair).collect();
    let public: Vec<PublicKeys> = crooks.iter().map(|k| k.public().clone()).collect();
    let list = seats(&crooks);
    let mut own = good.clone();
    own.voters = list.clone();
    own.lists = [list.clone(), list.clone()];
    own.page.voters = list.root();
    own.page.lists = [list.root(), list.root()];
    own.certificate = certify(&own.page, &crooks.iter().collect::<Vec<_>>());
    assert_eq!(learn(&own, &public), Err(No::Page));
    // True members, but other lists than the page names.
    let mut swapped = good.clone();
    swapped.lists = [list.clone(), list];
    assert_eq!(learn(&swapped, &public), Err(No::Page));
    // From the future.
    let mut future = good;
    future.page.time = now + 13 * 60 * MIN;
    future.certificate = certify(&future.page, &net.keys.iter().collect::<Vec<_>>());
    assert_eq!(learn(&future, &[]), Err(No::Page));
}

#[test]
fn a_count_is_judged_by_the_payee_and_not_by_the_helper() {
    let mut net = Net::new(4);
    let (payee, slip) = begin(&net, 4);
    net.vote(&slip, &[0, 1, 2]);
    let count = |net: &Net, s: &Arc<Slip>| {
        let one = std::slice::from_ref(s);
        net.counter.count(&net.records, one, 1).unwrap()
    };
    let good = count(&net, &slip);
    let marks = Shown::all(&net.records, &slip).unwrap();
    let now = net.now;
    let light = &payee.light;
    assert_eq!(light.accept(&slip, &good, &marks, now), Ok(Rule::C1));
    // For another payment, or without marks, or with old votes.
    let other = slip_of(5, 1, 6);
    let its = Shown::all(&net.records, &other).unwrap();
    assert_eq!(light.accept(&other, &good, &its, now), Err(No::Votes));
    assert_eq!(light.accept(&slip, &good, &[], now), Err(No::Marks));
    let day = net.records.times().day_ms;
    assert_eq!(light.accept(&slip, &good, &marks, now + day + 1), Err(No::Votes));
    // One vote less, one vote twice, one signature wrong.
    let mut few = good.clone();
    few.payments[0].openings.pop();
    assert_eq!(light.accept(&slip, &few, &marks, now), Err(No::Votes));
    let mut twice = few;
    let again = twice.payments[0].openings[0].clone();
    twice.payments[0].openings.push(again);
    assert_eq!(light.accept(&slip, &twice, &marks, now), Err(No::Votes));
    let mut forged = good;
    forged.votes[0].sig = forged.votes[1].sig.clone();
    assert_eq!(light.accept(&slip, &forged, &marks, now), Err(No::Votes));

    // A record that holds the note for a rival: refused for good.
    let rival = slip_of(4, 2, 6);
    net.close();
    let mut later = payee.light.clone();
    later.learn(&Votes, &net.page, &[], net.now).unwrap();
    net.vote(&rival, &[0, 1, 2, 3]);
    let marks = Shown::all(&net.records, &rival).unwrap();
    let mut wrong = few_votes_for(&net, 2);
    wrong.payments.clear();
    assert_eq!(later.accept(&rival, &wrong, &marks, net.now), Err(No::Forbidden));
    let marks = Shown::all(&net.records, &slip).unwrap();
    assert_eq!(later.booked(&slip, &marks, net.now), Ok(true));
    assert_eq!(later.booked(&rival, &marks, net.now), Ok(false));
}
/// Some count of epoch `e`; which votes are in it does not matter here.
fn few_votes_for(net: &Net, epoch: u64) -> bhram_vote::count::Count {
    assert_eq!(net.records.newest() + 1, epoch);
    bhram_vote::count::Count {
        epoch,
        votes: vec![],
        payments: vec![],
    }
}

#[test]
fn the_answer_was_lost_and_nobody_pays_twice() {
    let mut net = Net::new(5);
    let (mut payee, slip) = begin(&net, 6);
    let mut purse = Purse::new();
    purse.pay(slip.clone(), slip.to_bytes()).unwrap().written();
    let pay = What::Pay(payee.buy.papers().to_vec());
    // It arrives, all members vote, the answer is gone.
    assert!(!round(&mut net, &mut payee, &[Neighbour::EatsAnswer], &pay));
    assert_eq!(payee.buy.stage(WAIT_PUBLIC_MS, WAIT_PUBLIC_MS), Stage::Unknown);

    // The payer cannot sign the note again, also not after a crash.
    let rival = slip_of(6, 2, 6);
    let again = purse.pay(rival.clone(), rival.to_bytes());
    assert!(matches!(again, Err(PurseError::SignedAlready { .. })));
    // Only a note that stands in for the payment is given.
    let note = payee.buy.note().unwrap();
    assert!(note.fits(&slip) && !note.fits(&rival));
    assert_eq!(Instead::from_bytes(&note.to_bytes()).unwrap(), note);
    assert_eq!(payee.buy.give_note(), Some(Entry::Note));
    assert_eq!(payee.buy.give_note(), None);
    assert_eq!(note.due(&net.records), Due::Waits);

    // The payee asks later, through somebody else.
    net.close();
    let ask = What::Ask(slip.id());
    assert!(round(&mut net, &mut payee, &[Neighbour::Good], &ask));
    assert!(payee.buy.note_is_void());
    assert_eq!(note.due(&net.records), Due::Void);
    assert_eq!(purse.settle(&net.records), vec![slip.id()]);
    // For good, whatever comes later.
    for _ in 0..12 {
        net.close();
        assert_eq!(note.due(&net.records), Due::Void);
    }
}

#[test]
fn the_envelope_never_arrived_and_no_coin_is_lost() {
    let mut net = Net::new(6);
    let (mut payee, slip) = begin(&net, 7);
    let mut purse = Purse::new();
    purse.pay(slip.clone(), slip.to_bytes()).unwrap().written();
    let pay = What::Pay(payee.buy.papers().to_vec());
    assert!(!round(&mut net, &mut payee, &[Neighbour::Silent; 3], &pay));
    let note = payee.buy.note().unwrap();
    payee.buy.give_note();
    while net.records.newest() < slip.payment().last {
        assert_eq!(note.due(&net.records), Due::Waits);
        assert_eq!(purse.settle(&net.records), vec![]);
        net.close();
    }
    // The payee has the offline note, the payer his online note back.
    assert_eq!(note.due(&net.records), Due::Pays);
    assert_eq!(purse.settle(&net.records), vec![slip.id()]);
    assert_eq!(purse.uses(&slip.payment().spends), None);
    // Whoever finds the envelope now can do nothing with it.
    assert!(!round(&mut net, &mut payee, &[Neighbour::Good], &pay));
    net.close();
    assert_eq!(note.due(&net.records), Due::Pays);
}

#[test]
fn the_log_brings_a_purchase_back() {
    let net = Net::new(7);
    let (payee, slip) = begin(&net, 8);
    let (mut p, first) = Purchase::begin(slip.clone(), slip.to_bytes());
    assert_eq!(p, payee.buy);
    let mut log = vec![first];
    log.extend(p.give_note());
    log.extend(p.is_final());
    let read = |e: &Entry| Entry::from_bytes(&e.to_bytes()).unwrap();
    assert_eq!(Purchase::restore(log.iter().map(read)), Some(p));
    log.swap(0, 1);
    assert_eq!(Purchase::restore(log), None);
}

/// Any helpers, any losses, crooked payers, crashes: exactly one of
/// payment and note is paid, and whoever thinks he is paid is.
#[test]
fn random_streets() {
    let mut ends = BTreeMap::new();
    for seed in 1..=120u64 {
        let mut net = Net::new(1_000 + seed);
        for _ in 0..net.dice.below(4) {
            net.close();
        }
        let (mut payee, slip) = begin(&net, 9);
        // Sometimes the payer signs a rival and shows it to some members.
        let crooked = net.dice.below(3) == 0;
        let rival = slip_of(9, 2, slip.payment().last);
        if crooked && net.dice.below(2) == 0 {
            let some = 1 + net.dice.below(4) as usize;
            net.vote(&rival, &[0, 1, 2, 3][..some]);
        }
        let mut what = What::Pay(payee.buy.papers().to_vec());
        let mut note = None;
        for step in 0..14 {
            let who: Vec<Neighbour> = (0..net.dice.below(4))
                .map(|_| ALL[net.dice.below(6) as usize])
                .collect();
            round(&mut net, &mut payee, &who, &what);
            if step == 0 && payee.buy.stage(WAIT_PUBLIC_MS, WAIT_PUBLIC_MS) == Stage::Unknown {
                note = payee.buy.note();
                payee.buy.give_note();
            }
            if crooked && step == 0 {
                net.vote(&rival, &[2, 3]);
            }
            if net.dice.below(2) == 0 {
                what = What::Ask(slip.id());
            }
            net.close();
            let paid = net.records.is_spent_by(&slip.id());
            assert!(paid || !matches!(payee.buy.stage(0, 1), Stage::Final), "seed {seed}");
        }
        let paid = net.records.is_spent_by(&slip.id());
        assert!(!(paid && net.records.is_spent_by(&rival.id())), "seed {seed}");
        if let Some(n) = note {
            let want = if paid { Due::Void } else { Due::Pays };
            assert_eq!(n.due(&net.records), want, "seed {seed}");
        } else {
            assert!(paid, "seed {seed}: final at once, and not paid");
        }
        *ends.entry((crooked, paid)).or_insert(0) += 1;
    }
    // Every kind of end was really seen.
    assert_eq!(ends.len(), 4, "{ends:?}");
}

#[test]
fn helpers_see_nothing_twice() {
    let mut net = Net::new(8);
    let slip = slip_of(3, 1, 6);
    let mut make = |b: Vec<u8>| -> (Vec<u8>, ReplyKey) {
        envelope(&net.door, What::Pay(b), 0, &net.dice.bytes()).unwrap()
    };
    let (a, key_a) = make(slip.to_bytes());
    let (b, _) = make(slip.to_bytes());
    let mut large = Vec::new();
    put_bytes(&mut large, &[1; 7_600]);
    let (c, _) = make(large);
    // The same size for small and large, and nothing in common but the
    // name of the door, which is the same for everybody.
    assert_eq!(a.len(), 4 << 10);
    assert_eq!(c.len(), 16 << 10);
    let parts: BTreeSet<&[u8]> = a[8..].windows(8).collect();
    assert!(b[8..].windows(8).all(|w| !parts.contains(w)));
    let id = slip.id().0 .0;
    let note = slip.payment().spends[0].note.0 .0;
    assert!(a.windows(8).all(|w| *w != id[..8] && *w != note[..8]));
    // The call has nothing fixed but door and size.
    let call = Call::of(&a, [5; 8]).unwrap();
    assert_eq!(call.bytes(), Some(4 << 10));
    assert_eq!(Call::from_bytes(&call.to_bytes()).unwrap(), call);

    // Two answers to one envelope: different bytes, both good for him who
    // asked and for nobody else.
    let (x, y) = (net.answer(&a).unwrap(), net.answer(&a).unwrap());
    assert_ne!(x, y);
    assert!(key_a.open(&x).is_ok() && key_a.open(&y).is_ok());
    let (_, key_b) = envelope(&net.door, What::Page, 0, &net.dice.bytes()).unwrap();
    assert!(key_b.open(&x).is_err());
    // Rubbish at the door, or a changed envelope.
    let mut bad = a.clone();
    for at in [0, 9, 60, 2_000, 4_000] {
        bad[at] ^= 1;
        assert!(net.door_key.open(&bad).is_err());
        bad[at] ^= 1;
    }
    assert!(net.door_key.open(&a[..4_095]).is_err());
}

#[test]
fn a_door_must_belong_to_a_member() {
    let mut net = Net::new(9);
    let light = net.light();
    assert!(net.door.check(&G, &light, net.now).is_ok());
    let door = Door::from_bytes(&net.door.to_bytes()).unwrap();
    assert!(door.check(&G, &light, net.now).is_ok());
    assert!(door.check(&GenesisHash([1; 32]), &light, net.now).is_err());
    assert!(door.check(&G, &light, net.now + 90 * 60 * MIN).is_err());
    let key = DoorKey::new(&net.dice.bytes()).unwrap();
    let trap = key.publish(&G, &pair(77), net.now + MIN).unwrap();
    assert!(trap.check(&G, &light, net.now).is_err());
}
