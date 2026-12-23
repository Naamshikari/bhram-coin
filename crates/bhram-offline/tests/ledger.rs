//! The same rules inside the real ledger: real blocks, notes, keys and
//! certificates.
#[path = "../../bhram-ledger/tests/common/mod.rs"]
mod common;
use bhram_core::params::{MAX_TX_LIFE_MS, MIN_FEE_MICRO};
use bhram_core::*;
use bhram_ledger::module::{ModuleId, ModuleVersion};
use bhram_ledger::Ledger;
use bhram_offline::ledger::{Certificate, Handover, KnownValidators};
use bhram_offline::module::{self, Call, Offline};
use bhram_offline::testbed::{claim_sign, ladder_of, steal_sign};
use bhram_offline::*;
use common::{amt, bhram, key, Chain, LIFE, T0};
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

/// A chain on which a wallet, open for seven days, made a note of 25 in the
/// newest block. The validators agreed on the emergency lock for `lock_at`,
/// if given.
struct Issued {
    c: Chain,
    wallet: Arc<KeyPair>,
    phone: Arc<KeyPair>,
    helper: Arc<KeyPair>,
    lot: Lot,
}
fn issued(lock_at: Option<u64>) -> Issued {
    let mut c = Chain::new(4, 24 * HOUR);
    c.genesis.modules = vec![ModuleVersion::of(&Offline::default())];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![Arc::new(Offline::default())]).unwrap();
    let (wallet, phone, helper) = (key(3, 1), key(6, 1), key(3, 9));
    // A node with other chip settings is on another chain.
    let other = attest::ChipSettings {
        apple: Some(attest::apple::AppleApp {
            app_id: "T.app".into(),
            development: false,
        }),
        android: None,
    };
    assert!(Ledger::genesis_with(&c.genesis, vec![Arc::new(Offline::new(other))]).is_err());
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
    if let Some(at_ms) = lock_at {
        while c.ledger.time_ms() < at_ms - 30 * HOUR {
            c.block(HOUR, &[]);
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
        c.block(2_000, &votes);
        assert_eq!(c.ledger.emergency().lock.locks_at_ms, Some(at_ms));
    }
    while c.ledger.time_ms() < T0 + 169 * HOUR {
        c.block(HOUR, &[]);
    }
    c.block(
        2_000,
        &[call(&c, &wallet, &issue, bhram(25).micro(), 0, &[])],
    );
    let (_, store) = c.ledger.module(ModuleId::Offline).unwrap();
    let lot = store
        .iter()
        .find_map(|(k, v)| {
            Lot::from_bytes(v)
                .ok()
                .filter(|l| module::lot_key(&l.id) == *k)
        })
        .unwrap();
    Issued {
        c,
        wallet,
        phone,
        helper,
        lot,
    }
}
fn sum_of(c: &Chain, who: &OwnerCommit) -> u64 {
    let notes = c.ledger.notes_of(who);
    notes.iter().map(|n| n.value.micro()).sum()
}

