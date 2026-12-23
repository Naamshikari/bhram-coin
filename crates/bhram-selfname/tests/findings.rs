//! One test per finding of docs/reviews/DESIGN-CHECK-1.md, section 2.
//! Each fails when its fix is taken out (docs/SELFNAME.md, section 7).
mod common;
use bhram_core::encoding::Encode;
use bhram_core::OwnerCommit;
use bhram_selfname::circuit::Shape;
use bhram_selfname::hash;
use bhram_selfname::note::{challenge, Opening, Tap, PAIRS};
use bhram_selfname::rules;
use bhram_selfname::state;
use bhram_selfname::wallet::*;
use bhram_selfname::Error;
use common::*;

/// S1: a claim seen on its way is worth nothing to anybody else.
#[test]
fn s1_only_the_payee_can_claim_and_only_it_is_paid() {
    let mut w = World::new(1);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, 25 * COIN, 0);
    let (payee, mallory) = (who(1), who(66));
    let req = w.request(payee);
    let tap = payer.pay(&note.id(), &req).unwrap();
    // Mallory relays P's claim as her own, then with herself in it.
    assert!(w.claim(mallory, &note.id(), &req, &tap).is_err());
    let mut hers = req.clone();
    hers.payee = mallory;
    assert!(w.claim(mallory, &note.id(), &hers, &tap).is_err());
    w.claim(payee, &note.id(), &req, &tap).unwrap();
    w.pass(7 * HOUR);
    assert_eq!(w.paid(payee), 25 * COIN);
    assert_eq!(w.paid(mallory), 0);
}

/// S1 again, with a request ground to the same challenge: only the note's
/// own key makes it a payment. Modelled by a tap whose opening is right.
#[test]
fn s1_a_ground_request_is_not_signed_by_the_payer() {
    let mut w = World::new(2);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, COIN, 0);
    let req = w.request(who(1));
    let good = payer.pay(&note.id(), &req).unwrap();
    let theirs = w.request(who(66));
    // As if 2^77 tries had found an opening that fits `theirs`.
    let opening = forge(
        &payer.s,
        &good.opening,
        challenge(&note, &req),
        challenge(&note, &theirs),
    );
    let tap = Tap { opening, ..good };
    assert_eq!(
        w.claim(who(66), &note.id(), &theirs, &tap),
        Err(Error::BadTapKey)
    );
}

/// Turn an opening for `from` into one for `to`, as anybody can once `s`
/// is public.
fn forge(s: &[u8; 32], o: &Opening, from: u128, to: u128) -> Opening {
    let mut out = o.clone();
    for i in 0..PAIRS {
        let (a, b) = ((from >> i) & 1, (to >> i) & 1);
        if a == b {
            continue;
        }
        let x = o.revealed[i];
        out.hidden[i] = hash::leaf(&x, i as u32, a as u32);
        out.revealed[i] = if a == 0 {
            hash::add(&x, s)
        } else {
            hash::sub(&x, s)
        };
    }
    out
}

/// S2: a refund is built by the pool from an owner and the note's own
/// value. The record has no place for a finished commitment, whose value
/// nobody could see, and no owner serves two notes.
#[test]
fn s2_a_refund_is_worth_the_note_and_nothing_else() {
    let mut w = World::new(3);
    let mut payer = w.bonded();
    let before = w.host.taken;
    let note = w.arm(&mut payer, COIN, 0);
    assert_eq!(w.host.taken - before, u128::from(COIN));
    w.pass(79 * HOUR);
    assert_eq!(
        w.host.to_pool,
        vec![(note.refund_owner, COIN, note.refund_blinding())]
    );
    let mut fresh = w.rng.fresh();
    let slot = |w: &mut World, p: &mut Wallet, f, s| {
        let record = p.prepare(COIN, (rules::epoch_of(w.now), s), f).unwrap();
        let a = bhram_selfname::wallet::Arming {
            record,
            bond_root: w.root(),
            proof: bhram_selfname::proof::Proof(vec![]),
        };
        w.arm_raw(&a)
    };
    let owner = fresh.refund_owner;
    slot(&mut w, &mut payer, fresh, 0).unwrap();
    fresh = w.rng.fresh();
    fresh.refund_owner = owner;
    assert!(slot(&mut w, &mut payer, fresh, 1).is_err());
}

/// S3: with `s` public, an outsider opens the note for as many requests
/// as he likes, and gets nothing; the victim is paid in full.
#[test]
fn s3_forged_claims_do_not_dilute_the_victim() {
    let mut w = World::new(4);
    let mut thief = w.bonded();
    let note = w.arm(&mut thief, 100 * COIN, 0);
    let mut twin = copy_of(&thief);
    let (r1, r2) = (w.request(who(1)), w.request(who(2)));
    let (t1, t2) = (
        thief.pay(&note.id(), &r1).unwrap(),
        twin.pay(&note.id(), &r2).unwrap(),
    );
    w.claim(who(1), &note.id(), &r1, &t1).unwrap();
    w.claim(who(2), &note.id(), &r2, &t2).unwrap();
    let (bond, s) = (w.cuts()[0].bond.0, w.cuts()[0].s.0);
    assert_eq!(s, thief.s);
    for i in 0..200u32 {
        let req = w.request(who(100 + (i % 100) as u8));
        let opening = forge(
            &s,
            &t1.opening,
            challenge(&note, &r1),
            challenge(&note, &req),
        );
        assert_eq!(
            opening.root(challenge(&note, &req)),
            Some(note.r),
            "the forgery is real"
        );
        let tap = Tap {
            opening,
            ..t1.clone()
        };
        let signer = req.payee;
        assert!(w.claim(signer, &note.id(), &req, &tap).is_err());
    }
    w.pass(96 * HOUR);
    assert_eq!(w.paid(who(1)), 100 * COIN);
    assert_eq!(w.paid(who(2)), 100 * COIN);
    assert!((100..200u8).all(|i| w.paid(who(i)) == 0));
    assert!(w.bond(&bond).flag.unwrap().closed);
}

