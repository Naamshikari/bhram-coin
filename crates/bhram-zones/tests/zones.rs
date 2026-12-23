//! A real main network with zones on it: real blocks, votes, signatures.
#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod common;
use bhram_core::*;
use bhram_ledger::module::*;
use bhram_ledger::params::*;
use bhram_ledger::{Error, Ledger};
use bhram_zones::*;
use common::*;
use std::sync::Arc;

const EPOCH: u64 = MIN_EPOCH_MS;
const FEE: u64 = MIN_FEE_MICRO;

struct World {
    main: Chain,
    /// Pays every fee on the main network and opens the zones.
    rich: Arc<KeyPair>,
    witnesses: Vec<Arc<KeyPair>>,
    books: Vec<Book>,
}

impl World {
    /// Four founders; `n` more members with a bond of 1000 each.
    fn new(n: u8) -> Self {
        let mut main = Chain::new(4, EPOCH);
        main.genesis.modules = vec![ModuleVersion::of(&MainSide)];
        main.ledger = Ledger::genesis_with(&main.genesis, vec![Arc::new(MainSide)]).unwrap();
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
        Self {
            main,
            rich,
            witnesses,
            books: vec![],
        }
    }
    /// The main network as the next block will find it.
    fn look<R>(&self, f: impl FnOnce(&View<'_>) -> R) -> R {
        let time = self.main.ledger.time_ms() + MIN_BLOCK_MS;
        self.main
            .ledger
            .try_module(ModuleId::Zones, vec![], &[], Amount::ZERO, time, |cx| {
                Ok(f(&cx.view()))
            })
            .unwrap()
    }
    /// One block; every book follows it.
    fn block(&mut self, txs: &[Tx]) {
        // An empty block comes only as a heartbeat.
        let gap = if txs.is_empty() {
            HEARTBEAT_MS
        } else {
            MIN_BLOCK_MS
        };
        self.main.block(gap, txs);
        let block = &self.main.blocks.last().unwrap().0;
        for b in &mut self.books {
            b.follow(block).unwrap();
        }
        for b in &self.books {
            // The witness of the whole thing: what the network keeps is
            // what everybody can rebuild, and the reserve is exactly the
            // coins in the tree and at the door.
            let Some(z) = MainSide::find(self.store(), &b.zone).unwrap() else {
                assert!(b.tree().is_empty());
                continue;
            };
            assert_eq!(z.root, b.tree().root());
            assert!(self.look(|v| b.fits(v)).unwrap());
            let inside: u64 = b.tree().notes().iter().map(|n| n.value.micro()).sum();
            let item = |n| MainSide::item(self.store(), &b.zone, n).unwrap().unwrap();
            let door: u64 = (z.taken..z.came)
                .map(|n| match item(n).what {
                    What::Coins { amount, .. } => amount.micro(),
                    What::Asked(_) => ITEM_FEE,
                })
                .sum();
            assert_eq!(z.reserve, inside + door);
        }
    }
    fn epochs(&mut self, n: u64) {
        let to = self.main.ledger.epoch() + n;
        self.main.until_epoch(to);
    }
    fn store(&self) -> &Store {
        self.main.ledger.module(ModuleId::Zones).unwrap().1
    }
    fn zone(&self, z: usize) -> Zone {
        MainSide::zone(self.store(), &self.books[z].zone).unwrap()
    }
    /// A module transaction paid from all notes of `from`.
    fn paid(&self, from: &KeyPair, p: Payload, deposit: u64, also: &[&KeyPair]) -> Tx {
        let notes = self.main.ledger.notes_of(&from.commit());
        let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
        let mut by = vec![from];
        by.extend_from_slice(also);
        let left = total - deposit - FEE;
        self.main.signed(
            p,
            notes.iter().map(|n| n.id).collect(),
            (left > 0)
                .then_some((from.commit(), left))
                .into_iter()
                .collect(),
            FEE,
            &by,
        )
    }
    fn open_tx(&self, who: &[Arc<KeyPair>], reserve: u64) -> Tx {
        let mut witnesses: Vec<_> = who.iter().map(|k| k.commit()).collect();
        witnesses.sort();
        let o = Open {
            owner: self.rich.commit(),
            reserve: amt(reserve),
            witnesses,
        };
        let by: Vec<&KeyPair> = who.iter().map(|k| k.as_ref()).collect();
        let p = Payload::Module {
            kind: OPEN,
            body: o.to_bytes(),
        };
        self.paid(&self.rich, p, reserve, &by)
    }
    fn open(&mut self, who: std::ops::Range<usize>, reserve: u64) -> usize {
        let tx = self.open_tx(&self.witnesses[who], reserve);
        self.block(std::slice::from_ref(&tx));
        self.books.push(Book::new(Hash32(tx.hash().0)));
        self.books.len() - 1
    }
    fn enter(&mut self, z: usize, to: &KeyPair, amount: u64) {
        let p = move_in(self.books[z].zone, to.commit(), amt(amount));
        let tx = self.paid(&self.rich, p, amount, &[]);
        self.block(&[tx]);
    }
    fn signed(&self, z: usize, from: &KeyPair, go: Go) -> Tx {
        let b = &self.books[z];
        let net = self.main.net();
        let mut tx = b.draft(&net, from.commit(), &go, amt(FEE), 0).unwrap();
        tx.sign(from).unwrap();
        tx
    }
    fn pay(&self, z: usize, from: &KeyPair, to: &KeyPair, amount: u64) -> Tx {
        let to = to.commit();
        let amount = amt(amount);
        self.signed(z, from, Go::Pay { to, amount })
    }
    fn leave(&self, z: usize, from: &KeyPair, to: &KeyPair, amount: u64, on: Option<usize>) -> Tx {
        let e = Exit {
            to: to.commit(),
            amount: amt(amount),
            zone: on.map(|i| self.books[i].zone),
        };
        self.signed(z, from, Go::Leave(e))
    }
    fn ask(&self, z: usize, tx: Tx) -> Tx {
        let p = past_the_witnesses(self.books[z].zone, tx);
        self.paid(&self.rich, p, ITEM_FEE, &[])
    }
    /// The key of the witness who has the turn in the next block.
    fn turn(&self, z: usize) -> Arc<KeyPair> {
        let zone = self.zone(z);
        let who = self.look(|v| MainSide::turn(v, &zone)).unwrap();
        let mut all = self.witnesses.iter();
        all.find(|k| k.commit() == who).unwrap().clone()
    }
    fn made_by(&self, z: usize, by: &KeyPair, take: u32, txs: &[Tx]) -> Made {
        let payee = self.rich.commit();
        self.look(|v| self.books[z].make(v, by.commit(), payee, take, txs))
            .unwrap()
            .expect("something to do")
    }
    fn made(&self, z: usize, take: u32, txs: &[Tx]) -> Made {
        self.made_by(z, &self.turn(z), take, txs)
    }
    fn sent(&self, m: &Made, by: &KeyPair) -> Tx {
        let mut tx = m.tx.clone();
        tx.sign(by).unwrap();
        tx
    }
    /// What an honest witness does.
    fn step(&mut self, z: usize, txs: &[Tx]) -> StepData {
        let m = self.made(z, MAX_TAKEN, txs);
        assert!(m.left_out.is_empty(), "{:?}", m.left_out);
        let tx = self.sent(&m, &self.turn(z));
        self.block(std::slice::from_ref(&tx));
        data(&tx)
    }
    /// The same step with other data or another claim, everything else
    /// around it made right again.
    fn changed(&self, z: usize, m: &Made, f: impl FnOnce(&mut Step, &mut StepData)) -> Tx {
        let (mut step, mut d) = (m.step, data(&m.tx));
        f(&mut step, &mut d);
        let proof = ModuleProof::Raw(d.to_bytes());
        step.data = proof.commitment().unwrap();
        let fee = FEE * (d.taken.len() + d.txs.len()).max(1) as u64;
        let tip = step.fees.micro().saturating_sub(fee);
        let outs = (tip > 0).then_some((self.rich.commit(), tip));
        let p = Payload::Module {
            kind: STEP,
            body: step.to_bytes(),
        };
        let mut tx = self
            .main
            .signed(p, vec![], outs.into_iter().collect(), fee, &[]);
        tx.sign(&self.turn(z)).unwrap();
        tx.proof = proof;
        tx
    }
}
fn data(step: &Tx) -> StepData {
    let ModuleProof::Raw(bytes) = &step.proof else {
        unreachable!()
    };
    StepData::from_bytes(bytes).unwrap()
}
fn says(e: Error, what: &str) {
    let text = format!("{e:?} {e}");
    assert!(text.contains(what), "{text} instead of {what}");
}

#[test]
fn there_and_back_again() {
    let mut w = World::new(7);
    let (a, b) = (key(3, 0), key(3, 1));
    let z = w.open(0..7, 50_000_000);
    w.enter(z, &a, 20_000_000);
    assert_eq!(w.zone(z).reserve, 70_000_000);
    w.step(z, &[]);
    assert_eq!(
        w.books[z].notes_of(&a.commit())[0].value,
        amt(20_000_000 - FEE)
    );

    // Two payments in a row, the second with money from the first.
    let one = w.pay(z, &a, &b, 5_000_000);
    w.step(z, &[one]);
    let two = w.leave(z, &b, &b, 4_000_000, None);
    w.step(z, std::slice::from_ref(&two));
    // In the same block, without any waiting.
    assert_eq!(w.main.balance(&b), 4_000_000);
    assert_eq!(w.zone(z).reserve, 66_000_000 - 4 * FEE);
    // It is gone inside.
    says(
        w.look(|v| w.books[z].check(v, &[], &two)).unwrap_err(),
        "UnknownNote",
    );
    // Nothing of it is worth anything on the main network.
    says(w.main.why(&two), "another chain");

    // Snapshots carry zones.
    let head = &w.main.blocks.last().unwrap().0.header;
    let l = &w.main.ledger;
    let back = Ledger::restore_with(
        &w.main.genesis,
        vec![Arc::new(MainSide)],
        &l.snapshot(),
        head,
    );
    assert_eq!(back.unwrap().state_root(), l.state_root());

    // The last one turns off the light.
    let rich = w.rich.clone();
    let out = [
        w.leave(z, &rich, &rich, 50_000_000 - 2 * FEE, None),
        w.leave(z, &a, &a, 15_000_000 - 3 * FEE, None),
        w.leave(z, &b, &b, 1_000_000 - 2 * FEE, None),
    ];
    w.step(z, &out);
    assert!(MainSide::find(w.store(), &w.books[z].zone)
        .unwrap()
        .is_none());
    assert_eq!(w.main.ledger.module(ModuleId::Zones).unwrap().0, 0);
}

/// Finding C1: all seven witnesses together, with every false step they
/// can think of. No member takes any of it.
#[test]
fn all_witnesses_together_cannot_steal() {
    let mut w = World::new(7);
    let (a, thief) = (key(3, 0), key(3, 9));
    let z = w.open(0..7, 40_000_000);
    w.enter(z, &a, 9_000_000);
    w.step(z, &[]);
    let good = w.pay(z, &a, &thief, 1_000_000);
    let m = w.made(z, 0, std::slice::from_ref(&good));
    // Unchanged it is right; each lie is refused for its own reason.
    let fine = w.changed(z, &m, |_, _| {});
    w.main.ledger.check_tx(&fine).unwrap();

    // Just another root.
    let tx = w.changed(z, &m, |s, _| s.root = Hash32([7; 32]));
    says(w.main.why(&tx), "does not lead there");
    // More fees than were paid: the way to the reserve.
    let tx = w.changed(z, &m, |s, _| s.fees = amt(30_000_000));
    says(w.main.why(&tx), "does not lead there");
    // A tree of their own, in which everything is the thief's.
    let tx = w.changed(z, &m, |_, d| {
        d.tree = Tree::new();
        let note = entry_note(&Hash32([1; 32]), 0, thief.commit(), amt(49_000_000));
        d.tree.insert(note.unwrap()).unwrap();
    });
    says(w.main.why(&tx), "not the zone's tree");
    // Somebody's coins without his signature, or signed by the thief.
    let steal = w.leave(z, &a, &thief, 8_000_000, None);
    let mut unsigned = steal.clone();
    unsigned.signers.clear();
    let mut wrong = unsigned.clone();
    wrong.sign(&thief).unwrap();
    let mut forged = steal.clone();
    let other = w.pay(z, &a, &thief, 2_000_000);
    forged.signers = other.signers.clone();
    for (tx, why) in [
        (unsigned, "NotSigned"),
        (wrong, "NotSigned"),
        (forged, "ignature"),
    ] {
        let tx = w.changed(z, &m, |_, d| d.txs = vec![tx]);
        says(w.main.why(&tx), why);
    }
    // Right, but with a signature nobody asked for.
    let mut stray = steal.clone();
    stray.sign(&thief).unwrap();
    let tx = w.changed(z, &m, |_, d| d.txs = vec![stray]);
    says(w.main.why(&tx), "nobody asked for");
    // More out than in.
    let mut more = steal.clone();
    more.outputs[0].value = amt(8_999_999);
    more.signers.clear();
    more.sign(&a).unwrap();
    let tx = w.changed(z, &m, |_, d| d.txs = vec![more]);
    says(w.main.why(&tx), "Unbalanced");
    // The same payment twice in one step.
    let tx = w.changed(z, &m, |s, d| {
        d.txs = vec![good.clone(), good.clone()];
        s.fees = amt(2 * FEE);
    });
    says(w.main.why(&tx), "UnknownNote");
    // Hiding what the step needs.
    let tx = w.changed(z, &m, |_, d| d.tree = d.tree.opened(&Default::default()));
    says(w.main.why(&tx), "hides");
    // Data the step does not name.
    let mut swapped = w.sent(&m, &w.turn(z));
    swapped.proof = ModuleProof::Raw(vec![0; 9]);
    says(w.main.why(&swapped), "other data");
    // Items nobody brought, an old step again, no payment to the network.
    let (to, amount) = (thief.commit(), amt(5_000_000));
    let tx = w.changed(z, &m, |s, d| {
        d.taken.push(Taken::Coins { to, amount });
        s.fees = amt(3 * FEE);
    });
    says(w.main.why(&tx), "at the zone's door");
    let tx = w.sent(&m, &w.turn(z));
    w.block(std::slice::from_ref(&tx));
    says(w.main.why(&tx), "next step");
    assert_eq!(w.zone(z).reserve, 49_000_000 - 3 * FEE);
}

#[test]
fn who_may_open_and_who_may_step() {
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
    says(w.main.why(&w.open_tx(&ws[..7], 99_999)), "reserve");
    // No cover rule: far more than a third of the bonds may go in.
    let z = w.open(0..7, 900_000_000);

    // Only the one who has the turn; it goes round.
    let m = w.made(z, MAX_TAKEN, &[]);
    let first = w.turn(z);
    for k in ws.iter().filter(|k| k.commit() != first.commit()) {
        let theirs = w.made_by(z, k, MAX_TAKEN, &[]);
        says(w.main.why(&w.sent(&theirs, k)), "the turn");
        // Nor in his name.
        says(w.main.why(&w.sent(&m, k)), "its author");
    }
    let mut seen = vec![first.commit()];
    for _ in 0..7 * TURN_BLOCKS {
        w.block(&[]);
        let now = w.turn(z).commit();
        if !seen.contains(&now) {
            seen.push(now);
        }
    }
    assert_eq!(seen.len(), 7);
    // Too little for the network.
    w.step(z, &[]);
    let rich = w.rich.clone();
    let m = w.made(z, 0, &[w.pay(z, &rich, &rich, 1_000_000)]);
    let mut cheap = m.tx.clone();
    cheap.outputs.push(TxOut {
        value: amt(1),
        owner: rich.commit(),
        lock: None,
    });
    cheap.fee = amt(FEE - 1);
    cheap.sign(&w.turn(z)).unwrap();
    says(w.main.why(&cheap), "least fee");
}

/// The witnesses do nothing. A user goes on without them.
#[test]
fn a_zone_without_witnesses_lets_everybody_go() {
    let mut w = World::new(7);
    let (a, helper) = (key(3, 0), key(3, 1));
    let z = w.open(0..7, 40_000_000);
    w.enter(z, &a, 9_000_000);
    w.step(z, &[]);
    let out = w.leave(z, &a, &a, 9_000_000 - 2 * FEE, None);
    // Not before he asked, and not before it is due.
    let m = w.made_by(z, &helper, 0, std::slice::from_ref(&out));
    says(w.main.why(&w.sent(&m, &helper)), "the turn");
    let ask = w.ask(z, out);
    w.block(&[ask]);
    let m = w.made_by(z, &helper, MAX_TAKEN, &[]);
    assert_eq!(data(&m.tx).taken.len(), 1);
    says(w.main.why(&w.sent(&m, &helper)), "the turn");
    w.epochs(DUE_EPOCHS);
    assert!(
        w.look(|v| MainSide::status(v, &w.books[z].zone))
            .unwrap()
            .open_to_all
    );
    // Now even the witnesses must take it first.
    let rich = w.rich.clone();
    let own = w.pay(z, &rich, &rich, 1_000_000);
    let skip = w.made(z, 0, &[own]);
    says(w.main.why(&w.sent(&skip, &w.turn(z))), "overdue");
    // Anybody with a copy of the blocks makes the step.
    let m = w.made_by(z, &helper, MAX_TAKEN, &[]);
    let tx = w.sent(&m, &helper);
    w.block(&[tx]);
    assert_eq!(w.main.balance(&a), 9_000_000 - 2 * FEE);
    // Nothing is overdue any more: the witnesses have it back.
    assert!(
        !w.look(|v| MainSide::status(v, &w.books[z].zone))
            .unwrap()
            .open_to_all
    );
}

#[test]
fn brought_payments_are_taken_or_shown_to_be_impossible() {
    let mut w = World::new(7);
    let (a, b) = (key(3, 0), key(3, 1));
    let z = w.open(0..7, 40_000_000);
    w.enter(z, &a, 9_000_000);
    w.step(z, &[]);
    // Two payments with the same note, both at the door.
    let one = w.leave(z, &a, &a, 9_000_000 - 2 * FEE, None);
    let two = w.pay(z, &a, &b, 1_000_000);
    let mut broken = one.clone();
    broken.signers = two.signers.clone();
    says(w.main.why(&w.ask(z, broken.clone())), "ignature");
    for t in [&one, &two] {
        let tx = w.ask(z, t.clone());
        w.block(&[tx]);
    }
    let m = w.made(z, MAX_TAKEN, &[]);
    // The witness cannot make the first one fail with a broken copy, or
    // leave it out, or put it later.
    let door = "at the zone's door";
    let tx = w.changed(z, &m, |_, d| d.taken[0] = Taken::Refused(broken));
    says(w.main.why(&tx), door);
    let tx = w.changed(z, &m, |_, d| d.taken.swap(0, 1));
    says(w.main.why(&tx), door);
    let tx = w.changed(z, &m, |_, d| d.taken[0] = Taken::Refused(one));
    says(w.main.why(&tx), "a good payment is refused");
    let done = w.step(z, &[]);
    assert!(matches!(
        done.taken[..],
        [Taken::Done(_), Taken::Refused(_)]
    ));
    assert_eq!(w.main.balance(&a), 9_000_000 - 2 * FEE);
    assert_eq!(w.zone(z).came, w.zone(z).taken);
}

#[test]
fn from_zone_to_zone() {
    let mut w = World::new(8);
    let a = key(3, 0);
    let x = w.open(0..7, 50_000_000);
    let y = w.open(1..8, 10_000_000);
    w.step(x, &[]);
    w.step(y, &[]);
    let rich = w.rich.clone();
    let tx = w.leave(x, &rich, &a, 8_000_000, Some(y));
    w.step(x, &[tx]);
    assert_eq!(w.zone(x).reserve, 42_000_000 - 2 * FEE);
    assert_eq!(w.zone(y).reserve, 18_000_000 - FEE);
    assert_eq!(w.main.balance(&a), 0);
    w.step(y, &[]);
    assert_eq!(
        w.books[y].notes_of(&a.commit())[0].value,
        amt(8_000_000 - FEE)
    );
    // To itself: nonsense. To a zone that is gone: paid out here.
    let own = w.leave(x, &rich, &a, 1_000_000, Some(x));
    says(
        w.look(|v| w.books[x].check(v, &[], &own)).unwrap_err(),
        "where to",
    );
    for (who, much) in [(&rich, 10_000_000 - 2 * FEE), (&a, 8_000_000 - 2 * FEE)] {
        let tx = w.leave(y, who, who, much, None);
        w.step(y, &[tx]);
    }
    let tx = w.leave(x, &rich, &key(3, 5), 3_000_000, Some(y));
    w.step(x, &[tx]);
    assert_eq!(w.main.balance(&key(3, 5)), 3_000_000);
}

/// A witness fills a step with as much as fits; the rest is named.
#[test]
fn a_full_step() {
    let mut w = World::new(7);
    let z = w.open(0..7, 40_000_000);
    let many: Vec<_> = (0..30).map(|i| key(3, i)).collect();
    for k in &many {
        w.enter(z, k, 1_000_000);
    }
    w.step(z, &[]);
    let mut txs: Vec<Tx> = many
        .iter()
        .map(|k| w.pay(z, k, &many[0], 100_000))
        .collect();
    let mut bad = txs[3].clone();
    bad.signers.clear();
    txs.insert(0, bad);
    let m = w.made(z, 0, &txs);
    let ModuleProof::Raw(bytes) = &m.tx.proof else {
        unreachable!()
    };
    let done = txs.len() - m.left_out.len();
    println!("{done} payments in {} bytes", bytes.len());
    assert!(done >= 20 && bytes.len() <= MAX_MODULE_PROOF_BYTES);
    assert_eq!(m.left_out.iter().filter(|l| l.1.is_some()).count(), 1);
    let tx = w.sent(&m, &w.turn(z));
    w.block(&[tx]);
}

/// Months of random use: books and main network never part, and the
/// reserve is always exactly what is inside and at the door (checked in
/// `World::block`).
#[test]
fn random_use_keeps_the_books_right() {
    let mut w = World::new(7);
    let mut rng = Rng(7);
    let z = w.open(0..7, 40_000_000);
    let people: Vec<_> = (0..5).map(|i| key(3, i)).collect();
    for k in &people {
        w.enter(z, k, 5_000_000);
    }
    w.step(z, &[]);
    for _ in 0..40 {
        let from = &people[rng.below(5) as usize];
        let to = &people[rng.below(5) as usize];
        let much = 1 + rng.below(700_000);
        let has = w.books[z].balance(&from.commit()).unwrap().micro();
        match rng.below(4) {
            0 => w.enter(z, to, 100_000 + much),
            1 if has > much + FEE => {
                let tx = w.leave(z, from, to, much, None);
                w.step(z, &[tx]);
            }
            2 if has > much + FEE => {
                let tx = w.pay(z, from, to, much);
                let tx = w.ask(z, tx);
                w.block(&[tx]);
                w.step(z, &[]);
            }
            3 if has > much + FEE => {
                let tx = w.pay(z, from, to, much);
                w.step(z, &[tx]);
            }
            _ => {
                w.block(&[]);
            }
        }
    }
    assert!(w.zone(z).steps > 5);
    // Somebody who comes later gets the same from the steps alone, and a
    // copy from a stranger is believed only if it is right.
    let mut late = Book::new(w.books[z].zone);
    for (b, _) in &w.main.blocks {
        late.follow(b).unwrap();
    }
    assert!(w.look(|v| late.fits(v)).unwrap());
    let copy = Book::from_bytes(&w.books[z].to_bytes()).unwrap();
    assert!(w.look(|v| copy.fits(v)).unwrap());
    let old = Book::new(w.books[z].zone);
    assert!(!w.look(|v| old.fits(v)).unwrap());
}

/// From the wallet over nodes that know nothing of the zone to the
/// witness, and past witnesses who sleep.
#[test]
fn nodes_carry_payments_and_make_steps() {
    let mut w = World::new(7);
    let (a, b, helper) = (key(3, 0), key(3, 1), key(5, 40));
    let z = w.open(0..7, 40_000_000);
    let id = w.books[z].zone;
    w.enter(z, &a, 9_000_000);
    w.step(z, &[]);
    let net = w.main.net();
    let order = |k: &KeyPair, help| Order {
        author: k.commit(),
        payee: k.commit(),
        help,
    };

    let mut far = Desk::new();
    let mut near = Desk::new();
    w.look(|v| near.keep(v, w.books[z].clone())).unwrap();
    let first = w.witnesses[0].commit();
    assert_eq!(w.look(|v| far.missing(v, &first)).unwrap(), [id]);
    assert!(w.look(|v| near.missing(v, &first)).unwrap().is_empty());

    let pay = w.pay(z, &a, &b, 1_000_000);
    let raw = Offer::of(&w.books[z], pay.clone()).wrap(&net).to_bytes();
    let sent = Tx::from_bytes(&raw).unwrap();
    // No block takes it.
    says(w.main.why(&sent), "UnknownTxKind");
    let read = || offer(&sent).unwrap().unwrap();
    assert_eq!(w.look(|v| far.take(v, read())), Ok(true));
    assert_eq!(w.look(|v| far.take(v, read())), Ok(false));
    assert_eq!(w.look(|v| near.take(v, read())), Ok(true));
    // Not signed; the same notes twice; another tree.
    let mut o = read();
    o.tx.signers.clear();
    assert!(matches!(
        w.look(|v| Desk::new().take(v, o)),
        Err(OfferError::Bad(_))
    ));
    let mut o = read();
    o.tx = w.pay(z, &a, &b, 2_000_000);
    assert_eq!(w.look(|v| far.take(v, o)), Err(OfferError::Conflict));
    let mut o = read();
    o.tree = Tree::new();
    assert_eq!(w.look(|v| Desk::new().take(v, o)), Err(OfferError::Old));

    // Only the witness with the turn makes the step, and once.
    let now = w.turn(z);
    for k in w.witnesses.iter().filter(|k| k.commit() != now.commit()) {
        assert!(w.look(|v| near.due(v, &order(k, true))).is_empty());
    }
    let made = w.look(|v| near.due(v, &order(&now, false)));
    assert_eq!(made.len(), 1);
    assert!(w.look(|v| near.due(v, &order(&now, false))).is_empty());
    let tx = w.sent(&made[0], &now);
    w.block(&[tx]);
    let block = w.main.blocks.last().unwrap().0.clone();
    for d in [&mut far, &mut near] {
        assert!(d.waits(&pay.hash()));
        assert!(d.block(&block).is_empty());
        assert!(!d.waits(&pay.hash()));
    }
    assert_eq!(near.book(&id).unwrap().steps(), w.zone(z).steps);

    // The witnesses sleep. A helper waits his few blocks, then does it.
    let out = w.leave(z, &b, &b, 900_000, None);
    let ask = w.ask(z, out);
    w.block(&[ask]);
    near.block(&w.main.blocks.last().unwrap().0.clone());
    assert!(w.look(|v| near.due(v, &order(&helper, true))).is_empty());
    w.epochs(DUE_EPOCHS);
    let mut tries = 0;
    let made = loop {
        let m = w.look(|v| near.due(v, &order(&helper, true)));
        if let Some(m) = m.into_iter().next() {
            break m;
        }
        tries += 1;
        assert!(tries < 9);
        w.block(&[]);
    };
    let tx = w.sent(&made, &helper);
    w.block(&[tx]);
    assert_eq!(w.main.balance(&b), 900_000);
}

/// Busy zones use up their share of the line; a late one still gets
/// through.
#[test]
fn zones_share_a_limit() {
    let mut w = World::new(7);
    let z = w.open(0..7, 40_000_000);
    let x = w.open(0..7, 1_000_000);
    let q = w.open(0..7, 1_000_000);
    let many: Vec<_> = (0..25).map(|i| key(3, i)).collect();
    for k in &many {
        w.enter(z, k, 5_000_000);
        w.enter(x, k, 5_000_000);
    }
    w.epochs(DUE_EPOCHS);
    // Zone `q` is late by now, the others after these steps not.
    w.step(z, &[]);
    w.step(x, &[]);
    assert!(w.look(|v| MainSide::room(v)).unwrap() > MAX_ROOM - 20_000);
    let mut blocks = 0;
    let why = loop {
        // Two full steps a block are more than the share.
        let mut both = Vec::new();
        for zone in [z, x] {
            let txs: Vec<Tx> = many.iter().map(|k| w.pay(zone, k, k, 100_000)).collect();
            let m = w.made(zone, 0, &txs);
            both.push(w.sent(&m, &w.turn(zone)));
        }
        if let Err(e) = w.main.ledger.check_tx(&both[0]) {
            break e;
        }
        let (_, refused) = w.main.build(MIN_BLOCK_MS, &both);
        if let Some((_, e)) = refused.into_iter().next() {
            break e;
        }
        w.block(&both);
        blocks += 1;
        assert!(blocks < 20);
    };
    assert_eq!(why, Error::BlockFull("steps of zones"));
    assert!(why.is_temporary());
    let m = w.made(q, MAX_TAKEN, &[]);
    let tx = w.sent(&m, &w.turn(q));
    w.main.ledger.check_tx(&tx).unwrap();
    // It fills up again with time.
    w.block(&[]);
    assert_eq!(w.look(|v| MainSide::room(v)).unwrap(), MAX_ROOM);
}
