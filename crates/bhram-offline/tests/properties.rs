//! Random behaviour and random bytes.
use bhram_core::{Decode, Encode, Hash32, OwnerCommit};
use bhram_offline::frames::Receiver;
use bhram_offline::module::{self, Call};
use bhram_offline::session::{Hello, Invite, Message};
use bhram_offline::testbed::*;
use bhram_offline::*;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const PEOPLE: usize = 5;
const NOTES: usize = 2;

#[derive(Debug, Clone)]
enum Act {
    /// Holder of a random history gives it to somebody. `cheat`: even if
    /// he gave it away before.
    Give {
        from: usize,
        to: usize,
        cheat: bool,
    },
    /// Shown on chain, claimed by the holder or only shown by somebody.
    Show {
        which: usize,
        claim: bool,
        cheat: bool,
    },
    Proof {
        which: usize,
    },
    Wait {
        minutes: u64,
    },
}
fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        5 => (any::<usize>(), 0..PEOPLE, prop::bool::weighted(0.4)).prop_map(|(from, to, cheat)| Act::Give { from, to, cheat }),
        4 => (any::<usize>(), any::<bool>(), prop::bool::weighted(0.3)).prop_map(|(which, claim, cheat)| Act::Show { which, claim, cheat }),
        1 => any::<usize>().prop_map(|which| Act::Proof { which }),
        2 => (1u64..500).prop_map(|minutes| Act::Wait { minutes }),
    ]
}

fn story(acts: Vec<Act>, params: Params) {
    let mut w = World::new(params);
    let people: Vec<Phone> = (0..PEOPLE)
        .map(|i| Phone::new(i as u64, i % 2 == 0))
        .collect();
    for p in &people {
        w.join(p, bhr(1000));
        w.fund(&p.owner, bhr(1000));
    }
    w.wait(168 * HOUR);
    let all = w.host.total();
    let mut lots = Vec::new();
    let mut relays = Vec::new();
    for (i, p) in people.iter().enumerate() {
        if i < NOTES {
            lots.push(w.issue(p, LotKind::Note, bhr(20), i as u64).unwrap());
        }
        for n in 0..NOTES * usize::from(params.max_hops > 1) {
            relays.push((
                i,
                n,
                w.issue(p, LotKind::Relay, bhr(20), (100 + i * 10 + n) as u64)
                    .unwrap(),
            ));
        }
    }
    let find = |id: &Hash32| relays.iter().map(|(_, _, l)| l).find(|l| l.id == *id);
    let who = |id: &OwnerCommit| people.iter().position(|p| p.id() == *id).unwrap();
    // Every history that exists in the field: note number and hops.
    let mut field: Vec<(usize, Vec<SignedHop>)> = (0..NOTES).map(|n| (n, vec![])).collect();
    // What each phone signed: receivers by note and index.
    let mut signed: BTreeMap<(usize, usize, u8), BTreeSet<OwnerCommit>> = BTreeMap::new();
    let chain =
        |f: &(usize, Vec<SignedHop>)| verify_chain(&params, &GENESIS, &lots[f.0], &f.1, find);
    let mut nonce = 0;
    let mut flagged = BTreeSet::new();
    for a in acts {
        nonce += 1;
        match a {
            Act::Give { from, to, cheat } => {
                let f = field[from % field.len()].clone();
                let at = chain(&f).unwrap();
                let me = who(&at.holder);
                let (n, to) = (f.0, people[to].id());
                let mine = signed.entry((me, n, at.next)).or_default();
                let fair = mine.is_empty() || (mine.len() == 1 && mine.contains(&to));
                if to == at.holder || (!cheat && !fair) {
                    continue;
                }
                // An honest phone refuses a note it had before, so in this
                // story notes come back only to those who do not care.
                let had = f.1.iter().any(|h| h.signer() == to) || lots[n].device == to;
                if had && !cheat {
                    continue;
                }
                let (lot, secret) = if at.next == 0 {
                    (&lots[n], n as u64)
                } else {
                    let own = relays.iter().find(|(i, m, _)| *i == me && *m == n);
                    // Without relay lots the note can only be claimed.
                    let Some(l) = own else { continue };
                    (&l.2, (100 + me * 10 + n) as u64)
                };
                if w.host.time_ms - lot.issued_ms > 5 * HOUR {
                    continue;
                }
                let hop = steal_sign(
                    &people[me],
                    &at,
                    &lots[n],
                    lot,
                    secret,
                    to,
                    nonce,
                    w.host.time_ms,
                );
                let mut g = f.clone();
                g.1.push(hop);
                if chain(&g).is_err() {
                    continue; // too old, too long
                }
                mine.insert(to);
                field.push(g);
            }
            Act::Show {
                which,
                claim,
                cheat,
            } => {
                let f = field[which % field.len()].clone();
                let at = chain(&f).unwrap();
                let me = who(&at.holder);
                let the_chain = Target::Redeem {
                    payout: people[me].owner,
                }
                .receiver();
                let mine = signed.entry((me, f.0, at.next)).or_default();
                let fair = mine.is_empty() || mine.contains(&the_chain);
                let claim = (claim && (fair || cheat)).then(|| {
                    mine.insert(the_chain);
                    claim_sign(&people[me], &at, &lots[f.0].id)
                });
                let _ = w.redeem(&lots[f.0].id, &f.1, claim);
            }
            Act::Proof { which } => {
                let a = &field[which % field.len()];
                let hit = field.iter().filter(|b| b.0 == a.0).find_map(|b| {
                    let i = a.1.iter().zip(&b.1).position(|(x, y)| {
                        x.signer() == y.signer() && x.hop.to.receiver() != y.hop.to.receiver()
                    })?;
                    Some((
                        a.1[..i].to_vec(),
                        CopyProof::new(a.1[i].clone(), b.1[i].clone()).unwrap(),
                    ))
                });
                if let Some((history, proof)) = hit {
                    let call = Call::CopyProof {
                        proof: Box::new(proof),
                        history,
                    };
                    let _ = w.run(&[], &people[0].owner, &call);
                }
            }
            Act::Wait { minutes } => w.wait(minutes * 60_000),
        }
        assert_eq!(w.host.total(), all, "conservation");
        // Whoever was just flagged lost a bond, or had none left to lose.
        for (i, p) in people.iter().enumerate() {
            if !w.flagged(&p.id()) || !flagged.insert(i) {
                continue;
            }
            let mine = lots.iter().chain(relays.iter().map(|(_, _, l)| l));
            let states: Vec<_> = mine
                .filter(|l| l.device == p.id())
                .filter_map(|l| module::lot_state(&w.host, &l.id).unwrap())
                .collect();
            assert!(
                states.is_empty() || states.iter().any(|s| s.bond.is_zero()),
                "a copier kept his bonds"
            );
        }
    }
    w.wait(300 * HOUR);
    assert_eq!(w.host.total(), all, "conservation");
    // Only cheats are ever flagged.
    let cheats: BTreeSet<usize> = signed
        .iter()
        .filter(|(_, r)| r.len() > 1)
        .map(|((p, _, _), _)| *p)
        .collect();
    for (i, p) in people.iter().enumerate() {
        assert_eq!(w.flagged(&p.owner), w.flagged(&p.id()));
        assert!(
            !w.flagged(&p.id()) || cheats.contains(&i),
            "an honest phone was flagged"
        );
        let free = module::account(&w.host, &p.owner)
            .unwrap()
            .unwrap()
            .free
            .micro();
        if !cheats.contains(&i) {
            assert!(free >= bhr(1000).micro(), "an honest bond was cut");
        }
    }
    // Every bond and note is resolved: only free deposits are left.
    let free: u64 = people
        .iter()
        .map(|p| {
            module::account(&w.host, &p.owner)
                .unwrap()
                .unwrap()
                .free
                .micro()
        })
        .sum();
    assert_eq!(w.host.bucket, free);
    for l in &lots {
        assert!(module::lot(&w.host, &l.id).unwrap().is_none());
    }
}