/// S3: the thief himself can still make claims, with the tap key. The one
/// that proved the copy comes first; his later ones share the rest, and
/// he never gets the penalty back.
#[test]
fn s3_the_claim_that_proved_the_copy_is_paid_first() {
    let mut w = World::new(5);
    let mut thief = w.bonded();
    let note = w.arm(&mut thief, 100 * COIN, 0);
    let pay = |w: &mut World, t: &Wallet, to: u8| {
        let req = w.request(who(to));
        let tap = copy_of(t).pay(&note.id(), &req).unwrap();
        w.claim(who(to), &note.id(), &req, &tap)
    };
    pay(&mut w, &thief, 1).unwrap();
    pay(&mut w, &thief, 2).unwrap();
    for i in 10..210 {
        pay(&mut w, &thief, i).unwrap();
    }
    w.pass(108 * HOUR);
    assert_eq!(w.paid(who(2)), 100 * COIN);
    let his: u64 = (10..210).map(|i| w.paid(who(i))).sum();
    let p = rules::Params::V1;
    let open = rules::bond_amount(&p) - rules::penalty(&p);
    assert!(his <= open - 100 * COIN);
    assert!(his < rules::bond_amount(&p));
    thief.journal = Default::default();
}

/// S4: the arming proof has the pool prover's size: 8,192 rows at rate
/// 1/16, which is about 600 MB (measured by `arm_probe`).
#[test]
fn s4_arming_fits_the_memory_of_a_pool_payment() {
    let s = Shape::V1;
    assert_eq!(s.pairs, PAIRS);
    assert_eq!(s.depth, rules::BOND_DEPTH);
    let main_table =
        (2 * s.rows() * (1 << s.log_blowup) * bhram_selfname::circuit::col::WIDTH * 4) as u64;
    assert!(main_table <= 400 << 20, "{} MB", main_table >> 20);
}

/// S5: other people's comings and goings do not spoil a proof being made,
/// and a bond that leaves stays locked while a root with it can arm.
#[test]
fn s5_roots_expire_by_time_and_unbonding_waits_for_them() {
    let mut w = World::new(6);
    let mut honest = w.bonded();
    let mut leaver = w.bonded();
    let thief = {
        let mut t = w.bonded();
        let n = w.arm(&mut t, COIN, 0);
        (t, n)
    };
    let root = w.root();
    // Someone unbonds, someone is cut, while `honest` makes its proof.
    let left = hash::bond_id(&leaver.s);
    let owner = w.bond(&left).owner;
    w.host.signer = Some(owner);
    let t0 = w.now;
    w.unbond(&left).unwrap();
    w.tick();
    for to in [1, 2] {
        let req = w.request(who(to));
        let tap = copy_of(&thief.0).pay(&thief.1.id(), &req).unwrap();
        w.claim(who(to), &thief.1.id(), &req, &tap).unwrap();
    }
    // The cut one is refused in the same block, though still in the tree.
    let mut again = copy_of(&thief.0);
    assert_eq!(
        w.arm_under(&mut again, COIN, 1, root).unwrap_err(),
        Error::Flagged
    );
    w.tick();
    assert_ne!(root, w.root());
    w.pass(rules::ROOT_LIFE_MS / 2);
    w.arm_under(&mut honest, COIN, 0, root).unwrap();
    // The leaver can still arm too, up to the last moment of that root,
    // so his bond must outlast that note.
    w.now = t0 + rules::ROOT_LIFE_MS;
    w.tick();
    let slot = 1;
    let note = w.arm_under(&mut leaver, COIN, slot, root).unwrap();
    // The cut one cannot, though the root still contains him.
    let mut t = thief.0;
    assert_eq!(
        w.arm_under(&mut t, COIN, 1, root).unwrap_err(),
        Error::Flagged
    );
    w.now += 1;
    w.tick();
    assert!(w.arm_under(&mut honest, COIN, 1, root).is_err(), "expired");
    // Last moment of the note's claim time: the bond is still here to cut.
    w.now = rules::deadline(&rules::Params::V1, t0 + rules::ROOT_LIFE_MS);
    w.host.signer = Some(owner);
    assert!(w.withdraw(&left, w.now).is_err());
    for to in [3, 4] {
        let req = w.request(who(to));
        let tap = copy_of(&leaver).pay(&note.id(), &req).unwrap();
        w.claim(who(to), &note.id(), &req, &tap).unwrap();
    }
    assert!(w.bond(&left).flag.is_some());
}