/// Under the emergency lock a payee needs no signature and no fee: he shows
/// where the note went, and the rung in the hop stands for it. He is paid.
/// The bond goes back to the offline account of the wallet that made the
/// note. From there anybody can send it home, and nowhere else; at home the
/// backup key spends it. Before 22 Dec 2026 the value went home too, and the
/// payee had nothing.
#[test]
fn the_emergency_lock_pays_who_was_paid_and_the_bond_goes_home() {
    let at_ms = T0 + 170 * HOUR;
    let Issued {
        mut c,
        wallet,
        phone,
        helper,
        lot,
    } = issued(Some(at_ms));
    let (net, me, shop) = (c.net(), wallet.commit(), key(6, 2));
    let start = verify_chain(&Params::V1, &net, &lot, &[], |_| None).unwrap();
    let payer = testbed::Phone {
        owner: me,
        key: KeyPair::from_seed(&seed(6, 1), keys::KeyRole::Wallet).unwrap(),
        chip: None,
    };
    let hop = steal_sign(
        &payer,
        &start,
        &lot,
        &lot,
        1,
        shop.commit(),
        1,
        c.ledger.time_ms(),
    )
    .hop;
    let hop = SignedHop::sign_unchecked(&net, hop, &phone, None).unwrap();
    let redeem = Call::Redeem {
        note: lot.id,
        hops: vec![hop],
        claim: None,
    };
    let claim = call(&c, &helper, &redeem, 0, 0, &[]);
    c.ledger.check_tx(&claim).unwrap();
    let bare = |c: &Chain, x: &Call| {
        let (kind, body) = (x.kind(), x.body());
        c.signed(Payload::Module { kind, body }, vec![], vec![], 0, &[])
    };
    let show = bare(&c, &redeem);
    assert!(
        c.ledger.check_tx(&show).is_err(),
        "free only under the lock"
    );
    while c.ledger.time_ms() < at_ms {
        c.block(HOUR / 2, &[]);
    }
    assert!(c.ledger.locked());
    assert!(c.why(&claim).to_string().contains("only backup keys"));
    // With a rung he was not given nobody can make a hop, whatever he
    // signs with.
    let mut guess = redeem.clone();
    if let Call::Redeem { hops, .. } = &mut guess {
        let mut hop = hops[0].hop.clone();
        if let Target::Pay { receiver, rung, .. } = &mut hop.to {
            *receiver = key(6, 3).commit();
            rung[0] ^= 1;
        }
        hops[0] = SignedHop::sign_unchecked(&net, hop, &phone, None).unwrap();
    }
    assert!(c
        .why(&bare(&c, &guess))
        .to_string()
        .contains("moving number"));
    c.block(2_000, std::slice::from_ref(&show));
    assert!(c.why(&show).to_string().contains("nothing new"));
    for _ in 0..48 {
        c.block(HOUR, &[]);
    }
    let paid = bhram(25).micro();
    assert_eq!(sum_of(&c, &shop.commit()), paid);
    let (_, store) = c.ledger.module(ModuleId::Offline).unwrap();
    let account = module::account_from(store.get(&module::account_key(&me)).unwrap()).unwrap();
    assert_eq!(account.free, bhram(125));
    let all = account.free.micro();
    // Signed with keys that may be forged: refused.
    let out = Call::Withdraw {
        owner: me,
        amount: account.free,
    };
    let out = call(&c, &wallet, &out, 0, all, &[]);
    assert!(c.why(&out).to_string().contains("only backup keys"));
    let home = |amount: u64, to: OwnerCommit, fee: u64| {
        let out = Call::Withdraw {
            owner: me,
            amount: amt(amount),
        };
        let payload = Payload::Module {
            kind: out.kind(),
            body: out.body(),
        };
        c.signed(payload, vec![], vec![(to, amount - fee)], fee, &[])
    };
    // To a thief, in part, or with the money burned as a fee.
    let least = MIN_FEE_MICRO;
    assert!(c.ledger.check_tx(&home(all, shop.commit(), least)).is_err());
    assert!(c.ledger.check_tx(&home(all - 1, me, least)).is_err());
    assert!(c.ledger.check_tx(&home(all, me, all / 2)).is_err());
    let before = sum_of(&c, &me);
    let out = home(all, me, least);
    c.block(2_000, std::slice::from_ref(&out));
    assert!(c.ledger.check_tx(&out).is_err(), "once");
    assert_eq!(sum_of(&c, &me), before + all - least);
    c.ledger.audit().unwrap();

    // The backup key moves it on.
    let words = BackupKeyPair::from_seed(&seed(3, 1), KeyRole::Wallet).unwrap();
    let notes = c.ledger.notes_of(&me);
    let inputs = notes
        .iter()
        .map(|n| TxIn {
            note: n.id,
            unlock: Unlock::Key,
        })
        .collect();
    let to = TxOut {
        value: amt(sum_of(&c, &me) - least),
        owner: shop.commit(),
        lock: None,
    };
    let normal = wallet.public().normal_hash();
    let end = c.ledger.time_ms() + HOUR;
    let tx = Tx::backup_transfer(net, normal, &words, inputs, vec![to], amt(least), end).unwrap();
    c.block(2_000, &[tx]);
    assert_eq!(sum_of(&c, &me), 0);
}

