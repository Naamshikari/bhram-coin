//! Kill test: taps with a crash at every step, restores, rolled-back
//! disks, two devices of one owner, and payees that ask again with a new
//! nonce or replay claims. Every payer is honest, so a single cut bond is
//! a failure. `TAPS` sets the number (default 20,000; the report's run
//! used 1,000,000).
mod common;
use bhram_core::encoding::{Decode, Encode};
use bhram_core::OwnerCommit;
use bhram_selfname::hash::Digest;
use bhram_selfname::note::{NoteRecord, Request, Tap};
use bhram_selfname::rules::{self, Params};
use bhram_selfname::state::Event;
use bhram_selfname::wallet::*;
use bhram_selfname::{Error, Result};
use common::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// Where the next crash happens: after this many more writes, before or
/// after the write lands. Shared by every store of one device.
#[derive(Clone, Default)]
struct Fuse(Rc<Cell<Option<(u32, bool)>>>);
impl Fuse {
    fn blow(&self) -> Option<bool> {
        let (n, after) = self.0.get()?;
        if n == 0 {
            self.0.set(None);
            Some(after)
        } else {
            self.0.set(Some((n - 1, after)));
            None
        }
    }
}
#[derive(Clone, Default)]
struct Disk {
    data: MemStore,
    fuse: Fuse,
}
impl Durable for Disk {
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<()> {
        match self.fuse.blow() {
            None => self.data.put(key, value),
            Some(true) => {
                self.data.put(key, value)?;
                Err(Error::Storage)
            }
            Some(false) => Err(Error::Storage),
        }
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.data.get(key)
    }
}
#[derive(Clone, Default)]
struct Hw {
    head: Digest,
    fuse: Fuse,
}
impl Guard for Hw {
    fn head(&self) -> Digest {
        self.head
    }
    fn advance(&mut self, from: &Digest, head: Digest) -> Result<()> {
        assert_eq!(self.head, *from);
        match self.fuse.blow() {
            None => {
                self.head = head;
                Ok(())
            }
            Some(true) => {
                self.head = head;
                Err(Error::Storage)
            }
            Some(false) => Err(Error::Storage),
        }
    }
}

type Dev = Payer<Disk, Hw>;
struct Owner {
    devices: Vec<Dev>,
    fuse: Fuse,
    snapshot: Option<(MemStore, Vault)>,
}

#[derive(Default, Debug)]
struct Count {
    taps: u64,
    paid: u64,
    crashes: u64,
    retries: u64,
    reserved: u64,
    restores: u64,
    rollbacks: u64,
    refused_claims: u64,
    two_device_slot_clash: u64,
    lost: u64,
}

fn run(taps: u64, seed: u64) -> (Count, World) {
    let mut w = World::new(seed);
    let mut owners: Vec<Owner> = Vec::new();
    for i in 0..120 {
        let fuse = Fuse::default();
        let base = w.bonded();
        let mut devices = vec![Payer {
            s: base.s,
            journal: Disk {
                data: MemStore::default(),
                fuse: fuse.clone(),
            },
            guard: Hw {
                head: [0; 32],
                fuse: fuse.clone(),
            },
            vault: Vault::default(),
        }];
        if i % 4 == 0 {
            // A second device of the same owner: same words, own hardware.
            devices.push(Payer {
                s: base.s,
                journal: Disk {
                    data: MemStore::default(),
                    fuse: fuse.clone(),
                },
                guard: Hw::default(),
                vault: Vault::default(),
            });
        }
        owners.push(Owner {
            devices,
            fuse,
            snapshot: None,
        });
    }
    let mut c = Count::default();
    let mut payee_fuse = Fuse::default();
    let p = Params::V1;
    let step = rules::EPOCH_MS / 200;
    while c.taps < taps {
        w.now += step;
        w.tick();
        let o = w.rng.below(owners.len() as u64) as usize;
        let d = w.rng.below(owners[o].devices.len() as u64) as usize;
        // Rare events first.
        let event = w.rng.below(1000);
        if event < 3 {
            // Lost phone, restored from the words: no armed notes.
            let fuse = owners[o].fuse.clone();
            let dev = &mut owners[o].devices[d];
            dev.vault = Vault::default();
            dev.journal = Disk {
                data: MemStore::default(),
                fuse,
            };
            c.restores += 1;
        } else if event < 6 {
            let dev = &owners[o].devices[d];
            owners[o].snapshot = Some((dev.journal.data.clone(), dev.vault.clone()));
        } else if event < 9 {
            if let Some((j, v)) = owners[o].snapshot.take() {
                let dev = &mut owners[o].devices[d];
                dev.journal.data = j;
                dev.vault = v;
                c.rollbacks += 1;
            }
        }
        let dev = &mut owners[o].devices[d];
        let slot = w.rng.below(2) as u32;
        let fresh = w.rng.fresh();
        let Ok(record) = dev.prepare(25 * COIN, (rules::epoch_of(w.now), slot), fresh) else {
            continue;
        };
        let arming = Arming {
            record: record.clone(),
            bond_root: w.state.root(),
            proof: bhram_selfname::proof::Proof(vec![]),
        };
        if w.state.arm(&mut w.host, &arming, w.now).is_err() {
            dev.vault.0.remove(&record.id());
            c.two_device_slot_clash += 1;
            continue;
        }
        let mut anchor = Final::default();
        anchor.0.insert(record.id(), w.now);
        c.taps += 1;
        let payee_key = OwnerCommit(w.rng.digest());
        let mut payee = Payee {
            key: payee_key,
            store: Disk {
                data: MemStore::default(),
                fuse: payee_fuse.clone(),
            },
            synced_ms: w.now,
            flags: vec![],
            params: p,
        };
        tap(
            &mut w,
            &mut owners[o],
            d,
            &mut payee,
            &record,
            &anchor,
            &mut c,
        );
        payee_fuse = Fuse::default();
    }
    w.pass(48 * rules::EPOCH_MS);
    (c, w)
}

