//! New rules by vote, modules that stop, traps, exits at a rate, and the
//! way back, in a real chain with real signatures.
mod common;
use bhram_core::*;
use bhram_law::rules::*;
use bhram_ledger::module::*;
use bhram_ledger::params::*;
use bhram_ledger::rules::TRAP_REWARD_PART;
use bhram_ledger::{Error, Ledger, Parent, Result, RulesProof, Why};
use common::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Kind 40 puts money in for a signer, 41 takes a record out through the
/// outputs, 42 pays it by the module, 43 gives it up. A trap opens with the claimant's name
/// backwards: this chest is broken by whoever knows that.
struct Chest {
    version: u16,
    settings: Vec<u8>,
    exits: &'static [u8],
    fault: AtomicU32,
}
const FINE: u32 = 0;
const FAILS: u32 = 1;
const EATS: u32 = 2;
const FORGETS: u32 = 3;
const DROPS: u32 = 4;
fn chest(version: u16, fault: u32) -> Arc<Chest> {
    Arc::new(Chest {
        version,
        settings: vec![],
        exits: &[41, 42],
        fault: AtomicU32::new(fault),
    })
}
struct Rec(OwnerCommit, u64);
impl Encode for Rec {
    fn encode(&self, o: &mut Vec<u8>) {
        self.0.encode(o);
        self.1.encode(o);
    }
}
impl Decode for Rec {
    const MAX_BYTES: usize = 40;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self(Decode::decode(r)?, r.u64()?))
    }
}
fn backwards(who: &OwnerCommit) -> Vec<u8> {
    who.0.iter().rev().copied().collect()
}
impl Chest {
    fn is(&self, fault: u32) -> bool {
        self.fault.load(Ordering::Relaxed) == fault
    }
}
impl Module for Chest {
    fn id(&self) -> ModuleId {
        ModuleId::Offline
    }
    fn version(&self) -> u16 {
        self.version
    }
    fn params(&self) -> Vec<u8> {
        self.settings.clone()
    }
    fn kinds(&self) -> &[u8] {
        &[40, 41, 42, 43]
    }
    fn exits(&self) -> &[u8] {
        self.exits
    }
    fn tuned(&self, settings: &[u8]) -> Option<Arc<dyn Module>> {
        Some(Arc::new(Self {
            version: self.version,
            settings: settings.to_vec(),
            exits: self.exits,
            fault: AtomicU32::new(FINE),
        }))
    }
    /// Reads its neighbours' records.
    fn take_over(&self, cx: &mut Cx<'_>, from: u16) -> Result<()> {
        if self.is(EATS) {
            cx.burn(amt(1))?;
        }
        if self.is(DROPS) {
            // Money kept right, the record gone: the sums see nothing.
            let first = cx.store().iter().next().map(|(k, v)| (*k, v.to_vec()));
            if let Some((k, v)) = first {
                cx.store_mut().delete(&k);
                cx.store_mut().put(Hash32([9; 32]), v)?;
            }
        }
        if from.abs_diff(self.version) > 1 {
            return Err(Error::Module("too far".into()));
        }
        Ok(())
    }
    fn trap_units(&self) -> Option<u32> {
        Some(5)
    }
    fn trap(&self, _: &GenesisHash, claimant: &OwnerCommit, proof: &[u8]) -> Result<()> {
        if proof == backwards(claimant) {
            Ok(())
        } else {
            Err(Error::Module("this proves nothing".into()))
        }
    }
    fn quote(&self, v: &View<'_>, _: &Tx, kind: u8, body: &[u8]) -> Result<Quote> {
        if kind == 40 {
            return Ok(Quote {
                deposit: Amount::from_bytes(body)?,
                ..Quote::default()
            });
        }
        let r: Rec = v
            .store()
            .read(&Hash32::from_bytes(body)?)?
            .ok_or(Error::UnknownRecord)?;
        Ok(Quote {
            release: amt(if kind == 41 { r.1 } else { 0 }),
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
        if kind == 40 {
            let owner = *tx.signer_commits().first().ok_or(Error::NotOwner)?;
            if !cx.signed(&owner) {
                return Err(Error::NotOwner);
            }
            let r = Rec(owner, Amount::from_bytes(body)?.micro());
            return cx.store_mut().write(Hash32(tx.hash().0), &r);
        }
        let id = Hash32::from_bytes(body)?;
        let r: Rec = cx.store().read(&id)?.ok_or(Error::UnknownRecord)?;
        if !cx.signed_by(&r.0) {
            return Err(Error::NotOwner);
        }
        cx.store_mut().delete(&id);
        if kind == 42 {
            cx.pay(r.0, amt(r.1))?;
        }
        if kind == 43 {
            cx.burn(amt(r.1 / 2))?;
            cx.to_insurance(amt(r.1 - r.1 / 2))?;
        }
        Ok(())
    }
    fn on_block(&self, cx: &mut Cx<'_>) -> Result<()> {
        if self.is(FAILS) {
            return Err(Error::Module("broken".into()));
        }
        if self.is(FORGETS) {
            let first = cx.store().iter().next().map(|(k, _)| *k);
            if let Some(k) = first {
                cx.store_mut().delete(&k);
            }
        }
        Ok(())
    }
    fn held(&self, s: &Store) -> Result<u128> {
        s.iter()
            .map(|(_, v)| Ok(u128::from(Rec::from_bytes(v)?.1)))
            .sum()
    }
}
const ME: ModuleId = ModuleId::Offline;

/// Four validators, one epoch a day.
fn chain(first: Arc<Chest>, later: Vec<Arc<dyn Module>>) -> Chain {
    let mut c = Chain::new(4, DAY_MS);
    c.genesis.modules = vec![ModuleVersion::of(first.as_ref())];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![first]).unwrap();
    c.ledger.learn(later);
    c
}
fn days(c: &mut Chain, n: u64) {
    for _ in 0..n {
        c.block(DAY_MS, &[]);
        let k = c.blocks.len();
        c.blocks.drain(..k - 1);
    }
}
fn put(c: &Chain, w: &KeyPair, n: Amount) -> Tx {
    let p = Payload::Module {
        kind: 40,
        body: n.to_bytes(),
    };
    let notes = c.ledger.notes_of(&w.commit());
    let have: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let left = have - n.micro() - MIN_FEE_MICRO;
    let out = if left > 0 {
        vec![(w.commit(), left)]
    } else {
        vec![]
    };
    let ids = notes.iter().map(|n| n.id).collect();
    c.signed(p, ids, out, MIN_FEE_MICRO, &[w])
}
fn take(c: &Chain, w: &KeyPair, id: Hash32, n: Amount) -> Tx {
    let p = Payload::Module {
        kind: 41,
        body: id.to_bytes(),
    };
    let out = vec![(w.commit(), n.micro() - MIN_FEE_MICRO)];
    c.signed(p, vec![], out, MIN_FEE_MICRO, &[w])
}
/// `n` wallets with 900 BHRAM each in the chest.
fn filled(c: &mut Chain, n: u8) -> Vec<(Arc<KeyPair>, Hash32)> {
    (0..n)
        .map(|i| {
            let w = key(3, i);
            c.fund(&w, 10);
            let tx = put(c, &w, bhram(900));
            let id = Hash32(tx.hash().0);
            c.block(MIN_BLOCK_MS, &[tx]);
            (w, id)
        })
        .collect()
}
fn now(c: &Chain) -> ModuleRule {
    c.ledger.rules().record.now[&(ME as u8)].clone()
}
fn change(c: &Chain, repair: bool, version: u16, settings: &[u8]) -> RuleChange {
    RuleChange {
        repair,
        steps: vec![Step {
            over: Some(now(c).hash()),
            to: ModuleRule {
                version,
                settings: settings.to_vec(),
                ..now(c)
            },
        }],
        text: Hash32([1; 32]),
        source: Hash32([2; 32]),
    }
}
fn publish(c: &Chain, w: &KeyPair, r: &RuleChange) -> Tx {
    let notes = c.ledger.notes_of(&w.commit());
    let have: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let ids = notes.iter().map(|n| n.id).collect();
    let out = vec![(w.commit(), have - params::RULES_FEE_MICRO)];
    let p = Payload::PublishRules(r.to_bytes());
    c.signed(p, ids, out, params::RULES_FEE_MICRO, &[w])
}
fn vote(c: &Chain, v: u8, rules: Hash32, ready: bool) -> Tx {
    let v = key(1, v);
    let p = Payload::RulesVote {
        validator: v.commit(),
        rules,
        ready,
    };
    c.signed(p, vec![], vec![], 0, &[&v])
}
/// Published, wanted by three of four, and carried to its day.
fn carry(c: &mut Chain, w: &KeyPair, r: &RuleChange) -> Hash32 {
    let hash = r.hash();
    let tx = publish(c, w, r);
    c.block(MIN_BLOCK_MS, &[tx]);
    let votes: Vec<Tx> = (0..3).map(|i| vote(c, i, hash, true)).collect();
    c.block(MIN_BLOCK_MS, &votes);
    let lane = r.lane();
    days(c, (lane.support_ms + lane.notice_ms) / DAY_MS + 3);
    hash
}
fn trap(c: &Chain, who: &KeyPair, proof: Vec<u8>) -> Tx {
    let claim = TrapClaim {
        module: ME as u8,
        claimant: who.commit(),
        proof,
    };
    let p = Payload::TrapClaim(Box::new(claim));
    c.signed(p, vec![], vec![], 0, &[])
}

#[test]
fn new_rules_come_by_vote_and_notice_and_nobody_pushes_them() {
    let mut c = chain(chest(1, FINE), vec![chest(2, FINE)]);
    let w = filled(&mut c, 1);
    let author = key(6, 0);
    c.fund(&author, 1);
    days(&mut c, 2);
    let r = change(&c, false, 2, b"");
    let hash = r.hash();
    assert_eq!(
        c.why(&vote(&c, 0, hash, true)),
        Error::Rules("no such change")
    );
    let tx = publish(&c, &author, &r);
    c.block(MIN_BLOCK_MS, &[tx]);
    // Exactly half wants it, for longer than needed: nothing happens.
    let two = [vote(&c, 0, hash, true), vote(&c, 1, hash, true)];
    c.block(MIN_BLOCK_MS, &two);
    assert_eq!(c.why(&two[0]), Error::Rules("one vote an epoch"));
    days(&mut c, 20);
    assert_eq!(c.ledger.rules().record.coming, vec![]);
    // The third makes it more than two thirds. It is not ready yet.
    let third = vote(&c, 2, hash, false);
    c.block(MIN_BLOCK_MS, &[third]);
    let since = c.ledger.time_ms();
    while c.ledger.rules().record.coming.is_empty() {
        days(&mut c, 1);
    }
    let from = c.ledger.rules().record.coming[0].from_ms;
    assert!(from - since >= NORMAL.support_ms + NORMAL.notice_ms);
    assert!(from - since <= NORMAL.support_ms + NORMAL.notice_ms + 2 * DAY_MS);
    // A wallet with a header alone can warn its owner.
    let head = c.blocks.last().unwrap().0.header.clone();
    let proof = c.ledger.prove_rules().unwrap();
    let proof = RulesProof::from_bytes(&proof.to_bytes()).unwrap();
    assert_eq!(proof.verify(&head.state_root).unwrap().coming[0].from_ms, from);
    assert!(proof.verify(&Hash32([1; 32])).is_err());
    // The day comes and only half is ready: the old rules go on.
    while c.ledger.time_ms() < from + 2 * DAY_MS {
        days(&mut c, 1);
    }
    assert_eq!(now(&c).version, 1);
    let third = vote(&c, 2, hash, true);
    c.block(MIN_BLOCK_MS, &[third]);
    days(&mut c, 8);
    assert_eq!(now(&c).version, 2);
    let record = &c.ledger.rules().record;
    assert!(record.coming.is_empty() && record.trial.is_some());
    assert!(c.ledger.rules().proposals.is_empty());
    // The money is where it was, and leaves as before.
    let (owner, id) = &w[0];
    let before = c.balance(owner);
    let tx = take(&c, owner, *id, bhram(900));
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.balance(owner), before + bhram(900).micro() - MIN_FEE_MICRO);
}

