//! Transactions and every rule about them that needs no ledger state.
//!
//! The transaction id covers everything except the signatures, so
//! nobody but the signers can change it, and it is what every signer
//! signs. The block commits to the full bytes, signatures included.

use crate::backup::{BackupKeyPair, BackupPublic, BackupSig};
use crate::block::Vote;
use crate::canary::CanaryClaim;
use crate::chain::LeaderChain;
use crate::encoding::{put_bytes, put_list, put_option, Decode, Encode, Reader};
use crate::error::{CoreError, Result};
use crate::hash::{tagged_hash, GenesisHash, Hash32, NoteId, OwnerCommit, TxHash};
use crate::keys::{wallet_commit, HybridSig, KeyPair, KeyRole, PublicKeys, SigPurpose};
use crate::lock::{strictly_ascending, Lock, Unlock};
use crate::params::*;
use crate::Amount;
use alloc::{boxed::Box, vec::Vec};

/// An unspent output as the ledger stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: NoteId,
    pub value: Amount,
    pub owner: OwnerCommit,
    pub lock: Option<Lock>,
}
impl Encode for Note {
    fn encode(&self, out: &mut Vec<u8>) {
        self.id.encode(out);
        self.value.encode(out);
        self.owner.encode(out);
        put_option(out, &self.lock);
    }
}
impl Decode for Note {
    const MAX_BYTES: usize = 32 + TxOut::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            id: Decode::decode(r)?,
            value: Decode::decode(r)?,
            owner: Decode::decode(r)?,
            lock: r.option()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxIn {
    pub note: NoteId,
    pub unlock: Unlock,
}
impl Encode for TxIn {
    fn encode(&self, out: &mut Vec<u8>) {
        self.note.encode(out);
        self.unlock.encode(out);
    }
}
impl Decode for TxIn {
    const MAX_BYTES: usize = 32 + Unlock::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            note: Decode::decode(r)?,
            unlock: Decode::decode(r)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxOut {
    pub value: Amount,
    pub owner: OwnerCommit,
    pub lock: Option<Lock>,
}
impl Encode for TxOut {
    fn encode(&self, out: &mut Vec<u8>) {
        self.value.encode(out);
        self.owner.encode(out);
        put_option(out, &self.lock);
    }
}
impl Decode for TxOut {
    const MAX_BYTES: usize = 41 + Lock::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            value: Decode::decode(r)?,
            owner: Decode::decode(r)?,
            lock: r.option()?,
        })
    }
}

/// Bytes a note takes in the ledger: its id, value, owner and lock.
pub fn note_bytes(lock: &Option<Lock>) -> u64 {
    let mut out = Vec::new();
    put_option(&mut out, lock);
    (32 + 8 + 32 + out.len()) as u64
}
/// The least fee of a transaction that leaves notes of `left` bytes and
/// removes notes of `removed` bytes. Bytes that stay are paid for, so
/// filling every node's memory costs more than it is worth to anybody,
/// and cleaning up is free.
pub fn state_fee(left: u64, removed: u64) -> u64 {
    let more = left.saturating_sub(removed);
    let priced = more.saturating_sub(FREE_STATE_BYTES);
    MIN_FEE_MICRO.saturating_add(priced.saturating_mul(STATE_BYTE_MICRO))
}
/// [`state_fee`] of a transaction that spends `spent`.
pub fn notes_fee(spent: &[Note], outputs: &[TxOut]) -> u64 {
    let left = outputs.iter().map(|o| note_bytes(&o.lock)).sum();
    state_fee(left, spent.iter().map(|n| note_bytes(&n.lock)).sum())
}

/// Wire numbers of the transaction kinds, see [`TxKind::number`]. 20 and 21
/// are kept for evidence about votes (echo and late report). The
/// numbers in [`MODULE_KINDS`] belong to ledger modules and always
/// decode; any other number without a definition here does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TxKind {
    Transfer,
    #[cfg(feature = "testnet")]
    Faucet,
    Bond,
    Unbond,
    Withdraw,
    RotateKey,
    Evidence,
    DutyAnswer,
    Stake,
    Unstake,
    Recover,
    CancelRecovery,
    RegisterChain,
    CanaryClaim,
    EmergencyVote,
    BackupTransfer,
    ChainCatchUp,
    PublishRules,
    RulesVote,
    TrapClaim,
    DutyKey,
    ShowProof,
    /// A module's kind, by number.
    Module(u8),
}
impl TxKind {
    pub fn number(self) -> u8 {
        match self {
            Self::Transfer => 0,
            #[cfg(feature = "testnet")]
            Self::Faucet => 1,
            Self::Bond => 2,
            Self::Unbond => 3,
            Self::Withdraw => 4,
            Self::RotateKey => 5,
            Self::Evidence => 6,
            Self::DutyAnswer => 7,
            Self::Stake => 8,
            Self::Unstake => 9,
            Self::Recover => 10,
            Self::CancelRecovery => 11,
            Self::RegisterChain => 12,
            Self::CanaryClaim => 13,
            Self::EmergencyVote => 14,
            Self::BackupTransfer => 15,
            Self::ChainCatchUp => 16,
            Self::PublishRules => 17,
            Self::RulesVote => 18,
            Self::TrapClaim => 19,
            // 20 and 21 belong to the joined vote.
            Self::DutyKey => 22,
            Self::ShowProof => 23,
            Self::Module(kind) => kind,
        }
    }
}

