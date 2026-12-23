//! Real ledger, real blocks, real signatures; and a phone that checks a
//! lock without internet.
#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod chain;
use bhram_core::keys::KeyRole;
use bhram_core::params::*;
use bhram_core::{Decode, Encode, Hash32, KeyPair, OwnerCommit, Payload, Tx};
use bhram_island::journal::Persist;
use bhram_island::keeper::{Answer, Keeper};
use bhram_island::ledger::LockProof;
use bhram_island::module::*;
use bhram_island::params::HALT_MS;
use bhram_island::payee::{Status, Till};
use bhram_island::payer::Purse;
use bhram_island::*;
use bhram_ledger::module::{ModuleId, ModuleVersion};
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_ledger::Ledger;
use chain::*;
use std::sync::Arc;

const OPENING: Hash32 = Hash32([9; 32]);

#[derive(Default)]
struct Ram(Vec<u8>, u64);
impl Persist for Ram {
    fn append(&mut self, b: &[u8]) -> bhram_island::Result<()> {
        self.0.extend_from_slice(b);
        Ok(())
    }
    fn mark(&mut self, n: u64) -> bhram_island::Result<()> {
        self.1 = n;
        Ok(())
    }
}
fn call(c: &Chain, from: &KeyPair, x: &Call, deposit: u64, also: &[&KeyPair]) -> Tx {
    let notes: Vec<_> = c
        .ledger
        .notes_of(&from.commit())
        .into_iter()
        .take(60)
        .collect();
    let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let mut by = vec![from];
    by.extend_from_slice(also);
    c.signed(
        Payload::Module {
            kind: x.kind(),
            body: x.body(),
        },
        notes.iter().map(|n| n.id).collect(),
        vec![(from.commit(), total - deposit - MIN_FEE_MICRO)],
        MIN_FEE_MICRO,
        &by,
    )
}

/// An island with seven keepers, and in the newest block a note of 20
/// locked to it. The validators agreed on the emergency lock for `lock_at`,
/// if given.
struct Ready {
    c: Chain,
    island: Hash32,
    payer: Arc<KeyPair>,
    secrets: Vec<[u8; 32]>,
    /// The witnesses the phones know from before.
    set: bhram_ledger::ValidatorSet,
}
fn ready(spend_ms: u64, lock_at: Option<u64>) -> Ready {
    // Small island so that test coins suffice.
    let p = Params {
        min_keeper_bond: 10 * MICRO_PER_BHRAM,
        ..Params::V1
    };
    let rules = Arc::new(Islands::new(p));
    let mut c = Chain::new(4, 60 * HEARTBEAT_MS);
    c.genesis.modules = vec![ModuleVersion::of(rules.as_ref())];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![rules.clone()]).unwrap();
    let g = c.net();
    let (rich, payer) = (key(3, 0), key(3, 1));
    c.fund(&rich, 2);
    c.fund(&payer, 2);
    let secrets: Vec<[u8; 32]> = (0..7u8).map(|i| [60 + i; 32]).collect();
    let keepers: Vec<KeyPair> = secrets
        .iter()
        .map(|s| KeyPair::from_seed(s, KeyRole::Validator).unwrap())
        .collect();
    let open = Call::Open {
        salt: Hash32::ZERO,
        seats: std::array::from_fn(|i| keepers[i].commit()),
        bond: bhram(10),
        cap: bhram(20),
        fee_ppm: 1_000,
    };
    let island = island_id(&g, &open.body());
    let tx = call(&c, &rich, &open, 0, &[]);
    c.block(MIN_BLOCK_MS, &[tx]);
    for (i, k) in keepers.iter().enumerate() {
        let join = Call::Join {
            island,
            seat: i as u8,
            keys: Box::new(k.public().clone()),
            owner: rich.commit(),
            approvals: vec![],
        };
        let tx = call(&c, &rich, &join, bhram(10).micro(), &[k]);
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    if let Some(at_ms) = lock_at {
        // Weight counts from the first epoch boundary on.
        while c.ledger.epoch() == 0 {
            c.block(HEARTBEAT_MS, &[]);
        }
        // Three of four are enough; a fourth would come too late.
        let votes: Vec<Tx> = (0..3)
            .map(|i| {
                let v = key(1, i);
                let p = Payload::EmergencyVote {
                    validator: v.commit(),
                    at_ms,
                };
                c.signed(p, vec![], vec![], 0, &[&v])
            })
            .collect();
        c.block(MIN_BLOCK_MS, &votes);
        assert_eq!(c.ledger.emergency().lock.locks_at_ms, Some(at_ms));
    }
    let value = bhram(VALUE);
    let lock = Call::Lock {
        owner: payer.commit(),
        island,
        roster: 1,
        spend_key: payer.commit(),
        seal: seal_of(&OPENING),
        value,
        fallback: false,
        spend_ms,
    };
    let tx = call(
        &c,
        &payer,
        &lock,
        value.micro() + value.micro() / 1_000,
        &[],
    );
    let set =
        bhram_ledger::ValidatorSet::clone(&c.ledger.validators_at(c.ledger.height() + 1).unwrap());
    c.block(MIN_BLOCK_MS, &[tx]);
    Ready {
        c,
        island,
        payer,
        secrets,
        set,
    }
}
const VALUE: u64 = 20;

