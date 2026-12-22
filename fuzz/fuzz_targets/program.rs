#![no_main]
//! Any bytes as a published package: decoding, verifying and running
//! never crash, a package has one encoding, and what the verifier
//! accepts never reaches an impossible place.
use bhram_vm::{run, verify, Entry, Env, Instance, NoStorage, Package, Trap, Type, Value};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Ok(mut p) = Package::from_bytes(bytes) else {
        return;
    };
    assert_eq!(p.to_bytes(), bytes);
    // Nearly every random package states a wrong cost; give it the right
    // one so that the other rules are reached.
    bhram_vm::verify::measure(&mut p);
    if verify(&p).is_err() {
        return;
    }
    let env = Env {
        now_ms: 1_800_000_000_000,
        id: [1; 32],
        signers: &[[2; 32]],
        supply: &[1 << 40; 8],
        storage: &NoStorage,
    };
    let zero = |t: &Type| -> Option<Value> {
        // Enough zero bytes are a value of every type.
        p.decode_value(t, &mut bhram_core::Reader::new(&[0; 70_000])).ok()
    };
    let all = |f: &[bhram_vm::Field]| f.iter().map(|f| zero(&f.ty)).collect::<Option<Vec<_>>>();
    let internal = |r: Result<bhram_vm::Outcome, Trap>| {
        assert!(!matches!(r, Err(Trap::Internal(_) | Trap::OutOfCost | Trap::OutOfMemory)), "{r:?}");
    };
    if let Some(args) = all(&p.create.params) {
        internal(run(&p, Entry::Create, args, &env));
    }
    let (Some(terms), Some(state)) = (all(&p.terms), all(&p.state)) else {
        return;
    };
    let inst = Instance {
        terms,
        state,
        holds: p.holds.iter().map(|f| u64::from(matches!(f.ty, Type::Coin(_))) * 1_000).collect(),
    };
    for (i, a) in p.actions.iter().enumerate() {
        if let Some(args) = all(&a.params) {
            internal(run(&p, Entry::Action(i as u8, &inst), args, &env));
        }
    }
});