/// S5: the money waits for the roots to expire and then for the last note
/// armed under them. With today's numbers the settlement time alone would
/// cover it; this holds the rule if they change.
#[test]
fn s5_a_leaving_bond_waits_for_roots_and_notes() {
    let mut w = World::new(14);
    let a = w.bonded();
    let id = hash::bond_id(&a.s);
    let owner = w.bond(&id).owner;
    w.host.signer = Some(owner);
    let t0 = w.now;
    w.unbond(&id).unwrap();
    // Not before the bond is out of the tree, however long that takes.
    assert!(w.withdraw(&id, u64::MAX).is_err());
    w.tick();
    let last = t0 + rules::ROOT_LIFE_MS + rules::drain_ms(&rules::Params::V1);
    assert!(w.withdraw(&id, last).is_err());
    w.withdraw(&id, last + 1).unwrap();
}

/// S6: an older copy of the disk (snapshot, system restore, folder sync)
/// never opens a note again, so it cannot frame its owner.
#[test]
fn s6_a_rolled_back_disk_opens_nothing() {
    let mut w = World::new(8);
    let mut payer = w.bonded();
    let (a, b) = (w.arm(&mut payer, COIN, 0), w.arm(&mut payer, COIN, 1));
    let snapshot = (payer.journal.clone(), payer.vault.clone());
    let r1 = w.request(who(1));
    let t1 = payer.pay(&a.id(), &r1).unwrap();
    w.claim(who(1), &a.id(), &r1, &t1).unwrap();
    // Same machine, same hardware, yesterday's disk.
    (payer.journal, payer.vault) = snapshot;
    let r2 = w.request(who(2));
    assert_eq!(payer.pay(&a.id(), &r2), Err(Error::RolledBack));
    assert_eq!(payer.pay(&b.id(), &r2), Err(Error::RolledBack));
    // It gives the old notes up and works again with new ones.
    payer.abandon_armed().unwrap();
    w.pass(6 * HOUR);
    let c = w.arm(&mut payer, COIN, 0);
    let r3 = w.request(who(3));
    payer.pay(&c.id(), &r3).unwrap();
    assert!(w.cuts().is_empty());
}

/// S5: no flood of bonds pushes out the root somebody's proof is being
/// made for. Two bonds enter in every block for an hour of one-second
/// blocks; the root from before is good to the last moment, and the
/// number kept is bounded by time alone.
#[test]
fn s5_a_flood_of_bonds_pushes_no_root_out() {
    const HOUR_OF_BLOCKS: u64 = rules::ROOT_LIFE_MS / 1000;
    let mut w = World::new(15);
    let mut honest = w.bonded();
    let start = w.now;
    for i in 0..=HOUR_OF_BLOCKS {
        for _ in 0..2 {
            let owner = OwnerCommit(w.rng.digest());
            let id = hash::bond_id(&w.rng.digest());
            w.now = start + i * 1000;
            w.deposit(id, owner).unwrap();
        }
    }
    let root = w.root();
    let first = start + rules::Params::V1.wallet_age_ms;
    let mut kept = 0;
    for i in 0..=HOUR_OF_BLOCKS {
        w.now = first + i * 1000;
        let before = w.root();
        w.state.tick(&mut w.host, w.now).unwrap();
        assert_ne!(before, w.root());
        kept = kept.max(state::roots_kept(&w.host).unwrap());
    }
    assert!(kept <= HOUR_OF_BLOCKS + 2, "{kept}");
    w.arm_under(&mut honest, COIN, 0, root).unwrap();
}

