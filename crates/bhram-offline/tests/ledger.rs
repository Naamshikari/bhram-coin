//! The same rules inside the real ledger: real blocks, notes, keys and
//! certificates.
#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod common;
use bhram_core::params::MIN_FEE_MICRO;
use bhram_core::*;
use bhram_ledger::module::{ModuleId, ModuleVersion};
use bhram_ledger::Ledger;
use bhram_offline::ledger::{Certificate, Handover, KnownValidators};
use bhram_offline::module::{self, Call, Offline};
use bhram_offline::testbed::{claim_sign, ladder_of, steal_sign};
use bhram_offline::*;
use common::{bhram, key, Chain, T0};
use std::sync::Arc;

const HOUR: u64 = 3_600_000;

fn call(c: &Chain, from: &KeyPair, call: &Call, put: u64, take: u64, also: &[&KeyPair]) -> Tx {
    let notes = c.ledger.notes_of(&from.commit());
    let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let mut by = vec![from];
    by.extend(also);
    c.signed(
        Payload::Module {
            kind: call.kind(),
            body: call.body(),
        },
        notes.iter().map(|n| n.id).collect(),
        vec![(from.commit(), total + take - put - MIN_FEE_MICRO)],
        MIN_FEE_MICRO,
        &by,
    )
}

