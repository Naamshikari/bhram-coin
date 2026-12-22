//! Two or three real chains side by side: real blocks, commits, proofs.
#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod common;
use bhram_core::*;
use bhram_ledger::module::*;
use bhram_ledger::params::*;
use bhram_ledger::{Error, Ledger, Parent};
use bhram_zones::*;
use common::*;
use std::sync::Arc;

const EPOCH: u64 = MIN_EPOCH_MS;
const FEE: u64 = MIN_FEE_MICRO;

struct World {
    main: Chain,
    /// Pays every fee on the main network.
    rich: Arc<KeyPair>,
    witnesses: Vec<Arc<KeyPair>>,
}
struct Side {
    id: Hash32,
    chain: Chain,
}

fn with_modules(
    mut g: bhram_ledger::Genesis,
    m: Arc<dyn Module>,
) -> (bhram_ledger::Genesis, Ledger) {
    g.modules = vec![ModuleVersion::of(m.as_ref())];
    let l = Ledger::genesis_with(&g, vec![m]).unwrap();
    (g, l)
}

impl World {
    /// Four founders; `n` validators with a bond of 1000 each.
    fn new(n: u8) -> Self {
        let mut main = Chain::new(4, EPOCH);
        (main.genesis, main.ledger) = with_modules(main.genesis.clone(), Arc::new(MainSide));
        let rich = key(6, 0);
        let mut draws = Vec::new();
        for i in 0..n {
            draws.extend((0..10).map(|k| main.faucet_n(&key(4, i), bhram(100), k)));
        }
        draws.extend((0..10).map(|k| main.faucet_n(&rich, bhram(100), k)));
        for ten in draws.chunks(10) {
            main.block(MIN_BLOCK_MS, ten);
        }
        let pays: Vec<_> = (0..n).map(|i| (key(4, i).commit(), FEE)).collect();
        let tx = main.act(&rich, Payload::Transfer, &pays, &[]);
        main.block(MIN_BLOCK_MS, &[tx]);
        let witnesses: Vec<_> = (0..n).map(|i| key(5, i)).collect();
        for (i, w) in witnesses.iter().enumerate() {
            let tx = main.bond(&key(4, i as u8), w, bhram(1000));
            main.block(MIN_BLOCK_MS, &[tx]);
        }
        main.signers.extend(witnesses.iter().cloned());
        for w in &witnesses {
            main.until_seated(w);
        }
        main.beat();
        // Every witness has a seat, and the four starters keep theirs until
        // a million is minted.
        let set = main.ledger.validators_at(main.ledger.height() + 1).unwrap();
        assert!(witnesses.iter().all(|w| set.get(&w.commit()).is_some()));
        assert_eq!(set.members().len(), n as usize + 4);
        Self {
            main,
            rich,
            witnesses,
        }
    }
    fn epochs(&mut self, n: u64) {
        let to = self.main.ledger.epoch() + n;
        self.main.until_epoch(to);
    }
    /// A module transaction paid by the rich wallet.
    fn paid(&self, kind: u8, body: Vec<u8>, deposit: u64, also: &[&KeyPair]) -> Tx {
        module_tx(&self.main, &self.rich, kind, body, deposit, also)
    }
    fn free(&self, kind: u8, body: Vec<u8>) -> Tx {
        self.main
            .signed(Payload::Module { kind, body }, vec![], vec![], 0, &[])
    }
    fn open_tx(&self, who: &[Arc<KeyPair>], reserve: u64) -> Tx {
        self.open_with(who, reserve, ZONE_CHAIN_NUMBERS)
    }
    /// With leader chains of this number.
    fn open_with(&self, who: &[Arc<KeyPair>], reserve: u64, number: u32) -> Tx {
        let mut witnesses: Vec<_> = who.iter().map(|k| k.commit()).collect();
        witnesses.sort();
        let by_id = |id| who.iter().find(|k| k.commit() == id).unwrap();
        let chains = witnesses
            .iter()
            .map(|w| *secret(by_id(*w), number, 1).public())
            .collect();
        let o = Open {
            epoch_ms: EPOCH,
            owner: self.rich.commit(),
            reserve: amt(reserve),
            witnesses,
            chains,
        };
        let by: Vec<&KeyPair> = who.iter().map(|k| k.as_ref()).collect();
        self.paid(OPEN, o.to_bytes(), reserve, &by)
    }
    fn open(&mut self, range: std::ops::Range<usize>, reserve: u64) -> Side {
        let who = self.witnesses[range].to_vec();
        let tx = self.open_tx(&who, reserve);
        let id = Hash32(tx.hash().0);
        self.main.block(MIN_BLOCK_MS, &[tx]);
        let z = self.zone(&id);
        // What a witness starts its zone node with.
        let mut chain = Chain::new(1, EPOCH);
        chain.genesis = z.genesis.clone();
        chain.ledger = Ledger::genesis_with(&z.genesis, vec![Arc::new(ZoneSide)]).unwrap();
        chain.signers = who;
        Side { id, chain }
    }
    fn store(&self) -> &Store {
        self.main.ledger.module(ModuleId::Zones).unwrap().1
    }
    fn zone(&self, id: &Hash32) -> Zone {
        MainSide::zone(self.store(), id).unwrap()
    }
    fn enter(&mut self, z: &Side, to: &KeyPair, amount: u64) {
        let e = Enter {
            zone: z.id,
            to: to.commit(),
            amount: amt(amount),
        };
        let tx = self.paid(ENTER, e.to_bytes(), amount, &[]);
        self.main.block(MIN_BLOCK_MS, &[tx]);
    }
    /// What honest witnesses do: carry new entries over.
    fn import_tx(&self, z: &Side, signers: usize) -> Tx {
        let first = ZoneSide::imported(z.store()).unwrap();
        let entries = (first..self.zone(&z.id).entries)
            .map(|n| MainSide::entry(self.store(), &z.id, n).unwrap().unwrap())
            .collect();
        let by: Vec<&KeyPair> = z.chain.signers[..signers]
            .iter()
            .map(|k| k.as_ref())
            .collect();
        z.chain.signed(
            Payload::Module {
                kind: IMPORT,
                body: Import { first, entries }.to_bytes(),
            },
            vec![],
            vec![],
            FEE,
            &by,
        )
    }
    fn import(&self, z: &mut Side) {
        let tx = self.import_tx(z, 5);
        z.chain.block(MIN_BLOCK_MS, &[tx]);
    }
    fn claim_tx(&self, z: &Side, n: u64, fee: u64) -> Tx {
        let c = Claim {
            zone: z.id,
            n,
            cert: z.cert(z.chain.ledger.height()),
            proof: z
                .chain
                .ledger
                .prove_module(ModuleId::Zones, &exit_key(n))
                .unwrap(),
        };
        self.main.signed(
            Payload::Module {
                kind: CLAIM,
                body: c.to_bytes(),
            },
            vec![],
            vec![],
            fee,
            &[],
        )
    }
    fn collect_tx(&self, z: &Hash32, n: u64, to: Option<(&KeyPair, u64)>, fee: u64) -> Tx {
        let outs = to.map(|(k, v)| (k.commit(), v)).into_iter().collect();
        let body = ClaimId { zone: *z, n }.to_bytes();
        self.main.signed(
            Payload::Module {
                kind: COLLECT,
                body,
            },
            vec![],
            outs,
            fee,
            &[],
        )
    }
    fn header_tx(&self, z: &Side, height: u64) -> Tx {
        let h = ShowHeader {
            zone: z.id,
            cert: z.cert(height),
        };
        self.paid(HEADER, h.to_bytes(), 0, &[])
    }
    fn conflict_tx(&self, a: &Side, b: &Side, height: u64) -> Tx {
        let c = Conflict {
            zone: a.id,
            a: a.cert(height),
            b: b.cert(height),
        };
        self.free(CONFLICT, c.to_bytes())
    }
    fn note_claim(&self, z: &Side, who: &KeyPair) -> Tx {
        let n = z.chain.ledger.notes_of(&who.commit())[0].clone();
        let c = ClaimNote {
            zone: z.id,
            proof: z.chain.ledger.prove_note(&n.id).unwrap(),
        };
        self.main.signed(
            Payload::Module {
                kind: CLAIM_NOTE,
                body: c.to_bytes(),
            },
            vec![],
            vec![(who.commit(), n.value.micro() - FEE)],
            FEE,
            &[who],
        )
    }
    /// Every coin in the zone, or on its way in or out, is in the
    /// reserve; nothing else is.
    fn balanced(&self, z: &Side) {
        let main = self.zone(&z.id);
        let waiting: u64 = (ZoneSide::imported(z.store()).unwrap()..main.entries)
            .map(|n| {
                MainSide::entry(self.store(), &z.id, n)
                    .unwrap()
                    .unwrap()
                    .amount
                    .micro()
            })
            .sum();
        let leaving: u64 = (0..ZoneSide::exits(z.store()).unwrap())
            .filter(|n| {
                MainSide::pending(self.store(), &z.id, *n)
                    .unwrap()
                    .is_none()
            })
            .map(|n| {
                Exit::from_bytes(z.store().get(&exit_key(n)).unwrap())
                    .unwrap()
                    .amount
                    .micro()
            })
            .sum();
        assert_eq!(
            main.reserve,
            z.chain.ledger.supply().issued + waiting + leaving
        );
    }
}
impl Side {
    fn store(&self) -> &Store {
        self.chain.ledger.module(ModuleId::Zones).unwrap().1
    }
    fn cert(&self, height: u64) -> Certificate {
        let (b, c) = &self.chain.blocks[height as usize - 1];
        Certificate {
            header: b.header.clone(),
            commit: c.clone(),
        }
    }
    fn leave(&mut self, who: &KeyPair, to: &KeyPair, amount: u64, zone: Option<Hash32>) -> u64 {
        let n = ZoneSide::exits(self.store()).unwrap();
        let e = Exit {
            to: to.commit(),
            amount: amt(amount),
            fee: amt(FEE),
            zone,
        };
        let tx = module_tx(&self.chain, who, LEAVE, e.to_bytes(), amount, &[]);
        self.chain.block(MIN_BLOCK_MS, &[tx]);
        n
    }
    /// The same past, a different future.
    fn fork(&self) -> Self {
        let c = &self.chain;
        Self {
            id: self.id,
            chain: Chain {
                genesis: c.genesis.clone(),
                ledger: c.ledger.clone(),
                blocks: c.blocks.clone(),
                signers: c.signers.clone(),
                silent: vec![],
                last_receipt: None,
            },
        }
    }
}
fn module_tx(
    c: &Chain,
    from: &KeyPair,
    kind: u8,
    body: Vec<u8>,
    deposit: u64,
    also: &[&KeyPair],
) -> Tx {
    let notes = c.ledger.notes_of(&from.commit());
    let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let mut by = vec![from];
    by.extend_from_slice(also);
    let left = total - deposit - FEE;
    let outs = if left > 0 {
        vec![(from.commit(), left)]
    } else {
        vec![]
    };
    c.signed(
        Payload::Module { kind, body },
        notes.iter().map(|n| n.id).collect(),
        outs,
        FEE,
        &by,
    )
}
fn says(e: Error, what: &str) {
    assert!(format!("{e:?}").contains(what), "{e:?} instead of {what}");
}