#[test]
fn support_that_breaks_off_counts_from_the_start_again() {
    let mut c = chain(chest(1, FINE), vec![chest(2, FINE)]);
    let author = key(6, 0);
    c.fund(&author, 1);
    days(&mut c, 2);
    let r = change(&c, false, 2, b"");
    let tx = publish(&c, &author, &r);
    c.block(MIN_BLOCK_MS, &[tx]);
    let votes: Vec<Tx> = (0..3).map(|i| vote(&c, i, r.hash(), true)).collect();
    c.block(MIN_BLOCK_MS, &votes);
    days(&mut c, 13);
    let back = vote(&c, 1, Hash32::default(), false);
    c.block(MIN_BLOCK_MS, &[back]);
    days(&mut c, 2);
    assert_eq!(c.ledger.rules().proposals[&r.hash()].since_ms, None);
    let again = vote(&c, 1, r.hash(), true);
    c.block(MIN_BLOCK_MS, &[again]);
    days(&mut c, 13);
    assert!(c.ledger.rules().record.coming.is_empty());
    days(&mut c, 3);
    assert_eq!(c.ledger.rules().record.coming.len(), 1);
    // A snapshot carries votes, dates and all.
    let head = &c.blocks.last().unwrap().0.header;
    let have: Vec<Arc<dyn Module>> = vec![chest(1, FINE)];
    let copy = Ledger::restore_with(&c.genesis, have, &c.ledger.snapshot(), head).unwrap();
    assert_eq!(copy.rules(), c.ledger.rules());
    // Nobody but a validator votes.
    let p = Payload::RulesVote {
        validator: key(1, 9).commit(),
        rules: r.hash(),
        ready: true,
    };
    let tx = c.signed(p, vec![], vec![], 0, &[&key(1, 9)]);
    assert_eq!(c.why(&tx), Error::UnknownValidator);
}