/// What a transaction does, beyond moving notes. Every kind except
/// faucet, evidence and module spends notes and pays a fee.
///
/// Where a payload names a key by commitment and that key must consent,
/// it signs the whole transaction like any other signer; its public
/// keys are then in [`Tx::signer_keys`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    Transfer,
    /// Create test coins for `to`, which signs. No inputs, outputs or
    /// fee: the ledger makes one note of `amount`. `nonce` is the number
    /// of earlier claims by the same address, so none can be replayed.
    #[cfg(feature = "testnet")]
    Faucet {
        to: OwnerCommit,
        amount: Amount,
        nonce: u64,
    },
    /// Move `amount` from the inputs into the bond of `validator`, which
    /// signs. `owner` signs too and controls the bond afterwards.
    Bond {
        validator: OwnerCommit,
        owner: OwnerCommit,
        amount: Amount,
        chain: LeaderChain,
    },
    /// Start releasing bond money. The ledger requires its owner to sign.
    Unbond {
        validator: OwnerCommit,
        amount: Amount,
    },
    /// Turn one finished release (bond, stake or reward) into the
    /// outputs and the fee. Inputs are optional, so an owner with no
    /// notes left can still withdraw; the id can be used only once.
    Withdraw {
        id: Hash32,
    },
    /// Replace a validator key. The new key signs; the ledger requires
    /// the bond owner to sign. The old key may be lost.
    RotateKey {
        validator: OwnerCommit,
        new_validator: OwnerCommit,
        chain: LeaderChain,
    },
    /// Two votes by one validator that contradict each other, in the
    /// order [`Payload::evidence`] puts them. Carries nothing else: no
    /// notes, fee, height limit or signers, so it has one form.
    Evidence(Box<(Vote, Vote)>),
    /// Answer to the duty challenge of `epoch`: the pieces of history the
    /// ledger asked `stake` for. The stake's duty key signs alone, so that
    /// a node can answer without its owner. No notes, no fee.
    DutyAnswer {
        stake: Hash32,
        epoch: u64,
        answer: Vec<u8>,
    },
    /// Move `amount` from the inputs into a new stake of `owner`, which
    /// signs.
    Stake {
        owner: OwnerCommit,
        amount: Amount,
    },
    /// Start releasing a stake. The ledger requires its owner to sign.
    Unstake {
        id: Hash32,
    },
    /// Hand everything of a wallet to `new_owner`, with the backup key.
    /// Takes effect [`RECOVERY_WAIT_MS`] after it enters the chain,
    /// unless the wallet's normal keys cancel it first.
    ///
    /// It spends plain notes of the recovered wallet, only to pay the
    /// fee and to be unique: all the rest goes back to the same wallet.
    /// `new_owner` signs, so a mistyped address cannot be the target.
    Recover(Box<Recovery>),
    /// Stop a waiting recovery of `owner`, which signs with its normal
    /// keys.
    CancelRecovery {
        owner: OwnerCommit,
    },
    /// The next leader chain of `validator`, which signs alone. Carries
    /// no notes and no fee.
    RegisterChain {
        validator: OwnerCommit,
        chain: LeaderChain,
    },
    /// A canary was opened. Carries nothing else and needs no signer: the
    /// canary's signature names who is paid. See docs/KEYS.md.
    CanaryClaim(Box<CanaryClaim>),
    /// `validator`, signing alone, asks for the emergency lock from the
    /// first block at or after `at_ms`; 0 takes its vote back. No notes, no
    /// fee.
    EmergencyVote {
        validator: OwnerCommit,
        at_ms: u64,
    },
    /// Under the emergency lock only: spend plain notes of one wallet
    /// with its backup key. Needs no other signer.
    BackupTransfer(Box<BackupAuth>),
    /// The element of `validator`'s current leader chain for a `height`
    /// already passed, signed by the validator alone, so that its next
    /// reveal stays within [`crate::chain::CHAIN_MAX_GAP`]. Shows nothing
    /// about later heights. No notes, no fee.
    ChainCatchUp {
        validator: OwnerCommit,
        height: u64,
        value: Hash32,
    },
    /// New rules, as data: an encoded `bhram_law::RuleChange`. Anybody may
    /// publish; nothing happens until validators vote for its hash. See
    /// docs/LAW-KERNEL.md.
    PublishRules(Vec<u8>),
    /// `validator`, signing alone, wants the published change `rules`, or
    /// none with [`Hash32::default`]. It replaces its earlier vote. No
    /// notes, no fee.
    RulesVote {
        validator: OwnerCommit,
        rules: Hash32,
        /// Its program has these rules and its owner said yes to them.
        ready: bool,
    },
    /// Proof that a module can be broken. Carries nothing else and needs
    /// no signer: the proof names who is paid.
    TrapClaim(Box<TrapClaim>),
    /// Name the key that answers for a stake from now on; zero for none.
    /// The ledger requires the stake's owner to sign. The key can do
    /// nothing else: not move the stake, not choose where its pay goes.
    DutyKey {
        stake: Hash32,
        key: OwnerCommit,
    },
    /// An old raw proof that paid checking has picked, beside the
    /// transaction as [`Tx::proof`], so that every node can repeat the
    /// checks of it. Carries nothing else and needs no signer: whoever
    /// builds it builds the same bytes.
    ShowProof {
        paper: u16,
        module: u8,
        statement: Vec<u8>,
        /// To the root of its epoch's proofs.
        path: Vec<Hash32>,
    },
    /// Input for a ledger module (private pool, offline cash). `kind` is
    /// in [`MODULE_KINDS`]; the ledger refuses one it has no module for,
    /// and the module defines what `body` means.
    ///
    /// Inputs, fee and signers may all be missing here, so the module
    /// must require what it needs. With no signer nothing in this crate
    /// protects the outputs, fee or height limit from being changed in
    /// transit, or stops a replay: the module has to do both.
    Module {
        kind: u8,
        body: Vec<u8>,
    },
}

