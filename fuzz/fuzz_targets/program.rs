#![no_main]
//! Any bytes as a published package: decoding, verifying and running
//! never crash, a package has one encoding, and what the verifier
//! accepts never reaches an impossible place.
use bhram_vm::{run, verify, Entry, Env, Instance, NoStorage, Package, Trap, Type, Value};
use libfuzzer_sys::fuzz_target;

/// The smallest value of a type.
fn least(p: &Package, t: &Type) -> Value {
    match t {
        Type::Bool => Value::Bool(false),
        Type::Int => Value::Int(0),
        Type::Wide => Value::Wide(0),
        Type::Time => Value::Time(0),
        Type::Key => Value::Key([1; 32]),
        Type::Hash => Value::Hash([0; 32]),
        Type::Bytes(_) => Value::Bytes(vec![]),
        Type::Amount(_) => Value::Amount(0),
        Type::Enum(_) => Value::Enum(0),
        // Only structs written earlier, which the verifier has checked.
        Type::Struct(i) => {
            let s = &p.structs[usize::from(*i)];
            Value::Struct(s.fields.iter().map(|f| least(p, &f.ty)).collect())
        }
        Type::List(..) => Value::List(vec![]),
        Type::Coin(a) => Value::Coin { asset: *a, amount: 0 },
        Type::Right(a) => Value::Right(*a),
        Type::Owed(_) => unreachable!("refused as a parameter"),
    }
}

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
    let zero = |t: &Type| Some(least(&p, t));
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