/// S6 with one-use hardware keys in place of the running hash: every crash
/// point, before and after each write, with the disk set back or not, and
/// then two more payees who ask. At most one request is ever opened, and
/// without a crash or an old disk the payment always works.
#[test]
fn s6_a_one_use_key_opens_for_one_request() {
    /// Breaks at the n-th write, before or after it lands.
    #[derive(Clone, Default)]
    struct Fuse(std::rc::Rc<std::cell::Cell<Option<(u32, bool)>>>);
    impl Fuse {
        fn write(
            &self,
            act: impl FnOnce() -> bhram_selfname::Result<()>,
        ) -> bhram_selfname::Result<()> {
            match self.0.get() {
                Some((0, lands)) => {
                    self.0.set(None);
                    if lands {
                        act()?;
                    }
                    Err(Error::Storage)
                }
                Some((n, l)) => {
                    self.0.set(Some((n - 1, l)));
                    act()
                }
                None => act(),
            }
        }
    }
    #[derive(Clone)]
    struct Disk(MemStore, Fuse);
    impl Durable for Disk {
        fn put(&mut self, k: &[u8], v: &[u8]) -> bhram_selfname::Result<()> {
            let Self(store, fuse) = self;
            fuse.write(|| store.put(k, v))
        }
        fn get(&self, k: &[u8]) -> Option<Vec<u8>> {
            self.0.get(k)
        }
    }
    struct Hw(Keystore, Fuse);
    impl OneUseKeys for Hw {
        fn make(&mut self, n: &[u8; 32]) -> bhram_selfname::Result<()> {
            self.0.make(n)
        }
        fn use_up(&mut self, n: &[u8; 32]) -> bhram_selfname::Result<()> {
            let Self(keys, fuse) = self;
            fuse.write(|| keys.use_up(n))
        }
    }
    let mut w = World::new(16);
    let bonded = w.bonded();
    let mut opened_after_crash = 0;
    for crash in [
        None,
        Some((0, false)),
        Some((0, true)),
        Some((1, false)),
        Some((1, true)),
    ] {
        for old_disk in [false, true] {
            let fuse = Fuse::default();
            let mut p = Payer {
                s: bonded.s,
                journal: Disk(MemStore::default(), fuse.clone()),
                guard: OneUse(Hw(Keystore::default(), fuse.clone())),
                vault: Vault::default(),
            };
            let fresh = w.rng.fresh();
            let note = p
                .prepare(COIN, (rules::epoch_of(w.now), 0), fresh)
                .unwrap()
                .id();
            let snapshot = (p.journal.0.clone(), clone_vault(&p.vault));
            let reqs = [w.request(who(1)), w.request(who(2)), w.request(who(3))];
            let mut opened = std::collections::BTreeSet::new();
            fuse.0.set(crash);
            let first = p.pay(&note, &reqs[0]);
            assert_eq!(first.is_ok(), crash.is_none());
            if first.is_ok() {
                opened.insert(0);
            }
            if old_disk {
                (p.journal.0, p.vault) = snapshot;
            }
            for (i, r) in reqs.iter().enumerate().chain(reqs.iter().enumerate()) {
                if p.pay(&note, r).is_ok() {
                    opened.insert(i);
                    opened_after_crash += u32::from(crash.is_some());
                }
            }
            assert!(opened.len() <= 1, "{crash:?} {old_disk}: {opened:?}");
            // A note on an honest disk with no crash stays payable.
            assert!(crash.is_some() || opened.contains(&0));
            assert!(p.forget(&note).is_ok());
        }
    }
    assert!(opened_after_crash > 0);
    // Forgotten before it was ever used: gone for good.
    let mut p = Payer {
        s: bonded.s,
        journal: MemStore::default(),
        guard: OneUse(Keystore::default()),
        vault: Vault::default(),
    };
    let note = w.arm(&mut p, COIN, 0);
    let old = clone_vault(&p.vault);
    p.forget(&note.id()).unwrap();
    p.vault = old;
    assert_eq!(p.pay(&note.id(), &w.request(who(1))), Err(Error::Spent));
}

/// S6: two copies of the app on one machine share its hardware, not their
/// disks. Only one of them goes on.
#[test]
fn s6_two_copies_of_the_app_cannot_both_pay() {
    let mut w = World::new(17);
    let mut a = w.bonded();
    let note = w.arm(&mut a, COIN, 0);
    let mut b = Payer {
        s: a.s,
        journal: a.journal.clone(),
        guard: a.guard.clone(),
        vault: clone_vault(&a.vault),
    };
    // `b` read the hardware before `a` paid, and writes after.
    a.pay(&note.id(), &w.request(who(1))).unwrap();
    struct Late(std::cell::Cell<Option<[u8; 32]>>, Chip);
    impl Guard for Late {
        fn head(&self) -> [u8; 32] {
            self.0.take().unwrap_or(self.1.head())
        }
        fn advance(&mut self, from: &[u8; 32], to: [u8; 32]) -> bhram_selfname::Result<()> {
            self.1.advance(from, to)
        }
    }
    let mut late = Payer {
        s: b.s,
        journal: std::mem::take(&mut b.journal),
        guard: Late(Some(b.guard.head()).into(), a.guard.clone()),
        vault: clone_vault(&b.vault),
    };
    let req = w.request(who(2));
    assert!(late.pay(&note.id(), &req).is_err());
    assert_eq!(late.pay(&note.id(), &req), Err(Error::RolledBack));
}

