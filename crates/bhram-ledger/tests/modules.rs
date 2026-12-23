//! The extension interface, driven by a small honest module and by one
//! that tries to cheat the ledger.
mod common;
use bhram_core::*;
use bhram_ledger::module::*;
use bhram_ledger::params::*;
use bhram_ledger::{Error, Genesis, Ledger, ModuleProof, Parent, Result, Why};
use common::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Kind 40: deposit for an owner. 41: the owner takes it out; the fee
/// may come from the bucket. 42: "evidence". Anything left for two
/// epochs is paid back by `on_epoch`.
#[derive(Default)]
struct Vault {
    /// Set to make it misbehave.
    fault: AtomicU32,
    proofs: AtomicU32,
}
const PAY_TWICE: u32 = 1;
const FORGET: u32 = 2;
const FAIL_IN_BLOCK: u32 = 3;
/// Does the expensive work of a deposit, then refuses it.
const REFUSE: u32 = 4;

struct Rec(OwnerCommit, u64, u64);
impl Encode for Rec {
    fn encode(&self, o: &mut Vec<u8>) {
        self.0.encode(o);
        self.1.encode(o);
        self.2.encode(o);
    }
}
impl Decode for Rec {
    const MAX_BYTES: usize = 48;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self(Decode::decode(r)?, r.u64()?, r.u64()?))
    }
}