#[test]
fn an_opened_trap_pays_the_finder_and_stops_the_module_at_once() {
    let mut c = chain(chest(1, FINE), vec![]);
    let w = filled(&mut c, 2);
    let (finder, copycat) = (key(6, 1), key(6, 2));
    c.fund(&copycat, 1);
    // Fees have filled the insurance pool a little.
    days(&mut c, 2);
    let pool = c.ledger.supply().insurance;
    assert!(pool > 0);
    assert!(matches!(
        c.why(&trap(&c, &finder, vec![1; 32])),
        Error::Module(_)
    ));
    // Seen on its way and sent under another name: worth nothing.
    let stolen = trap(&c, &copycat, backwards(&finder.commit()));
    assert!(matches!(c.why(&stolen), Error::Module(_)));
    let open = trap(&c, &finder, backwards(&finder.commit()));
    let late = put(&c, &copycat, bhram(50));
    // In the same block nothing goes in after it.
    let (b, refused) = c.build(MIN_BLOCK_MS, &[open.clone(), late]);
    assert_eq!(refused.len(), 1);
    c.push(b.unwrap());
    assert_eq!(c.balance(&finder), pool / TRAP_REWARD_PART);
    assert_eq!(c.ledger.stop_of(ME).unwrap().why, Why::Trap);
    let twice = trap(&c, &copycat, backwards(&copycat.commit()));
    assert!(matches!(c.why(&twice), Error::Rules(_)), "one prize");
    // Out it goes, as always.
    let (owner, id) = &w[0];
    let before = c.balance(owner);
    let tx = take(&c, owner, *id, bhram(900));
    c.block(MIN_BLOCK_MS, &[tx]);
    assert!(c.balance(owner) > before);

    // The short way, 3 and 14 days, is open now.
    let r = change(&c, true, 1, b"");
    carry(&mut c, &copycat, &r);
    assert_eq!(c.ledger.stop_of(ME), None);
    let tx = put(&c, &copycat, bhram(50));
    c.block(MIN_BLOCK_MS, &[tx]);
    // A network that stands still after it goes back, and to the stop too.
    for _ in 0..KERNEL_BLOCKS {
        c.block(KERNEL_GAP_MS, &[]);
    }
    assert_eq!(c.ledger.stop_of(ME).unwrap().why, Why::Trap);
}

