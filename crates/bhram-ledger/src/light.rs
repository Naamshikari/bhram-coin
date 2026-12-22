//! What a wallet needs to check a node's answers for itself, without a
//! ledger: a final header (`ValidatorSet::verify_commit`) and a note
//! under its state root.

use crate::error::{Error, Result};
use crate::module::{Blob, ModuleId, MAX_VALUE_BYTES};
use crate::state::{module_leaf, MODULES_SECTION, MODULES_TREE, NOTES_SECTION, STATE_TREE};
use crate::table::EntryProof;
use bhram_core::encoding::{put_bytes, put_list};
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

/// Proof that a module's table has a record in one exact state. With
/// `ValidatorSet::verify_commit` for the header this works offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleProof {
    pub module: ModuleId,
    pub key: Hash32,
    pub value: Vec<u8>,
    /// Everything the module held in that state.
    pub bucket: u64,
    pub(crate) entry: EntryProof,
    pub(crate) modules: u64,
    pub(crate) index: u64,
    pub(crate) among_modules: Vec<Hash32>,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}

impl ModuleProof {
    /// `state_root` must come from a header whose commit was verified.
    /// Returns the record's bytes.
    pub fn verify(&self, state_root: &Hash32) -> Result<&[u8]> {
        let stored = Blob::bytes_of(&self.value);
        let table = self.entry.root(&self.key.0, &stored)?;
        let all = merkle_root_from_path(
            MODULES_TREE,
            self.modules,
            self.index,
            &module_leaf(self.module, self.bucket, &table),
            &self.among_modules,
        )?;
        let root = merkle_root_from_path(
            STATE_TREE,
            self.sections,
            MODULES_SECTION as u64,
            &all.0,
            &self.path,
        )?;
        if root == *state_root {
            Ok(&self.value)
        } else {
            Err(Error::StateRootMismatch)
        }
    }
}
impl Encode for ModuleProof {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(self.module as u8);
        self.key.encode(o);
        put_bytes(o, &self.value);
        self.bucket.encode(o);
        self.entry.encode(o);
        self.modules.encode(o);
        self.index.encode(o);
        put_list(o, &self.among_modules);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for ModuleProof {
    const MAX_BYTES: usize = 128 + MAX_VALUE_BYTES + EntryProof::MAX_BYTES + 32 * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            module: ModuleId::from_u8(r.u8()?).ok_or(CoreError::Invalid("module"))?,
            key: Decode::decode(r)?,
            value: r.bytes(MAX_VALUE_BYTES, "module value")?,
            bucket: r.u64()?,
            entry: Decode::decode(r)?,
            modules: r.u64()?,
            index: r.u64()?,
            among_modules: r.list(16, "path")?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}
