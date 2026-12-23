//! "Only if that online payment does not come true": exactly one of the two
//! is paid. The records are the real ones of the vote; only their
//! signatures are left out.
use bhram_core::{Hash32, OwnerCommit};
use bhram_offline::module;
use bhram_offline::testbed::*;
use bhram_offline::*;
use bhram_vote::count::Opened;
use bhram_vote::fate::Fate as Seen;
use bhram_vote::list::{Member, MemberList};
use bhram_vote::records::{Judged, Orders, Records};
use bhram_vote::sim;
use bhram_vote::types::{NoteKey, Payment, PaymentId, Slip, Spend, Times};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const DAY: u64 = 24 * HOUR;
const EPOCH: u64 = HOUR / 6;
const V: u64 = 25_000_000;

fn member(i: u8) -> OwnerCommit {
    OwnerCommit([i + 1; 32])
}
/// The ledger with the module and the records of the vote beside it.
struct Net {
    w: World,
    votes: Arc<Mutex<Records>>,
    slips: BTreeMap<PaymentId, Arc<Slip>>,
    giver: Phone,
    all: u128,
}
impl Net {
    fn new() -> Self {
        let mut w = World::new(Params::V1);
        let giver = Phone::new(1, false);
        w.join(&giver, bhr(125));
        w.fund(&giver.owner, bhr(25));
        w.wait(7 * DAY);
        let list = (0..4).map(|i| Member {
            bond: OwnerCommit([i + 101; 32]),
            vote_key: member(i),
            weight: 1,
        });
        let votes = Records::genesis(
            GENESIS,
            Times::default(),
            MemberList::new(list.collect()).unwrap(),
            Hash32([7; 32]),
            w.host.time_ms,
        );
        let votes = Arc::new(Mutex::new(votes));
        let v = votes.clone();
        w.host.votes = Some(Arc::new(move |p: &Promise| {
            let spends: Vec<Spend> = p
                .spends
                .iter()
                .map(|(n, version)| Spend {
                    note: NoteKey(*n),
                    version: *version,
                })
                .collect();
            let r = v.lock().unwrap();
            match r.fate(&PaymentId(p.payment), p.last, &spends) {
                Some(Seen::Waits) => Fate::Waits,
                Some(Seen::Final) => Fate::Final,
                Some(Seen::Dead) => Fate::Dead,
                None if p.last > r.newest() => Fate::Early,
                None => Fate::Gone,
            }
        }));
        Self {
            all: w.host.total(),
            w,
            votes,
            slips: BTreeMap::new(),
            giver,
        }
    }
    /// A slip of the giver on these notes, for six epochs.
    fn slip(&mut self, id: u8, notes: &[u8]) -> (Arc<Slip>, Promise) {
        let last = self.votes.lock().unwrap().newest() + 6;
        let p = Payment {
            rules: Hash32([7; 32]),
            last,
            spends: notes
                .iter()
                .map(|n| Spend {
                    note: NoteKey(Hash32([*n; 32])),
                    version: 0,
                })
                .collect(),
            parents: vec![],
            until: vec![0; notes.len()],
            proof_later: false,
        };
        let owners = vec![self.giver.owner; notes.len()];
        let id = PaymentId(Hash32([id; 32]));
        let s = Arc::new(Slip::checked(id, p, &owners, false).unwrap());
        self.slips.insert(id, s.clone());
        let promise = Promise {
            payment: id.0,
            last,
            spends: notes.iter().map(|n| (Hash32([*n; 32]), 0)).collect(),
        };
        (s, promise)
    }
    /// Ten minutes: a block, and a record in which these members echoed.
    fn epoch(&mut self, echoes: &[(u8, PaymentId)], counts: &[Opened]) {
        self.w.host.time_ms += EPOCH;
        {
            let mut r = self.votes.lock().unwrap();
            let (e, now) = (r.newest() + 1, self.w.host.time_ms);
            let reports: Vec<_> = (0..4)
                .map(|m| {
                    let ids: Vec<_> = echoes.iter().filter(|x| x.0 == m).map(|x| x.1).collect();
                    sim::report(member(m), e, now, &ids).unwrap()
                })
                .collect();
            let known = |id: &PaymentId| {
                Some(
                    self.slips
                        .get(id)
                        .cloned()
                        .map_or(Judged::Bad, Judged::Good),
                )
            };
            let c = r.plan(&reports, counts, known, &Orders::default()).unwrap();
            r.apply(c).unwrap();
        }
        self.w.block();
    }
    fn wait(&mut self, ms: u64) {
        for _ in 0..ms / EPOCH {
            self.epoch(&[], &[]);
        }
        self.w.audit();
        assert_eq!(self.w.host.total(), self.all);
    }
    fn note(&mut self, n: u64) -> Lot {
        self.w
            .issue(&self.giver, LotKind::Note, bhr(25), n)
            .unwrap()
    }
    fn hop(&self, note: &Lot, n: u64, to: &Phone, instead: Option<&Promise>) -> SignedHop {
        steal_instead(
            &self.giver,
            &chain_of(note, &[], &[]),
            note,
            note,
            n,
            to.id(),
            1,
            self.w.host.time_ms,
            instead.cloned(),
        )
    }
    fn show(&mut self, note: &Lot, hop: &SignedHop, claim: Option<&Phone>) -> Result<()> {
        let hops = std::slice::from_ref(hop);
        let at = chain_of(note, hops, &[]);
        let claim = claim.map(|p| claim_sign(p, &at, &note.id));
        self.w.redeem(&note.id, hops, claim)
    }
    fn got(&self, p: &Phone) -> u64 {
        self.w.balance(&p.owner) + self.w.balance(&p.id())
    }
    fn free(&self) -> u64 {
        module::account(&self.w.host, &self.giver.owner)
            .unwrap()
            .unwrap()
            .free
            .micro()
    }
}