#[test]
fn the_short_way_is_only_for_a_module_that_stands_still() {
    let mut c = chain(chest(1, FINE), vec![chest(2, FINE)]);
    let author = key(6, 0);
    c.fund(&author, 1);
    days(&mut c, 2);
    let r = change(&c, true, 2, b"");
    assert!(matches!(
        c.why(&publish(&c, &author, &r)),
        Error::Rules(_)
    ));
}

/// The network does not stop with a module.
#[test]
fn a_failing_module_stops_itself_and_lets_its_money_out() {
    let m = chest(1, FINE);
    let mut c = chain(m.clone(), vec![]);
    let w = filled(&mut c, 1);
    m.fault.store(FAILS, Ordering::Relaxed);
    c.block(HEARTBEAT_MS, &[]);
    assert_eq!(c.ledger.stop_of(ME).unwrap().why, Why::Failed);
    let (owner, id) = &w[0];
    let tx = take(&c, owner, *id, bhram(900));
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(c.ledger.module(ME).unwrap().0, 0);

    // One that loses its records stops at the next count.
    let m = chest(1, FINE);
    let mut c = chain(m.clone(), vec![]);
    filled(&mut c, 1);
    m.fault.store(FORGETS, Ordering::Relaxed);
    let (b, _) = c.build(HEARTBEAT_MS, &[]);
    let sigs = c.sigs();
    let commit = c.commit_for(b.as_ref().unwrap());
    c.ledger
        .apply_block(b.as_ref().unwrap(), Parent::Signed(sigs.as_ref()))
        .unwrap();
    c.blocks.push((b.unwrap(), commit));
    let (b, _) = c.build(DAY_MS, &[]);
    let sigs = c.sigs();
    let commit = c.commit_for(b.as_ref().unwrap());
    c.ledger
        .apply_block(b.as_ref().unwrap(), Parent::Signed(sigs.as_ref()))
        .unwrap();
    c.blocks.push((b.unwrap(), commit));
    c.block(HEARTBEAT_MS, &[]);
    assert_eq!(c.ledger.stop_of(ME).unwrap().why, Why::Count);
    assert_eq!(c.ledger.module(ME).unwrap().0, bhram(900).micro());
}

