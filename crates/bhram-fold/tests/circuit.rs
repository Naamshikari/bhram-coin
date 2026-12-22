//! The circuit against the native check, table by table, without proofs.
#![cfg(not(debug_assertions))]
mod common;
use bhram_fold::blake;
use bhram_fold::check;
use bhram_fold::inner::{self, PoolProof, Shape};
use bhram_fold::system::public_values;
use bhram_fold::tables;
use bhram_fold::wires::{Builder, F};
use common::*;
use p3_field::PrimeField32;
use rand_core::Rng;

#[test]
fn hashing_is_blake3() {
    let r = &mut rng(1);
    for len in [1usize, 2, 15, 16, 17, 255, 256, 257, 343, 512, 513, 800, 1025, 3000] {
        let words: Vec<u32> = (0..len).map(|_| r.next_u32()).collect();
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut b = Builder::default();
        let w: Vec<_> = words.iter().map(|v| b.word(*v)).collect();
        let d = b.hash(&w).map(|w| b.word_value(w));
        assert_eq!(d, inner::words_of(blake3::hash(&bytes).as_bytes()), "{len} words");
        let (program, values) = b.finish().unwrap();
        let (airs, traces) = (tables::prover_side(&program), tables::traces(&program, &values));
        let public = public_values(&[0; 8]);
        assert_eq!(check::constraints(&airs, &traces, &public), None, "{len} words");
        assert!(check::buses(&airs, &traces, &public));
    }
    assert_eq!(blake::ROWS, 32);
}

#[test]
fn a_real_proof_satisfies_the_circuit() {
    let shape = Shape::new().unwrap();
    let (s, p) = payment(1);
    let raw: inner::RawProof = postcard::from_bytes(&p.0).unwrap();
    let proof = PoolProof::new(&shape, &raw).expect("sizes");
    let mut b = Builder::default();
    let words: Vec<_> =
        s.to_field().unwrap().iter().map(|v: &F| b.word(v.to_unique_u32())).collect();
    inner::verify(&mut b, &shape, &words, &proof).unwrap();
    let (program, values) = b.finish().unwrap();
    println!("rows {:?}", tables::used_rows(&program));
    let (airs, traces) = (tables::prover_side(&program), tables::traces(&program, &values));
    let public = public_values(&[0; 8]);
    assert_eq!(check::constraints(&airs, &traces, &public), None);
    assert!(check::buses(&airs, &traces, &public));
}