#[test]
fn there_and_back_again() {
    let mut w = World::new(7);
    let (a, b) = (key(3, 0), key(3, 1));
    let mut z = w.open(0..7, 50_000_000);
    w.enter(&z, &a, 20_000_000);
    w.balanced(&z);
    // Four of seven witnesses are no quorum.
    says(z.chain.why(&w.import_tx(&z, 4)), "quorum");
    let tx = w.import_tx(&z, 5);
    z.chain.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    says(z.chain.why(&tx), "not the next");
    w.balanced(&z);
    assert_eq!(z.chain.balance(&w.rich), 50_000_000 - FEE);
    assert_eq!(z.chain.balance(&a), 20_000_000);
    let tx = z.chain.pay(&a, &b, 5_000_000);
    z.chain.block(MIN_BLOCK_MS, &[tx]);

    let n = z.leave(&b, &b, 4_000_000, None);
    assert_eq!(z.chain.balance(&b), 1_000_000 - FEE);
    w.balanced(&z);
    let tx = w.claim_tx(&z, n, FEE);
    // Nobody can take more than the exit allows, or change who gets it.
    says(
        w.main.why(&w.claim_tx(&z, n, 2 * FEE)),
        "not what the exit says",
    );
    w.main.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    w.balanced(&z);
    says(w.main.why(&tx), "already claimed");
    let good = w.collect_tx(&z.id, n, Some((&b, 4_000_000 - 2 * FEE)), FEE);
    assert!(matches!(w.main.why(&good), Error::NotYet { .. }));
    w.epochs(EXIT_EPOCHS);
    says(
        w.main
            .why(&w.collect_tx(&z.id, n, Some((&a, 4_000_000 - 2 * FEE)), FEE)),
        "not what",
    );
    w.main.block(MIN_BLOCK_MS, std::slice::from_ref(&good));
    assert_eq!(w.main.balance(&b), 4_000_000 - 2 * FEE);
    says(w.main.why(&good), "already paid");
    says(w.main.why(&tx), "already claimed");
    w.balanced(&z);

    // A zone issues nothing, however long it runs.
    let before = z.chain.ledger.supply().issued;
    for _ in 0..20 {
        z.chain.beat();
    }
    assert_eq!(z.chain.ledger.supply().issued, before);
    w.balanced(&z);
    // What belongs on the main network is refused, snapshots work.
    assert_eq!(
        z.chain.why(&z.chain.faucet(&a, bhram(1))),
        Error::NotInAZone
    );
    let l = &z.chain.ledger;
    let head = &z.chain.blocks.last().unwrap().0.header;
    let back = Ledger::restore_with(
        &z.chain.genesis,
        vec![Arc::new(ZoneSide)],
        &l.snapshot(),
        head,
    )
    .unwrap();
    assert_eq!(back.state_root(), l.state_root());
}