/// A payment that was final under rules that were thrown out stays final.
#[test]
fn rules_that_fail_throw_themselves_out() {
    let bad = chest(2, FINE);
    let mut c = chain(chest(1, FINE), vec![bad.clone()]);
    let w = filled(&mut c, 2);
    days(&mut c, 2);
    let r = change(&c, false, 2, b"");
    let author = key(6, 0);
    c.fund(&author, 1);
    let hash = carry(&mut c, &author, &r);
    assert_eq!(now(&c).version, 2);
    let (owner, id) = &w[0];
    let tx = take(&c, owner, *id, bhram(900));
    c.block(MIN_BLOCK_MS, &[tx]);
    let paid = c.balance(owner);

    bad.fault.store(FAILS, Ordering::Relaxed);
    c.block(HEARTBEAT_MS, &[]);
    let record = &c.ledger.rules().record;
    assert_eq!((now(&c).version, record.thrown.clone()), (1, vec![hash]));
    assert_eq!(c.ledger.stop_of(ME), None, "the old ones run on");
    assert_eq!(c.balance(owner), paid);
    let (owner, id) = &w[1];
    let tx = take(&c, owner, *id, bhram(900));
    c.block(MIN_BLOCK_MS, &[tx]);
    // The same rules a second time: no.
    assert!(matches!(
        c.why(&publish(&c, &author, &r)),
        Error::Rules(_)
    ));
    // Others may follow, but not at once.
    let until = c.ledger.rules().record.cooling_until_ms;
    assert!(until > c.ledger.time_ms());
    let other = change(&c, false, 1, b"other");
    let tx = publish(&c, &author, &other);
    c.block(MIN_BLOCK_MS, &[tx]);
    days(&mut c, 1);
    let votes: Vec<Tx> = (0..3).map(|i| vote(&c, i, other.hash(), true)).collect();
    c.block(MIN_BLOCK_MS, &votes);
    days(&mut c, 20);
    assert_eq!(c.ledger.rules().proposals[&other.hash()].since_ms, None);
    days(&mut c, 12);
    let since = c.ledger.rules().proposals[&other.hash()].since_ms;
    assert!(since.is_some_and(|t| t >= until));
}