#[test]
fn from_lock_to_certificate_on_a_real_chain() {
    let Ready {
        mut c,
        island,
        payer,
        secrets,
        set,
    } = ready(3_600_000, None);
    let (g, value) = (c.net(), bhram(VALUE));

    // The payer packs the proof and everybody goes offline.
    let (b, commit) = c.blocks.last().unwrap().clone();
    let id = lock_id(&g, &payer.commit(), 1);
    let proof = LockProof {
        header: b.header.clone(),
        commit,
        lock: c
            .ledger
            .prove_module(ModuleId::Island, &lock_key(&id))
            .unwrap(),
        roster: c
            .ledger
            .prove_module(ModuleId::Island, &roster_key(&island, 1))
            .unwrap(),
    }
    .to_bytes();
    println!(
        "proof of a lock with {} witnesses: {} bytes",
        set.members().len(),
        proof.len()
    );
    let (lock, roster) = LockProof::from_bytes(&proof)
        .unwrap()
        .check(&g, std::slice::from_ref(&set))
        .unwrap();
    assert_eq!((lock.value, lock.owner), (value, payer.commit()));
    assert!(LockProof::from_bytes(&proof)
        .unwrap()
        .check(&g, &[])
        .is_err());
    let mut bad = LockProof::from_bytes(&proof).unwrap();
    let mut more = lock;
    more.value = bhram(25);
    bad.lock.value = more.to_bytes();
    assert!(bad.check(&g, &[set]).is_err(), "changed value");

    let shop = key(3, 9); // has no other money
    let mut till = Till::new(g, shop.commit(), [42; 32]);
    let mut disk = Ram::default();
    let mut purse = Purse::create(g, &mut disk).unwrap();
    let now = lock.locked_ms + 1_000;
    let s = purse
        .pay(
            payer.as_ref(),
            &lock,
            till.request().challenge(),
            OPENING,
            &mut disk,
        )
        .unwrap();
    till.receive(&Real, &lock, &roster, s.clone(), now).unwrap();
    for i in [6usize, 1, 2, 5, 3] {
        let mut disk = Ram::default();
        let make = |s: &[u8; 32]| {
            Ok(Box::new(KeyPair::from_seed(s, KeyRole::Validator)?) as Box<dyn Sign>)
        };
        let mut k = Keeper::create(g, island, i as u8, &secrets[i], make, &mut disk).unwrap();
        let Answer::Vote(v) = k.answer(&Real, &lock, &roster, &s, now, &mut disk).unwrap() else {
            panic!()
        };
        // Over the wire.
        let m = Message::from_bytes(&Message::Vote(v).to_bytes()).unwrap();
        till.hear(&Real, m, now).unwrap();
    }
    assert!(matches!(till.status(), Status::IslandFinal { .. }));

    // Online. The shop has no coin for a fee: the note pays it.
    let claim = Call::Claim {
        spend: Box::new(s),
        request: *till.request(),
        certificate: till.certificate().cloned().map(Box::new),
    };
    let free = |fee: u64, by: &[&KeyPair], outputs: Vec<(OwnerCommit, u64)>| {
        c.signed(
            Payload::Module {
                kind: CLAIM,
                body: claim.body(),
            },
            vec![],
            outputs,
            fee,
            by,
        )
    };
    let thief = key(3, 10);
    assert!(
        c.ledger.check_tx(&free(2_000, &[&thief], vec![])).is_err(),
        "not the payee"
    );
    assert!(
        c.ledger.check_tx(&free(200_000, &[&shop], vec![])).is_err(),
        "fee too high"
    );
    assert!(c
        .ledger
        .check_tx(&free(2_000, &[&shop], vec![(shop.commit(), 5)]))
        .is_err());
    let tx = free(2_000, &[&shop], vec![]);
    println!("claim with certificate: {} bytes", tx.to_bytes().len());
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&tx));
    assert_eq!(c.balance(&shop), value.micro() - 2_000);
    assert!(c.ledger.check_tx(&tx).is_err(), "once");
    c.ledger.audit().unwrap();
}

