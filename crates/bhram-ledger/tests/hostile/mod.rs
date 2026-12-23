//! Everything the ledger crate reads from a peer, a node or a file: light
//! proofs, validator sets, genesis files, snapshots, duty answers.
//! Used by `hostile_bytes.rs` and by `fuzz/fuzz_targets/ledger.rs`.
use crate::common::*;
use bhram_core::*;
use bhram_hostile::Reader;
use bhram_ledger::duty::EpochRecord;
use bhram_ledger::module::ModuleVersion;
use bhram_ledger::params::*;
use bhram_ledger::*;
use std::time::Duration;

/// A few epochs with payments, a bond, stakes and a waiting recovery's
/// empty corner, so that every proof has something to prove.
pub fn world() -> Chain {
    let mut c = Chain::new(3, 5 * HEARTBEAT_MS);
    let (a, v) = (key(3, 0), key(5, 0));
    c.fund(&a, 10);
    let pay = c.pay(&a, &key(3, 1), 7);
    c.block(MIN_BLOCK_MS, &[pay]);
    let p = Payload::Stake { owner: a.commit(), amount: bhram(20) };
    let stake = c.act(&a, p, &[], &[]);
    c.block(MIN_BLOCK_MS, &[stake]);
    let bond = c.bond(&a, &v, bhram(700));
    c.signers.push(v);
    c.block(MIN_BLOCK_MS, &[bond]);
    c.until_epoch(2);
    c
}

/// Decodes, one encoding, and `verify` against a wrong and the right root:
/// only untouched bytes may prove something there.
fn proof<T: Decode + Encode + 'static>(
    good: &T,
    root: Hash32,
    verify: impl Fn(&T, &Hash32) -> bool + 'static,
) -> (Vec<Vec<u8>>, impl Fn(&[u8]) -> bool) {
    let good = good.to_bytes();
    let seeds = vec![good.clone()];
    (seeds, move |b: &[u8]| {
        let Ok(p) = T::from_bytes(b) else { return false };
        assert_eq!(p.to_bytes(), b, "a second encoding");
        assert!(!verify(&p, &Hash32([9; 32])));
        if verify(&p, &root) {
            assert_eq!(b, good, "a changed proof still proves");
        }
        true
    })
}

pub fn readers() -> Vec<Reader> {
    let c = world();
    let l = &c.ledger;
    let root = l.state_root();
    let a = key(3, 0).commit();
    let note = l.prove_note(&l.notes_of(&a)[0].id).unwrap();
    let recovery = l.prove_recovery(&a).unwrap();
    let lock = l.prove_lock().unwrap();
    let hashes: Vec<BlockHash> = c.blocks.iter().map(|b| b.0.hash()).collect();
    let old = l.epoch_of(1).unwrap();
    let from = old.first_height as usize - 1;
    let block = l
        .prove_block(old.first_height, &hashes[from..from + old.blocks as usize])
        .unwrap();
    let set = l.validators_at(l.height() + 1).unwrap();
    let last = c.blocks.last().unwrap().0.header.clone();
    let snapshot = l.snapshot();
    let genesis = c.genesis.clone();
    let stake = l.stake_info()[0].id;
    let challenge = l.challenge(&stake).unwrap();
    let Payload::DutyAnswer { answer, .. } = c.duty(&key(3, 0), stake).unwrap().payload else {
        unreachable!()
    };
    let height = block.height;

    let (s, f) = proof(&note, root, |p: &NoteProof, r| p.verify(r).is_ok());
    let note = Reader::new("note proof", s, f);
    let (s, f) = proof(&recovery, root, |p: &RecoveryProof, r| p.verify(r).is_ok());
    let recovery = Reader::new("recovery proof", s, f);
    let (s, f) = proof(&lock, root, |p: &LockProof, r| p.verify(r).is_ok());
    let lock = Reader::new("lock proof", s, f);
    let (s, f) = proof(&block, root, |p: &BlockProof, r| p.verify(r).is_ok());
    let block = Reader::new("block proof", s, f);

    vec![
        note,
        recovery,
        lock,
        block,
        Reader::new("epoch record", vec![old.to_bytes()], bhram_hostile::canonical!(EpochRecord)),
        Reader::new("validator set", vec![set.to_bytes()], |b| {
            let Ok(s) = ValidatorSet::from_bytes(b) else { return false };
            assert_eq!(s.to_bytes(), b, "a second encoding");
            let _ = s.hash();
            // Whoever holds a set asks for the leader of any height.
            if !s.members().is_empty() {
                for h in [0, 1, u64::MAX] {
                    let _ = s.proposer(&GenesisHash([1; 32]), h, u32::MAX);
                }
            }
            true
        })
        .room(1 << 20, 64),
        Reader::new("genesis", vec![genesis.to_bytes()], |b| {
            let Ok(g) = Genesis::from_bytes(b) else { return false };
            assert_eq!(g.to_bytes(), b, "a second encoding");
            if g.first_set().is_ok() {
                g.validate().unwrap();
                if let Ok(l) = Ledger::genesis(&g) {
                    l.audit().unwrap();
                }
            }
            true
        })
        .room(4 << 20, 64),
        Reader::new(
            "module version",
            vec![ModuleVersion {
                id: ModuleId::Offline,
                version: 1,
                params: vec![3; 40],
            }
            .to_bytes()],
            bhram_hostile::canonical!(ModuleVersion),
        ),
        Reader::new("snapshot", vec![snapshot], move |b| {
            let Ok(mut l) = Ledger::restore(&genesis, b, &last) else { return false };
            assert_eq!(l.snapshot(), b, "a second encoding");
            l.audit().unwrap();
            assert_eq!(l.state_root(), last.state_root);
            let _ = l.prove_block(height, &hashes);
            // Still a working ledger.
            let h = l.height();
            assert!(l.apply_block(&c.blocks[0].0, Parent::Proven).is_err());
            assert_eq!(l.height(), h);
            true
        })
        .room(8 << 20, 200)
        .within(Duration::from_secs(5)),
        Reader::new("duty answer", vec![answer], move |b| challenge.check(b).is_ok()),
    ]
}