#[test]
fn a_network_that_new_rules_stopped_goes_back_after_36_kernel_blocks() {
    let mut c = chain(chest(1, FINE), vec![chest(2, FINE)]);
    days(&mut c, 2);
    let author = key(6, 0);
    c.fund(&author, 1);
    let r = change(&c, false, 2, b"");
    let hash = r.hash();
    let tx = publish(&c, &author, &r);
    c.block(MIN_BLOCK_MS, &[tx]);
    let votes: Vec<Tx> = (0..3).map(|i| vote(&c, i, hash, true)).collect();
    c.block(MIN_BLOCK_MS, &votes);
    while now(&c).version == 1 {
        days(&mut c, 1);
    }
    // One long pause, or many short ones, are no fault of the rules.
    c.block(DAY_MS, &[]);
    for _ in 0..KERNEL_BLOCKS + 1 {
        c.block(KERNEL_GAP_MS - 1, &[]);
    }
    // Nor do kernel blocks count that are not in a row.
    for _ in 0..KERNEL_BLOCKS - 1 {
        c.block(KERNEL_GAP_MS, &[]);
    }
    c.block(HEARTBEAT_MS, &[]);
    assert_eq!(now(&c).version, 2);
    // A kernel block takes no transaction, so none can hold it up.
    let height = c.ledger.height();
    let tx = c.pay(&author, &key(6, 1), 5);
    for i in 0..KERNEL_BLOCKS {
        assert_eq!(now(&c).version, 2, "{i}");
        let (b, _) = c.build(KERNEL_GAP_MS, std::slice::from_ref(&tx));
        let b = b.unwrap();
        assert!(b.txs.is_empty());
        c.push(b);
    }
    assert_eq!(now(&c).version, 1);
    let height_now = c.ledger.height();
    assert_eq!(height_now, height + u64::from(KERNEL_BLOCKS), "nothing is undone");
    assert_eq!(c.ledger.rules().record.thrown, vec![hash]);
}

#[test]
fn rules_that_close_an_exit_or_take_money_never_begin() {
    let closed = Arc::new(Chest {
        version: 2,
        settings: vec![],
        exits: &[41],
        fault: AtomicU32::new(FINE),
    });
    for bad in [closed, chest(2, EATS), chest(2, DROPS), chest(3, FINE)] {
        let version = bad.version;
        let mut c = chain(chest(1, FINE), vec![bad]);
        filled(&mut c, 1);
        days(&mut c, 2);
        let author = key(6, 0);
        c.fund(&author, 1);
        let r = change(&c, false, version, b"");
        let hash = carry(&mut c, &author, &r);
        assert_eq!(now(&c).version, 1);
        assert_eq!(c.ledger.rules().record.thrown, vec![hash]);
        assert_eq!(c.ledger.module(ME).unwrap().0, bhram(900).micro());
    }
}

/// Settings alone are pure data: every program that knows the version can
/// follow, and nothing is installed.
#[test]
fn new_settings_need_no_new_program() {
    let mut c = chain(chest(1, FINE), vec![]);
    let author = key(6, 0);
    c.fund(&author, 1);
    days(&mut c, 2);
    let r = change(&c, false, 1, b"slower");
    assert!(c.ledger.can_run(&r));
    carry(&mut c, &author, &r);
    assert_eq!(now(&c).settings, b"slower");
}

