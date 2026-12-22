//! The circuit that checks compressed proofs, against real compressed
//! proofs of a small program: few queries, all six tables, of four
//! different heights.
#![cfg(not(debug_assertions))]
use bhram_fold::check;
use bhram_fold::hashing::{Blake3, Hashing};
use bhram_fold::inner::words_of;
use bhram_fold::recursive::{self, ChildProof, Shape};
use bhram_fold::system::{public_values, Key, Prover, Settings, Verifier};
use bhram_fold::tables;
use bhram_fold::wires::{Builder, Program, Values, Word, E, F};
use p3_field::PrimeCharacteristicRing;
use std::sync::OnceLock;

const SETTINGS: Settings = Settings {
    log_blowup: 2,
    queries: 5,
    query_grinding: 6,
    commit_grinding: 3,
    batch_grinding: 4,
    log_arity: 3,
    log_final: 5,
};
const DOMAIN: [u8; 32] = [7; 32];

/// Uses every table: hashing, arithmetic, packing, runs, splits. Makes
/// `hashes` compressions and publishes a digest of `seed`.
fn small(seed: u32, hashes: usize) -> (Program, Values) {
    let mut b = Builder::default();
    let start: [Word; 8] = core::array::from_fn(|i| b.word(seed.wrapping_mul(i as u32 + 1)));
    let mut d = b.hash(&start);
    for _ in 1..hashes {
        d = b.hash(&d);
    }
    let one = b.base_number_of(start[0]);
    let two = b.combine(&start, one);
    b.inverse(two);
    let bits: Vec<_> = (0..4).flat_map(|i| b.split(d[i]).1).collect();
    let mut sum = two;
    for bit in bits {
        sum = b.mul_add(sum, bit, two);
    }
    b.power_of_2(sum, 400);
    assert!(b.value(sum) != E::ZERO);
    for w in d {
        b.publish(w);
    }
    b.finish().unwrap()
}

struct Setup {
    prover: Prover,
    values: Values,
    key: Key,
    shape: Shape,
    public: [u32; 8],
    proof: Vec<u8>,
}
fn setup() -> &'static Setup {
    static S: OnceLock<Setup> = OnceLock::new();
    S.get_or_init(|| {
        let (program, values) = small(5, 60);
        let public = program.public.iter().map(|p| match p {
            bhram_fold::wires::Pin::Make(w) | bhram_fold::wires::Pin::Read(w) => values.words[*w as usize],
            bhram_fold::wires::Pin::None => 0,
        });
        let public: [u32; 8] = public.collect::<Vec<_>>().try_into().unwrap();
        let prover = Prover::new(SETTINGS, DOMAIN, program).unwrap();
        let key = prover.key().unwrap();
        println!("child tables, log rows {:?}", key.log_rows);
        let proof = prover.prove(&values).unwrap();
        Verifier::new(SETTINGS, &DOMAIN, &key).unwrap().verify(&public, &proof).unwrap();
        let shape = Shape::new(SETTINGS, DOMAIN, key.log_rows).unwrap();
        Setup { prover, values, key, shape, public, proof }
    })
}

fn circuit(s: &Setup, fixed: &[u8; 32], public: &[u32; 8], proof: &ChildProof<[u32; 8]>) -> Option<(Program, Values)> {
    let mut b = Builder::default();
    let fixed = b.digest(&words_of(fixed));
    let public = b.digest(public);
    let items = recursive::public_items::<Blake3>(&mut b, &public);
    recursive::verify::<Blake3>(&mut b, &s.shape, &fixed, &items, proof).ok()?;
    Some(b.finish().unwrap())
}
/// Whether the filled circuit satisfies every constraint and both buses.
fn holds((program, values): &(Program, Values)) -> bool {
    let (airs, traces) = (tables::prover_side(program), tables::traces(program, values));
    let public = public_values(&[0; 8]);
    check::constraints(&airs, &traces, &public).is_none() && check::buses(&airs, &traces, &public)
}

#[test]
fn a_real_compressed_proof_satisfies_the_circuit() {
    let s = setup();
    let logs = s.key.log_rows;
    let different: std::collections::BTreeSet<_> = logs.iter().collect();
    assert!(different.len() >= 4, "heights {logs:?}");
    let proof = ChildProof::parse(&s.shape, &s.proof).unwrap();
    let filled = circuit(s, &s.key.fixed, &s.public, &proof).unwrap();
    println!("rows {:?}", tables::used_rows(&filled.0));
    assert!(holds(&filled));
}

#[test]
fn the_circuit_does_not_depend_on_the_proof() {
    let s = setup();
    let proof = ChildProof::parse(&s.shape, &s.proof).unwrap();
    let (program, _) = circuit(s, &s.key.fixed, &s.public, &proof).unwrap();
    // The blank proof fails its checks, but writes down the same program.
    // Its challenges are lucky or not like any other's.
    let blank = ChildProof::blank(&s.shape, Blake3::blank());
    let (empty, _) = circuit(s, &[0; 32], &[0; 8], &blank).expect("unlucky");
    assert!(program == empty);
}

