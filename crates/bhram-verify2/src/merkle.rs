//! Opened leaves against a root (section 7.4): binary tree with
//! node = BLAKE3(left || right); the digests not computable from the
//! opened leaves come in `hashes`, in the order they are needed.

use crate::proof::Digest;
use crate::trace::Log;
use crate::Reason;

/// `leaves`: (index, leaf bytes) per query, in query order, with repeats.
/// `fail` is the reason for a wrong leaf or root; a wrong number of
/// `hashes` is SHAPE.
pub(crate) fn check(
    root: &Digest,
    depth: u32,
    leaves: &[(usize, Vec<u8>)],
    hashes: &[Digest],
    fail: Reason,
    log: &mut Log,
) -> Result<(), Reason> {
    let digests: Vec<Digest> = leaves.iter().map(|(_, b)| *blake3::hash(b).as_bytes()).collect();
    for d in &digests {
        log.digest(d);
    }
    // Equal indices must have equal rows and salts.
    for (n, (i, bytes)) in leaves.iter().enumerate() {
        for (j, other) in leaves.iter().take(n) {
            if j == i && other != bytes {
                return Err(fail);
            }
        }
    }
    // The present nodes of the current level, ascending and distinct.
    let mut level: Vec<(usize, Digest)> = Vec::new();
    for ((i, _), digest) in leaves.iter().zip(&digests) {
        if !level.iter().any(|(j, _)| j == i) {
            level.push((*i, *digest));
        }
    }
    level.sort_by_key(|(i, _)| *i);

    let mut supply = hashes.iter();
    for _ in 0..depth {
        let mut parents: Vec<usize> = level.iter().map(|(i, _)| i / 2).collect();
        parents.dedup(); // ascending already, so repeats are adjacent
        let mut next = Vec::new();
        for p in parents {
            let mut child = |c: usize| -> Result<Digest, Reason> {
                match level.iter().find(|(i, _)| *i == c) {
                    Some((_, d)) => Ok(*d),
                    None => supply.next().copied().ok_or(Reason::Shape),
                }
            };
            let left = child(2 * p)?;
            let right = child(2 * p + 1)?;
            let mut both = [0u8; 64];
            both[..32].copy_from_slice(&left);
            both[32..].copy_from_slice(&right);
            next.push((p, *blake3::hash(&both).as_bytes()));
        }
        level = next;
    }
    if supply.next().is_some() {
        return Err(Reason::Shape);
    }
    let [(0, top)] = level.as_slice() else {
        return Err(fail);
    };
    log.digest(top);
    if top == root {
        Ok(())
    } else {
        Err(fail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(
        root: &Digest,
        depth: u32,
        leaves: &[(usize, Vec<u8>)],
        hashes: &[Digest],
        fail: Reason,
    ) -> Result<(), Reason> {
        super::check(root, depth, leaves, hashes, fail, &mut Log::off())
    }

    fn node(l: &Digest, r: &Digest) -> Digest {
        let mut b = [0u8; 64];
        b[..32].copy_from_slice(l);
        b[32..].copy_from_slice(r);
        *blake3::hash(&b).as_bytes()
    }

    #[test]
    fn small_tree() {
        // Depth 2, leaves "a" "b" "c" "d".
        let lf: Vec<Digest> = ["a", "b", "c", "d"]
            .iter()
            .map(|s| *blake3::hash(s.as_bytes()).as_bytes())
            .collect();
        let n0 = node(&lf[0], &lf[1]);
        let n1 = node(&lf[2], &lf[3]);
        let root = node(&n0, &n1);
        let opened = vec![(2usize, b"c".to_vec()), (0usize, b"a".to_vec()), (2, b"c".to_vec())];
        // Needed: sibling of 0 (leaf 1), sibling of 2 (leaf 3); nothing above.
        assert_eq!(check(&root, 2, &opened, &[lf[1], lf[3]], Reason::InputTree), Ok(()));
        assert_eq!(check(&root, 2, &opened, &[lf[1]], Reason::InputTree), Err(Reason::Shape));
        assert_eq!(
            check(&root, 2, &opened, &[lf[1], lf[3], lf[3]], Reason::InputTree),
            Err(Reason::Shape)
        );
        assert_eq!(
            check(&root, 2, &opened, &[lf[3], lf[1]], Reason::InputTree),
            Err(Reason::InputTree)
        );
        let bad = vec![(2usize, b"c".to_vec()), (2, b"x".to_vec())];
        assert_eq!(check(&root, 2, &bad, &[lf[3], n0], Reason::InputTree), Err(Reason::InputTree));
        let single = vec![(3usize, b"d".to_vec())];
        assert_eq!(check(&root, 2, &single, &[lf[2], n0], Reason::InputTree), Ok(()));
    }
}