/// A program without the new rules stops there and says so. It does not
/// sign, and it does not call the others' block wrong.
#[test]
fn a_program_that_lacks_the_rules_stops_and_says_so() {
    let mut c = chain(chest(1, FINE), vec![chest(2, FINE)]);
    days(&mut c, 2);
    let author = key(6, 0);
    c.fund(&author, 1);
    let r = change(&c, false, 2, b"");
    let hash = r.hash();
    let tx = publish(&c, &author, &r);
    c.block(MIN_BLOCK_MS, &[tx]);
    let votes: Vec<Tx> = (0..3).map(|i| vote(&c, i, hash, true)).collect();
    c.block(MIN_BLOCK_MS, &votes);
    let mut old = c.ledger.clone();
    loop {
        // The same state in a program that knows version 1 only.
        let head = &c.blocks.last().unwrap().0.header;
        if now(&c).version == 1 {
            let have: Vec<Arc<dyn Module>> = vec![chest(1, FINE)];
            old = Ledger::restore_with(&c.genesis, have, &c.ledger.snapshot(), head).unwrap();
        }
        let sigs = c.sigs();
        c.block(DAY_MS, &[]);
        let b = &c.blocks.last().unwrap().0;
        let got = old.apply_block(b, Parent::Signed(sigs.as_ref()));
        if now(&c).version == 2 {
            assert!(!old.can_run(&r));
            assert_eq!(got.unwrap_err(), Error::OtherRules(hash));
            break;
        }
        got.unwrap();
    }
}

#[test]
fn exits_have_a_daily_rate_and_what_is_above_waits_its_turn() {
    let mut c = chain(chest(1, FINE), vec![]);
    let w = filled(&mut c, 3);
    // A fresh day, in the middle of an epoch or not.
    days(&mut c, 1);
    let had = 3 * bhram(900).micro();
    assert_eq!(c.ledger.exit_meter(ME).unwrap().had, had);
    let before: Vec<u64> = w.iter().map(|(k, _)| c.balance(k)).collect();
    // 2700 are in it; 1000 a day can leave. The first gets his 900 now.
    let txs: Vec<Tx> = w.iter().map(|(k, id)| take(&c, k, *id, bhram(900))).collect();
    let r = c.block(MIN_BLOCK_MS, &txs);
    assert_eq!(r.txs.len(), 3, "nobody is refused");
    assert_eq!(r.txs[1].created, vec![]);
    let net = bhram(900).micro() - MIN_FEE_MICRO;
    assert_eq!(c.balance(&w[0].0), before[0] + net);
    assert_eq!(c.balance(&w[1].0), before[1]);
    let waiting = c.ledger.waiting(ME);
    assert_eq!(waiting.len(), 2);
    assert_eq!((waiting[0].to, waiting[0].amount), (w[1].0.commit(), net));
    // The money is still in the bucket, and a snapshot knows whose it is.
    let head = &c.blocks.last().unwrap().0.header;
    let have: Vec<Arc<dyn Module>> = vec![chest(1, FINE)];
    let copy = Ledger::restore_with(&c.genesis, have, &c.ledger.snapshot(), head).unwrap();
    assert_eq!(copy.waiting(ME), waiting);
    // Every day the next 1000, in order, in parts if need be.
    for _ in 0..3 {
        let bucket = c.ledger.module(ME).unwrap().0;
        days(&mut c, 1);
        let left = bucket - c.ledger.module(ME).unwrap().0;
        assert!(left <= bhram_law::exit::FLOOR);
    }
    assert_eq!(c.ledger.waiting(ME), vec![]);
    for (i, (k, _)) in w.iter().enumerate() {
        assert_eq!(c.balance(k), before[i] + net);
    }
    assert_eq!(c.ledger.module(ME).unwrap().0, 0);
}