impl Module for Vault {
    fn id(&self) -> ModuleId {
        ModuleId::Offline
    }
    fn version(&self) -> u16 {
        1
    }
    fn kinds(&self) -> &[u8] {
        &[40, 41, 42, 43]
    }
    fn takes_proof(&self, kind: u8) -> bool {
        kind == 43
    }
    fn quote(&self, v: &View<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<Quote> {
        Ok(match kind {
            40 => Quote {
                verify_units: 100,
                deposit: Amount::from_bytes(body)?,
                ..Quote::default()
            },
            41 => {
                let id = Hash32::from_bytes(body)?;
                let r: Rec = v.store().read(&id)?.ok_or(Error::UnknownRecord)?;
                Quote {
                    release: Amount::from_micro(r.1)?,
                    ..Quote::default()
                }
            }
            43 => Quote::default(),
            _ => Quote {
                evidence: true,
                verify_units: 1,
                ..Quote::default()
            },
        })
        .inspect(|_| assert!(tx.payload.absorbs().is_zero()))
    }
    fn apply(&self, cx: &mut Cx<'_>, tx: &Tx, kind: u8, body: &[u8]) -> Result<()> {
        self.proofs.fetch_add(1, Ordering::Relaxed);
        if self.fault.load(Ordering::Relaxed) == REFUSE && kind == 40 {
            return Err(Error::Module("no".into()));
        }
        match kind {
            40 => {
                let amount = Amount::from_bytes(body)?;
                let owner = cx.spent().first().ok_or(Error::NotOwner)?.owner;
                let r = Rec(owner, amount.micro(), cx.epoch());
                if self.fault.load(Ordering::Relaxed) != FORGET {
                    cx.store_mut().write(Hash32(tx.hash().0), &r)?;
                }
            }
            41 => {
                let id = Hash32::from_bytes(body)?;
                let r: Rec = cx.store().read(&id)?.ok_or(Error::UnknownRecord)?;
                if !cx.signed_by(&r.0) {
                    return Err(Error::NotOwner);
                }
                cx.store_mut().delete(&id);
                if self.fault.load(Ordering::Relaxed) == PAY_TWICE {
                    cx.pay(r.0, Amount::from_micro(r.1)?)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn on_block(&self, _: &mut Cx<'_>) -> Result<()> {
        if self.fault.load(Ordering::Relaxed) == FAIL_IN_BLOCK {
            return Err(Error::Module("stop".into()));
        }
        Ok(())
    }
    fn on_epoch(&self, cx: &mut Cx<'_>) -> Result<()> {
        let old: Vec<(Hash32, Rec)> = cx
            .store()
            .iter()
            .map(|(k, v)| Ok((*k, Rec::from_bytes(v)?)))
            .collect::<Result<_>>()?;
        for (k, r) in old {
            if r.2 + 2 <= cx.epoch() {
                cx.store_mut().delete(&k);
                // A tenth burned, a tenth insured, the rest back.
                let tenth = Amount::from_micro(r.1 / 10)?;
                cx.burn(tenth)?;
                cx.to_insurance(tenth)?;
                cx.pay(r.0, Amount::from_micro(r.1 - 2 * (r.1 / 10))?)?;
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

fn chain() -> (Chain, Arc<Vault>) {
    let vault = Arc::new(Vault::default());
    let mut c = Chain::new(4, 5 * HEARTBEAT_MS);
    c.genesis.modules = vec![ModuleVersion::of(vault.as_ref())];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![vault.clone()]).unwrap();
    (c, vault)
}
fn module(kind: u8, body: Vec<u8>) -> Payload {
    Payload::Module { kind, body }
}
/// Deposit `n` micro from the first note of `w`.
fn deposit(c: &Chain, w: &KeyPair, n: u64) -> Tx {
    let note = c.ledger.notes_of(&w.commit())[0].clone();
    let left = note.value.micro() - n - MIN_FEE_MICRO;
    c.signed(
        module(40, amt(n).to_bytes()),
        vec![note.id],
        vec![(w.commit(), left)],
        MIN_FEE_MICRO,
        &[w],
    )
}
fn take(c: &Chain, w: &KeyPair, id: Hash32, n: u64, fee: u64) -> Tx {
    c.signed(
        module(41, id.to_bytes()),
        vec![],
        vec![(w.commit(), n - fee)],
        fee,
        &[w],
    )
}

#[test]
fn money_goes_in_and_out_and_everything_still_adds_up() {
    let (mut c, _) = chain();
    let a = key(3, 0);
    c.fund(&a, 2);
    let tx = deposit(&c, &a, 5_000_000);
    let id = Hash32(tx.hash().0);
    let root = c.ledger.state_root();
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_ne!(c.ledger.state_root(), root);
    assert_eq!(c.ledger.module(ModuleId::Offline).unwrap().0, 5_000_000);
    assert_eq!(
        c.ledger.supply().modules,
        vec![(ModuleId::Offline, 5_000_000)]
    );
    // Anyone can check the record from a final header alone.
    let head = c.blocks.last().unwrap().0.header.clone();
    let proof = c.ledger.prove_module(ModuleId::Offline, &id).unwrap();
    let bytes = proof.to_bytes();
    let got = ModuleProof::from_bytes(&bytes).unwrap();
    let rec = Rec::from_bytes(got.verify(&head.state_root).unwrap()).unwrap();
    assert_eq!((rec.0, rec.1), (a.commit(), 5_000_000));
    assert!(got.verify(&root).is_err(), "not in the state before");
    for i in 0..bytes.len() {
        let mut bad = bytes.clone();
        bad[i] ^= 1 << (i % 8);
        if let Ok(p) = ModuleProof::from_bytes(&bad) {
            assert!(p.verify(&head.state_root).is_err(), "byte {i}");
        }
    }
    // No public input: the fee comes out of the bucket.
    let before = c.balance(&a);
    let tx = take(&c, &a, id, 5_000_000, 2_000);
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(c.balance(&a), before + 5_000_000 - 2_000);
    assert_eq!(c.why(&tx), Error::UnknownRecord);
}

#[test]
fn nobody_gets_free_or_unbounded_verification() {
    let (mut c, v) = chain();
    let a = key(3, 0);
    c.fund(&a, 5);
    let tx = deposit(&c, &a, 1_000_000);
    let id = Hash32(tx.hash().0);
    c.block(MIN_BLOCK_MS, &[tx]);
    let done = v.proofs.load(Ordering::Relaxed);
    // No fee; claims more than it brings; more than the bucket holds.
    let free = take(&c, &a, id, 1_000_000, 0);
    let greedy = take(&c, &a, id, 1_500_000, 2_000);
    let mut signed_free = c.signed(module(42, vec![]), vec![], vec![], 0, &[&a]);
    assert!(matches!(c.why(&free), Error::Core(_)));
    assert_eq!(c.why(&greedy), Error::Unbalanced);
    assert!(matches!(c.why(&signed_free), Error::Module(_)));
    assert_eq!(
        v.proofs.load(Ordering::Relaxed),
        done,
        "refused before any proof work"
    );

    // Free evidence: four in a block, the rest waits.
    signed_free.signers.clear();
    let many: Vec<Tx> = (0..6)
        .map(|i| c.signed(module(42, vec![i]), vec![], vec![], 0, &[]))
        .collect();
    let (b, refused) = c.build(MIN_BLOCK_MS, &many);
    assert_eq!(
        (b.unwrap().txs.len(), refused.len()),
        (MAX_FREE_MODULE_TXS as usize, 0)
    );

    // Three deposits use up the proof budget of 300.
    let notes = c.ledger.notes_of(&a.commit());
    let four: Vec<Tx> = notes[..4]
        .iter()
        .map(|n| {
            let left = n.value.micro() - 10_000 - MIN_FEE_MICRO;
            c.signed(
                module(40, amt(10_000).to_bytes()),
                vec![n.id],
                vec![(a.commit(), left)],
                MIN_FEE_MICRO,
                &[&a],
            )
        })
        .collect();
    let (b, refused) = c.build(MIN_BLOCK_MS, &four);
    assert_eq!((b.unwrap().txs.len(), refused.len()), (3, 0));
}

#[test]
fn refused_work_cannot_stall_a_proposer() {
    let (mut c, v) = chain();
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 9);
    c.fund(&b, 1);
    let many: Vec<_> = (10..18).map(|i| key(3, i)).collect();
    let gifts: Vec<Tx> = many.iter().map(|k| c.faucet(k, bhram(1))).collect();
    c.block(MIN_BLOCK_MS, &gifts);
    let val = key(1, 3);
    // Two different blocks of one height, signed by validator 3.
    let double = c.double(&val, c.ledger.height());
    let ask = |k: &KeyPair, n: &Note| {
        let left = n.value.micro() - 10_000 - MIN_FEE_MICRO;
        c.signed(
            module(40, amt(10_000).to_bytes()),
            vec![n.id],
            vec![(k.commit(), left)],
            MIN_FEE_MICRO,
            &[k],
        )
    };
    let notes = |k: &KeyPair| c.ledger.notes_of(&k.commit());
    let one: Vec<Tx> = notes(&a)[..8].iter().map(|n| ask(&a, n)).collect();
    let mut txs: Vec<Tx> = many.iter().map(|k| ask(k, &notes(k)[0])).collect();
    let payment = c.pay(&b, &a, 5);
    txs.extend([payment.clone(), double.clone()]);
    v.fault.store(REFUSE, Ordering::Relaxed);
    let done = v.proofs.load(Ordering::Relaxed);
    // One sender is held back after its first refusal, others are not.
    let (_, refused) = c.build(MIN_BLOCK_MS, &one);
    assert_eq!(v.proofs.swap(done, Ordering::Relaxed) - done, 1);
    assert_eq!(refused.len(), 1);
    let (block, refused) = c.build(MIN_BLOCK_MS, &txs);
    // 100 units each: the fourth passes the limit of 300, the other
    // four are not tried and stay in the pool.
    assert_eq!(v.proofs.load(Ordering::Relaxed) - done, 4);
    assert_eq!(refused.len(), 4);
    assert_eq!(block.unwrap().txs, vec![payment, double]);
}

#[test]
fn a_faulty_module_cannot_create_a_coin() {
    let (mut c, v) = chain();
    let a = key(3, 0);
    c.fund(&a, 2);
    let tx = deposit(&c, &a, 4_000_000);
    let id = Hash32(tx.hash().0);
    c.block(MIN_BLOCK_MS, &[tx]);
    let before = c.ledger.snapshot();

    v.fault.store(PAY_TWICE, Ordering::Relaxed);
    let tx = take(&c, &a, id, 4_000_000, 1_000);
    assert!(c.ledger.check_tx(&tx).is_err());
    assert_eq!(c.ledger.snapshot(), before, "nothing half done");
    // It fails at its own work: it stops, and everybody else goes on.
    v.fault.store(FAIL_IN_BLOCK, Ordering::Relaxed);
    let good = c.pay(&a, &key(3, 1), 5);
    let (b, refused) = c.build(MIN_BLOCK_MS, &[good]);
    assert!(refused.is_empty());
    let parent = c.sigs();
    let (after, _) = c
        .ledger
        .after_block(&b.unwrap(), Parent::Signed(parent.as_ref()))
        .unwrap();
    assert_eq!(after.stop_of(ModuleId::Offline).unwrap().why, Why::Failed);
    assert_eq!(after.module(ModuleId::Offline).unwrap().0, 4_000_000);
    after.audit().unwrap();

    // Losing track of its own records is found by the audit.
    v.fault.store(FORGET, Ordering::Relaxed);
    let tx = deposit(&c, &a, 1_000_000);
    let (b, _) = c.build(MIN_BLOCK_MS, &[tx]);
    let (after, _) = c
        .ledger
        .after_block(&b.unwrap(), Parent::Signed(c.sigs().as_ref()))
        .unwrap();
    assert!(matches!(after.audit(), Err(Error::Supply(_))));
}

#[test]
fn epochs_reach_modules_and_snapshots_keep_them() {
    let (mut c, v) = chain();
    let a = key(3, 0);
    c.fund(&a, 1);
    let tx = deposit(&c, &a, 10_000_000);
    c.block(MIN_BLOCK_MS, &[tx]);
    let bytes = c.ledger.snapshot();
    let head = c.blocks.last().unwrap().0.header.clone();
    let l = Ledger::restore_with(&c.genesis, vec![v.clone()], &bytes, &head).unwrap();
    assert_eq!(l.module(ModuleId::Offline).unwrap().0, 10_000_000);
    assert!(
        Ledger::restore(&c.genesis, &bytes, &head).is_err(),
        "not without the module"
    );

    let (burned, balance) = (c.ledger.supply().burned, c.balance(&a));
    let mut made = Vec::new();
    while c.ledger.epoch() < 2 {
        made = c.beat().module_notes;
    }
    assert_eq!(made.len(), 1);
    assert_eq!(c.balance(&a), balance + 8_000_000);
    assert!(c.ledger.supply().burned >= burned + 1_000_000);
    assert_eq!(c.ledger.module(ModuleId::Offline).unwrap().0, 0);
}

#[test]
fn another_set_of_modules_is_another_chain() {
    let (c, v) = chain();
    let mut plain = c.genesis.clone();
    plain.modules.clear();
    assert_ne!(plain.hash(), c.genesis.hash());
    let mut newer = c.genesis.clone();
    newer.modules[0].version = 2;
    assert_ne!(newer.hash(), c.genesis.hash());
    assert!(Ledger::genesis(&c.genesis).is_err());
    assert!(Ledger::genesis_with(&plain, vec![v.clone()]).is_err());
    assert!(Ledger::genesis_with(&newer, vec![v]).is_err());
    // A network without modules does not know the kind.
    let c = Chain::new(1, 5 * HEARTBEAT_MS);
    let tx = c.signed(module(42, vec![]), vec![], vec![], 0, &[]);
    assert_eq!(c.why(&tx), Error::Core(CoreError::UnknownTxKind(42)));
}

/// Same module, other settings: another network, and a node with the
/// wrong ones does not start.
#[test]
fn settings_are_part_of_the_genesis() {
    struct Tuned(Vec<u8>);
    impl Module for Tuned {
        fn id(&self) -> ModuleId {
            ModuleId::Offline
        }
        fn version(&self) -> u16 {
            1
        }
        fn params(&self) -> Vec<u8> {
            self.0.clone()
        }
        fn kinds(&self) -> &[u8] {
            &[40]
        }
        fn quote(&self, _: &View<'_>, _: &Tx, _: u8, _: &[u8]) -> Result<Quote> {
            Ok(Quote::default())
        }
        fn apply(&self, _: &mut Cx<'_>, _: &Tx, _: u8, _: &[u8]) -> Result<()> {
            Ok(())
        }
        fn held(&self, _: &Store) -> Result<u128> {
            Ok(0)
        }
    }
    let with = |p: Vec<u8>| {
        let mut g = Chain::new(4, 5 * HEARTBEAT_MS).genesis;
        g.modules = vec![ModuleVersion::of(&Tuned(p))];
        g
    };
    let (on, off) = (with(vec![1]), with(vec![0]));
    assert_ne!(on.hash(), off.hash());
    assert_eq!(Genesis::from_bytes(&on.to_bytes()).unwrap(), on);
    assert!(Ledger::genesis_with(&on, vec![Arc::new(Tuned(vec![1]))]).is_ok());
    assert!(matches!(
        Ledger::genesis_with(&on, vec![Arc::new(Tuned(vec![0]))]),
        Err(Error::Genesis(_))
    ));
    let big = with(vec![0; MAX_PARAMS_BYTES + 1]);
    assert!(big.validate().is_err());
    assert!(Genesis::from_bytes(&big.to_bytes()).is_err());
}

/// The proof stands outside the id, so only a kind that asks for one may
/// carry one, and a kind that asks may not come without.
#[test]
fn a_proof_only_where_the_module_wants_one() {
    use bhram_core::ModuleProof as Proof;
    let (mut c, _) = chain();
    let (w, z) = (key(3, 0), key(3, 1));
    c.fund(&w, 1);
    c.fund(&z, 1);
    let no = Error::Module("a proof is missing or not wanted".into());
    let plain = deposit(&c, &z, 5_000);
    let mut waste = plain.clone();
    waste.proof = Proof::Raw(vec![7; 9]);
    assert_eq!(waste.hash(), plain.hash());
    assert_eq!(c.why(&waste), no);
    let bare = c.act(&w, module(43, vec![]), &[], &[]);
    assert_eq!(c.why(&bare), no);
    let mut good = bare.clone();
    good.proof = Proof::Raw(vec![7; 9]);
    let mut dropped = good.clone();
    dropped.proof = good.proof.pruned();
    assert!(matches!(c.why(&dropped), Error::Core(_)));
    let r = c.block(MIN_BLOCK_MS, &[good, plain]);
    assert_eq!(r.txs.len(), 2);
}

// ---- money between modules ----

/// Kind 44: send this many micro of a record to the other module, by
/// `data`. As a receiver: keeps it, unless `data` says otherwise.
struct Desk(ModuleId, &'static [u8]);
fn other(id: ModuleId) -> ModuleId {
    match id {
        ModuleId::PrivatePool => ModuleId::Zones,
        _ => ModuleId::PrivatePool,
    }
}
const TILL: Hash32 = Hash32([1; 32]);
fn till(s: &Store) -> Result<u64> {
    Ok(s.read::<Amount>(&TILL)?.map_or(0, |a| a.micro()))
}
impl Module for Desk {
    fn id(&self) -> ModuleId {
        self.0
    }
    fn version(&self) -> u16 {
        1
    }
    fn kinds(&self) -> &[u8] {
        self.1
    }
    fn quote(&self, _: &View<'_>, _: &Tx, _: u8, body: &[u8]) -> Result<Quote> {
        let deposit = Amount::from_bytes(body.get(..8).ok_or(Error::UnknownRecord)?)?;
        Ok(Quote {
            deposit,
            ..Quote::default()
        })
    }
    fn apply(&self, cx: &mut Cx<'_>, _: &Tx, _: u8, body: &[u8]) -> Result<()> {
        let amount = Amount::from_bytes(&body[..8])?;
        let sent = cx.send_to(other(self.0), amount, &body[8..]);
        match body.get(8) {
            // Swallows the refusal and keeps the money itself.
            Some(b'k') => {
                assert!(sent.is_err());
                let sum = Amount::from_micro(till(cx.store())? + amount.micro())?;
                cx.store_mut().write(TILL, &sum)
            }
            _ => sent,
        }
    }
    fn receive(&self, cx: &mut Cx<'_>, from: ModuleId, amount: Amount, data: &[u8]) -> Result<()> {
        assert_eq!(from, other(self.0));
        let sum = Amount::from_micro(till(cx.store())? + amount.micro())?;
        cx.store_mut().write(TILL, &sum)?;
        match data.first() {
            Some(b'r' | b'k') => {
                // Changes everything it can reach, then refuses.
                cx.to_insurance(amount)?;
                Err(Error::Module("no".into()))
            }
            Some(b'b') => cx.send_to(from, amount, b""),
            // Forgets to write down a part of it.
            Some(b'f') => cx.store_mut().write(TILL, &Amount::from_micro(1)?),
            _ => Ok(()),
        }
    }
    fn held(&self, s: &Store) -> Result<u128> {
        till(s).map(u128::from)
    }
}

#[test]
fn money_moves_between_modules_whole_or_not_at_all() {
    let mods: Vec<Arc<dyn Module>> = vec![
        Arc::new(Desk(ModuleId::PrivatePool, &[32])),
        Arc::new(Desk(ModuleId::Zones, &[48])),
    ];
    let mut c = Chain::new(4, 5 * HEARTBEAT_MS);
    c.genesis.modules = mods.iter().map(|m| ModuleVersion::of(m.as_ref())).collect();
    c.ledger = Ledger::genesis_with(&c.genesis, mods).unwrap();
    let w = key(3, 0);
    c.fund(&w, 1);
    let send = |c: &Chain, how: &[u8]| {
        let mut body = amt(7_000).to_bytes();
        body.extend_from_slice(how);
        let note = c.ledger.notes_of(&w.commit())[0].clone();
        let left = note.value.micro() - 7_000 - MIN_FEE_MICRO;
        let outs = vec![(w.commit(), left)];
        c.signed(module(32, body), vec![note.id], outs, MIN_FEE_MICRO, &[&w])
    };
    let held = |c: &Chain, id| c.ledger.module(id).unwrap().0;
    let tx = send(&c, b"");
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(held(&c, ModuleId::PrivatePool), 0);
    assert_eq!(held(&c, ModuleId::Zones), 7_000);
    // Refused: the transaction fails and nothing has moved.
    assert_eq!(c.why(&send(&c, b"r")), Error::Module("no".into()));
    // Money cannot be sent back into a module that is still at work.
    assert!(matches!(c.why(&send(&c, b"b")), Error::Module(_)));
    // Refused, but the sender goes on: all of it is still there, and the
    // insurance the receiver touched is untouched.
    let insured = c.ledger.supply().insurance;
    let tx = send(&c, b"k");
    c.block(MIN_BLOCK_MS, &[tx]);
    assert_eq!(held(&c, ModuleId::PrivatePool), 7_000);
    assert_eq!(held(&c, ModuleId::Zones), 7_000);
    assert_eq!(c.ledger.supply().insurance, insured);
    // A receiver that loses track is found by the audit, not by users.
    let tx = send(&c, b"f");
    let (b, _) = c.build(MIN_BLOCK_MS, &[tx]);
    let mut l = c.ledger.clone();
    let sigs = c.sigs();
    l.apply_block(&b.unwrap(), Parent::Signed(sigs.as_ref()))
        .unwrap();
    assert!(matches!(l.audit(), Err(Error::Supply(_))));
}