/// See [`Payload::TrapClaim`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrapClaim {
    /// Number of the module that is broken.
    pub module: u8,
    pub claimant: OwnerCommit,
    /// Of something that module's rules make impossible, made for this
    /// claimant.
    pub proof: Vec<u8>,
}
impl Encode for TrapClaim {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.module);
        self.claimant.encode(out);
        put_bytes(out, &self.proof);
    }
}
impl Decode for TrapClaim {
    const MAX_BYTES: usize = 37 + MAX_MODULE_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            module: r.u8()?,
            claimant: Decode::decode(r)?,
            proof: r.bytes(MAX_MODULE_PROOF_BYTES, "trap proof")?,
        })
    }
}

/// See [`Payload::BackupTransfer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupAuth {
    /// [`PublicKeys::normal_hash`] of the wallet's normal keys.
    pub normal: Hash32,
    pub backup: BackupPublic,
    /// Over the whole transaction, as for a recovery.
    pub sig: BackupSig,
}
impl BackupAuth {
    /// The wallet whose notes are spent.
    pub fn owner(&self) -> OwnerCommit {
        wallet_commit(&self.normal, &self.backup.hash())
    }
}
impl Encode for BackupAuth {
    fn encode(&self, out: &mut Vec<u8>) {
        self.normal.encode(out);
        self.backup.encode(out);
        self.sig.encode(out);
    }
}
impl Decode for BackupAuth {
    const MAX_BYTES: usize = 32 + BackupPublic::MAX_BYTES + BackupSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            normal: Decode::decode(r)?,
            backup: Decode::decode(r)?,
            sig: Decode::decode(r)?,
        })
    }
}

/// See [`Payload::Recover`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// [`PublicKeys::normal_hash`] of the wallet's normal keys.
    pub normal: Hash32,
    pub backup: BackupPublic,
    pub new_owner: OwnerCommit,
    /// By the backup key over the whole transaction, see
    /// [`Tx::recover`].
    pub sig: BackupSig,
}
impl Recovery {
    /// The wallet being recovered. Follows from the revealed keys.
    pub fn owner(&self) -> OwnerCommit {
        wallet_commit(&self.normal, &self.backup.hash())
    }
}
impl Encode for Recovery {
    fn encode(&self, out: &mut Vec<u8>) {
        self.normal.encode(out);
        self.backup.encode(out);
        self.new_owner.encode(out);
        self.sig.encode(out);
    }
}
impl Decode for Recovery {
    const MAX_BYTES: usize = 64 + BackupPublic::MAX_BYTES + BackupSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            normal: Decode::decode(r)?,
            backup: Decode::decode(r)?,
            new_owner: Decode::decode(r)?,
            sig: Decode::decode(r)?,
        })
    }
}