/// S6: the three kinds of lock on random histories. Up to four disks of one
/// owner, copied from each other at any moment, share one piece of
/// hardware; every write and every use of the hardware can break before or
/// after it lands; old copies give up their notes at random and go on.
/// No note is ever opened for two requests.
#[test]
fn s6_no_lock_opens_twice_on_random_histories() {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::rc::Rc;
    type R = bhram_selfname::Result<()>;
    #[derive(Clone, Default)]
    struct Fuse(Rc<Cell<Option<(u32, bool)>>>);
    impl Fuse {
        fn write<T>(
            &self,
            act: impl FnOnce() -> bhram_selfname::Result<T>,
        ) -> bhram_selfname::Result<T> {
            match self.0.get() {
                Some((0, lands)) => {
                    self.0.set(None);
                    if lands {
                        let _ = act();
                    }
                    Err(Error::Storage)
                }
                left => {
                    self.0.set(left.map(|(n, l)| (n - 1, l)));
                    act()
                }
            }
        }
    }
    #[derive(Clone)]
    struct Disk(MemStore, Fuse);
    impl Durable for Disk {
        fn put(&mut self, k: &[u8], v: &[u8]) -> R {
            let Self(store, fuse) = self;
            fuse.write(|| store.put(k, v))
        }
        fn get(&self, k: &[u8]) -> Option<Vec<u8>> {
            self.0.get(k)
        }
    }
    /// One piece of hardware, whatever it is.
    #[derive(Clone, Default)]
    struct Hw<T>(Rc<RefCell<T>>, Fuse);
    impl Guard for Hw<Chip> {
        fn head(&self) -> [u8; 32] {
            self.0.borrow().head()
        }
        fn advance(&mut self, from: &[u8; 32], to: [u8; 32]) -> R {
            self.1.write(|| self.0.borrow_mut().advance(from, to))
        }
    }
    impl OneUseKeys for Hw<Keystore> {
        fn make(&mut self, n: &[u8; 32]) -> R {
            self.0.borrow_mut().make(n)
        }
        fn use_up(&mut self, n: &[u8; 32]) -> R {
            self.1.write(|| self.0.borrow_mut().use_up(n))
        }
    }
    impl CountingKey for Hw<u64> {
        fn count(&mut self) -> bhram_selfname::Result<u64> {
            self.1.write(|| {
                *self.0.borrow_mut() += 1;
                Ok(*self.0.borrow())
            })
        }
    }
    /// Payments made, refusals of an old disk, tries cut off by a crash,
    /// payments of notes made after a fresh start.
    fn run<L: Lock<Disk> + Clone>(new: impl Fn(Fuse) -> L, seed: u64) -> [u32; 4] {
        let mut w = World::new(seed);
        let mut seen = [0; 4];
        for _ in 0..250 {
            let fuse = Fuse::default();
            let lock = new(fuse.clone());
            let s = w.rng.digest();
            let mut p = Payer {
                s,
                journal: Disk(MemStore::default(), fuse.clone()),
                guard: lock,
                vault: Vault::default(),
            };
            let mut notes = Vec::new();
            for slot in 0..2 {
                let fresh = w.rng.fresh();
                notes.push(
                    p.prepare(COIN, (rules::epoch_of(w.now), slot), fresh)
                        .unwrap()
                        .id(),
                );
            }
            let copy = |p: &Payer<Disk, L>| Payer {
                s,
                journal: p.journal.clone(),
                guard: p.guard.clone(),
                vault: clone_vault(&p.vault),
            };
            let mut disks = vec![p];
            let mut opened: BTreeMap<[u8; 32], Vec<u8>> = BTreeMap::new();
            let reqs = [w.request(who(1)), w.request(who(2)), w.request(who(3))];
            for _ in 0..30 {
                let r = w.rng.digest();
                let i = r[0] as usize % disks.len();
                if r[1] < 40 {
                    let c = copy(&disks[i]);
                    if disks.len() < 4 {
                        disks.push(c);
                    } else {
                        disks[r[2] as usize % 4] = c;
                    }
                    continue;
                }
                fuse.0
                    .set((r[1] < 100).then_some((u32::from(r[2] % 4), r[3].is_multiple_of(2))));
                let (note, req) = (notes[r[4] as usize % notes.len()], &reqs[r[5] as usize % 3]);
                match disks[i].pay(&note, req) {
                    Ok(_) => {
                        seen[0] += 1;
                        seen[3] += u32::from(!notes[..2].contains(&note));
                        let first = opened.entry(note).or_insert_with(|| req.to_bytes());
                        assert_eq!(*first, req.to_bytes(), "opened for two");
                    }
                    Err(Error::RolledBack | Error::Spent) => {
                        seen[1] += 1;
                        if r[6] < 60 {
                            if disks[i].abandon_armed().is_err() {
                                continue;
                            }
                            fuse.0.set(None);
                            let fresh = w.rng.fresh();
                            let new = disks[i].prepare(COIN, (rules::epoch_of(w.now), 0), fresh);
                            notes.push(new.unwrap().id());
                            // What an even older copy still has.
                            if r[7] < 128 {
                                let old = clone_vault(&disks[0].vault);
                                disks[i].vault.0.extend(old.0);
                            }
                        }
                    }
                    Err(Error::Storage) => seen[2] += 1,
                    Err(_) => {}
                }
                fuse.0.set(None);
            }
        }
        seen
    }
    for (name, seen) in [
        ("running hash", run(|f| Hw::<Chip>(Rc::default(), f), 21)),
        (
            "one-use keys",
            run(|f| OneUse(Hw::<Keystore>(Rc::default(), f)), 22),
        ),
        (
            "counting key",
            run(|f| Counted(Hw::<u64>(Rc::default(), f)), 23),
        ),
    ] {
        println!(
            "{name}: paid {} ({} after a fresh start), refused as old {}, cut off {}",
            seen[0], seen[3], seen[1], seen[2]
        );
        assert!(seen.iter().all(|n| *n > 50), "{name}: {seen:?}");
    }
}

/// S7: cut bonds do not fill the tree for good.
#[test]
fn s7_a_cut_bond_gives_its_place_back() {
    let mut w = World::small(18, 1);
    let (thief, _other) = (w.bonded(), w.bonded());
    let owner = who(3);
    assert!(w.deposit([3; 32], owner).is_err(), "full");
    let mut t = thief;
    let note = w.arm(&mut t, COIN, 0);
    for to in [1, 2] {
        let req = w.request(who(to));
        let tap = copy_of(&t).pay(&note.id(), &req).unwrap();
        w.claim(who(to), &note.id(), &req, &tap).unwrap();
    }
    w.tick();
    let new = w.bonded();
    assert!(w.place(&hash::bond_id(&new.s)).is_some());
    // The secret of the cut one is public; its id never works again.
    assert!(w.deposit(hash::bond_id(&t.s), owner).is_err());
}