/// What the network makes of the slip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Course {
    /// The envelope never arrived.
    Lost,
    /// Final in the first epoch; the answer was lost.
    Final,
    /// One member echoed it, and that was all.
    Stuck,
    /// The same, and after days the payee shows a count.
    ShownLate,
    /// The giver signed another payment on one of the notes.
    Beaten,
    /// He signed one, and neither got a count.
    Quarrel,
}

/// Every course, with the note shown early, late or before the slip is
/// decided, and with or without the payee's own claim.
#[test]
fn exactly_one_of_the_two_is_paid() {
    use Course::*;
    for course in [Lost, Final, Stuck, ShownLate, Beaten, Quarrel] {
        for (hours, signed) in [(0, false), (0, true), (3, true), (48, false), (72, true)] {
            let mut n = Net::new();
            let shop = Phone::new(2, false);
            let (slip, promise) = n.slip(10, &[1, 2]);
            let (rival, _) = n.slip(11, &[2, 3]);
            let note = n.note(1);
            let hop = n.hop(&note, 1, &shop, Some(&promise));
            let first = n.w.host.time_ms + EPOCH;
            let (p, r) = (slip.id(), rival.id());
            match course {
                Lost => n.epoch(&[], &[]),
                Final => n.epoch(&[(0, p), (1, p), (2, p)], &[]),
                Stuck | ShownLate => n.epoch(&[(3, p)], &[]),
                Beaten => n.epoch(&[(0, r), (1, r), (2, r), (3, p)], &[]),
                Quarrel => n.epoch(&[(0, r), (3, p)], &[]),
            }
            n.wait(hours * HOUR);
            n.show(&note, &hop, signed.then_some(&shop)).unwrap();
            assert_eq!(n.show(&note, &hop, None), Err(Error::Rule("nothing new")));
            n.wait(85 * HOUR);
            let late = matches!(course, Stuck | ShownLate | Quarrel);
            if late {
                // Longer than any clock of the note: nothing has moved.
                assert_eq!((n.got(&shop), n.free()), (0, 0), "{course:?}");
                assert_eq!(n.w.host.bucket, 6 * V);
            }
            if course == ShownLate {
                let votes = (0..3).map(|m| (member(m), first)).collect();
                let count = Opened {
                    slip: slip.clone(),
                    epoch: 1,
                    votes,
                };
                n.epoch(&[], &[count]);
            }
            if late {
                n.wait(4 * DAY);
            }
            let online = matches!(course, Final | ShownLate);
            let done = n.votes.lock().unwrap().is_spent_by(&p);
            assert_eq!(done, online, "{course:?}");
            let paid = if online { 0 } else { V };
            assert_eq!(n.got(&shop), paid, "{course:?} {hours} {signed}");
            // The bond is back, and the value if the note was void.
            assert_eq!(n.free(), 6 * V - paid, "{course:?} {hours} {signed}");
            assert!(module::lot(&n.w.host, &note.id).unwrap().is_none());
            assert!(!n.w.flagged(&n.giver.owner));
        }
    }
}