impl Payload {
    /// Evidence in canonical order, or an error if the votes do not
    /// conflict.
    pub fn evidence(a: Vote, b: Vote) -> Result<Self> {
        let (a, b) = if a.block <= b.block { (a, b) } else { (b, a) };
        Vote::check_conflict(&a, &b)?;
        Ok(Self::Evidence(Box::new((a, b))))
    }
    pub fn kind(&self) -> TxKind {
        match self {
            Self::Transfer => TxKind::Transfer,
            #[cfg(feature = "testnet")]
            Self::Faucet { .. } => TxKind::Faucet,
            Self::Bond { .. } => TxKind::Bond,
            Self::Unbond { .. } => TxKind::Unbond,
            Self::Withdraw { .. } => TxKind::Withdraw,
            Self::RotateKey { .. } => TxKind::RotateKey,
            Self::Evidence(_) => TxKind::Evidence,
            Self::DutyAnswer { .. } => TxKind::DutyAnswer,
            Self::Stake { .. } => TxKind::Stake,
            Self::Unstake { .. } => TxKind::Unstake,
            Self::Recover(_) => TxKind::Recover,
            Self::CancelRecovery { .. } => TxKind::CancelRecovery,
            Self::RegisterChain { .. } => TxKind::RegisterChain,
            Self::CanaryClaim(_) => TxKind::CanaryClaim,
            Self::EmergencyVote { .. } => TxKind::EmergencyVote,
            Self::BackupTransfer(_) => TxKind::BackupTransfer,
            Self::ChainCatchUp { .. } => TxKind::ChainCatchUp,
            Self::PublishRules(_) => TxKind::PublishRules,
            Self::RulesVote { .. } => TxKind::RulesVote,
            Self::TrapClaim(_) => TxKind::TrapClaim,
            Self::DutyKey { .. } => TxKind::DutyKey,
            Self::ShowProof { .. } => TxKind::ShowProof,
            Self::Module { kind, .. } => TxKind::Module(*kind),
        }
    }
    /// Value that leaves the notes for a bond or stake.
    pub fn absorbs(&self) -> Amount {
        match self {
            Self::Bond { amount, .. } | Self::Stake { amount, .. } => *amount,
            _ => Amount::ZERO,
        }
    }
    /// Signers the payload itself names. Owners that only the ledger
    /// knows (of a bond, stake or release) are checked there.
    pub fn required_signers(&self) -> Vec<OwnerCommit> {
        match self {
            #[cfg(feature = "testnet")]
            Self::Faucet { to, .. } => Vec::from([*to]),
            Self::Bond {
                validator, owner, ..
            } => Vec::from([*validator, *owner]),
            Self::RotateKey { new_validator, .. } => Vec::from([*new_validator]),
            Self::Stake { owner, .. } | Self::CancelRecovery { owner } => Vec::from([*owner]),
            Self::Recover(r) => Vec::from([r.new_owner]),
            Self::RegisterChain { validator, .. }
            | Self::EmergencyVote { validator, .. }
            | Self::RulesVote { validator, .. }
            | Self::ChainCatchUp { validator, .. } => Vec::from([*validator]),
            _ => Vec::new(),
        }
    }
    /// The signer that must be a validator key.
    fn validator_key(&self) -> Option<&OwnerCommit> {
        match self {
            Self::Bond { validator, .. }
            | Self::RegisterChain { validator, .. }
            | Self::EmergencyVote { validator, .. }
            | Self::RulesVote { validator, .. }
            | Self::ChainCatchUp { validator, .. } => Some(validator),
            Self::RotateKey { new_validator, .. } => Some(new_validator),
            _ => None,
        }
    }
    fn is_faucet(&self) -> bool {
        #[cfg(feature = "testnet")]
        return matches!(self, Self::Faucet { .. });
        #[cfg(not(feature = "testnet"))]
        return false;
    }
}
impl Encode for Payload {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.kind().number());
        match self {
            Self::Transfer => {}
            #[cfg(feature = "testnet")]
            Self::Faucet { to, amount, nonce } => {
                to.encode(out);
                amount.encode(out);
                nonce.encode(out);
            }
            Self::Bond {
                validator,
                owner,
                amount,
                chain,
            } => {
                validator.encode(out);
                owner.encode(out);
                amount.encode(out);
                chain.encode(out);
            }
            Self::Unbond { validator, amount } => {
                validator.encode(out);
                amount.encode(out);
            }
            Self::Withdraw { id } | Self::Unstake { id } => id.encode(out),
            Self::RotateKey {
                validator,
                new_validator,
                chain,
            } => {
                validator.encode(out);
                new_validator.encode(out);
                chain.encode(out);
            }
            Self::Evidence(pair) => {
                pair.0.encode(out);
                pair.1.encode(out);
            }
            Self::DutyAnswer {
                stake,
                epoch,
                answer,
            } => {
                stake.encode(out);
                epoch.encode(out);
                put_bytes(out, answer);
            }
            Self::Stake { owner, amount } => {
                owner.encode(out);
                amount.encode(out);
            }
            Self::Recover(r) => r.encode(out),
            Self::CancelRecovery { owner } => owner.encode(out),
            Self::RegisterChain { validator, chain } => {
                validator.encode(out);
                chain.encode(out);
            }
            Self::CanaryClaim(c) => c.encode(out),
            Self::EmergencyVote { validator, at_ms } => {
                validator.encode(out);
                at_ms.encode(out);
            }
            Self::BackupTransfer(a) => a.encode(out),
            Self::ChainCatchUp {
                validator,
                height,
                value,
            } => {
                validator.encode(out);
                height.encode(out);
                value.encode(out);
            }
            Self::PublishRules(bytes) => put_bytes(out, bytes),
            Self::RulesVote {
                validator,
                rules,
                ready,
            } => {
                validator.encode(out);
                rules.encode(out);
                out.push(u8::from(*ready));
            }
            Self::TrapClaim(c) => c.encode(out),
            Self::DutyKey { stake, key } => {
                stake.encode(out);
                key.encode(out);
            }
            Self::ShowProof {
                paper,
                module,
                statement,
                path,
            } => {
                paper.encode(out);
                out.push(*module);
                put_bytes(out, statement);
                put_list(out, path);
            }
            Self::Module { body, .. } => put_bytes(out, body),
        }
    }
}
impl Decode for Payload {
    // A module body may fill the transaction.
    const MAX_BYTES: usize = MAX_TX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Transfer,
            #[cfg(feature = "testnet")]
            1 => Self::Faucet {
                to: Decode::decode(r)?,
                amount: Decode::decode(r)?,
                nonce: r.u64()?,
            },
            2 => Self::Bond {
                validator: Decode::decode(r)?,
                owner: Decode::decode(r)?,
                amount: Decode::decode(r)?,
                chain: Decode::decode(r)?,
            },
            3 => Self::Unbond {
                validator: Decode::decode(r)?,
                amount: Decode::decode(r)?,
            },
            4 => Self::Withdraw {
                id: Decode::decode(r)?,
            },
            5 => Self::RotateKey {
                validator: Decode::decode(r)?,
                new_validator: Decode::decode(r)?,
                chain: Decode::decode(r)?,
            },
            6 => Self::Evidence(Box::new((Decode::decode(r)?, Decode::decode(r)?))),
            7 => Self::DutyAnswer {
                stake: Decode::decode(r)?,
                epoch: r.u64()?,
                answer: r.bytes(MAX_DUTY_ANSWER_BYTES, "duty answer")?,
            },
            8 => Self::Stake {
                owner: Decode::decode(r)?,
                amount: Decode::decode(r)?,
            },
            9 => Self::Unstake {
                id: Decode::decode(r)?,
            },
            10 => Self::Recover(Box::new(Decode::decode(r)?)),
            11 => Self::CancelRecovery {
                owner: Decode::decode(r)?,
            },
            12 => Self::RegisterChain {
                validator: Decode::decode(r)?,
                chain: Decode::decode(r)?,
            },
            13 => Self::CanaryClaim(Box::new(Decode::decode(r)?)),
            14 => Self::EmergencyVote {
                validator: Decode::decode(r)?,
                at_ms: r.u64()?,
            },
            15 => Self::BackupTransfer(Box::new(Decode::decode(r)?)),
            16 => Self::ChainCatchUp {
                validator: Decode::decode(r)?,
                height: r.u64()?,
                value: Decode::decode(r)?,
            },
            17 => Self::PublishRules(r.bytes(MAX_RULES_BYTES, "rules")?),
            18 => Self::RulesVote {
                validator: Decode::decode(r)?,
                rules: Decode::decode(r)?,
                ready: r.bool()?,
            },
            19 => Self::TrapClaim(Box::new(Decode::decode(r)?)),
            22 => Self::DutyKey {
                stake: Decode::decode(r)?,
                key: Decode::decode(r)?,
            },
            23 => Self::ShowProof {
                paper: r.u16()?,
                module: r.u8()?,
                statement: r.bytes(MAX_STATEMENT_BYTES, "statement")?,
                path: r.list(64, "path")?,
            },
            kind if MODULE_KINDS.contains(&kind) => Self::Module {
                kind,
                body: r.bytes(MAX_TX_BYTES, "module body")?,
            },
            k => return Err(CoreError::UnknownTxKind(k)),
        })
    }
}