/// Never more to receivers than note + bond - penalty.
fn payout_bound(copies: usize, names: usize) {
    let mut w = World::new(Params::V1);
    let a = Phone::new(1, false);
    w.join(&a, bhr(125));
    w.fund(&a.owner, bhr(25));
    w.wait(168 * HOUR);
    let n = w.issue(&a, LotKind::Note, bhr(25), 1).unwrap();
    let at = chain_of(&n, &[], &[]);
    let now = w.host.time_ms;
    for i in 0..copies + names {
        if i == copies {
            w.wait(3 * HOUR);
        }
        let to = OwnerCommit([i as u8 + 1; 32]);
        w.redeem(&n.id, &[steal_sign(&a, &at, &n, &n, 1, to, 1, now)], None)
            .unwrap();
    }
    w.wait(100 * HOUR);
    let paid: u64 = (0..copies + names)
        .map(|i| w.balance(&OwnerCommit([i as u8 + 1; 32])))
        .sum();
    let bound = match copies + names {
        1 => bhr(25),
        // Up to five are whole.
        n @ 2..=5 => bhr(25 * n as u64),
        _ => bhr(125),
    };
    assert!(paid <= bound.micro());
    if copies + names <= 5 {
        assert_eq!(paid, bound.micro());
    }
}

fn no_crash(b: &[u8]) {
    fn same<T: Decode + Encode>(b: &[u8]) {
        if let Ok(v) = T::from_bytes(b) {
            assert_eq!(v.to_bytes(), b);
        }
    }
    same::<Lot>(b);
    same::<Hop>(b);
    same::<SignedHop>(b);
    same::<HeldNote>(b);
    same::<CopyProof>(b);
    same::<Flag>(b);
    same::<Diary>(b);
    same::<Invite>(b);
    same::<Hello>(b);
    same::<Message>(b);
    same::<attest::Evidence>(b);
    same::<nearby::Ask>(b);
    same::<nearby::Answer>(b);
    let _ = Journal::from_bytes(b);
    let _ = FlagStore::from_bytes(b);
    for k in module::KINDS {
        if let Ok(c) = Call::parse(k, b) {
            assert_eq!(c.body(), b);
        }
    }
    let _ = attest::android::describe(b);
    let _ = attest::x509::Cert::parse(b);
}