#[test]
fn who_may_open_and_how_much_fits() {
    let mut w = World::new(8);
    let ws = w.witnesses.clone();
    says(w.main.why(&w.open_tx(&ws[..6], 1_000_000)), "7 to 15");
    let mut fake = ws[..6].to_vec();
    fake.push(key(1, 0)); // a founder without a bond
    says(w.main.why(&w.open_tx(&fake, 1_000_000)), "no bond");
    let mut unsigned = w.open_tx(&ws[..7], 1_000_000);
    let gone = ws[3].commit();
    unsigned.signers.retain(|s| s.keys.commit() != gone);
    says(w.main.why(&unsigned), "every witness must sign");
    // Seven bonds of 1000 cover 2333.
    let z = w.open(0..7, 900_000_000);
    says(w.main.why(&w.open_tx(&ws[1..8], 1_000_000)), "used before");
    let second = w.open_with(&ws[1..8], 1_000_000, ZONE_CHAIN_NUMBERS + 1_000);
    says(w.main.why(&second), "another zone");
    // One leaves: six are left, nothing more goes in.
    let p = Payload::Unbond {
        validator: ws[0].commit(),
        amount: bhram(1000),
    };
    let owner = key(4, 0);
    let pay = w.main.pay(&w.rich, &owner, 2 * FEE);
    w.main.block(MIN_BLOCK_MS, &[pay]);
    let tx = w.main.act(&owner, p, &[], &[]);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    let e = Enter {
        zone: z.id,
        to: w.rich.commit(),
        amount: amt(1_000_000),
    };
    says(
        w.main.why(&w.paid(ENTER, e.to_bytes(), 1_000_000, &[])),
        "fewer than 7",
    );
}

