//! Slips, the pen, the payee and the packer.
use bhram_core::encoding::{Decode, Encode};
use bhram_core::error::{CoreError, Result};
use bhram_slip::note::{commitment, tap, VERSIONS};
use bhram_slip::packer::{Packed, Proofs};
use bhram_slip::payment::{Asked, Outside};
use bhram_slip::pen::{Book, Pen};
use bhram_slip::slip::{Draft, Spent, MAX_LIFE_EPOCHS};
use bhram_slip::*;
use std::cell::RefCell;
use std::rc::Rc;

/// A disk that survives the pen, and can be made to fail.
#[derive(Clone, Default)]
struct Disk {
    kept: Rc<RefCell<Vec<(Spent, SlipId)>>>,
    broken: bool,
}
impl Book for Disk {
    fn kept(&self) -> Vec<(Spent, SlipId)> {
        self.kept.borrow().clone()
    }
    fn keep(&mut self, entries: &[(Spent, SlipId)]) -> Result<()> {
        if self.broken {
            return Err(CoreError::Rule("disk"));
        }
        self.kept.borrow_mut().extend_from_slice(entries);
        Ok(())
    }
}

struct World {
    used: bool,
}
impl Outside for World {
    fn proof(&self, p: &Payment, proof: &[u8]) -> bool {
        proof == p.id().0
    }
    fn count(&self, slip: &SlipId, count: &[u8]) -> bool {
        count == slip.0
    }
    fn tag_used(&self, _: &NoteTag) -> bool {
        self.used
    }
}
const FRESH: World = World { used: false };

struct Case {
    notes: [NoteKeys; 2],
    asked: Asked,
    offer: Offer,
    payment: Payment,
    draft: Draft,
}
fn case() -> Case {
    let notes = [1, 2].map(|i| NoteKeys::derive(&[1; 32], &[i; 16]));
    let payee = NoteKeys::derive(&[2; 32], &[3; 16]);
    let offer = Offer {
        output: 1,
        value: 500,
        r: [5; 24],
    };
    let payment = Payment {
        network: [4; 32],
        rules: [1; 32],
        tree: 0,
        root: [6; 32],
        spent: [notes[0].number(), notes[1].number()],
        taps: [(700, [1; 24]), (0, [2; 24])].map(|(v, s)| tap(notes[0].blind(), v, &s)),
        made: [[9; 32], commitment(&payee.tag(), 500, &offer.r)],
        sealed: [[7; 32], [8; 32]],
        fee: 10,
    };
    let draft = Draft {
        payment: payment.id(),
        last_epoch: 100,
        spent: payment.spent.map(|note| Spent { note, version: 0 }),
    };
    Case {
        asked: Asked {
            tag: payee.tag(),
            value: 500,
            network: [4; 32],
            rules: [1; 32],
        },
        notes,
        offer,
        payment,
        draft,
    }
}
fn signed(c: &Case) -> Slip {
    Pen::new(Disk::default())
        .sign(c.draft, [&c.notes[0], &c.notes[1]], 0)
        .unwrap()
}

#[test]
fn sizes_are_those_of_the_paper() {
    let c = case();
    let s = signed(&c).to_bytes();
    assert_eq!((s.len(), Slip::BYTES), (1355, 1355));
    assert_eq!((c.payment.to_bytes().len(), Payment::BYTES), (364, 364));
    assert_eq!(
        Payment::from_bytes(&c.payment.to_bytes()).unwrap(),
        c.payment
    );
}

#[test]
fn the_statement_follows_every_field() {
    let p = case().payment;
    let s = p.statement();
    assert_eq!(s.len(), 212);
    assert_eq!(s[..32], p.root);
    assert_eq!(s[36..68], p.spent[0].0);
    assert_eq!(s[100..132], p.made[0]);
    assert_eq!(s[164..172], [0; 8]);
    assert_eq!(s[172..180], 10u64.to_le_bytes());
    // Fields that are not in the list are bound by the context.
    let bytes = p.to_bytes();
    for i in 0..bytes.len() {
        let mut b = bytes.clone();
        b[i] ^= 1;
        let q = Payment::from_bytes(&b).unwrap();
        assert_ne!(q.statement_digest(), p.statement_digest(), "byte {i}");
    }
}

#[test]
fn every_byte_of_a_slip_counts() {
    let c = case();
    let slip = signed(&c);
    assert_eq!(slip.check(100), Ok(c.draft.id()));
    let bytes = slip.to_bytes();
    assert_eq!(Slip::from_bytes(&bytes).unwrap(), slip);
    for i in 0..bytes.len() {
        let mut b = bytes.clone();
        b[i] ^= 1;
        assert!(
            Slip::from_bytes(&b).and_then(|s| s.check(100)).is_err(),
            "byte {i}"
        );
    }
    assert!(Slip::from_bytes(&bytes[..1354]).is_err());
    assert!(Slip::from_bytes(&[&bytes[..], &[0]].concat()).is_err());
}