/// One signer: revealed public keys and the signature over the id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub keys: PublicKeys,
    pub sig: HybridSig,
}
impl Encode for Signer {
    fn encode(&self, out: &mut Vec<u8>) {
        self.keys.encode(out);
        self.sig.encode(out);
    }
}
impl Decode for Signer {
    const MAX_BYTES: usize = PublicKeys::MAX_BYTES + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            keys: Decode::decode(r)?,
            sig: Decode::decode(r)?,
        })
    }
}

/// The proof a module transaction carries next to its signers. Not part
/// of [`Tx::hash`], so the id does not depend on it: the proof itself
/// binds that id. Exactly one encoding for each case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleProof {
    None,
    /// The proof bytes; never empty.
    Raw(Vec<u8>),
    /// A node dropped the raw proof of a final block and keeps its hash.
    /// Only for serving history: no transaction with it is checked or
    /// applied.
    Pruned(Hash32),
}
impl ModuleProof {
    /// What the block commits to.
    pub fn commitment(&self) -> Option<Hash32> {
        match self {
            Self::None => None,
            Self::Raw(bytes) => Some(Hash32(tagged_hash("tx-proof", &[bytes]))),
            Self::Pruned(h) => Some(*h),
        }
    }
    /// The same proof with the raw bytes dropped.
    pub fn pruned(&self) -> Self {
        match self.commitment() {
            None => Self::None,
            Some(h) => Self::Pruned(h),
        }
    }
}
impl Encode for ModuleProof {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::None => out.push(0),
            Self::Raw(bytes) => {
                out.push(1);
                put_bytes(out, bytes);
            }
            Self::Pruned(h) => {
                out.push(2);
                h.encode(out);
            }
        }
    }
}
impl Decode for ModuleProof {
    const MAX_BYTES: usize = 5 + MAX_MODULE_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Self::None,
            1 => {
                let bytes = r.bytes(MAX_MODULE_PROOF_BYTES, "module proof")?;
                if bytes.is_empty() {
                    return Err(CoreError::Invalid("empty module proof"));
                }
                Self::Raw(bytes)
            }
            2 => Self::Pruned(Decode::decode(r)?),
            _ => return Err(CoreError::Invalid("module proof")),
        })
    }
}

/// The encoding starts with [`PROTOCOL_VERSION`]; other versions do not
/// decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tx {
    /// The chain this is for.
    pub network: GenesisHash,
    pub payload: Payload,
    pub inputs: Vec<TxIn>,
    pub outputs: Vec<TxOut>,
    pub fee: Amount,
    /// Latest time of a block that may include it, unix milliseconds; see
    /// [`Tx::check_expiry`]. Block times only grow, so once a final block
    /// has a later one, a pending payment is certainly refused.
    pub valid_until_ms: u64,
    /// Strictly ascending by commitment, one entry per key.
    pub signers: Vec<Signer>,
    /// Module kinds only. See [`ModuleProof`].
    pub proof: ModuleProof,
}