/// One tap with up to three crashes, at random steps, on either side.
fn tap(
    w: &mut World,
    owner: &mut Owner,
    d: usize,
    payee: &mut Payee<Disk>,
    record: &NoteRecord,
    anchor: &Final,
    c: &mut Count,
) {
    let id = record.id();
    for attempt in 0..6 {
        // Arm a crash somewhere in this attempt.
        if attempt < 3 && w.rng.below(2) == 0 {
            let at = (w.rng.below(4) as u32, w.rng.below(2) == 0);
            if w.rng.below(2) == 0 {
                owner.fuse.0.set(Some(at));
            } else {
                payee.store.fuse.0.set(Some(at));
            }
        }
        if attempt > 0 {
            c.retries += 1;
        }
        let nonce = w.rng.digest();
        let Ok(mut req) = payee.request(record, w.now, nonce) else {
            c.crashes += 1;
            continue;
        };
        // A payee that lost its nonce, or a greedy one, asks anew.
        if w.rng.below(50) == 0 {
            req.nonce = w.rng.digest();
        }
        let dev = &mut owner.devices[d];
        let tap = match dev.pay(&id, &req) {
            Ok(t) => t,
            Err(Error::Storage) => {
                c.crashes += 1;
                continue;
            }
            Err(Error::Reserved) | Err(Error::Unknown) => {
                c.reserved += 1;
                continue;
            }
            Err(Error::RolledBack) => {
                dev.abandon_armed().ok();
                c.reserved += 1;
                return;
            }
            Err(e) => panic!("{e}"),
        };
        // The radio may cut the payment short.
        let mut bytes = tap.to_bytes();
        if w.rng.below(10) == 0 {
            bytes.truncate(w.rng.below(bytes.len() as u64) as usize);
        }
        let Ok(got) = Tap::from_bytes(&bytes) else {
            c.crashes += 1;
            continue;
        };
        match payee.accept(record, &[], &got, anchor, w.now) {
            Ok(req) => {
                // A replay of the claim under another request fails.
                let k = OwnerCommit(w.rng.digest());
                let other = w.request(k);
                if w.claim(other.payee, &id, &other, &got).is_err() {
                    c.refused_claims += 1;
                }
                w.claim(req.payee, &id, &req, &got).expect("honest claim");
                if w.claim(req.payee, &id, &req, &got).is_err() {
                    c.refused_claims += 1;
                }
                c.paid += 1;
                return;
            }
            Err(Error::Storage) => c.crashes += 1,
            Err(_) => c.crashes += 1,
        }
    }
    c.lost += 1;
    let _: Option<Request> = None;
}

fn report(c: &Count, w: &World, secs: f64) {
    let slashed = w
        .state
        .events
        .iter()
        .filter(|e| matches!(e, Event::Slashed { .. }))
        .count();
    let refunded = w
        .state
        .events
        .iter()
        .filter(|e| matches!(e, Event::Refunded { .. }))
        .count();
    println!("{c:?}\nhonest bonds cut: {slashed}; refunded notes: {refunded}; {secs:.0} s");
    assert_eq!(slashed, 0, "an honest payer was named");
    assert!(w.state.flagged.is_empty());
    assert!(w.state.bonds.values().all(|b| b.flag.is_none()));
    // Every note was paid to its payee or refunded, nothing else.
    assert_eq!(c.paid as usize + refunded, c.taps as usize);
}

#[test]
fn honest_payers_are_never_named() {
    let n = std::env::var("TAPS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(20_000);
    let t = Instant::now();
    let (c, w) = run(n, 77);
    report(&c, &w, t.elapsed().as_secs_f64());
    assert!(c.crashes > n / 4 && c.rollbacks > 0 && c.restores > 0 && c.reserved > 0);
}

/// The same with the hardware guard taken away: a rolled-back disk now
/// names its owner. This shows the guard is what holds S6 closed.
#[test]
fn without_the_guard_a_rollback_names_an_honest_owner() {
    let mut w = World::new(5);
    let mut a = w.bonded();
    let note = w.arm(&mut a, COIN, 0);
    let snap = (a.journal.clone(), a.vault.clone());
    let r1 = w.request(who(1));
    let t1 = a.pay(&note.id(), &r1).unwrap();
    w.claim(who(1), &note.id(), &r1, &t1).unwrap();
    // Old disk, and a guard that was rolled back with it (no hardware).
    (a.journal, a.vault) = snap;
    a.guard = Chip::default();
    let r2 = w.request(who(2));
    let t2 = a.pay(&note.id(), &r2).unwrap();
    w.claim(who(2), &note.id(), &r2, &t2).unwrap();
    assert!(matches!(w.state.events.last(), Some(Event::Slashed { .. })));
}
