//! The trap: what does not open it. That something does can only be shown
//! by whoever breaks the pool.
#![cfg(not(debug_assertions))]
use bhram_core::{Encode, GenesisHash, OwnerCommit};
use bhram_private::proof::{prove, prove_trace, Proof};
use bhram_private::trace::{generate, InputWitness, OutputWitness, Witness};
use bhram_private::Trap;

fn dummy(n: u8) -> InputWitness {
    InputWitness {
        spend_key: [n; 32],
        nullifier_key: [n + 1; 32],
        value: 0,
        blinding: [n; 24],
        position: n.into(),
        path: [[0; 32]; 28],
        dummy: true,
    }
}
fn out(value: u64) -> OutputWitness {
    OutputWitness {
        owner: [9; 32],
        value,
        blinding: [8; 24],
    }
}

#[test]
fn no_honest_or_simply_dishonest_prover_opens_it() {
    let (net, me, other) = (GenesisHash([1; 32]), OwnerCommit([2; 32]), OwnerCommit([3; 32]));
    let w = Witness {
        inputs: [dummy(10), dummy(20)],
        outputs: [out(0), out(0)],
    };
    let trap = |proof: Proof| Trap {
        nullifiers: [w.inputs[0].nullifier(0), w.inputs[1].nullifier(0)],
        commitments: [w.outputs[0].commitment(), w.outputs[1].commitment()],
        proof: proof.0,
    };
    let s = trap(Proof(vec![])).statement(&net, &me);
    assert!(prove(&s, &w, &[4; 32]).is_err());
    // A prover who claims it all the same.
    if let Ok(p) = prove_trace(&s, generate(&w, 0, 0, 1), [4; 32]) {
        assert!(trap(p).open(&net, &me).is_err());
    }
    // The same payment of nothing at all is true, and its proof is good for
    // that and not for the trap.
    let mut zero = s.clone();
    zero.value_out = 0;
    let good = trap(prove(&zero, &w, &[4; 32]).unwrap());
    assert!(good.open(&net, &me).is_err());
    assert_ne!(s.context, good.statement(&net, &other).context);
    assert!(good.to_bytes().len() <= bhram_core::params::MAX_MODULE_PROOF_BYTES);
}
