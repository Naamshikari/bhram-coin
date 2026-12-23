//! Any bytes: no panic, bounded memory and time, one encoding only, and a
//! node that got them goes on.
mod hostile;
use bhram_consensus::wal::{MemWal, Read, Wal};
use bhram_consensus::Msg;
use bhram_core::{Decode, Encode, GenesisHash, VoteKind};
use bhram_hostile::{first_seed, mangle, rounds, storm, Meter, Rng};
use std::time::Instant;

#[global_allocator]
static METER: Meter = Meter;

#[test]
fn any_bytes() {
    storm(&hostile::readers(), rounds(300));
}

/// One node gets damaged messages all day, and still decides with the
/// honest majority.
#[test]
fn a_flooded_node_still_decides() {
    let net = hostile::Net::new();
    let good: Vec<Vec<u8>> = net.messages().iter().map(Msg::to_bytes).collect();
    let mut r = Rng::new(first_seed());
    for _ in 0..5 {
        let mut f = net.follower();
        let mut now = net.now();
        let mut read = 0;
        for i in 0..rounds(1_000) {
            let b = mangle(&mut r, r.clone().pick(&good), &good[i % good.len()]);
            // A whole second block is a decision; leave those out.
            let Ok(m) = Msg::from_bytes(&b) else { continue };
            if matches!(m, Msg::Blocks { .. }) {
                continue;
            }
            read += 1;
            now.mono_ms += 1;
            f.handle(now, [r.below(9) as u8; 32], m).expect("a peer cannot stop a node");
        }
        now.mono_ms += 20_000;
        f.tick(now).unwrap();
        f.handle(now, [1; 32], net.proposal()).unwrap();
        for kind in [VoteKind::Prevote, VoteKind::Precommit] {
            for i in 0..4 {
                let v = net.vote(i, kind, 2, 0, Some(net.blocks[1].0.hash()));
                f.handle(now, [1; 32], Msg::Vote(v)).unwrap();
            }
        }
        assert_eq!(f.app.tip().height, 2, "stuck after {read} strange messages");
    }
}

/// FUZZ-FOUND 1. What stands behind the last whole record is a torn write
/// and may be as long as a block (4 MiB), or a run of zeros where the file
/// system had grown the file but not filled it. Looking for lost records
/// in it must not take minutes, or a node that lost power stays away.
#[test]
fn a_long_torn_tail_is_read_in_a_moment() {
    let g = GenesisHash([7; 32]);
    let (mut w, _) = Wal::open(MemWal::default(), g, 1).unwrap();
    w.append(b"one").unwrap();
    let start = w.into_store().0;
    let noise = Rng::new(3).bytes(256 << 10);
    for (what, tail) in [("zeros", vec![0; 64 << 10]), ("noise", noise)] {
        let bytes = [start.clone(), tail].concat();
        let t = Instant::now();
        let (_, read) = Wal::open(MemWal(bytes), g, 1).unwrap();
        assert_eq!(read, Read::Records(vec![b"one".to_vec()]));
        // A 64th of a block each: a second here is a minute or more there.
        assert!(t.elapsed().as_millis() < 1_000, "{what}: {:?}", t.elapsed());
    }
}
