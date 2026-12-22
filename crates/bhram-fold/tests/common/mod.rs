#![allow(dead_code)]
use bhram_private::circuit::{Statement, DEPTH};
use bhram_private::hash::{node, Digest};
use bhram_private::trace::{InputWitness, OutputWitness, Witness};
use bhram_private::proof::{self, Proof};
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};

pub fn rng(seed: u64) -> ChaCha20Rng {
    ChaCha20Rng::seed_from_u64(seed)
}
pub fn bytes<const N: usize>(r: &mut ChaCha20Rng) -> [u8; N] {
    let mut b = [0; N];
    r.fill_bytes(&mut b);
    b
}

pub fn climb(leaf: Digest, position: u32, path: &[Digest; DEPTH]) -> Digest {
    path.iter().enumerate().fold(leaf, |n, (i, s)| {
        if position >> i & 1 == 0 {
            node(&n, s)
        } else {
            node(s, &n)
        }
    })
}

/// Two real inputs and two outputs. Both inputs share the root: the
/// second one's leaf is the first one's sibling.
pub fn honest(seed: u64, values: [u64; 4], value_in: u64, value_out: u64) -> (Statement, Witness) {
    let r = &mut rng(seed);
    let position = r.next_u32() % (1 << DEPTH);
    let mut input = |value, position| InputWitness {
        spend_key: bytes(r),
        nullifier_key: bytes(r),
        value,
        blinding: bytes(r),
        position,
        path: core::array::from_fn(|_| bytes(r)),
        dummy: false,
    };
    let mut a = input(values[0], position);
    let mut b = input(values[1], position ^ 1);
    b.path = a.path;
    a.path[0] = b.commitment();
    b.path[0] = a.commitment();
    let output = |r: &mut ChaCha20Rng, value| OutputWitness {
        owner: bytes(r),
        value,
        blinding: bytes(r),
    };
    let w = Witness {
        inputs: [a, b],
        outputs: [output(r, values[2]), output(r, values[3])],
    };
    let mut s = statement(&w, 7, value_in, value_out);
    s.context = bytes(r);
    (s, w)
}

pub fn statement(w: &Witness, tree: u32, value_in: u64, value_out: u64) -> Statement {
    Statement {
        root: climb(
            w.inputs[0].commitment(),
            w.inputs[0].position,
            &w.inputs[0].path,
        ),
        tree,
        nullifiers: [w.inputs[0].nullifier(tree), w.inputs[1].nullifier(tree)],
        commitments: [w.outputs[0].commitment(), w.outputs[1].commitment()],
        value_in,
        value_out,
        context: [9; 32],
    }
}


/// A real pool proof.
pub fn payment(seed: u64) -> (Statement, Proof) {
    let (s, w) = honest(seed, [700 + seed, 300, 600 + seed, 390], 0, 10);
    let p = proof::prove(&s, &w, &bytes(&mut rng(seed ^ 0xff))).unwrap();
    (s, p)
}