#[test]
fn a_reserve_never_outgrows_the_bonds() {
    let mut w = World::new(7);
    for i in 0..10 {
        let many: Vec<Tx> = (0..10)
            .map(|k| w.main.faucet_n(&key(7, i), bhram(100), k))
            .collect();
        w.main.block(MIN_BLOCK_MS, &many);
    }
    let z = w.open(0..7, 900_000_000);
    let add = |w: &World, from: u8, n: u64| {
        let e = Enter {
            zone: z.id,
            to: key(3, 0).commit(),
            amount: bhram(n),
        };
        module_tx(
            &w.main,
            &key(7, from),
            ENTER,
            e.to_bytes(),
            bhram(n).micro(),
            &[],
        )
    };
    let tx = add(&w, 0, 990);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    says(w.main.why(&add(&w, 1, 500)), "cover");
    let tx = add(&w, 1, 443);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    says(w.main.why(&add(&w, 2, 1)), "cover");
}

/// Without two thirds of the witnesses nothing can be claimed.
#[test]
fn forged_certificates_are_refused() {
    let mut w = World::new(7);
    let a = key(3, 0);
    let mut z = w.open(0..7, 50_000_000);
    w.import(&mut z);
    let rich = w.rich.clone();
    let n = z.leave(&rich, &a, 10_000_000, None);
    let good = w.claim_tx(&z, n, FEE);
    w.main.ledger.check_tx(&good).unwrap();
    let Payload::Module { body, .. } = &good.payload else {
        unreachable!()
    };
    let c = Claim::from_bytes(body).unwrap();
    let refused = |c: Claim| {
        let tx = w.main.signed(
            Payload::Module {
                kind: CLAIM,
                body: c.to_bytes(),
            },
            vec![],
            vec![],
            FEE,
            &[],
        );
        w.main.why(&tx)
    };
    // Too few signatures; another number; another chain's certificate.
    let mut few = c.clone();
    few.cert.commit.sigs.truncate(4);
    says(refused(few), "quorum");
    let mut other = c.clone();
    other.n += 1;
    says(refused(other), "something else");
    let mut main = c.clone();
    let (b, k) = w.main.blocks.last().unwrap();
    main.cert = Certificate {
        header: b.header.clone(),
        commit: k.clone(),
    };
    says(refused(main), "something else");
    // No single changed byte passes.
    let mut tried = 0;
    for i in (0..body.len()).step_by(37) {
        let mut bad = body.clone();
        bad[i] ^= 1 << (i % 8);
        let tx = w.main.signed(
            Payload::Module {
                kind: CLAIM,
                body: bad,
            },
            vec![],
            vec![],
            FEE,
            &[],
        );
        assert!(w.main.ledger.check_tx(&tx).is_err(), "byte {i}");
        tried += 1;
    }
    assert!(tried > 400);
}