/// S3, what is left and must be said: the signature stops outsiders, not
/// the thief, who has the tap key. A gang arms the four notes one bond
/// allows, pays each to `k` real shops, and claims under its own names
/// too. It loses with two shops a note and gains with three.
#[test]
fn s3_what_a_gang_still_wins() {
    let gang = |k: u8| -> i128 {
        let mut w = World::new(19);
        // The last seconds of one epoch and the first of the next.
        w.now = w.now.next_multiple_of(rules::EPOCH_MS);
        let thief = w.wallet();
        let owner = OwnerCommit(w.rng.digest());
        w.deposit(hash::bond_id(&thief.s), owner).unwrap();
        w.now += 7 * 24 * HOUR + rules::EPOCH_MS - 1000;
        w.tick();
        let mut thief = thief;
        let mut notes = vec![
            w.arm(&mut thief, 100 * COIN, 0),
            w.arm(&mut thief, 100 * COIN, 1),
        ];
        w.now += 1000;
        w.tick();
        notes.extend([
            w.arm(&mut thief, 100 * COIN, 0),
            w.arm(&mut thief, 100 * COIN, 1),
        ]);
        let claim = |w: &mut World, note: &bhram_selfname::note::NoteRecord, to: u8| {
            let req = w.request(who(to));
            let tap = copy_of(&thief).pay(&note.id(), &req).unwrap();
            w.claim(who(to), &note.id(), &req, &tap).unwrap();
        };
        // The gang is quicker than its victims everywhere.
        for n in &notes {
            for i in 0..60 {
                claim(&mut w, n, 100 + i);
            }
        }
        for (i, n) in notes.iter().enumerate() {
            for v in 0..k {
                claim(&mut w, n, 1 + 4 * v + i as u8);
            }
        }
        w.pass(108 * HOUR);
        let back: i128 = (100..160).map(|i| i128::from(w.paid(who(i)))).sum();
        let shops: i128 = (1..100).map(|i| i128::from(w.paid(who(i)))).sum();
        let goods = i128::from(100 * COIN) * 4 * i128::from(k);
        let spent = i128::from(rules::bond_amount(&rules::Params::V1)) + i128::from(400 * COIN);
        println!(
            "{k} shops a note: gang {} BHRAM, shops missing {}",
            (goods + back - spent) / i128::from(COIN),
            (goods - shops) / i128::from(COIN)
        );
        goods + back - spent
    };
    assert!(gang(2) < 0);
    assert!(gang(3) > 0);
}

/// S7: due work is bounded per block, and a removed bond's place is used
/// again.
#[test]
fn s7_bounded_work_and_reused_places() {
    let mut w = World::new(9);
    let mut ids = vec![];
    for i in 0..100u8 {
        let owner = who(i);
        w.host.signer = Some(owner);
        let id = hash::bond_id(&w.rng.digest());
        w.deposit(id, owner).unwrap();
        ids.push((id, owner));
    }
    w.now += 7 * 24 * HOUR;
    let placed = |w: &World| {
        ids.iter()
            .filter(|(i, _)| w.place(i).is_some())
            .count()
    };
    for blocks in 1..=2 {
        w.now += 1000;
        w.tick();
        assert_eq!(placed(&w), (rules::MAX_STEPS as usize * blocks).min(100));
    }
    let (gone, owner) = ids[7];
    let place = w.place(&gone).unwrap();
    w.host.signer = Some(owner);
    w.unbond(&gone).unwrap();
    w.tick();
    let new = w.bonded();
    assert_eq!(w.place(&hash::bond_id(&new.s)).unwrap(), place);
}

/// Found while fixing S5: a bond taken out and put back under the same id
/// must wait its seven days again.
#[test]
fn a_returning_bond_waits_seven_days_again() {
    let mut w = World::new(10);
    let owner = who(1);
    let id = hash::bond_id(&[7; 32]);
    w.host.signer = Some(owner);
    w.deposit(id, owner).unwrap();
    let first = w.now;
    w.unbond(&id).unwrap();
    w.pass(88 * HOUR);
    w.withdraw(&id, w.now).unwrap();
    w.deposit(id, owner).unwrap();
    w.pass(first + 7 * 24 * HOUR + HOUR - w.now);
    assert!(w.place(&id).is_none());
    w.pass(90 * HOUR);
    assert!(w.place(&id).is_some());
}

/// Sizes that travel at the tap.
#[test]
fn sizes() {
    let mut w = World::new(11);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, COIN, 0);
    let req = w.request(who(1));
    let tap = payer.pay(&note.id(), &req).unwrap();
    let (n, r, o, t) = (
        note.to_bytes().len(),
        req.to_bytes().len(),
        tap.opening.to_bytes().len(),
        tap.to_bytes().len(),
    );
    println!("note record {n}, request {r}, opening {o}, whole tap {t} bytes");
    assert_eq!(o, 64 * PAIRS);
    // Wallet keys are ML-DSA-87 now, 2 KB more than when this was 8 KB.
    assert!(t < 13 * 1024);
}

