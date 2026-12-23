//! The keys of one private note.
//!
//! The payee makes a tree of four one-time keys, one for each version of
//! the note. Its root is the **note number** `t`, shown when the note is
//! spent. The payer gets only the **note tag** `T = BK(K_tag, t || b)`
//! and puts it where the owner stood in the note. Without `b` nobody can
//! tell that `T` and `t` belong together.

use crate::hash::{hash, keys};
use crate::onetime::{KeyTree, Sig};
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::error::Result;
use zeroize::Zeroizing;

/// One key for each version of the note.
pub const VERSIONS: u8 = 4;
const HEIGHT: usize = 2;
pub type NoteSig = Sig<HEIGHT>;

macro_rules! digest_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; 32]);
        impl Encode for $name {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.0);
            }
        }
        impl Decode for $name {
            const MAX_BYTES: usize = 32;
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                r.array().map(Self)
            }
        }
    };
}
pub(crate) use digest_type;

digest_type!(
    /// `t`: the name under which members remember a spent note.
    NoteNumber
);
digest_type!(
    /// `T`: what the payer writes into the note.
    NoteTag
);

pub struct NoteKeys {
    tree: KeyTree<HEIGHT>,
    blind: Zeroizing<[u8; 32]>,
}

/// `b`: one secret for all notes of an account. The proof shows that
/// both spent notes have the same one, so a payment never mixes the
/// notes of two accounts. It cannot spend anything. But whoever has it
/// can tell which spent numbers belong to which tags of this account:
/// it is guarded like a viewing key.
pub fn blind(wallet: &[u8; 32]) -> [u8; 32] {
    hash(wallet, &[b"note blind"])
}

/// `T = BK(K_tag, t || b)`.
pub fn tag(number: &NoteNumber, blind: &[u8; 32]) -> NoteTag {
    NoteTag(hash(&keys().tag, &[&number.0, blind]))
}
/// The tap commitment, `C = BK(K_tap, b || v || s)`: it ties the two
/// halves of the proof to the same value and the same owner. `s` is
/// fresh for every first half.
pub fn tap(blind: &[u8; 32], value: u64, s: &[u8; 24]) -> [u8; 32] {
    hash(&keys().tap, &[blind, &value.to_le_bytes(), s])
}
/// The public keys of [`tag`] and [`tap`], for the circuit.
pub fn circuit_keys() -> (&'static [u8; 32], &'static [u8; 32]) {
    (&keys().tag, &keys().tap)
}

impl NoteKeys {
    /// From the wallet's secret for this use and a salt: 16 fresh random
    /// bytes for every note, never a counter. The salt is handed out with
    /// the tag and comes back inside the sealed note, so a wallet
    /// restored from its words finds its keys again and never gives the
    /// same tag twice.
    pub fn derive(wallet: &[u8; 32], salt: &[u8; 16]) -> Self {
        let secret = Zeroizing::new(hash(wallet, &[b"note keys ", salt]));
        Self {
            tree: KeyTree::new(&secret),
            blind: Zeroizing::new(blind(wallet)),
        }
    }
    pub fn number(&self) -> NoteNumber {
        NoteNumber(*self.tree.root())
    }
    pub fn tag(&self) -> NoteTag {
        tag(&self.number(), &self.blind)
    }
    /// Secret, a witness of the proof. See [`blind`].
    pub fn blind(&self) -> &[u8; 32] {
        &self.blind
    }
    /// Only [`crate::pen::Pen`] signs, because it remembers.
    pub(crate) fn sign(&self, version: u8, message: &[u8; 32]) -> Result<NoteSig> {
        self.tree.sign(version.into(), message)
    }
}

/// `Note(T, v, r)`, one compression as in the pool of today.
pub fn commitment(tag: &NoteTag, value: u64, r: &[u8; 24]) -> [u8; 32] {
    hash(&keys().note, &[&tag.0, &value.to_le_bytes(), r])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_do_not_show_numbers_and_come_back() {
        let k = NoteKeys::derive(&[1; 32], &[2; 16]);
        let again = NoteKeys::derive(&[1; 32], &[2; 16]);
        assert_eq!((k.number(), k.tag()), (again.number(), again.tag()));
        let other = NoteKeys::derive(&[1; 32], &[3; 16]);
        assert_ne!(k.number(), other.number());
        assert_ne!(k.tag(), other.tag());
        // One blind for the account, another for the next one.
        assert_eq!(k.blind(), other.blind());
        assert_ne!(blind(&[1; 32]), blind(&[2; 32]));
        assert_ne!(k.tag(), tag(&k.number(), &[0; 32]));
        assert_ne!(tap(k.blind(), 1, &[0; 24]), tap(k.blind(), 2, &[0; 24]));
        assert_ne!(
            commitment(&k.tag(), 1, &[0; 24]),
            commitment(&k.tag(), 2, &[0; 24])
        );
    }
}
