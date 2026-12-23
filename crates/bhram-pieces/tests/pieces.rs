//! Cut, seal, prove, lose, restore and repair, over runs of many items.

use bhram_core::{Decode, Encode, Hash32};
use bhram_pieces::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    /// Some different columns in random order.
    fn columns(&mut self, count: usize) -> Vec<u8> {
        let mut all: Vec<u8> = (0..COLUMNS as u8).collect();
        for i in (1..all.len()).rev() {
            all.swap(i, self.below(i as u64 + 1) as usize);
        }
        all.truncate(count);
        all
    }
}

/// Items, the 96 columns they become, and the seal a chain would hold.
fn epoch(r: &mut Rng, sizes: &[usize]) -> (Vec<Vec<u8>>, Vec<Vec<u8>>, Seal) {
    let items: Vec<Vec<u8>> = sizes.iter().map(|n| r.bytes(*n)).collect();
    let mut columns = vec![Vec::new(); COLUMNS];
    let mut sealer = Sealer::default();
    assert_eq!(sealer.seal(), Seal::default());
    for item in &items {
        let strips = cut(item);
        for (c, s) in columns.iter_mut().zip(&strips) {
            c.extend_from_slice(s);
        }
        sealer.push(&strips).unwrap();
        // A node may stop and go on at any block.
        sealer = Sealer::from_bytes(&sealer.to_bytes()).unwrap();
        assert_eq!(sealer.seal(), Seal::of(&columns).unwrap());
    }
    (items, columns, sealer.seal())
}
fn held<'a>(columns: &'a [Vec<u8>], names: &[u8]) -> Vec<(u8, &'a [u8])> {
    names
        .iter()
        .map(|c| (*c, columns[usize::from(*c)].as_slice()))
        .collect()
}
const SIZES: [usize; 9] = [0, 1, 24, 25, 300, 8_184, 8_185, 40_000, 7];

#[test]
fn any_third_restores_everything() {
    let mut r = Rng(1);
    let (items, columns, seal) = epoch(&mut r, &SIZES);
    let first: Vec<u8> = (0..32).collect();
    let last: Vec<u8> = (64..96).collect();
    let mut sets = vec![first, last];
    sets.extend((0..6).map(|_| r.columns(DATA)));
    for names in sets {
        let back = restore(&seal, &held(&columns, &names)).unwrap();
        assert_eq!(back.items, items);
        assert_eq!(back.columns, columns);
    }
    let few = r.columns(DATA - 1);
    let mut have = held(&columns, &few);
    assert_eq!(restore(&seal, &have), Err(Error::TooFew { have: 31 }));
    // The same column twice does not count twice.
    have.push(have[0]);
    assert_eq!(restore(&seal, &have), Err(Error::TooFew { have: 31 }));
}

#[test]
fn a_false_column_is_found_and_left_out() {
    let mut r = Rng(2);
    let (items, columns, seal) = epoch(&mut r, &[5_000, 900]);
    let roots = column_roots(&columns);
    let names = r.columns(40);
    let mut have = held(&columns, &names);
    let mut bad = columns[usize::from(names[3])].clone();
    bad[17] ^= 1;
    have[3].1 = &bad;
    assert_eq!(restore(&seal, &have), Err(Error::NotSealed));
    have.retain(|(c, b)| {
        let beside = Seal::beside(&roots, *c).unwrap();
        seal.check_column(*c, b, &beside).is_ok()
    });
    assert_eq!(have.len(), 39);
    assert_eq!(restore(&seal, &have).unwrap().items, items);
}

#[test]
fn a_lost_column_is_made_again() {
    let mut r = Rng(3);
    let (_, columns, seal) = epoch(&mut r, &SIZES);
    let roots = column_roots(&columns);
    for lost in [0u8, 31, 32, 95] {
        let mut names = r.columns(60);
        names.retain(|c| *c != lost);
        let new = repair(&seal, &held(&columns, &names), lost).unwrap();
        assert_eq!(new, columns[usize::from(lost)]);
        let beside = Seal::beside(&roots, lost).unwrap();
        seal.check_column(lost, &new, &beside).unwrap();
        assert!(seal.check_column(lost ^ 1, &new, &beside).is_err());
    }
    assert_eq!(
        repair(&seal, &held(&columns, &r.columns(40)), 96),
        Err(Error::NoSuchColumn)
    );
}

