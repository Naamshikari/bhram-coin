//! The beacon and the daily draw, in a real chain with 105 bonds.
mod common;
use bhram_core::*;
use bhram_ledger::params::*;
use bhram_ledger::*;
use common::*;

fn set_of(c: &Chain) -> std::sync::Arc<ValidatorSet> {
    c.ledger.validators_at(c.ledger.height() + 1).unwrap()
}

#[test]
fn every_leader_adds_its_one_value() {
    let mut c = Chain::new(4, 5 * HEARTBEAT_MS);
    c.beat();
    let (b, _) = c.build(HEARTBEAT_MS, &[]);
    let b = b.unwrap();
    // Somebody else's value, or one for another height.
    let other = c
        .signers
        .iter()
        .find(|k| k.commit() != b.header.proposer)
        .unwrap();
    let mut bad = b.clone();
    bad.header.reveal = c.reveal(&other.commit());
    assert_eq!(c.try_block(&bad), Err(Error::Block("leader chain element")));
    let mut old = b.clone();
    old.header.reveal = c.blocks[0].0.header.reveal;
    assert_eq!(c.try_block(&old), Err(Error::Block("leader chain element")));
    // Whoever leads, the state differs: the value really counts.
    let roots: std::collections::BTreeSet<_> = c
        .signers
        .iter()
        .map(|k| {
            let p = k.commit();
            c.ledger
                .build_block(
                    c.ledger.time_ms() + HEARTBEAT_MS,
                    p,
                    c.reveal(&p),
                    None,
                    c.parent(),
                    &[],
                )
                .unwrap()
                .0
                .unwrap()
                .header
                .state_root
        })
        .collect();
    assert_eq!(roots.len(), 4);
    // The seed changes with the epoch, and with it the order of leaders.
    c.push(b);
    let before = set_of(&c);
    let now = c.ledger.epoch();
    c.until_epoch(now + 1);
    let after = set_of(&c);
    assert_ne!(before.seed(), after.seed());
    let order = |s: &ValidatorSet| -> Vec<_> {
        (100..140).map(|h| s.proposer(&c.net(), h, 0).id).collect()
    };
    assert_ne!(order(&before), order(&after));
}

#[test]
fn above_a_hundred_the_seats_are_drawn_once_a_day() {
    const N: u8 = 105;
    // A long first epoch: one founder decides alone while all bond.
    let mut c = Chain::new(1, 3600 * 1000);
    let rich = key(6, 0);
    c.fund(&rich, 1);
    let owners: Vec<_> = (0..N).map(|i| key(4, i)).collect();
    for group in owners.chunks(50) {
        let pays: Vec<_> = group.iter().map(|k| (k.commit(), MIN_FEE_MICRO)).collect();
        let tx = c.act(&rich, Payload::Transfer, &pays, &[]);
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    for (i, w) in owners.iter().enumerate() {
        let ten: Vec<Tx> = (0..10).map(|k| c.faucet_n(w, bhram(100), k)).collect();
        c.block(MIN_BLOCK_MS, &ten);
        let v = key(5, i as u8);
        let tx = c.bond(w, &v, bhram(1000));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v);
    }
    assert_eq!(c.ledger.epoch(), 0);
    let hour = |c: &mut Chain| c.block(3600 * 1000, &[]);
    // Leader chains begin to count up to a hundred heights after their
    // registration, so not all come in at one boundary. Until more than a
    // hundred are there, and for one epoch more because their bonds are
    // too fresh to draw by, everybody who sits votes by bond.
    let starts = c.ledger.validator_info();
    let last = starts.iter().map(|v| v.chain.first_height).max().unwrap();
    while c.ledger.height() < last {
        c.beat();
    }
    let mut early = 0;
    while set_of(&c).total() != seats::SEATS {
        let s = set_of(&c);
        let by_bond = |m: &Member| m.weight >= bhram(100).micro();
        assert!(s.members().len() <= 100 && s.members().iter().all(by_bond));
        early += 1;
        assert!(early < 8, "no draw");
        hour(&mut c);
    }
    let first = set_of(&c);
    assert_eq!(first.total(), seats::SEATS);
    assert_eq!(first.quorum(), 67);
    // The one starter weighs as much as all 105 others together while the
    // start lasts; each of them has one seat.
    let starter = c.signers[0].commit();
    let half = first.get(&starter).unwrap().weight;
    assert_eq!(half, 50);
    assert_eq!(first.members().len(), 51, "equal bonds, one seat each");
    let one = |m: &Member| m.weight == 1 || m.id == starter;
    assert!(first.members().iter().all(one));

    // The same people for the rest of the day, another seed every hour.
    let ids = |s: &ValidatorSet| s.members().iter().map(|m| m.id).collect::<Vec<_>>();
    let day = c.ledger.time_ms() / DRAW_MS;
    let mut hours = 0;
    while (c.ledger.time_ms() + 3600 * 1000) / DRAW_MS == day {
        hour(&mut c);
        assert_eq!(ids(&set_of(&c)), ids(&first));
        assert_ne!(set_of(&c).seed(), first.seed());
        hours += 1;
        if hours == 2 {
            // One who sits leaves: the seat stays empty.
            let gone = (0..N).find(|i| first.get(&key(5, *i).commit()).is_some());
            let i = gone.unwrap();
            let pay = c.pay(&rich, &owners[i as usize], 2 * MIN_FEE_MICRO);
            c.block(MIN_BLOCK_MS, &[pay]);
            let p = Payload::Unbond {
                validator: key(5, i).commit(),
                amount: bhram(1000),
            };
            let tx = c.act(&owners[i as usize], p, &[], &[]);
            c.block(MIN_BLOCK_MS, &[tx]);
            // One block passes the hour, the next one turns the epoch.
            hour(&mut c);
            c.beat();
            let now = set_of(&c);
            assert_eq!(now.members().len(), 50);
            assert!(now.members().iter().all(|m| first.get(&m.id).is_some()));
            break;
        }
    }
    assert!(hours >= 1);
    while c.ledger.time_ms() / DRAW_MS == day {
        hour(&mut c);
    }
    let second = set_of(&c);
    assert_ne!(ids(&second), ids(&first), "a new day, a new draw");
    assert_eq!(second.total(), seats::SEATS);
    // Everything about the draw survives a snapshot.
    let head = &c.blocks.last().unwrap().0.header;
    let back = Ledger::restore(&c.genesis, &c.ledger.snapshot(), head).unwrap();
    assert_eq!(back.state_root(), c.ledger.state_root());
    // And a replay from the beginning ends in the same place.
    let mut again = Ledger::genesis(&c.genesis).unwrap();
    for (b, _) in &c.blocks {
        again.apply_block(b, Parent::Proven).unwrap();
    }
    assert_eq!(again.state_root(), c.ledger.state_root());
}