/// Nobody shows it: it goes home by the clock, whatever the slip does.
#[test]
fn a_note_nobody_shows_goes_home() {
    let mut n = Net::new();
    let (slip, promise) = n.slip(10, &[1]);
    let note = n.note(1);
    n.hop(&note, 1, &Phone::new(2, false), Some(&promise));
    n.epoch(&[(3, slip.id())], &[]);
    n.wait(85 * HOUR);
    assert_eq!(n.free(), 6 * V);
}

/// The giver names, for the same phone, a payment that came true long ago,
/// so that his note looks void. In either order he is a cheat, and the shop
/// is paid.
#[test]
fn a_second_condition_for_the_same_phone_does_not_help_the_giver() {
    for true_one_first in [false, true] {
        for hours in [0, 8] {
            let mut n = Net::new();
            let shop = Phone::new(2, false);
            let (old, old_promise) = n.slip(9, &[8]);
            let p = old.id();
            n.epoch(&[(0, p), (1, p), (2, p)], &[]);
            let (_, promise) = n.slip(10, &[1]);
            let note = n.note(1);
            let good = n.hop(&note, 1, &shop, Some(&promise));
            let bad = n.hop(&note, 1, &shop, Some(&old_promise));
            let (a, b) = if true_one_first {
                (&good, &bad)
            } else {
                (&bad, &good)
            };
            n.show(&note, a, None).unwrap();
            n.wait(hours * HOUR);
            n.show(&note, b, Some(&shop)).unwrap();
            assert!(n.w.flagged(&n.giver.owner));
            n.wait(80 * HOUR);
            assert_eq!(n.got(&shop), V);
            assert_eq!(n.free(), 0);
            assert!(CopyProof::new(good, bad).is_ok());
        }
    }
}

/// A copied note: one receiver waits for a payment that is stuck, one does
/// not. The second is not held up, and the first loses nothing.
#[test]
fn a_waiting_claim_holds_nobody_up() {
    for dead in [false, true] {
        let mut n = Net::new();
        let (a, b) = (Phone::new(2, false), Phone::new(3, false));
        let (slip, promise) = n.slip(10, &[1]);
        let note = n.note(1);
        let waits = n.hop(&note, 1, &a, Some(&promise));
        let plain = n.hop(&note, 1, &b, None);
        let first = n.w.host.time_ms + EPOCH;
        n.epoch(&[(3, slip.id())], &[]);
        n.show(&note, &waits, Some(&a)).unwrap();
        n.show(&note, &plain, Some(&b)).unwrap();
        n.wait(74 * HOUR);
        assert_eq!((n.got(&a), n.got(&b)), (0, V));
        assert_eq!(n.w.host.bucket, V, "kept for the one who waits");
        if !dead {
            let votes = (0..3).map(|m| (member(m), first)).collect();
            let epoch = 1;
            n.epoch(&[], &[Opened { slip, epoch, votes }]);
        }
        n.wait(8 * DAY);
        assert_eq!(n.got(&a), if dead { V } else { 0 });
        assert_eq!((n.w.host.bucket, n.free()), (0, 0));
    }
}