/// Real encodings to damage.
fn seeds() -> &'static Vec<Vec<u8>> {
    static S: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    S.get_or_init(|| {
        let mut w = World::new(Params::V1);
        let a = Phone::new(1, true);
        w.join(&a, bhr(300));
        w.fund(&a.owner, bhr(100));
        w.wait(168 * HOUR);
        let n = w.issue(&a, LotKind::Note, bhr(100), 1).unwrap();
        let at = chain_of(&n, &[], &[]);
        let x = steal_sign(&a, &at, &n, &n, 1, OwnerCommit([1; 32]), 1, w.host.time_ms);
        let y = steal_sign(&a, &at, &n, &n, 1, OwnerCommit([2; 32]), 1, w.host.time_ms);
        let lot = ProvenLot {
            lot: n.clone(),
            proof: vec![1; 50],
        };
        let proof = CopyProof::new(x.clone(), y).unwrap();
        let held = HeldNote {
            note: lot.clone(),
            hops: vec![x.clone()],
            relays: vec![],
        };
        let mut all = vec![
            n.to_bytes(),
            x.to_bytes(),
            proof.to_bytes(),
            Flag {
                proof: proof.clone(),
                lot,
            }
            .to_bytes(),
            held.to_bytes(),
            Message::Offer {
                held: Box::new(held),
                relay: None,
                warned: true,
            }
            .to_bytes(),
            Call::CopyProof {
                proof: Box::new(proof),
                history: vec![],
            }
            .body(),
            Call::Redeem {
                note: n.id,
                hops: vec![x.clone()],
                claim: Some(Box::new(x)),
            }
            .body(),
        ];
        for l in include_str!("data/android-made-up.txt").lines().take(4) {
            all.push(bhram_core::hash::from_hex(l.split_once(' ').unwrap().1, 9999).unwrap());
        }
        all
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn money_is_conserved_and_the_honest_are_safe(acts in prop::collection::vec(act(), 1..25), many in any::<bool>()) {
        story(acts, if many { FOUR_HOPS } else { Params::V1 });
    }
    #[test]
    fn receivers_never_get_more_than_the_bound(copies in 1usize..6, names in 0usize..6) {
        payout_bound(copies, names);
    }
}
proptest! {
    #![proptest_config(ProptestConfig { cases: 20_000, ..ProptestConfig::default() })]

    #[test]
    fn random_bytes_do_not_crash(b in prop::collection::vec(any::<u8>(), 0..400)) {
        no_crash(&b);
    }
    #[test]
    fn damaged_messages_do_not_crash(
        which in any::<usize>(), at in any::<usize>(), to in any::<u8>(), cut in any::<usize>(), how in 0..3,
    ) {
        let s = seeds();
        let mut b = s[which % s.len()].clone();
        let i = at % b.len();
        match how {
            0 => b[i] = to,
            1 => b.truncate(cut % b.len()),
            _ => b.insert(i, to),
        }
        no_crash(&b);
    }
    /// Even the authenticated other side may send nonsense symbols.
    #[test]
    fn symbols_from_a_hostile_partner(
        packets in prop::collection::vec((1u32..5_000, prop::collection::vec((0u32..40, any::<u8>()), 1..12)), 1..6)
    ) {
        use hmac::{KeyInit, Mac};
        let mut rx = Receiver::new(&[1; 32], 1);
        for (len, syms) in packets {
            let mut p = 1u64.to_le_bytes().to_vec();
            p.extend(len.to_le_bytes());
            for (id, fill) in syms {
                p.extend(id.to_le_bytes());
                p.extend([fill; bhram_offline::frames::SYMBOL]);
            }
            let mut m = hmac::Hmac::<sha2::Sha256>::new_from_slice(&[1; 32]).unwrap();
            m.update(b"bhram-offline-frame");
            m.update(&p);
            p.extend(&m.finalize().into_bytes()[..16]);
            let _ = rx.packet(&p);
        }
    }
}