#[test]
fn from_zone_to_zone() {
    let mut w = World::new(14);
    let a = key(3, 0);
    let mut x = w.open(0..7, 50_000_000);
    let mut y = w.open(7..14, 10_000_000);
    w.import(&mut x);
    let rich = w.rich.clone();
    let n = x.leave(&rich, &a, 8_000_000, Some(y.id));
    // The same exit proves nothing against the other zone.
    let tx = w.claim_tx(&x, n, FEE);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    w.epochs(EXIT_EPOCHS);
    let net = 8_000_000 - 2 * FEE;
    says(
        w.main.why(&w.collect_tx(&x.id, n, Some((&a, net)), FEE)),
        "not what",
    );
    let tx = w.collect_tx(&x.id, n, None, FEE);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(w.zone(&y.id).reserve, 10_000_000 + net);
    w.import(&mut y);
    assert_eq!(y.chain.balance(&a), net);
    w.balanced(&x);
    w.balanced(&y);
    // To a zone that does not exist: paid out here instead.
    let n = x.leave(&rich, &a, 3_000_000, Some(Hash32([9; 32])));
    let tx = w.claim_tx(&x, n, FEE);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    w.epochs(EXIT_EPOCHS);
    let tx = w.collect_tx(&x.id, n, Some((&a, 3_000_000 - 2 * FEE)), FEE);
    w.main.block(MIN_BLOCK_MS, &[tx]);
}