#[test]
fn what_no_ledger_takes() {
    let mut n = Net::new();
    let shop = Phone::new(2, false);
    let (_, promise) = n.slip(10, &[1]);
    let note = n.note(1);
    let refused = |n: &mut Net, p: &Promise| {
        let hop = n.hop(&note, 1, &shop, Some(p));
        n.w.redeem(&note.id, &[hop], None).is_err()
    };
    let none = Promise {
        spends: vec![],
        ..promise.clone()
    };
    let twice = Promise {
        spends: vec![(Hash32([1; 32]), 0), (Hash32([1; 32]), 0)],
        ..promise.clone()
    };
    for bad in [none, twice] {
        assert!(refused(&mut n, &bad));
    }
    // A network that does not vote on payments.
    let votes = n.w.host.votes.take();
    assert!(refused(&mut n, &promise));
    n.w.host.votes = votes;
    assert!(!refused(&mut n, &promise));
}

/// The phones: one condition per note for the giver, and the payee takes
/// only the condition he knows from his own slip.
#[test]
fn the_phones_hold_to_one_condition() {
    let mut n = Net::new();
    let shop = Phone::new(2, false);
    let (_, promise) = n.slip(10, &[1]);
    let (_, other) = n.slip(11, &[2]);
    let note = n.note(1);
    let (at, now) = (chain_of(&note, &[], &[]), n.w.host.time_ms);
    let to = invitation(&shop, 1, now);
    let g = &n.giver;
    let mut j = Journal::new(g.id());
    let mut pay = |p: Option<&Promise>| {
        j.pay_instead(
            &GENESIS,
            &at,
            &note.id,
            &note,
            &ladder_of(1),
            &to,
            p,
            now,
            &g.key,
            None,
            &mut Disk::default(),
        )
    };
    let hop = pay(Some(&promise)).unwrap();
    assert_eq!(pay(Some(&promise)).unwrap(), hop);
    assert!(pay(None).is_err() && pay(Some(&other)).is_err());
    let held = HeldNote {
        note: ProvenLot {
            lot: note.clone(),
            proof: vec![],
        },
        hops: vec![hop],
        relays: vec![],
    };
    let clock = ReceiverClock {
        now_ms: now,
        last_sync_ms: now,
    };
    let mut mine = Journal::new(shop.id());
    let mut take = |p: Option<&Promise>| {
        mine.accept_instead(
            &Params::V1,
            &GENESIS,
            &clock,
            &held,
            &to,
            p,
            &TrustAll,
            &FlagStore::default(),
            &mut Disk::default(),
        )
    };
    assert!(take(None).is_err() && take(Some(&other)).is_err());
    assert!(matches!(take(Some(&promise)).unwrap(), Accepted::New(_)));
}

/// A payment that came true long ago, so long that the records have
/// forgotten its id. The first form of the rule called it dead and paid
/// twice. Named with notes it did not spend, it is known to nobody and the
/// claim is not taken; with its own notes the record still says who has them,
/// and the note is void.
#[test]
fn an_old_final_payment_is_never_paid_again() {
    let mut n = Net::new();
    let shop = Phone::new(2, false);
    let (old, promise) = n.slip(10, &[1]);
    let p = old.id();
    n.epoch(&[(0, p), (1, p), (2, p)], &[]);
    // The id is remembered for two longest lives of a payment.
    n.wait(3 * 7 * DAY);
    assert!(!n.votes.lock().unwrap().is_spent_by(&p));
    let wrong = Promise {
        spends: vec![(Hash32([77; 32]), 0)],
        ..promise.clone()
    };
    let note = n.note(1);
    let hop = n.hop(&note, 1, &shop, Some(&wrong));
    let before = n.w.host.records.clone();
    assert!(n.show(&note, &hop, Some(&shop)).is_err());
    assert_eq!(n.w.host.records, before);
    // The giver signs again, which makes him a cheat; his note is void
    // all the same.
    let hop = n.hop(&note, 1, &shop, Some(&promise));
    n.show(&note, &hop, Some(&shop)).unwrap();
    n.wait(85 * HOUR);
    assert_eq!((n.got(&shop), n.free()), (0, 6 * V));
}