/// Found by the S5 test: the root a block starts with is used by its own
/// transactions, so a removal in that block must not erase it.
#[test]
fn a_root_survives_a_removal_in_its_own_block() {
    let mut w = World::new(12);
    let mut a = w.bonded();
    let b = w.bonded();
    let root = w.root();
    let gone = hash::bond_id(&b.s);
    w.host.signer = Some(w.bond(&gone).owner);
    w.unbond(&gone).unwrap();
    w.tick();
    w.arm_under(&mut a, COIN, 0, root).unwrap();
}

/// S8, found while finishing S4: with few pairs a cheat who paid a shop
/// looks for a friend's request with the same challenge. One opening then
/// serves both, the friend claims first, the shop is refused and nobody
/// is named. This counts what the search costs. It fails for 35 pairs.
#[test]
fn s8_no_second_request_with_the_same_challenge() {
    let mut w = World::new(13);
    let mut payer = w.bonded();
    let note = w.arm(&mut payer, COIN, 0);
    let shop = w.request(who(1));
    let c = challenge(&note, &shop);
    // The search itself, on the low 16 bits only: it works.
    let mut friend = w.request(who(66));
    let mut tries = 0u32;
    while (challenge(&note, &friend) ^ c) & 0xffff != 0 {
        tries += 1;
        assert!(tries < 2_000_000);
        friend.nonce[..4].copy_from_slice(&tries.to_le_bytes());
    }
    println!("16 bits after {tries} tries");
    // The whole challenge, by a hundred graphics cards that make 10^10
    // SHA3 a second each, for all the time a note can be claimed. What
    // they could win is one note of 100.
    let seconds = rules::deadline(&rules::Params::V1, 0) / 1000;
    let tries = 100u128 * 10_000_000_000 * u128::from(seconds);
    assert!(tries * 1000 < 1 << PAIRS, "chance over 1 in 1000");
}

/// A wallet without other money pays the claim's fee out of the note. A
/// thief who does that a thousand times over cannot eat what is kept for
/// the shop that proved him.
#[test]
fn fees_out_of_claims_never_reach_the_first_victim() {
    let mut w = World::new(20);
    let mut thief = w.bonded();
    let note = w.arm(&mut thief, 100 * COIN, 0);
    let pay = |w: &mut World, to: u8, fee: u64| {
        let req = w.request(who(to));
        let tap = copy_of(&thief).pay(&note.id(), &req).unwrap();
        w.claim_with_fee(who(to), &note.id(), &req, &tap, fee)
    };
    let most = rules::MAX_CLAIM_FEE;
    assert!(pay(&mut w, 1, most + 1).is_err());
    pay(&mut w, 1, most).unwrap();
    pay(&mut w, 2, 1000).unwrap();
    for _ in 2..rules::MAX_CLAIMS {
        pay(&mut w, 66, most).unwrap();
    }
    assert!(pay(&mut w, 66, most).is_err(), "one note takes only so many");
    w.pass(108 * HOUR);
    assert_eq!(w.paid(who(1)), 100 * COIN - most);
    assert_eq!(w.paid(who(2)), 100 * COIN - 1000);
    // Every record of the note is gone again, a few in each step.
    let note = note.id();
    assert!(state::note(&w.host, &note).unwrap().is_none());
    let left = w.host.records.len();
    w.pass(rules::EPOCH_MS);
    assert!(w.host.records.len() <= left);
    // Tree, bond, cut, counters: nothing that grows with the claims.
    assert!(left < 60, "{left} records left");
}

/// Under the emergency lock a bond goes home without its owner's
/// signature, but not while a note under it could still be claimed, and
/// not if it was cut.
#[test]
fn a_bond_leaves_under_the_lock_without_a_signature() {
    let mut w = World::new(21);
    let mut a = w.bonded();
    let id = hash::bond_id(&a.s);
    let owner = w.bond(&id).owner;
    w.arm(&mut a, COIN, 0);
    let mut thief = w.bonded();
    let note = w.arm(&mut thief, COIN, 0);
    for to in [1, 2] {
        let req = w.request(who(to));
        let tap = copy_of(&thief).pay(&note.id(), &req).unwrap();
        w.claim(who(to), &note.id(), &req, &tap).unwrap();
    }
    w.host.signer = None;
    assert!(w.withdraw(&id, u64::MAX).is_err(), "no lock, no signature");
    let lock = w.now;
    w.host.locked_since = Some(lock);
    let last = lock + rules::drain_ms(&rules::Params::V1);
    w.pass(last - lock);
    assert!(w.withdraw(&id, last).is_err());
    let root = w.root();
    let got = w.withdraw(&id, last + 1).unwrap();
    assert_eq!(got, (owner, rules::bond_amount(&rules::Params::V1)));
    assert_ne!(w.root(), root);
    assert!(w.withdraw(&id, last + 2).is_err(), "once");
    assert!(w.withdraw(&hash::bond_id(&thief.s), u64::MAX).is_err());
    w.tick();
}

