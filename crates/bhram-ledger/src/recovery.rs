//! Wallet recovery: who holds the rights of an address now.
//!
//! The backup key of a wallet names a new owner. After seven days the
//! new owner holds every right of the old address: notes, budgets,
//! shared keys, bonds, stakes, whatever modules keep for it. Nothing is
//! moved; only the answer to "who may sign for this address" changes.
//! Until then the normal keys work and can stop it.

use crate::error::{Error, Result};
use crate::light::section_root;
use crate::state::{Ledger, RECOVERIES_SECTION};
use crate::table::GroupProof;
use bhram_core::encoding::put_list;
use bhram_core::params::RECOVERY_WAIT_MS;
use bhram_core::{CoreError, Decode, Encode, Hash32, OwnerCommit, Reader};

/// A recovery of a recovery of ...: more in a row are refused, so asking
/// for the heir stays cheap.
pub const MAX_HEIRS: u64 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryRecord {
    pub new_owner: OwnerCommit,
    /// In force in every block with this time or a later one.
    pub at_ms: u64,
}
impl Encode for RecoveryRecord {
    fn encode(&self, o: &mut Vec<u8>) {
        self.new_owner.encode(o);
        self.at_ms.encode(o);
    }
}
impl Decode for RecoveryRecord {
    const MAX_BYTES: usize = 40;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            new_owner: Decode::decode(r)?,
            at_ms: r.u64()?,
        })
    }
}

impl Ledger {
    /// Who may sign for `who` now, followed to the end.
    pub fn heir(&self, who: &OwnerCommit) -> OwnerCommit {
        let mut at = *who;
        for _ in 0..=MAX_HEIRS {
            match self.recoveries.get(&at) {
                Some(r) if self.in_force(r) => at = r.new_owner,
                _ => break,
            }
        }
        at
    }
    /// Under the emergency lock nobody can cancel with normal keys, so
    /// there is nothing left to wait for.
    pub(crate) fn in_force(&self, r: &RecoveryRecord) -> bool {
        r.at_ms <= self.time_ms || self.locked()
    }
    /// A recovery of this address, waiting or done.
    pub fn recovery_of(&self, who: &OwnerCommit) -> Option<RecoveryRecord> {
        self.recoveries.get(who).copied()
    }

    /// The backup key has signed (`Tx::check_signatures`).
    pub(crate) fn recover(&mut self, owner: OwnerCommit, new_owner: OwnerCommit) -> Result<()> {
        if self.recoveries.contains(&owner) {
            return Err(Error::Recovery("this wallet is being recovered already"));
        }
        if new_owner == owner || self.recoveries.contains(&new_owner) {
            // An owner that has an entry itself would allow circles.
            return Err(Error::Recovery("the new owner is a recovered wallet"));
        }
        let depth = self.heir_depth.get(&owner).copied().unwrap_or(0);
        let depth = depth.checked_add(1).ok_or(Error::Overflow)?;
        if depth > MAX_HEIRS {
            return Err(Error::Recovery("too many recoveries in a row"));
        }
        let known = self.heir_depth.get(&new_owner).copied().unwrap_or(0);
        self.heir_depth.insert(new_owner, known.max(depth));
        let at_ms = self
            .time_ms
            .checked_add(RECOVERY_WAIT_MS)
            .ok_or(Error::Overflow)?;
        self.recoveries
            .insert(owner, RecoveryRecord { new_owner, at_ms });
        Ok(())
    }

    /// Only the wallet itself, with its normal keys, and only in time.
    pub(crate) fn cancel_recovery(
        &mut self,
        signers: &[OwnerCommit],
        owner: &OwnerCommit,
    ) -> Result<()> {
        let r = self.recoveries.get(owner).ok_or(Error::UnknownRecord)?;
        if self.in_force(r) {
            return Err(Error::Recovery("the recovery is in force"));
        }
        if !signers.contains(owner) {
            return Err(Error::NotOwner);
        }
        self.recoveries.remove(owner);
        Ok(())
    }

    /// Proof, against the state root of the last block, of what the
    /// ledger says about a recovery of `who`, including that there is
    /// none.
    pub fn prove_recovery(&self, who: &OwnerCommit) -> Option<RecoveryProof> {
        let (path, sections) = self.section_path(RECOVERIES_SECTION)?;
        let proof = RecoveryProof {
            owner: *who,
            group: self.recoveries.prove_group(who)?,
            sections,
            path,
        };
        proof.verify(&self.root).ok()?;
        Some(proof)
    }
}

/// What the ledger says about a recovery of one address: a record, or
/// that there is none. It lists everything in the address's corner of
/// the table, so a node cannot leave out a waiting recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryProof {
    pub owner: OwnerCommit,
    pub(crate) group: GroupProof,
    pub(crate) sections: u64,
    pub(crate) path: Vec<Hash32>,
}
impl RecoveryProof {
    /// `state_root` must come from a header whose commit was verified,
    /// and is as fresh as that header. Whether a record is in force
    /// depends on the time in that header, and on the emergency lock
    /// ([`crate::LockProof`]), which puts every waiting one in force.
    pub fn verify(&self, state_root: &Hash32) -> Result<Option<RecoveryRecord>> {
        let table = self.group.root(&self.owner.0)?;
        let root = section_root(self.sections, RECOVERIES_SECTION, &table, &self.path)?;
        if root != *state_root {
            return Err(Error::StateRootMismatch);
        }
        self.group
            .find(&self.owner.0)
            .map(|b| RecoveryRecord::from_bytes(b).map_err(Error::from))
            .transpose()
    }
}
impl Encode for RecoveryProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.owner.encode(o);
        self.group.encode(o);
        self.sections.encode(o);
        put_list(o, &self.path);
    }
}
impl Decode for RecoveryProof {
    const MAX_BYTES: usize = 48 + GroupProof::MAX_BYTES + 16 * 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            owner: Decode::decode(r)?,
            group: Decode::decode(r)?,
            sections: r.u64()?,
            path: r.list(16, "path")?,
        })
    }
}
