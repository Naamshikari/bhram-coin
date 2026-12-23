//! The append-only tree of note commitments. Neither the ledger nor a
//! wallet keeps the leaves: a frontier of 28 hashes is enough to grow the
//! tree, and a wallet adds one [`Path`] per note of its own.
//!
//! A tree holds 2^28 notes. When one is full the next begins, and the
//! tree number is part of every nullifier.

use crate::circuit::DEPTH;
use crate::hash::{node, Digest};
use std::sync::OnceLock;

pub const CAPACITY: u32 = 1 << DEPTH;

/// `[level]`: root of an empty subtree of that height. An unused leaf is
/// 32 zero bytes, which no known note hashes to.
pub fn empty() -> &'static [Digest; DEPTH + 1] {
    static EMPTY: OnceLock<[Digest; DEPTH + 1]> = OnceLock::new();
    EMPTY.get_or_init(|| {
        let mut level = [0u8; 32];
        core::array::from_fn(|i| {
            if i > 0 {
                level = node(&level, &level);
            }
            level
        })
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frontier {
    pub count: u32,
    pub left: [Digest; DEPTH],
    pub root: Digest,
}

impl Default for Frontier {
    fn default() -> Self {
        Self {
            count: 0,
            left: [[0; 32]; DEPTH],
            root: empty()[DEPTH],
        }
    }
}

impl Frontier {
    pub fn is_full(&self) -> bool {
        self.count >= CAPACITY
    }
    /// `false`, changing nothing, if the tree is full.
    pub(crate) fn append(&mut self, leaf: Digest) -> bool {
        self.append_nodes(leaf).is_some()
    }
    /// Append, and return the node above the new leaf at every level below
    /// the root (level 0 is the leaf), as it is now.
    pub(crate) fn append_nodes(&mut self, leaf: Digest) -> Option<[Digest; DEPTH]> {
        if self.is_full() {
            return None;
        }
        let mut nodes = [[0; 32]; DEPTH];
        let mut current = leaf;
        let mut saved = false;
        for (level, ((left, blank), out)) in self
            .left
            .iter_mut()
            .zip(empty())
            .zip(&mut nodes)
            .enumerate()
        {
            *out = current;
            if self.count >> level & 1 == 1 {
                current = node(left, &current);
            } else {
                // The first left child on the way up now waits for its
                // sibling; those above it are not complete yet.
                if !saved {
                    *left = current;
                    saved = true;
                }
                current = node(&current, blank);
            }
        }
        self.root = current;
        self.count += 1;
        Some(nodes)
    }
}

/// The way from one leaf to the root, kept up to date as the tree grows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub position: u32,
    pub siblings: [Digest; DEPTH],
}

impl Path {
    /// For the leaf that is about to be appended to `before`.
    pub(crate) fn of_next(before: &Frontier) -> Self {
        let position = before.count;
        let mut siblings = [[0; 32]; DEPTH];
        for (level, (out, (left, blank))) in siblings
            .iter_mut()
            .zip(before.left.iter().zip(empty()))
            .enumerate()
        {
            *out = if position >> level & 1 == 1 {
                *left
            } else {
                *blank
            };
        }
        Self { position, siblings }
    }
    /// Another leaf went into the same tree, at `position`, and
    /// [`Frontier::append_nodes`] returned `nodes`. The two leaves' ways
    /// up meet above exactly one level; there the other's node is this
    /// one's sibling.
    pub(crate) fn grow(&mut self, position: u32, nodes: &[Digest; DEPTH]) {
        let Some(level) = (self.position ^ position).checked_ilog2() else {
            return;
        };
        if let (Some(out), Some(n)) = (
            self.siblings.get_mut(level as usize),
            nodes.get(level as usize),
        ) {
            *out = *n;
        }
    }
    /// The same way as it was when the tree held only the leaves of
    /// `before`; `None` if this one was not among them.
    pub(crate) fn back_to(&self, before: &Frontier) -> Option<Self> {
        if self.position >= before.count {
            return None;
        }
        let mut path = self.clone();
        // At each level, the root of the subtree that was only partly full:
        // the one that holds the first empty leaf.
        let mut part = empty()[0];
        for (level, (sibling, (left, blank))) in path
            .siblings
            .iter_mut()
            .zip(before.left.iter().zip(empty()))
            .enumerate()
        {
            let edge = before.count >> level;
            match (self.position >> level ^ 1).cmp(&edge) {
                core::cmp::Ordering::Less => {}
                core::cmp::Ordering::Equal => *sibling = part,
                core::cmp::Ordering::Greater => *sibling = *blank,
            }
            part = if edge & 1 == 1 {
                node(left, &part)
            } else {
                node(&part, blank)
            };
        }
        Some(path)
    }
    pub fn root(&self, leaf: &Digest) -> Digest {
        let mut current = *leaf;
        for (level, sibling) in self.siblings.iter().enumerate() {
            current = if self.position >> level & 1 == 0 {
                node(&current, sibling)
            } else {
                node(sibling, &current)
            };
        }
        current
    }
}
