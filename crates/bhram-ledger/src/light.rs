//! What a wallet needs to check a node's answers for itself, without a
//! ledger: a final header (`ValidatorSet::verify_commit`) and a note
//! under its state root.

use crate::error::{Error, Result};
use crate::state::{NOTES_SECTION, STATE_TREE};
use crate::table::EntryProof;
use bhram_core::encoding::put_list;
use bhram_core::merkle::merkle_root_from_path;
use bhram_core::{CoreError, Decode, Encode, Hash32, Note, Reader};

/// Proof that a note exists and is unspent in one exact state. Spent
/// notes are removed from the state, so there is nothing to prove for
/// them; the answer is as old as the header it is checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteProof {
    pub note: Note,
    pub(crate) entry: EntryProof,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}

impl NoteProof {
    /// `state_root` must come from a header whose commit was verified.
    pub fn verify(&self, state_root: &Hash32) -> Result<&Note> {
        let bytes = self.note.to_bytes();
        // A stored note is its encoding without the leading id.
        let value = bytes.get(32..).ok_or(Error::Overflow)?;
        let table = self.entry.root(&self.note.id.0, value)?;
        let root = merkle_root_from_path(
            STATE_TREE,
            self.sections,
            NOTES_SECTION as u64,
            &table.0,
            &self.path,
        )?;
        if root == *state_root {
            Ok(&self.note)
        } else {
            Err(Error::StateRootMismatch)
        }
    }
}
impl Encode for NoteProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.note.encode(o);
        self.entry.encode(o);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for NoteProof {
    const MAX_BYTES: usize = Note::MAX_BYTES + EntryProof::MAX_BYTES + 12 + 16 * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            note: Decode::decode(r)?,
            entry: Decode::decode(r)?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}