/// Too far ahead: not taken now, taken when members would vote for it.
#[test]
fn a_far_end_is_not_taken_yet() {
    let mut n = Net::new();
    let shop = Phone::new(2, false);
    let (_, promise) = n.slip(10, &[1]);
    let far = Promise {
        last: 1_010,
        ..promise
    };
    let note = n.note(1);
    let hop = n.hop(&note, 1, &shop, Some(&far));
    assert!(n.show(&note, &hop, Some(&shop)).is_err());
    n.wait(HOUR);
    n.show(&note, &hop, Some(&shop)).unwrap();
    n.wait(7 * DAY);
    assert_eq!((n.got(&shop), n.free()), (0, 0));
    n.wait(DAY);
    assert_eq!((n.got(&shop), n.free()), (V, 5 * V));
}

/// An honest receiver has three days. In all this time, and for days
/// longer, the records know his payment, whatever became of it.
#[test]
fn within_three_days_the_records_always_know() {
    for echoes in [0, 1, 3] {
        let mut n = Net::new();
        let (slip, promise) = n.slip(10, &[1, 2]);
        let all: Vec<_> = (0..echoes).map(|m| (m, slip.id())).collect();
        n.epoch(&all, &[]);
        let ask = n.w.host.votes.clone().unwrap();
        for _ in 0..6 * 24 * 6 {
            n.epoch(&[], &[]);
            assert!(matches!(
                ask(&promise),
                Fate::Waits | Fate::Final | Fate::Dead
            ));
        }
    }
}

/// Two people fill the ledger with a thousand claims whose payment the
/// records lose out of sight while the claims wait. All of them end; value
/// and bond are lost, and not one record stays.
#[test]
fn a_thousand_claims_nobody_can_answer_leave_nothing() {
    const N: u64 = 1_000;
    let mut w = World::new(Params::V1);
    let giver = Phone::new(1, false);
    w.join(&giver, bhr(5 * N));
    w.fund(&giver.owner, bhr(N));
    w.wait(7 * DAY);
    let now = Arc::new(Mutex::new(Fate::Waits));
    let says = now.clone();
    w.host.votes = Some(Arc::new(move |_| *says.lock().unwrap()));
    let promise = Promise {
        payment: Hash32([9; 32]),
        last: 6,
        spends: vec![(Hash32([1; 32]), 0)],
    };
    let clean = w.host.records.len();
    for i in 0..N {
        let call = module::Call::Issue {
            owner: giver.owner,
            device: giver.id(),
            kind: LotKind::Note,
            value: bhr(1),
            ladder: ladder_of(1).top(),
        };
        w.run(&[giver.owner], &giver.owner, &call).unwrap();
        let id = module::lot_id(&giver.owner, i + 1);
        let note = module::lot(&w.host, &id).unwrap().unwrap();
        let to = OwnerCommit(bhram_core::hash::tagged_hash("t", &[&i.to_le_bytes()]));
        let at = chain_of(&note, &[], &[]);
        let t = w.host.time_ms;
        let hop = steal_instead(
            &giver,
            &at,
            &note,
            &note,
            1,
            to,
            1,
            t,
            Some(promise.clone()),
        );
        w.redeem(&note.id, &[hop], None).unwrap();
    }
    w.wait(5 * DAY);
    assert_eq!(w.host.bucket, bhr(6 * N).micro(), "all of them wait");
    *now.lock().unwrap() = Fate::Gone;
    w.wait(DAY);
    assert_eq!(w.host.bucket, 0);
    assert_eq!(w.host.insurance + w.host.burned, bhr(6 * N).micro());
    // Only the cursor of the clock is new.
    assert!(w.host.records.len() <= clean + 1);
}