/// Everything a module and its rules can do, in any order, together with
/// bonds, stakes and cheaters. No honest block may break a law.
fn wild(seed: u64, blocks: usize) -> Chain {
    let mut r = Rng(seed);
    let mut c = chain(chest(1, FINE), vec![chest(2, FINE)]);
    let wallets: Vec<_> = (0..5).map(|i| key(3, i)).collect();
    for w in &wallets {
        c.fund(w, 10);
    }
    c.signers.extend((0..3).map(|i| key(5, i)));
    for _ in 0..blocks {
        let mut txs = Vec::new();
        for _ in 0..r.below(6) {
            let w = &wallets[r.below(5) as usize];
            let v = key(5, r.below(3) as u8);
            let have = c.balance(w);
            if have < 2 * params::RULES_FEE_MICRO {
                continue;
            }
            let part = 1 + r.below(have - params::RULES_FEE_MICRO);
            let recs: Vec<(Hash32, Rec)> = c
                .ledger
                .module_store(ME)
                .unwrap()
                .iter()
                .map(|(k, b)| (*k, Rec::from_bytes(b).unwrap()))
                .collect();
            let rec = recs.get(r.below(recs.len() as u64) as usize);
            let open: Vec<Hash32> = c.ledger.rules().proposals.keys().copied().collect();
            let mut votes = Vec::new();
            let tx = match (r.below(14), rec) {
                (0..=3, _) => put(&c, w, amt(part)),
                (4..=6, Some((id, x))) if x.1 > MIN_FEE_MICRO => {
                    let o = wallets.iter().find(|w| w.commit() == x.0).unwrap();
                    take(&c, o, *id, amt(x.1))
                }
                (7..=9, Some((id, x))) => {
                    let o = wallets.iter().find(|w| w.commit() == x.0).unwrap();
                    let p = Payload::Module {
                        kind: if r.below(4) == 0 { 43 } else { 42 },
                        body: id.to_bytes(),
                    };
                    c.act(o, p, &[], &[])
                }
                (10, _) if r.below(8) == 0 => trap(&c, w, backwards(&w.commit())),
                (10, _) => {
                    let repair = c.ledger.stop_of(ME).is_some();
                    let version = now(&c).version.max(1 + r.below(2) as u16);
                    let name = [r.below(9) as u8];
                    publish(&c, w, &change(&c, repair, version, &name))
                }
                (11, _) if !open.is_empty() => {
                    let h = open[r.below(open.len() as u64) as usize];
                    votes.extend((0..3).map(|i| vote(&c, i, h, true)));
                    c.double(&v, c.ledger.height())
                }
                (12, _) => c.bond(w, &v, amt(part)),
                (13, _) => {
                    let p = Payload::Stake {
                        owner: w.commit(),
                        amount: amt(part),
                    };
                    c.act(w, p, &[], &[])
                }
                _ => c.faucet(w, bhram(50)),
            };
            txs.extend(votes);
            txs.push(tx);
        }
        let gap = match r.below(6) {
            0 => KERNEL_GAP_MS + r.below(DAY_MS),
            1..=3 => HEARTBEAT_MS,
            _ => DAY_MS,
        };
        if let (Some(b), _) = c.build(gap, &txs) {
            c.push(b);
        }
        let n = c.blocks.len();
        c.blocks.drain(..n - 1);
    }
    c
}

#[test]
fn whatever_modules_and_rules_do_no_law_is_broken() {
    let (mut trapped, mut changed, mut waited) = (0, 0, 0);
    for seed in 0..12 {
        let c = wild(seed, 160);
        let record = &c.ledger.rules().record;
        trapped += usize::from(!record.stopped.is_empty());
        changed += usize::from(now(&c).settings != b"" || !record.thrown.is_empty());
        waited += usize::from(!c.ledger.waiting(ME).is_empty());
    }
    println!("at the end: stopped {trapped}, changed {changed}, waiting {waited}");
}

#[test]
#[ignore = "minutes on eight threads"]
fn many_wild_histories_break_no_law() {
    let next = std::sync::atomic::AtomicU64::new(100);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= 900 {
                    break;
                }
                let c = std::panic::catch_unwind(|| wild(seed, 200));
                assert!(c.is_ok(), "seed {seed}");
            });
        }
    });
}