#[test]
fn a_slip_lives_a_day_at_most() {
    let slip = signed(&case());
    assert!(slip.check(101).is_err());
    assert!(slip.check(100u64.saturating_sub(MAX_LIFE_EPOCHS)).is_ok());
    let mut c = case();
    c.draft.last_epoch = 1_000;
    let long = signed(&c);
    assert!(long.check(1_000 - MAX_LIFE_EPOCHS).is_ok());
    assert!(long.check(1_000 - MAX_LIFE_EPOCHS - 1).is_err());
}

#[test]
fn one_note_cannot_stand_twice_and_versions_end() {
    let c = case();
    let mut d = c.draft;
    d.spent[1] = d.spent[0];
    let mut pen = Pen::new(Disk::default());
    assert!(pen.sign(d, [&c.notes[0], &c.notes[0]], 0).is_err());
    d.spent[1].version = 1;
    assert!(pen.sign(d, [&c.notes[0], &c.notes[0]], 0).is_err());
    let mut d = c.draft;
    d.spent[0].version = VERSIONS;
    assert!(pen.sign(d, [&c.notes[0], &c.notes[1]], 0).is_err());
    // The wrong keys.
    assert!(pen.sign(c.draft, [&c.notes[1], &c.notes[0]], 0).is_err());
}

#[test]
fn the_pen_signs_one_slip_for_each_version() {
    let c = case();
    let keys = [&c.notes[0], &c.notes[1]];
    let disk = Disk::default();
    let mut pen = Pen::new(disk.clone());
    let first = pen.sign(c.draft, keys, 0).unwrap();
    let mut other = c.draft;
    other.payment = PaymentId([0; 32]);
    assert!(pen.sign(other, keys, 0).is_err());
    // After a crash: the same bytes, and still no second payment.
    let mut pen = Pen::new(disk.clone());
    assert!(pen.sign(other, keys, 0).is_err());
    assert_eq!(pen.sign(c.draft, keys, 0).unwrap(), first);
    assert_eq!(disk.kept().len(), 2);
    // One note in common is enough to refuse, and then the other note
    // must not be marked.
    let third = NoteKeys::derive(&[1; 32], &[9; 16]);
    let mut mixed = other;
    mixed.spent[1].note = third.number();
    assert!(pen.sign(mixed, [keys[0], &third], 0).is_err());
    assert_eq!(disk.kept().len(), 2);
    // Freed by a record: the next version, the next key.
    other.spent = other.spent.map(|s| Spent { version: 1, ..s });
    pen.sign(other, keys, 0).unwrap().check(100).unwrap();
}

#[test]
fn nothing_is_signed_that_is_not_on_disk() {
    let c = case();
    let disk = Disk {
        broken: true,
        ..Disk::default()
    };
    let mut pen = Pen::new(disk);
    assert!(pen.sign(c.draft, [&c.notes[0], &c.notes[1]], 0).is_err());
    let mut other = c.draft;
    other.payment = PaymentId([0; 32]);
    // The first draft was not signed, so it does not bind either.
    assert_eq!(
        pen.sign(other, [&c.notes[0], &c.notes[1]], 0),
        Err(CoreError::Rule("disk"))
    );
}

fn open(c: &Case, slip: &Slip) -> std::result::Result<Intake, Refusal> {
    Intake::open(&c.asked, c.payment.clone(), &c.offer, slip, 50, &FRESH)
}

#[test]
fn paid_only_with_proof_and_count() {
    let c = case();
    let slip = signed(&c);
    let (proof, count) = (c.payment.id().0, c.draft.id().0);
    let waiting = |proof, count| Verdict::Waiting { proof, count };

    let mut i = open(&c, &slip).unwrap();
    assert_eq!(i.verdict(), waiting(false, false));
    assert_eq!(i.count(&[0], &FRESH), waiting(false, false));
    assert_eq!(i.count(&count, &FRESH), waiting(false, true));
    assert_eq!(i.count(&[0], &FRESH), waiting(false, true));
    assert_eq!(i.proof(&proof, &FRESH), Verdict::Paid);
    assert_eq!(i.proof(&[0], &FRESH), Verdict::Paid);

    let mut i = open(&c, &slip).unwrap();
    assert_eq!(i.proof(&proof, &FRESH), waiting(true, false));
    assert_eq!(i.count(&count, &FRESH), Verdict::Paid);

    // Final and worthless: two crooks can do this, the payee sees it.
    let mut i = open(&c, &slip).unwrap();
    assert_eq!(i.count(&count, &FRESH), waiting(false, true));
    assert_eq!(i.proof(&[0], &FRESH), Verdict::Refused(Refusal::Proof));
    assert_eq!(i.proof(&proof, &FRESH), Verdict::Refused(Refusal::Proof));
}