#[test]
fn the_circuit_refuses_what_the_native_check_refuses() {
    let s = setup();
    let native = Verifier::new(SETTINGS, &DOMAIN, &s.key).unwrap();
    let good = ChildProof::parse(&s.shape, &s.proof).unwrap();
    // Another statement, another key.
    for i in 0..8 {
        let mut public = s.public;
        public[i] ^= 1 << (4 * i);
        assert!(native.verify(&public, &s.proof).is_err());
        assert!(!circuit(s, &s.key.fixed, &public, &good).is_some_and(|f| holds(&f)), "word {i}");
    }
    let mut fixed = s.key.fixed;
    fixed[9] ^= 1;
    assert!(!circuit(s, &fixed, &s.public, &good).is_some_and(|f| holds(&f)));

    // One bit of the proof. Every part is hit: the step is far below the
    // size of the smallest part that repeats per query.
    let (mut reached, mut unlucky, n) = (0, 0, s.proof.len());
    for at in (2..n).step_by((n / 120).max(1)) {
        let mut bad = s.proof.clone();
        bad[at] ^= 1;
        assert!(native.verify(&s.public, &bad).is_err(), "byte {at}");
        let Ok(proof) = ChildProof::parse(&s.shape, &bad) else { continue };
        match circuit(s, &s.key.fixed, &s.public, &proof) {
            None => unlucky += 1,
            Some(f) => assert!(!holds(&f), "byte {at}"),
        }
        reached += 1;
    }
    println!("{reached} damaged proofs reached the circuit and were refused, {unlucky} unlucky");
    assert!(reached >= 80 && unlucky <= 1);
}

/// Damage above changes the transcript and with it every check at once.
/// Here the real prover runs on false tables, so the transcript is right
/// and only the check that matters can refuse.
#[test]
fn proofs_of_false_tables_are_refused() {
    let s = setup();
    let native = Verifier::new(SETTINGS, &DOMAIN, &s.key).unwrap();
    let program = s.prover.program();
    let airs = tables::prover_side(program);
    let honest = tables::traces(program, &s.values);
    let public = public_values(&s.public);
    let refused = |traces: &[tables::Matrix], what: &str| {
        let proof = s.prover.prove_traces(traces, &public).unwrap();
        assert!(native.verify(&s.public, &proof).is_err(), "{what}: native");
        let proof = ChildProof::parse(&s.shape, &proof).expect("same sizes");
        assert!(!circuit(s, &s.key.fixed, &s.public, &proof).is_some_and(|f| holds(&f)), "{what}: circuit");
    };
    // One cell of each table: a constraint, a bus, or both.
    let used = tables::used_rows(program);
    println!("rows used by the child {used:?}");
    for table in 0..6 {
        let mut t = honest.clone();
        let width = t[table].width;
        // Row 2, or the first where the program fills fewer rows: what
        // stands in the rows after them means nothing.
        let row = if used[table] > 2 { 2 } else { 0 };
        t[table].values[row * width] += F::ONE;
        let name = airs[table].name();
        let harmless = check::constraints(&airs, &t, &public).is_none() && check::buses(&airs, &t, &public);
        assert!(!harmless, "{name}: a cell without meaning");
        refused(&t, name);
    }
    // 0 = 0 * 0 where another product was read: every constraint holds,
    // and only the sum over all buses shows it.
    let zero = F::ZERO;
    let product = |g: &bhram_fold::wires::Gate| {
        (g.m, g.p, g.q, g.k, g.x) == (F::ONE, zero, zero, zero, zero)
    };
    let row = program.gates.iter().position(product).unwrap();
    let mut t = honest.clone();
    t[1].row_mut(row).fill(zero);
    assert_eq!(check::constraints(&airs, &t, &public), None);
    assert!(!check::buses(&airs, &t, &public));
    refused(&t, "bus only");
}

/// The whole step once, with the settings of a record outside and the
/// small child inside: a proof that a proof was checked.
#[test]
#[ignore = "half a minute of processor time; prints what it costs"]
fn a_proof_of_a_proof() {
    let s = setup();
    let child = ChildProof::parse(&s.shape, &s.proof).unwrap();
    let (program, values) = circuit(s, &s.key.fixed, &s.public, &child).unwrap();
    let rows = tables::used_rows(&program);
    let outer = bhram_fold::epoch::SETTINGS;
    let prover = Prover::new(outer, DOMAIN, program).unwrap();
    let key = prover.key().unwrap();
    let t = std::time::Instant::now();
    let proof = prover.prove(&values).unwrap();
    println!("rows {rows:?} in {:?}, {} bytes, {:.1} s", key.log_rows, proof.len(), t.elapsed().as_secs_f64());
    for l in std::fs::read_to_string("/proc/self/status").unwrap().lines().filter(|l| l.starts_with("VmHWM")) {
        println!("{l}");
    }
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let ticks: Vec<_> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
    println!("processor time of this test program so far: {} + {} hundredths", ticks[11], ticks[12]);
    let check = Verifier::new(outer, &DOMAIN, &key).unwrap();
    check.verify(&[0; 8], &proof).unwrap();
    let mut bad = proof.clone();
    bad[proof.len() / 2] ^= 1;
    assert!(check.verify(&[0; 8], &bad).is_err());
}