/// Whoever pays a note names any 32 bytes as its receiver, and any 32 bytes
/// as the note of a proven copy. If they look like the start of a record
/// that holds money, the recount at the next epoch would fail, and with it
/// every block from then on.
#[test]
fn a_receiver_named_like_a_record_does_not_stop_the_chain() {
    let Issued {
        mut c,
        wallet,
        phone,
        helper,
        lot,
    } = issued(None);
    let net = c.net();
    let start = verify_chain(&Params::V1, &net, &lot, &[], |_| None).unwrap();
    let payer = testbed::Phone {
        owner: wallet.commit(),
        key: KeyPair::from_seed(&seed(6, 1), keys::KeyRole::Wallet).unwrap(),
        chip: None,
    };
    let mut name = [7; 32];
    name[..8].copy_from_slice(b"OFLSTAT1");
    let to = OwnerCommit(name);
    let hop = steal_sign(&payer, &start, &lot, &lot, 1, to, 1, c.ledger.time_ms()).hop;
    let hop = SignedHop::sign_unchecked(&net, hop, &phone, None).unwrap();
    let redeem = Call::Redeem {
        note: lot.id,
        hops: vec![hop],
        claim: None,
    };
    c.block(2_000, &[call(&c, &helper, &redeem, 0, 0, &[])]);
    c.ledger.audit().unwrap();
    let epoch = c.ledger.epoch();
    while c.ledger.epoch() < epoch + 2 {
        c.block(HOUR, &[]);
    }
}

