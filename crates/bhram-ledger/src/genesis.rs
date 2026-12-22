//! The one thing every node must already agree on. There are no opening
//! balances: every coin is issued by the rules after genesis.

use crate::error::{Error, Result};
use crate::module::ModuleVersion;
use crate::params::*;
use bhram_core::encoding::put_list;
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, GenesisHash, OwnerCommit, PublicKeys, Reader};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisValidator {
    pub keys: PublicKeys,
    /// Receives this validator's earnings and controls its bond.
    pub owner: OwnerCommit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genesis {
    pub time_ms: u64,
    pub epoch_ms: u64,
    pub validators: Vec<GenesisValidator>,
    /// Modules of this network, ascending by id.
    pub modules: Vec<ModuleVersion>,
}

impl Genesis {
    pub fn hash(&self) -> GenesisHash {
        // The faucet rule is part of the identity: a build without it
        // can never share a chain with a build that has it.
        let faucet = cfg!(feature = "testnet") as u8;
        GenesisHash(tagged_hash("genesis", &[&[faucet], &self.to_bytes()]))
    }
    pub fn validate(&self) -> Result<()> {
        if self.time_ms == 0 || self.time_ms > MAX_TIME_MS {
            return Err(Error::Genesis("time"));
        }
        if !(MIN_EPOCH_MS..=MAX_EPOCH_MS).contains(&self.epoch_ms) {
            return Err(Error::Genesis("epoch length"));
        }
        if self.validators.is_empty() || self.validators.len() > MAX_VALIDATORS {
            return Err(Error::Genesis("1 to 100 validators"));
        }
        let mut seen: Vec<OwnerCommit> = self.validators.iter().map(|v| v.keys.commit()).collect();
        seen.sort();
        seen.dedup();
        if seen.len() != self.validators.len() {
            return Err(Error::Genesis("duplicate validator key"));
        }
        if self.validators.iter().any(|v| v.owner.is_zero()) {
            return Err(Error::Genesis("validator without an owner"));
        }
        if !self
            .modules
            .windows(2)
            .all(|w| matches!(w, [a, b] if a.id < b.id))
        {
            return Err(Error::Genesis("modules repeated or unordered"));
        }
        Ok(())
    }
}

impl Encode for GenesisValidator {
    fn encode(&self, o: &mut Vec<u8>) {
        self.keys.encode(o);
        self.owner.encode(o);
    }
}
impl Decode for GenesisValidator {
    const MAX_BYTES: usize = PublicKeys::MAX_BYTES + 32;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            keys: Decode::decode(r)?,
            owner: Decode::decode(r)?,
        })
    }
}
impl Encode for Genesis {
    fn encode(&self, o: &mut Vec<u8>) {
        self.time_ms.encode(o);
        self.epoch_ms.encode(o);
        put_list(o, &self.validators);
        put_list(o, &self.modules);
    }
}
impl Decode for Genesis {
    const MAX_BYTES: usize = 48 + MAX_VALIDATORS * GenesisValidator::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            time_ms: r.u64()?,
            epoch_ms: r.u64()?,
            validators: r.list(MAX_VALIDATORS, "validators")?,
            modules: r.list(8, "modules")?,
        })
    }
}
