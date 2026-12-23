//! Merges with small sizes: what a merge binds, and that a false child is refused by the circuit itself.
use bhram_recursion::block;
use bhram_recursion::field::K;
use bhram_recursion::merge::*;
use bhram_recursion::payment::example;
use bhram_recursion::prover::satisfied;
use bhram_recursion::transcript::hash_words;
use bhram_recursion::verify::Refused;

fn node(a: &Record, b: &Record) -> [K; 4] {
    let w: Vec<u64> = a.d.iter().chain(&b.d).map(|k| k.0).collect();
    hash_words(&w).map(K)
}

#[test]
fn a_merge_binds_its_children_and_refuses_false_ones() {
    let pr = Prover::new(Params::weak()).unwrap();
    println!("{:?}", pr.sizes);
    let ok = |r: &Record| check(&pr.params, &pr.table, r);
    let leaves: Vec<Record> = (0..4).map(|i| example(i)).enumerate().map(|(i, (s, w))| pr.leaf(&s, &w, &[i as u64; 4]).unwrap()).collect();
    leaves.iter().for_each(|l| assert_eq!(ok(l), Ok(())));
    let m: Vec<Record> = leaves.chunks(2).map(|k| pr.merge([&k[0], &k[1]], &[7; 4]).unwrap()).collect();
    m.iter().for_each(|m| assert_eq!(ok(m), Ok(())));
    let top = pr.merge([&m[0], &m[1]], &[8; 4]).unwrap();
    assert_eq!(ok(&top), Ok(()));
    let top2 = pr.merge([&top, &top], &[9; 4]).unwrap();
    assert_eq!((ok(&top2), top2.layer), (Ok(()), 3));

    // the record names exactly these children in this order
    assert_eq!(m[0].d, node(&leaves[0], &leaves[1]));
    assert_eq!(top.d, node(&m[0], &m[1]));
    for d in [node(&m[1], &m[0]), node(&m[0], &m[0]), node(&m[1], &m[1]), m[0].d] {
        let mut r = top.clone();
        r.d = d;
        assert!(ok(&r).is_err());
    }
    // another number or layer
    for (id, layer) in [(3, 1), (3, 3), (2, 2), (2, 1), (1, 0), (0, 2), (4, 2), (8, 2), (3, 64)] {
        assert!(ok(&Record { id, layer, ..top.clone() }).is_err());
        // the same against m[0], whose own number and layer are 2 and 1
        assert_eq!((m[0].id, m[0].layer), (2, 1));
        if (id, layer) != (2, 1) {
            assert!(ok(&Record { id, layer, ..m[0].clone() }).is_err(), "{id} {layer}");
        }
    }
    // every word of the accumulator, some of the proof, lengths
    for i in 0..top.acc.len() {
        let mut r = top.clone();
        r.acc[i] ^= 1 << (i % 64);
        assert!(ok(&r).is_err());
    }
    for i in (0..top.proof.len()).step_by(97) {
        let mut r = top.clone();
        r.proof[i] ^= 1 << (i % 64);
        assert!(ok(&r).is_err());
    }
    let mut r = top.clone();
    r.acc.pop();
    assert_eq!(ok(&r), Err(Refused::Length));

    // children that do not pass: the builder refuses, and the circuit of a prover who goes on is not satisfied
    let mut lies: Vec<(&str, Record, Record)> = vec![];
    let changed = |r: &Record, f: &dyn Fn(&mut Record)| {
        let mut r = r.clone();
        f(&mut r);
        r
    };
    lies.push(("a child of circuit 2 as one of circuit 3", changed(&m[0], &|r| r.id = 3), m[1].clone()));
    lies.push(("a child of circuit 3 as one of circuit 2", changed(&top, &|r| r.id = 2), top.clone()));
    lies.push(("a number that is neither", changed(&m[0], &|r| r.id = 4), m[1].clone()));
    lies.push(("another digest", changed(&m[0], &|r| r.d = m[1].d), m[1].clone()));
    lies.push(("no second child", m[0].clone(), changed(&m[1], &|r| r.proof.fill(0))));
    lies.push(("another accumulator", m[0].clone(), changed(&m[1], &|r| r.acc = m[0].acc.clone())));
    lies.push(("a child of another layer", top.clone(), m[1].clone()));
    lies.push(("a leaf's digest", leaves[0].clone(), changed(&leaves[1], &|r| r.d[2] += K(1))));
    lies.push(("a leaf's proof", changed(&leaves[0], &|r| r.proof[9] ^= 1), leaves[1].clone()));
    for (what, a, b) in &lies {
        assert!(pr.merge([a, b], &[1; 4]).is_err(), "{what}");
        let (b, r) = pr.witness([a, b], true).unwrap();
        println!("{what}: {:?}", b.violated());
        assert!(!b.violated().is_empty(), "{what}");
        let sys = &pr.params.merge;
        let built = b.finish(sys).unwrap();
        assert!(built.entries == pr.table.circuit(r.id as usize), "{what}: the same circuit");
        assert!(!satisfied(sys, block::triple(), &built.entries, &built.z), "{what}");
    }
    // one of them to the end: the proof of an unsatisfied circuit is refused
    let (_, a, b) = &lies[3];
    let r = pr.prove(pr.witness([a, b], true).unwrap(), &[2; 4]).unwrap();
    assert!(ok(&r).is_err());
}