/// All seven witnesses write a second history to empty the reserve.
/// Shown in time, the false claim is void, everybody gets back what they
/// had before the contradiction, and the other zone notices nothing.
#[test]
fn witnesses_who_cheat_together_get_nothing() {
    let mut w = World::new(14);
    let (a, thief) = (key(3, 0), key(3, 9));
    let mut z = w.open(0..7, 40_000_000);
    let other = w.open(7..14, 10_000_000);
    w.enter(&z, &a, 9_000_000);
    w.import(&mut z);
    z.chain.beat();
    let split = z.chain.ledger.height();
    assert_eq!(split, 2);
    let mut lie = z.fork();
    // Honest history: `a` only waits. False one: the rich owner "leaves"
    // to the thief.
    z.chain.beat();
    let rich = w.rich.clone();
    let n = lie.leave(&rich, &thief, 39_000_000, None);
    let tx = w.claim_tx(&lie, n, FEE);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(w.zone(&z.id).reserve, 10_000_000);
    // The same block twice, or blocks of different heights, prove nothing.
    says(
        w.main.why(&w.conflict_tx(&z, &z, split + 1)),
        "no contradiction",
    );
    let tx = w.conflict_tx(&z, &lie, split + 1);
    w.main.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    says(w.main.why(&tx), "known already");
    let steal = w.collect_tx(&z.id, n, Some((&thief, 39_000_000 - 2 * FEE)), FEE);
    says(w.main.why(&steal), "contradicted");
    says(w.main.why(&w.header_tx(&lie, split + 1)), "contradicted");
    // An old header first, then the last good one.
    for h in [1, split] {
        let tx = w.header_tx(&z, h);
        w.main.block(MIN_BLOCK_MS, &[tx]);
    }
    w.epochs(CLOSE_EPOCHS);
    says(w.main.why(&steal), "contradicted");
    let body = ClaimId { zone: z.id, n }.to_bytes();
    let tx = w.paid(CANCEL, body, 0, &[]);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    // The fee of the false claim is gone, nothing else.
    assert_eq!(w.zone(&z.id).reserve, 49_000_000 - FEE);
    // The state at the split, as everybody can rebuild it.
    let mut good = z.fork();
    good.chain.ledger = Ledger::genesis_with(&z.chain.genesis, vec![Arc::new(ZoneSide)]).unwrap();
    good.chain.blocks.truncate(split as usize);
    for (b, _) in &good.chain.blocks {
        good.chain.ledger.apply_block(b, Parent::Proven).unwrap();
    }
    let tx = w.note_claim(&good, &a);
    w.main.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(w.main.balance(&a), 9_000_000 - FEE);
    says(w.main.why(&tx), "already claimed");
    assert_eq!(w.zone(&other.id).reserve, 10_000_000);
    // The witnesses are free to serve again, the zone is not.
    let e = Enter {
        zone: z.id,
        to: a.commit(),
        amount: amt(1_000_000),
    };
    says(
        w.main.why(&w.paid(ENTER, e.to_bytes(), 1_000_000, &[])),
        "closing",
    );
    // Their double votes cost the bonds on the main network.
    let v = z.chain.signers[0].clone();
    let vote = |b| z.chain.vote(&v, VoteKind::Precommit, split + 1, 0, Some(b));
    let (p, q) = (
        z.cert(split + 1).header.hash().0,
        lie.cert(split + 1).header.hash().0,
    );
    let (p, q) = (p.min(q), p.max(q));
    let d = DoubleVote {
        zone: z.id,
        a: vote(p),
        b: vote(q),
    };
    let burned = w.main.ledger.supply().burned;
    let tx = w.free(DOUBLE_VOTE, d.to_bytes());
    w.main.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(w.main.ledger.supply().burned, burned + 1_000_000_000);
    says(w.main.why(&tx), "punished");
}

