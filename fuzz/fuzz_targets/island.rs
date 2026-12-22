//! Everything a stranger's phone, a node or a certificate can send to
//! island notes. First byte picks the reader.
#![no_main]
use bhram_core::{Decode, Encode, GenesisHash};
use bhram_island::ledger::LockProof;
use bhram_island::module::*;
use bhram_island::*;
use libfuzzer_sys::fuzz_target;

fn same<T: Decode + Encode>(b: &[u8]) {
    if let Ok(v) = T::from_bytes(b) {
        assert_eq!(v.to_bytes(), b);
    }
}
fuzz_target!(|data: &[u8]| {
    let Some((which, b)) = data.split_first() else {
        return;
    };
    match which % 9 {
        0 => same::<Message>(b),
        1 => same::<Certificate>(b),
        2 => same::<Roster>(b),
        3 => same::<CopyProof>(b),
        4 => same::<KeeperProof>(b),
        5 => same::<LockProof>(b),
        6 => {
            same::<IslandRec>(b);
            same::<NoteRec>(b);
            same::<KeeperRec>(b);
        }
        7 => {
            let _ = payer::Purse::open(GenesisHash([7; 32]), b, 1);
        }
        _ => {
            for k in KINDS {
                if let Ok(c) = Call::parse(k, b) {
                    assert_eq!(c.body(), b);
                }
            }
        }
    }
});