/// The bond id is any 32 bytes its maker likes. It must not be able to
/// look like a record that holds money (compare bhram-offline).
#[test]
fn no_id_looks_like_money() {
    let mut w = World::new(22);
    let id = |first: u8| {
        let mut id = [0; 32];
        (id[0], id[31]) = (first, 1);
        id
    };
    for first in 0..8 {
        w.deposit(id(first), who(first)).unwrap();
        w.audit();
    }
    w.pass(8 * 24 * HOUR);
    assert!((0..8).all(|n| w.place(&id(n)).is_some()));
}

/// The three cases of a note under the emergency lock, where nobody's
/// signature counts. One receiver shown: he is paid, at the end of the
/// claim time. Two: neither, but the payer gets nothing back either and his
/// bond is gone. One before and one under the lock: the first is paid.
#[test]
fn under_the_lock_nothing_goes_back_to_who_paid_twice() {
    let run = |before: usize, under: usize| {
        let mut w = World::new(23);
        let mut payer = w.bonded();
        let id = hash::bond_id(&payer.s);
        let note = w.arm(&mut payer, 100 * COIN, 0);
        let taps: Vec<_> = (1..=before + under)
            .map(|to| {
                let req = w.request(who(to as u8));
                let tap = copy_of(&payer).pay(&note.id(), &req).unwrap();
                (req, tap)
            })
            .collect();
        for (req, tap) in &taps[..before] {
            w.claim(req.payee, &note.id(), req, tap).unwrap();
        }
        w.pass(HOUR);
        w.host.locked_since = Some(w.now);
        let nobody = who(99);
        for (i, (req, tap)) in taps[before..].iter().enumerate() {
            // Anybody brings it, but cannot turn it or take a fee from it.
            let mut mine = req.clone();
            mine.into = nobody.0;
            assert!(w.claim(nobody, &note.id(), &mine, tap).is_err());
            assert!(w.claim_with_fee(nobody, &note.id(), req, tap, 1).is_err());
            let r = w.claim(nobody, &note.id(), req, tap);
            assert_eq!(r.is_ok(), before + i < 2, "{before} {under} {i}: {r:?}");
        }
        w.pass(128 * HOUR);
        let paid = [1, 2].map(|n| w.paid(who(n)) / COIN);
        assert_eq!(w.paid(OwnerCommit(note.refund_owner)), 0, "nothing back");
        let bond_back = w.withdraw(&id, w.now).is_ok();
        (paid, bond_back, w.host.held() / u128::from(COIN))
    };
    let p = rules::Params::V1;
    let rest = u128::from((rules::bond_amount(&p) - rules::penalty(&p)) / COIN);
    assert_eq!(run(0, 1), ([100, 0], true, 0));
    assert_eq!(run(1, 0), ([100, 0], true, 0));
    // The value and what is left of the bond wait for the next release.
    assert_eq!(run(0, 2), ([0, 0], false, 100 + rest));
    assert_eq!(run(0, 3), ([0, 0], false, 100 + rest));
    assert_eq!(run(1, 1), ([100, 0], false, rest));
    assert_eq!(run(2, 0), ([100, 100], false, 0));
}

/// Who learns `s` under the lock opens the note for himself before the
/// victim is heard. He gains nothing by it.
#[test]
fn a_forger_under_the_lock_wins_nothing() {
    let mut w = World::new(24);
    let mut thief = w.bonded();
    let (a, b) = (
        w.arm(&mut thief, COIN, 0),
        w.arm(&mut thief, 100 * COIN, 1),
    );
    let pay = |w: &mut World, note: &bhram_selfname::note::NoteRecord, to: u8| {
        let req = w.request(who(to));
        let tap = copy_of(&thief).pay(&note.id(), &req).unwrap();
        (req, tap)
    };
    for to in [1, 2] {
        let (req, tap) = pay(&mut w, &a, to);
        w.claim(who(to), &a.id(), &req, &tap).unwrap();
    }
    let s = w.cuts()[0].s.0;
    let (req, tap) = pay(&mut w, &b, 3);
    w.host.locked_since = Some(w.now);
    // The victim's claim is on its way; the forger is quicker. With `s` he
    // makes the opening, and a broken scheme gives him the signature. What
    // he then has is what the thief's own device would have given him.
    let (hers, forged) = pay(&mut w, &b, 66);
    let by_hash = forge(&s, &tap.opening, challenge(&b, &req), challenge(&b, &hers));
    assert_eq!(by_hash, forged.opening);
    w.claim(who(66), &b.id(), &hers, &forged).unwrap();
    w.claim(who(3), &b.id(), &req, &tap).unwrap();
    let (more, again) = pay(&mut w, &b, 67);
    assert!(w.claim(who(67), &b.id(), &more, &again).is_err());
    w.pass(128 * HOUR);
    assert_eq!([3, 66, 67].map(|n| w.paid(who(n))), [0; 3]);
    // Before the lock both victims of the other note were heard.
    assert_eq!([1, 2].map(|n| w.paid(who(n))), [COIN; 2]);
    let bond = w.bond(&w.cuts()[0].bond.0).flag.unwrap();
    assert!(bond.closed && bond.doubt && bond.pool > 0);
}