/// Everybody goes home without a word.
#[test]
fn a_zone_that_stands_still_pays_everybody_back() {
    let mut w = World::new(7);
    let a = key(3, 0);
    let mut z = w.open(0..7, 40_000_000);
    w.enter(&z, &a, 9_000_000);
    w.import(&mut z);
    z.chain.beat();
    let claim = w.note_claim(&z, &a);
    says(w.main.why(&claim), "not closed");
    // Said too early: a newer header takes it back.
    let h = z.chain.ledger.height();
    let tx = w.header_tx(&z, h - 1);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(w.zone(&z.id).phase(w.main.ledger.epoch()), Phase::Closing);
    let tx = w.header_tx(&z, h);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(w.zone(&z.id).phase(w.main.ledger.epoch()), Phase::Open);
    // Now for good, with an exit nobody claimed yet.
    let rich = w.rich.clone();
    let n = z.leave(&rich, &rich, 5_000_000, None);
    let tx = w.header_tx(&z, h + 1);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    says(w.main.why(&w.claim_tx(&z, n, FEE)), "wait until");
    w.epochs(CLOSE_EPOCHS);
    says(w.main.why(&w.header_tx(&z, h)), "not newer");
    for tx in [
        w.claim_tx(&z, n, FEE),
        w.note_claim(&z, &a),
        w.note_claim(&z, &rich),
    ] {
        w.main.block(MIN_BLOCK_MS, &[tx]);
    }
    let before = w.main.balance(&rich);
    let tx = w.collect_tx(&z.id, n, Some((&rich, 5_000_000 - 2 * FEE)), FEE);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(w.main.balance(&rich), before + 5_000_000 - 2 * FEE);
    assert_eq!(w.main.balance(&a), 9_000_000 - FEE);
    // Fees and what the witnesses earned stay behind, nothing else.
    let left = w.zone(&z.id).reserve;
    assert!(left <= 3 * FEE, "{left}");
}

/// Nobody spoke up in time: the first header then starts a new wait, so
/// an old one cannot win by surprise.
#[test]
fn a_late_header_can_still_be_corrected() {
    let mut w = World::new(7);
    let mut z = w.open(0..7, 40_000_000);
    w.import(&mut z);
    z.chain.beat();
    let mut lie = z.fork();
    z.chain.beat();
    let rich = w.rich.clone();
    lie.leave(&rich, &rich, 1_000_000, None);
    let tx = w.conflict_tx(&z, &lie, 3);
    w.main.block(MIN_BLOCK_MS, &[tx]);
    w.epochs(CLOSE_EPOCHS);
    for h in [1, 2] {
        let tx = w.header_tx(&z, h);
        w.main.block(MIN_BLOCK_MS, &[tx]);
        assert_eq!(w.zone(&z.id).phase(w.main.ledger.epoch()), Phase::Closing);
    }
    w.epochs(CLOSE_EPOCHS);
    assert_eq!(w.zone(&z.id).closing.unwrap().last.unwrap().0, 2);
    assert_eq!(w.zone(&z.id).phase(w.main.ledger.epoch()), Phase::Closed);
}