#[test]
fn a_note_and_a_copy_on_the_real_ledger() {
    let Issued {
        mut c,
        wallet,
        phone,
        helper,
        lot,
    } = issued(None);
    let (net, me) = (c.net(), wallet.commit());
    let (b, d) = (key(6, 2), key(6, 3));

    // The certificate the phone takes along.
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
    let at = verify_chain(&Params::V1, &net, &lot, std::slice::from_ref(&to_b), |_| {
        None
    })
    .unwrap();
    let payout = key(3, 2).commit();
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
    c.block(2_000, std::slice::from_ref(&free));
    assert!(c.why(&free).to_string().contains("known"));
    let after = c.ledger.supply();
    assert_eq!(
        after.insurance - before.insurance,
        bhram(25).micro(),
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
    // Both are paid when nobody can claim the note any more.
    for _ in 0..26 {
        c.block(HOUR, &[]);
    }
    assert_eq!(sum_of(&c, &payout), bhram(25).micro());
    assert_eq!(sum_of(&c, &d.commit()), bhram(25).micro());
}
/// A real recovery with the backup key, while a note is out.
#[test]
fn a_recovered_wallet_on_the_real_ledger() {
    use bhram_core::params::RECOVERY_WAIT_MS;
    let mut c = Chain::new(4, 24 * HOUR);
    c.genesis.modules = vec![ModuleVersion::of(&Offline::default())];
    c.ledger = Ledger::genesis_with(&c.genesis, vec![Arc::new(Offline::default())]).unwrap();
    let net = c.net();
    let (wallet, phone, helper, new) = (key(3, 1), key(6, 1), key(3, 9), key(3, 7));
    c.fund(&wallet, 3);
    c.fund(&helper, 1);
    c.fund(&new, 1);
    let me = wallet.commit();
    let deposit = Call::Deposit {
        owner: me,
        amount: bhram(250),
    };
    c.block(
        2_000,
        &[call(&c, &wallet, &deposit, bhram(250).micro(), 0, &[])],
    );
    let reg = Call::Device {
        owner: me,
        device: phone.commit(),
        evidence: None,
    };
    c.block(2_000, &[call(&c, &wallet, &reg, 0, 0, &[&phone])]);
    // An hour later, so that the account's own seven days are over while
    // the old keys still count.
    c.block(HOUR, &[]);
    // The backup key names the new wallet; this takes seven days.
    let notes = c.ledger.notes_of(&me);
    let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
    let backup = BackupKeyPair::from_seed(&seed(3, 1), keys::KeyRole::Wallet).unwrap();
    let inputs = notes
        .iter()
        .map(|n| TxIn {
            note: n.id,
            unlock: Unlock::Key,
        })
        .collect();
    let mut tx = Tx::recover(
        net,
        wallet.public().normal_hash(),
        &backup,
        new.commit(),
        inputs,
        amt(total - MIN_FEE_MICRO),
        amt(MIN_FEE_MICRO),
        c.ledger.time_ms() + MAX_TX_LIFE_MS,
    )
    .unwrap();
    tx.sign(&new).unwrap();
    c.block(2_000, &[tx]);
    let at = c.ledger.time_ms() + RECOVERY_WAIT_MS;
    while c.ledger.time_ms() < at - 10 * 60_000 {
        let gap = (at - 10 * 60_000 - c.ledger.time_ms()).min(HOUR);
        c.block(gap.max(2_000), &[]);
    }
    // Ten minutes before the end the old keys still lock a note.
    let issue = |value, secret| Call::Issue {
        owner: me,
        device: phone.commit(),
        kind: LotKind::Note,
        value,
        ladder: ladder_of(secret).top(),
    };
    c.block(
        2_000,
        &[call(
            &c,
            &wallet,
            &issue(bhram(20), 1),
            bhram(20).micro(),
            0,
            &[],
        )],
    );
    while c.ledger.time_ms() < at {
        c.block(60_000, &[]);
    }
    assert_eq!(c.ledger.heir(&me), new.commit());
    // The old phone pays with it now. B is paid in full.
    let (_, store) = c.ledger.module(ModuleId::Offline).unwrap();
    let lot = Lot::from_bytes(
        store
            .get(&module::lot_key(&module::lot_id(&me, 1)))
            .unwrap(),
    )
    .unwrap();
    let old = testbed::Phone {
        owner: me,
        key: KeyPair::from_seed(&seed(6, 1), keys::KeyRole::Wallet).unwrap(),
        chip: None,
    };
    let b = key(6, 2);
    let start = verify_chain(&Params::V1, &net, &lot, &[], |_| None).unwrap();
    let hop = steal_sign(
        &old,
        &start,
        &lot,
        &lot,
        1,
        b.commit(),
        1,
        c.ledger.time_ms(),
    )
    .hop;
    let hop = SignedHop::sign_unchecked(&net, hop, &phone, None).unwrap();
    let show = Call::Redeem {
        note: lot.id,
        hops: vec![hop],
        claim: None,
    };
    c.block(2_000, &[call(&c, &helper, &show, 0, 0, &[])]);
    // The old wallet keys take nothing out and lock nothing; the new do.
    // The fee comes from notes of the signer's own.
    let take = Call::Withdraw {
        owner: me,
        amount: bhram(50),
    };
    let by = |c: &Chain, who: &KeyPair, x: &Call, take: u64| {
        let n = c.ledger.notes_of(&who.commit());
        let have: u64 = n.iter().map(|n| n.value.micro()).sum();
        let p = Payload::Module {
            kind: x.kind(),
            body: x.body(),
        };
        let ids = n.iter().map(|n| n.id).collect();
        c.signed(
            p,
            ids,
            vec![(who.commit(), have + take - MIN_FEE_MICRO)],
            MIN_FEE_MICRO,
            &[who],
        )
    };
    let mut stolen = by(&c, &helper, &take, bhram(50).micro());
    stolen.sign(&wallet).unwrap();
    assert!(c.why(&stolen).to_string().contains("owner did not sign"));
    let good = by(&c, &new, &take, bhram(50).micro());
    c.block(2_000, &[good]);
    for _ in 0..32 {
        c.block(HOUR, &[]);
    }
    let got: u64 = c
        .ledger
        .notes_of(&b.commit())
        .iter()
        .map(|n| n.value.micro())
        .sum();
    assert_eq!(got, bhram(20).micro());
    let (_, store) = c.ledger.module(ModuleId::Offline).unwrap();
    let account = module::account_from(store.get(&module::account_key(&me)).unwrap()).unwrap();
    assert_eq!(
        account.free,
        bhram(200),
        "the bond is back, for the new wallet"
    );
}
fn seed(kind: u8, i: u8) -> [u8; 32] {
    let mut s = [kind; 32];
    s[1] = i;
    s
}