#[test]
fn the_payee_refuses_what_is_not_his() {
    let refused = |c: &Case, s: &Slip| open(c, s).unwrap_err();
    let good = case();
    let slip = signed(&good);

    let mut c = case();
    c.asked.value = 501;
    assert_eq!(refused(&c, &slip), Refusal::NotToMe);
    let mut c = case();
    c.offer.value = 501;
    c.asked.value = 501;
    assert_eq!(refused(&c, &slip), Refusal::NotToMe);
    for output in [0, 2, 255] {
        let mut c = case();
        c.offer.output = output;
        assert_eq!(refused(&c, &slip), Refusal::NotToMe);
    }
    let mut c = case();
    c.asked.tag = NoteTag([1; 32]);
    assert_eq!(refused(&c, &slip), Refusal::NotToMe);
    let mut c = case();
    c.asked.rules = [2; 32];
    assert_eq!(refused(&c, &slip), Refusal::Rules);
    let mut c = case();
    c.asked.network = [2; 32];
    assert_eq!(refused(&c, &slip), Refusal::Rules);
    // Another payment than the slip names.
    let mut c = case();
    c.payment.fee = 11;
    assert_eq!(refused(&c, &slip), Refusal::Mismatch);
    // The right payment, but the slip spends other notes.
    let mut c = case();
    c.draft.spent.reverse();
    c.notes.reverse();
    assert_eq!(refused(&good, &signed(&c)), Refusal::Mismatch);
    // A damaged signature, and a slip that has run out.
    let mut bad = slip.clone();
    bad.sigs.swap(0, 1);
    assert_eq!(refused(&good, &bad), Refusal::Slip);
    let late = Intake::open(
        &good.asked,
        good.payment.clone(),
        &good.offer,
        &slip,
        101,
        &FRESH,
    );
    assert_eq!(late.unwrap_err(), Refusal::Slip);
    // A tag that has carried money.
    let again = Intake::open(
        &good.asked,
        good.payment.clone(),
        &good.offer,
        &slip,
        50,
        &World { used: true },
    );
    assert_eq!(again.unwrap_err(), Refusal::TagUsed);
}

#[test]
fn a_packer_answers_for_his_slips() {
    let s = |i| SlipId([i; 32]);
    // Room for ten without proof; packer 1 has 3 of 10 bonds, 2 has 1.
    let mut p = Proofs::new(10, 2);
    for i in 0..3 {
        assert_eq!(p.pack(1, (3, 10), s(i), 5), Packed::Yes);
    }
    assert_eq!(p.pack(1, (3, 10), s(9), 5), Packed::OverShare);
    assert_eq!(p.pack(1, (3, 10), s(0), 5), Packed::Already);
    assert_eq!(p.pack(2, (1, 10), s(9), 6), Packed::Yes);
    assert_eq!(p.pack(3, (0, 10), s(8), 6), Packed::OverShare);
    assert_eq!(p.pack(3, (1, 0), s(8), 6), Packed::OverShare);
    assert_eq!(p.overdue(7).count(), 0);
    let late: Vec<_> = p.overdue(8).collect();
    assert_eq!(late, [(s(0), 1), (s(1), 1), (s(2), 1)]);
    // Packer silent: a stranger brings the proof, late but welcome.
    assert!(p.proven(&s(1)));
    assert!(!p.proven(&s(1)));
    assert!(p.struck(&s(2)));
    assert_eq!(p.overdue(8).count(), 1);
    assert_eq!(p.pack(1, (3, 10), s(7), 8), Packed::Yes);
    assert_eq!(p.pack(1, (3, 10), s(6), 8), Packed::Yes);
    assert_eq!(p.pack(1, (3, 10), s(5), 8), Packed::OverShare);
}

#[test]
fn a_restored_wallet_waits_or_finishes() {
    let c = case();
    let keys = [&c.notes[0], &c.notes[1]];
    let mut pen = Pen::new(Disk::default());
    pen.restored_at(10);
    pen.restored_at(5);
    assert!(pen.sign(c.draft, keys, 9 + MAX_LIFE_EPOCHS).is_err());
    // What the members say is held may be finished at once.
    for s in c.draft.spent {
        pen.learn(s, c.draft.id()).unwrap();
        pen.learn(s, c.draft.id()).unwrap();
        assert!(pen.learn(s, SlipId([0; 32])).is_err());
    }
    pen.sign(c.draft, keys, 0).unwrap();
    let mut pen = Pen::new(Disk::default());
    pen.restored_at(10);
    pen.sign(c.draft, keys, 10 + MAX_LIFE_EPOCHS).unwrap();
}