#[test]
fn a_note_and_a_copy_on_the_real_ledger() {
    let mut c = Chain::new(4, 24 * HOUR);
    c.genesis.modules = vec![ModuleVersion::of(&Offline::default())];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![Arc::new(Offline::default())]).unwrap();
    // A node with other chip settings is on another chain.
    let other = attest::ChipSettings {
        apple: Some(attest::apple::AppleApp {
            app_id: "T.app".into(),
            development: false,
        }),
        android: None,
    };
    assert!(Ledger::genesis_with(&c.genesis, vec![Arc::new(Offline::new(other))]).is_err());
    let net = c.net();
    let (wallet, phone) = (key(5, 1), key(6, 1));
    let (b, d) = (key(6, 2), key(6, 3));
    let helper = key(5, 9);
    c.fund(&wallet, 3);
    c.fund(&helper, 1);
    let me = wallet.commit();
    let bond = bhram(125);
    let open = Call::Deposit {
        owner: me,
        amount: bond,
    };
    c.block(2_000, &[call(&c, &wallet, &open, bond.micro(), 0, &[])]);
    let reg = Call::Device {
        owner: me,
        device: phone.commit(),
        evidence: None,
    };
    c.block(2_000, &[call(&c, &wallet, &reg, 0, 0, &[&phone])]);
    let issue = Call::Issue {
        owner: me,
        device: phone.commit(),
        kind: LotKind::Note,
        value: bhram(25),
        ladder: ladder_of(1).top(),
    };
    let young = call(&c, &wallet, &issue, bhram(25).micro(), 0, &[]);
    assert!(c.why(&young).to_string().contains("7 days"));
    while c.ledger.time_ms() < T0 + 169 * HOUR {
        c.block(HOUR, &[]);
    }
    c.block(
        2_000,
        &[call(&c, &wallet, &issue, bhram(25).micro(), 0, &[])],
    );

    // The certificate the phone takes along.
    let (_, store) = c.ledger.module(ModuleId::Offline).unwrap();
    let lot = store
        .iter()
        .find_map(|(k, v)| {
            Lot::from_bytes(v)
                .ok()
                .filter(|l| module::lot_key(&l.id) == *k)
        })
        .unwrap();
    let (block, commit) = c.blocks.last().unwrap();
    let cert = Certificate {
        header: block.header.clone(),
        commit: commit.clone(),
        record: c
            .ledger
            .prove_module(ModuleId::Offline, &module::lot_key(&lot.id))
            .unwrap(),
    };
    println!(
        "lot proof with {} signatures: {} bytes",
        commit.sigs.len(),
        cert.to_bytes().len()
    );
    let known = KnownValidators {
        genesis: net,
        sets: vec![c
            .ledger
            .validators_at(block.header.height)
            .unwrap()
            .as_ref()
            .clone()],
    };
    let proven = ProvenLot {
        lot: lot.clone(),
        proof: cert.to_bytes(),
    };
    known.check(&proven).unwrap();
    let mut wrong = proven.clone();
    wrong.lot.value = bhram(24);
    assert!(known.check(&wrong).is_err());
    for i in (0..proven.proof.len()).step_by(97) {
        let mut p = proven.clone();
        p.proof[i] ^= 1;
        assert!(known.check(&p).is_err(), "byte {i}");
    }
    let strangers = KnownValidators {
        genesis: net,
        sets: vec![Chain::new(1, 24 * HOUR)
            .ledger
            .validators_at(1)
            .unwrap()
            .as_ref()
            .clone()],
    };
    assert!(strangers.check(&proven).is_err());

    // The set changed since the phone was online: the old set vouches for
    // the new one.
    let mut other = Chain::new(5, 24 * HOUR);
    let old = other.ledger.validators_at(1).unwrap().as_ref().clone();
    let next = known.sets[0].clone();
    let (mut b1, _) = other.build(HOUR, &[]);
    let b1 = b1.as_mut().unwrap();
    b1.header.next_validators = next.hash();
    let h = Handover {
        header: b1.header.clone(),
        commit: other.commit_for(b1),
        next,
    };
    let h = Handover::from_bytes(&h.to_bytes()).unwrap();
    let mut phone_knows = KnownValidators {
        genesis: other.net(),
        sets: vec![old],
    };
    let mut lie = h.clone();
    lie.header.time_ms += 1;
    assert!(phone_knows.learn(&lie).is_err());
    let mut lie = h.clone();
    lie.next = phone_knows.sets[0].clone();
    assert!(phone_knows.learn(&lie).is_err());
    phone_knows.learn(&h).unwrap();
    assert_eq!(phone_knows.sets.len(), 2);
    other.silent.clear();

    // Signed for this chain by the phone's key.
    let now = c.ledger.time_ms();
    let start = verify_chain(&Params::V1, &net, &lot, &[], |_| None).unwrap();
    let sign = |hop: Hop, k: &KeyPair| SignedHop::sign_unchecked(&net, hop, k, None).unwrap();
    let thief = testbed::Phone {
        owner: me,
        key: KeyPair::from_seed(&seed(6, 1), keys::KeyRole::Wallet).unwrap(),
        chip: None,
    };
    assert_eq!(thief.id(), phone.commit());
    let to_b = sign(
        steal_sign(&thief, &start, &lot, &lot, 1, b.commit(), 1, now).hop,
        &phone,
    );
    let to_d = sign(
        steal_sign(&thief, &start, &lot, &lot, 1, d.commit(), 2, now).hop,
        &phone,
    );
    let at = verify_chain(&Params::V1, &net, &lot, &[to_b.clone()], |_| None).unwrap();
    let payout = key(5, 2).commit();
    let bp = testbed::Phone {
        owner: payout,
        key: KeyPair::from_seed(&seed(6, 2), keys::KeyRole::Wallet).unwrap(),
        chip: None,
    };
    let claim = sign(claim_sign(&bp, &at, &lot.id).hop, &b);
    let redeem = Call::Redeem {
        note: lot.id,
        hops: vec![to_b.clone()],
        claim: Some(Box::new(claim)),
    };
    c.block(2_000, &[call(&c, &helper, &redeem, 0, 0, &[])]);

    // The copy arrives as a bare proof: no fee, no signature.
    let proof = Box::new(CopyProof::new(to_b, to_d.clone()).unwrap());
    let evidence = Call::CopyProof {
        proof,
        history: vec![],
    };
    let free = c.signed(
        Payload::Module {
            kind: evidence.kind(),
            body: evidence.body(),
        },
        vec![],
        vec![],
        0,
        &[],
    );
    let before = c.ledger.supply();
    c.block(2_000, &[free.clone()]);
    assert!(c.why(&free).to_string().contains("known"));
    let after = c.ledger.supply();
    assert_eq!(
        after.insurance - before.insurance,
        bhram(100).micro(),
        "the penalty"
    );
    let (_, store) = c.ledger.module(ModuleId::Offline).unwrap();
    assert!(store.contains(&module::flag_key(&me)));
    let show = Call::Redeem {
        note: lot.id,
        hops: vec![to_d],
        claim: None,
    };
    c.block(2_000, &[call(&c, &helper, &show, 0, 0, &[])]);
    // `push` audits the whole supply after every block.
    for _ in 0..8 {
        c.block(HOUR, &[]);
    }
    let got = |o: &OwnerCommit| {
        c.ledger
            .notes_of(o)
            .iter()
            .map(|n| n.value.micro())
            .sum::<u64>()
    };
    assert_eq!(got(&payout), bhram(25).micro());
    assert_eq!(got(&d.commit()), bhram(25).micro());
}
fn seed(kind: u8, i: u8) -> [u8; 32] {
    let mut s = [kind; 32];
    s[1] = i;
    s
}