impl Tx {
    /// An unsigned transaction; add signatures with [`Tx::sign`].
    pub fn new(
        network: GenesisHash,
        payload: Payload,
        inputs: Vec<TxIn>,
        outputs: Vec<TxOut>,
        fee: Amount,
        valid_until_ms: u64,
    ) -> Self {
        Self {
            network,
            payload,
            inputs,
            outputs,
            fee,
            valid_until_ms,
            signers: Vec::new(),
            proof: ModuleProof::None,
        }
    }
    /// A recovery signed by the backup key. `new_owner` still has to
    /// [`Tx::sign`] it. `inputs` are plain notes of the lost wallet and
    /// `returned` is their value less the fee.
    #[allow(clippy::too_many_arguments)]
    pub fn recover(
        network: GenesisHash,
        normal: Hash32,
        backup: &BackupKeyPair,
        new_owner: OwnerCommit,
        inputs: Vec<TxIn>,
        returned: Amount,
        fee: Amount,
        valid_until_ms: u64,
    ) -> Result<Self> {
        let recovery = Recovery {
            normal,
            backup: *backup.public(),
            new_owner,
            sig: BackupSig::blank(),
        };
        let back = TxOut {
            value: returned,
            owner: recovery.owner(),
            lock: None,
        };
        let payload = Payload::Recover(Box::new(recovery));
        let outputs = Vec::from([back]);
        let mut tx = Self::new(network, payload, inputs, outputs, fee, valid_until_ms);
        tx.check_shape(&network)?;
        let sig = backup.sign(&tx.recovery_digest())?;
        if let Payload::Recover(r) = &mut tx.payload {
            r.sig = sig;
        }
        Ok(tx)
    }
    /// A payment under the emergency lock, signed by the backup key of
    /// the wallet that owns all `inputs`. Complete as returned.
    pub fn backup_transfer(
        network: GenesisHash,
        normal: Hash32,
        backup: &BackupKeyPair,
        inputs: Vec<TxIn>,
        outputs: Vec<TxOut>,
        fee: Amount,
        valid_until_ms: u64,
    ) -> Result<Self> {
        let auth = BackupAuth {
            normal,
            backup: *backup.public(),
            sig: BackupSig::blank(),
        };
        let payload = Payload::BackupTransfer(Box::new(auth));
        let mut tx = Self::new(network, payload, inputs, outputs, fee, valid_until_ms);
        tx.check_shape(&network)?;
        let sig = backup.sign(&tx.recovery_digest())?;
        if let Payload::BackupTransfer(a) = &mut tx.payload {
            a.sig = sig;
        }
        Ok(tx)
    }
    pub fn kind(&self) -> TxKind {
        self.payload.kind()
    }
    /// Everything somebody signed must end: `valid_until_ms` is set, is not
    /// over at `time_ms`, the time of the block it would be in, and is at
    /// most [`MAX_TX_LIFE_MS`] after it. Only a proof of a fault, of a break
    /// or of a disagreement has no end, because nobody signs it and it stays
    /// true.
    ///
    /// The ledger cannot know when something was signed. That nobody signs
    /// for a day in the far future is up to the wallets, which ask this
    /// before they add a signature.
    pub fn check_expiry(&self, time_ms: u64) -> Result<()> {
        let proof_only = match &self.payload {
            Payload::Evidence(_)
            | Payload::CanaryClaim(_)
            | Payload::TrapClaim(_)
            | Payload::ShowProof { .. } => true,
            Payload::Module { .. } => {
                self.signers.is_empty()
                    && self.inputs.is_empty()
                    && self.outputs.is_empty()
                    && self.fee.is_zero()
            }
            _ => false,
        };
        let end = self.valid_until_ms;
        if end == 0 {
            return if proof_only {
                Ok(())
            } else {
                Err(CoreError::Rule("a signed transaction must name its end"))
            };
        }
        if end < time_ms {
            return Err(CoreError::Rule("too late: the transaction has ended"));
        }
        if end > time_ms.saturating_add(MAX_TX_LIFE_MS) {
            return Err(CoreError::Rule("the end is more than 24 hours ahead"));
        }
        Ok(())
    }
    fn encode_unsigned(&self, out: &mut Vec<u8>) {
        PROTOCOL_VERSION.encode(out);
        self.network.encode(out);
        self.payload.encode(out);
        put_list(out, &self.inputs);
        put_list(out, &self.outputs);
        self.fee.encode(out);
        self.valid_until_ms.encode(out);
    }
    /// Transaction id: everything but the signatures.
    pub fn hash(&self) -> TxHash {
        let mut bytes = Vec::new();
        self.encode_unsigned(&mut bytes);
        TxHash(tagged_hash("tx", &[&bytes]))
    }
    /// What the backup key signs: the transaction id as it would be with
    /// a signature of zeros.
    fn recovery_digest(&self) -> [u8; 32] {
        let mut blank = self.clone();
        blank.signers.clear();
        match &mut blank.payload {
            Payload::Recover(r) => r.sig = BackupSig::blank(),
            Payload::BackupTransfer(a) => a.sig = BackupSig::blank(),
            _ => {}
        }
        blank.hash().0
    }
    /// Everything but the raw proof, which is replaced by its hash. This
    /// is what a block commits to, so a node that dropped a raw proof can
    /// still show the block is whole.
    pub fn committed_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_unsigned(&mut out);
        put_list(&mut out, &self.signers);
        put_option(&mut out, &self.proof.commitment());
        out
    }
    /// Hash of the complete transaction: signatures and proof included.
    pub fn full_hash(&self) -> [u8; 32] {
        tagged_hash("tx-full", &[&self.committed_bytes()])
    }
    /// The notes the outputs become, in order.
    pub fn output_notes(&self) -> Vec<Note> {
        let hash = self.hash();
        (0u32..)
            .zip(&self.outputs)
            .map(|(i, out)| Note {
                id: NoteId::from_tx(&hash, i),
                value: out.value,
                owner: out.owner,
                lock: out.lock.clone(),
            })
            .collect()
    }
    /// Sign with `key`, replacing its earlier signature. Change nothing
    /// afterwards: any edit invalidates every signature.
    pub fn sign(&mut self, key: &KeyPair) -> Result<()> {
        let sig = key.sign(SigPurpose::Transaction, &self.hash().0)?;
        let commit = key.commit();
        self.signers.retain(|s| s.keys.commit() != commit);
        self.signers.push(Signer {
            keys: key.public().clone(),
            sig,
        });
        self.signers.sort_by_key(|s| s.keys.commit());
        Ok(())
    }
    /// Commitments of the listed signers. Only meaningful after
    /// [`Tx::check`] has verified the signatures.
    pub fn signer_commits(&self) -> Vec<OwnerCommit> {
        self.signers.iter().map(|s| s.keys.commit()).collect()
    }
    /// Public keys behind a signer's commitment.
    pub fn signer_keys(&self, commit: &OwnerCommit) -> Option<&PublicKeys> {
        self.signers
            .iter()
            .map(|s| &s.keys)
            .find(|k| k.commit() == *commit)
    }
    /// Outputs, fee and what the payload absorbs. The ledger requires
    /// this to equal the input notes (plus the release, for a
    /// withdrawal) exactly.
    pub fn total_out(&self) -> Result<Amount> {
        Amount::sum(self.outputs.iter().map(|o| o.value))?
            .checked_add(self.fee)?
            .checked_add(self.payload.absorbs())
    }

    /// Every stateless rule: network, shape, amounts, locks, signatures.
    pub fn check(&self, network: &GenesisHash) -> Result<()> {
        self.check_shape(network)?;
        self.check_signatures()
    }

    /// The cheap part of [`Tx::check`], for refusing junk early.
    pub fn check_shape(&self, network: &GenesisHash) -> Result<()> {
        let rule = |ok: bool, why| {
            if ok {
                Ok(())
            } else {
                Err(CoreError::Rule(why))
            }
        };
        rule(self.network == *network, "transaction is for another chain")?;
        if self.inputs.len() > MAX_TX_INPUTS
            || self.outputs.len() > MAX_TX_OUTPUTS
            || self.signers.len() > MAX_TX_SIGNERS
        {
            return Err(CoreError::TooLarge("transaction"));
        }
        let mut ids: Vec<&NoteId> = self.inputs.iter().map(|i| &i.note).collect();
        ids.sort_unstable();
        rule(strictly_ascending(&ids), "the same note is spent twice")?;
        for i in &self.inputs {
            if let Unlock::Claim { preimage } = &i.unlock {
                rule(
                    preimage.len() == PREIMAGE_BYTES,
                    "a secret must be 32 bytes",
                )?;
            }
        }
        for out in &self.outputs {
            rule(!out.value.is_zero(), "an output has no value")?;
            rule(!out.owner.is_zero(), "an output has no owner")?;
            if let Some(lock) = &out.lock {
                lock.check(&out.owner)?;
            }
        }
        self.total_out()?;

        let module = matches!(self.payload, Payload::Module { .. });
        match &self.proof {
            ModuleProof::None => {}
            ModuleProof::Raw(_) => rule(
                module || self.kind() == TxKind::ShowProof,
                "only a module transaction carries a proof",
            )?,
            ModuleProof::Pruned(_) => {
                return Err(CoreError::Rule("a pruned proof cannot be checked"))
            }
        }
        if self.payload.is_faucet() {
            rule(
                self.inputs.is_empty() && self.outputs.is_empty() && self.fee.is_zero(),
                "a faucet claim carries no notes and no fee",
            )?;
        } else if matches!(
            self.kind(),
            TxKind::Evidence | TxKind::CanaryClaim | TxKind::TrapClaim | TxKind::ShowProof
        ) {
            rule(
                self.inputs.is_empty()
                    && self.outputs.is_empty()
                    && self.fee.is_zero()
                    && self.valid_until_ms == 0
                    && self.signers.is_empty(),
                "evidence carries only its proof",
            )?;
        } else if matches!(
            self.kind(),
            TxKind::RegisterChain
                | TxKind::EmergencyVote
                | TxKind::RulesVote
                | TxKind::ChainCatchUp
                | TxKind::DutyAnswer
        ) {
            rule(
                self.inputs.is_empty()
                    && self.outputs.is_empty()
                    && self.fee.is_zero()
                    && self.signers.len() == 1,
                "a notice carries no notes and one signer",
            )?;
        } else if let Payload::Module { kind, .. } = &self.payload {
            if !MODULE_KINDS.contains(kind) {
                return Err(CoreError::UnknownTxKind(*kind));
            }
            // A longer one would not decode at anyone else's node.
            if self.to_bytes().len() > MAX_TX_BYTES {
                return Err(CoreError::TooLarge("transaction"));
            }
        } else {
            rule(
                self.fee.micro() >= MIN_FEE_MICRO,
                "fee is below the minimum",
            )?;
            rule(
                !self.inputs.is_empty() || self.kind() == TxKind::Withdraw,
                "transaction spends no note",
            )?;
        }
        match &self.payload {
            Payload::Transfer => rule(!self.outputs.is_empty(), "transfer pays nobody"),
            #[cfg(feature = "testnet")]
            Payload::Faucet { amount, .. } => {
                rule(!amount.is_zero(), "amount must be more than zero")
            }
            Payload::Bond { amount, .. }
            | Payload::Unbond { amount, .. }
            | Payload::Stake { amount, .. } => {
                rule(!amount.is_zero(), "amount must be more than zero")
            }
            Payload::Withdraw { .. } => rule(!self.outputs.is_empty(), "withdrawal pays nobody"),
            Payload::RotateKey {
                validator,
                new_validator,
                ..
            } => rule(
                validator != new_validator,
                "new validator key equals the old one",
            ),
            Payload::Evidence(pair) => Vote::check_conflict(&pair.0, &pair.1),
            Payload::DutyAnswer { answer, .. } => rule(
                (1..=MAX_DUTY_ANSWER_BYTES).contains(&answer.len()),
                "duty answer must be 1 to 4096 bytes",
            ),
            Payload::Unstake { .. }
            | Payload::DutyKey { .. }
            | Payload::CancelRecovery { .. }
            | Payload::Module { .. }
            | Payload::CanaryClaim(_)
            | Payload::EmergencyVote { .. }
            | Payload::ChainCatchUp { .. } => Ok(()),
            Payload::RulesVote { rules, ready, .. } => rule(
                !*ready || *rules != Hash32::default(),
                "nobody is ready for no rules",
            ),
            Payload::PublishRules(bytes) => {
                rule(
                    self.fee.micro() >= RULES_FEE_MICRO,
                    "publishing rules costs 1 BHRAM",
                )?;
                // A longer one would not decode at anyone else's node.
                rule(
                    (1..=MAX_RULES_BYTES).contains(&bytes.len()),
                    "the rules are too long",
                )
            }
            Payload::TrapClaim(c) => rule(
                !c.claimant.is_zero() && (1..=MAX_MODULE_PROOF_BYTES).contains(&c.proof.len()),
                "a trap claim names somebody and carries a proof",
            ),
            Payload::ShowProof {
                statement, path, ..
            } => rule(
                matches!(self.proof, ModuleProof::Raw(_))
                    && statement.len() <= MAX_STATEMENT_BYTES
                    && path.len() <= 64,
                "a shown proof has its proof beside it",
            ),
            Payload::RegisterChain { chain, .. } => {
                rule(chain.first_height > 0, "a leader chain starts above 0")
            }
            Payload::BackupTransfer(_) => rule(
                !self.outputs.is_empty() && self.inputs.iter().all(|i| i.unlock == Unlock::Key),
                "a backup payment spends plain notes and pays somebody",
            ),
            Payload::Recover(r) => {
                let owner = r.owner();
                rule(
                    !r.new_owner.is_zero() && r.new_owner != owner,
                    "recovery needs a different new owner",
                )?;
                rule(
                    !self.outputs.is_empty()
                        && self
                            .outputs
                            .iter()
                            .all(|o| o.owner == owner && o.lock.is_none())
                        && self.inputs.iter().all(|i| i.unlock == Unlock::Key),
                    "a recovery returns its notes to the same wallet",
                )?;
                rule(
                    self.fee.micro() <= MAX_RECOVERY_FEE_MICRO,
                    "recovery fee is too high",
                )
            }
        }
    }

    /// Every listed signature is valid, and every signer the payload
    /// names is there. The votes inside evidence are verified by the
    /// ledger with [`Vote::verify_conflict`], since only it knows the
    /// validator's keys.
    pub fn check_signatures(&self) -> Result<()> {
        let commits = self.signer_commits();
        if !strictly_ascending(&commits) {
            return Err(CoreError::Rule("signers must be distinct and sorted"));
        }
        let missing = CoreError::Rule("a required signature is missing");
        match &self.payload {
            Payload::Recover(r) => r.backup.verify(&self.recovery_digest(), &r.sig)?,
            Payload::BackupTransfer(a) => a.backup.verify(&self.recovery_digest(), &a.sig)?,
            Payload::CanaryClaim(c) => c.canary.verify(&c.claimant, &c.sig)?,
            _ => {}
        }
        let optional = matches!(
            self.kind(),
            TxKind::Evidence
                | TxKind::Module(_)
                | TxKind::CanaryClaim
                | TxKind::TrapClaim
                | TxKind::BackupTransfer
                | TxKind::ShowProof
        );
        if optional && commits.is_empty() {
            return Ok(());
        }
        if commits.is_empty() {
            return Err(missing);
        }
        for needed in self.payload.required_signers() {
            let at = commits.binary_search(&needed).map_err(|_| missing)?;
            let expected = if self.payload.validator_key() == Some(&needed) {
                KeyRole::Validator
            } else {
                KeyRole::Wallet
            };
            if self.signers.get(at).map(|s| s.keys.role()) != Some(expected) {
                return Err(CoreError::Rule("a signer has the wrong type of key"));
            }
        }
        let id = self.hash();
        for s in &self.signers {
            s.keys.verify(SigPurpose::Transaction, &id.0, &s.sig)?;
        }
        Ok(())
    }
}
impl Encode for Tx {
    fn encode(&self, out: &mut Vec<u8>) {
        self.encode_unsigned(out);
        put_list(out, &self.signers);
        self.proof.encode(out);
    }
}
impl Decode for Tx {
    const MAX_BYTES: usize = MAX_TX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let start = r.remaining();
        if r.u16()? != PROTOCOL_VERSION {
            return Err(CoreError::Invalid("transaction version"));
        }
        let tx = Self {
            network: Decode::decode(r)?,
            payload: Decode::decode(r)?,
            inputs: r.list(MAX_TX_INPUTS, "inputs")?,
            outputs: r.list(MAX_TX_OUTPUTS, "outputs")?,
            fee: Decode::decode(r)?,
            valid_until_ms: r.u64()?,
            signers: r.list(MAX_TX_SIGNERS, "signers")?,
            proof: Decode::decode(r)?,
        };
        // Also holds for a transaction inside a block.
        if start - r.remaining() > MAX_TX_BYTES {
            return Err(CoreError::TooLarge("transaction"));
        }
        Ok(tx)
    }
}
