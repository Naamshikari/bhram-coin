//! BHRAM 2 base layer. Everything other crates agree on byte for byte
//! lives here: constants, canonical encoding, hashing, keys, hybrid
//! signatures, addresses, transactions, blocks, and every validity rule
//! that can be decided without looking at the ledger.
//!
//! This is a test network. Its coins have no value and the code has had
//! no outside review.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod address;
pub mod amount;
pub mod backup;
pub mod block;
pub mod canary;
pub mod chain;
pub mod encoding;
pub mod error;
pub mod hash;
pub mod keys;
pub mod lock;
pub mod merkle;
pub mod mnemonic;
pub mod params;
pub mod tx;

pub use address::{contract_from_text, contract_text, Address};
pub use amount::Amount;
pub use backup::{BackupKeyPair, BackupPublic, BackupSig};
pub use block::{
    Block, BlockHeader, Commit, CommitSig, CommitSigs, OutsideValue, ParentCommit, Vote, VoteKind,
};
pub use canary::{Canary, CanaryClaim, CanaryScheme};
pub use chain::{ChainPoint, ChainSecret, LeaderChain};
pub use encoding::{Decode, Encode, Reader};
pub use error::{CoreError, Result};
pub use hash::{BlockHash, GenesisHash, Hash32, NoteId, OwnerCommit, TxHash};
pub use keys::{HybridSig, KeyPair, KeyRole, PublicKeys, SigPurpose};
pub use lock::{Allowance, Lock, Unlock};
pub use merkle::{BodyProof, TxProof};
pub use mnemonic::Mnemonic;
pub use params::NETWORK_ID;
pub use tx::{
    note_bytes, notes_fee, state_fee, BackupAuth, ModuleProof, Note, Payload, Recovery, Signer, Tx,
    TxIn, TxKind, TxOut,
};