/// Under the emergency lock no signature of a payer or a keeper counts. The
/// payee shows the secret the payer gave him, without signature or fee, and
/// has the note at t2. Before 22 Dec 2026 it went back to the payer.
#[test]
fn the_emergency_lock_does_not_give_a_paid_note_back() {
    const HOUR: u64 = 3_600_000;
    let at = T0 + 26 * HOUR;
    let Ready { mut c, payer, .. } = ready(HOUR, Some(at));
    let g = c.net();
    let id = lock_id(&g, &payer.commit(), 1);
    let (_, store) = c.ledger.module(ModuleId::Island).unwrap();
    let lock = Lock::from_bytes(store.get(&lock_key(&id)).unwrap()).unwrap();
    let shop = Till::new(g, key(3, 9).commit(), [42; 32]);
    let mut disk = Ram::default();
    let mut purse = Purse::create(g, &mut disk).unwrap();
    let c1 = shop.request().challenge();
    let paid = purse
        .pay(payer.as_ref(), &lock, c1, OPENING, &mut disk)
        .unwrap();
    let claim = Call::Claim {
        spend: Box::new(paid),
        request: *shop.request(),
        certificate: None,
    };
    let tx = call(&c, &payer, &claim, 0, &[]);
    c.ledger.check_tx(&tx).unwrap();
    let before = c.balance(&payer);
    // In small steps: a gap over ten minutes counts as a halt.
    let go = |c: &mut Chain, to: u64| {
        while c.ledger.time_ms() < to {
            c.block(HALT_MS, &[]);
        }
    };
    go(&mut c, at);
    assert!(c.ledger.locked());
    let tx = call(&c, &payer, &claim, 0, &[]);
    assert!(c.why(&tx).to_string().contains("only backup keys"));
    let bare = |c: &Chain, x: &Call| {
        let (kind, body) = (x.kind(), x.body());
        c.signed(Payload::Module { kind, body }, vec![], vec![], 0, &[])
    };
    // Who does not know the secret cannot use a forged signature.
    let mut guess = claim.clone();
    if let Call::Claim { spend, .. } = &mut guess {
        spend.opening = Hash32([8; 32]);
    }
    assert!(c.why(&bare(&c, &guess)).to_string().contains("secret"));
    let show = bare(&c, &claim);
    c.block(MIN_BLOCK_MS, std::slice::from_ref(&show));
    assert!(c.why(&show).to_string().contains("known"));
    go(&mut c, lock.claim_until_ms + HALT_MS);
    assert_eq!(c.balance(&key(3, 9)), bhram(VALUE).micro());
    // Only the keepers' fee, which nobody earned.
    assert_eq!(c.balance(&payer), before + bhram(VALUE).micro() / 1_000);
    c.ledger.audit().unwrap();
}