#[test]
fn a_cell_proof_holds_for_its_place_only() {
    let mut r = Rng(4);
    let (_, columns, seal) = epoch(&mut r, &[60_000, 12_345]);
    let roots = column_roots(&columns);
    assert!(seal.cells() > 8);
    for n in 0..seal.cells() {
        let c = r.below(96) as u8;
        let beside = Seal::beside(&roots, c).unwrap();
        let p = CellProof::build(&columns[usize::from(c)], &beside, n).unwrap();
        p.verify(&seal, c, n).unwrap();
        assert_eq!(CellProof::from_bytes(&p.to_bytes()).unwrap(), p);
        assert!(p.verify(&seal, (c + 1) % 96, n).is_err());
        assert!(p.verify(&seal, c, (n + 1) % seal.cells()).is_err());
        assert!(p.verify(&Seal::default(), c, n).is_err());
        let changes: [fn(&mut CellProof); 6] = [
            |p| p.cell[0] ^= 1,
            |p| p.cell.push(0),
            |p| {
                p.cell.pop();
            },
            |p| p.inside[0].0[5] ^= 1,
            |p| p.beside[5].0[5] ^= 1,
            |p| {
                p.beside.pop();
            },
        ];
        for change in changes {
            let mut q = p.clone();
            change(&mut q);
            assert!(q.verify(&seal, c, n).is_err());
        }
    }
    let beside = Seal::beside(&roots, 0).unwrap();
    assert_eq!(
        CellProof::build(&columns[0], &beside, seal.cells()),
        Err(Error::NoSuchCell)
    );
}

#[test]
fn an_empty_epoch_and_wrong_strips() {
    let none = Seal::default();
    assert_eq!(none.cells(), 0);
    assert!(restore(&none, &[]).unwrap().items.is_empty());
    let mut s = Sealer::default();
    let mut strips = cut(b"abc");
    assert!(s.push(&strips[1..]).is_err());
    strips[5].push(0);
    assert!(s.push(&strips).is_err());
    assert!(s.is_empty());
    assert!(s.push(&[]).is_err());
}

/// Decoders meet bytes from strangers.
#[test]
fn rubbish_never_panics() {
    let mut r = Rng(5);
    let (_, columns, seal) = epoch(&mut r, &[3_000]);
    for _ in 0..2_000 {
        let n = r.below(600) as usize;
        let b = r.bytes(n);
        let _ = Sealer::from_bytes(&b);
        let _ = Seal::from_bytes(&b);
        if let Ok(p) = CellProof::from_bytes(&b) {
            assert!(p.verify(&seal, 0, 0).is_err());
        }
    }
    // Sealed rubbish: consistent columns whose bytes are no list of items.
    let mut wrong = columns.clone();
    for c in &mut wrong {
        c.truncate(1);
    }
    let short = Seal::of(&wrong).unwrap();
    let names: Vec<u8> = (0..32).collect();
    assert_eq!(
        restore(&short, &held(&wrong, &names)),
        Err(Error::BadContent)
    );
}

/// Members holding what [`columns_of`] tells them, by stake; most vanish.
#[test]
fn members_come_and_go() {
    let mut r = Rng(6);
    let (items, columns, seal) = epoch(&mut r, &[10_000]);
    let salt = Hash32([8; 32]);
    let members: Vec<(Hash32, u64)> = (0..60u8)
        .map(|n| (Hash32([n; 32]), 10 + r.below(90)))
        .collect();
    let total: u64 = members.iter().map(|m| m.1).sum();
    for _ in 0..50 {
        // A quarter of the members stay.
        let mut names: Vec<u8> = Vec::new();
        for (id, stake) in &members {
            if r.below(4) == 0 {
                names.extend(columns_of(id, &salt, load(*stake, total)));
            }
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(restore(&seal, &held(&columns, &names)).unwrap().items, items);
    }
}

/// A column longer than one part: the proof comes from the one part the
/// cell lies in and the hashes above the others.
#[test]
fn long_columns_are_handled_in_parts() {
    let mut r = Rng(7);
    let mut columns = vec![vec![0u8; PART_BYTES * 2 + 700]; COLUMNS];
    let len = columns[40].len();
    columns[40] = r.bytes(len);
    let roots = column_roots(&columns);
    let seal = Seal::of(&columns).unwrap();
    let beside = Seal::beside(&roots, 40).unwrap();
    let tops: Vec<Hash32> = columns[40].chunks(PART_BYTES).map(part_top).collect();
    seal.check_parts(40, &tops, &beside).unwrap();
    assert!(seal.check_parts(40, &tops[..2], &beside).is_err());
    assert!(seal.check_parts(41, &tops, &beside).is_err());
    for cell in [0, 1, 4095, 4096, 8191, 8192, seal.cells() - 1] {
        let p = CellProof::build(&columns[40], &beside, cell).unwrap();
        p.verify(&seal, 40, cell).unwrap();
        assert!(p.verify(&seal, 40, cell ^ 1).is_err());
    }
    assert!(CellProof::build(&columns[40], &beside, seal.cells()).is_err());
}
