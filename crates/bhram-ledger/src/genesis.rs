//! The one thing every node must already agree on. There are no opening
//! balances: every coin is issued by the rules after genesis.

use crate::error::{Error, Result};
use crate::module::{ModuleVersion, MAX_PARAMS_BYTES};
use crate::params::*;
use bhram_core::encoding::{put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::{
    CoreError, Decode, Encode, GenesisHash, Hash32, LotteryKey, OwnerCommit, PublicKeys, Reader,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisValidator {
    pub keys: PublicKeys,
    pub lottery_key: LotteryKey,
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
    /// Set in a zone, see [`ZoneOrigin`].
    pub zone: Option<ZoneOrigin>,
}

const MAX_MODULES: usize = 8;

/// Makes this chain a zone of another one. A zone issues no units of its
/// own: every coin in it was locked on the main network first. Bonds,
/// punishment and stakes stay on the main network, and the witnesses are
/// those of this file for as long as the zone lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneOrigin {
    pub main: GenesisHash,
    /// The transaction that opened the zone.
    pub zone: Hash32,
}
impl Encode for ZoneOrigin {
    fn encode(&self, o: &mut Vec<u8>) {
        self.main.encode(o);
        self.zone.encode(o);
    }
}
impl Decode for ZoneOrigin {
    const MAX_BYTES: usize = 64;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            main: Decode::decode(r)?,
            zone: Decode::decode(r)?,
        })
    }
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
        if self.modules.len() > MAX_MODULES
            || self
                .modules
                .iter()
                .any(|m| m.params.len() > MAX_PARAMS_BYTES)
        {
            return Err(Error::Genesis("module settings too large"));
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
        self.lottery_key.encode(o);
        self.owner.encode(o);
    }
}
impl Decode for GenesisValidator {
    const MAX_BYTES: usize = PublicKeys::MAX_BYTES + 64;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            keys: Decode::decode(r)?,
            lottery_key: Decode::decode(r)?,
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
        put_option(o, &self.zone);
    }
}
impl Decode for Genesis {
    const MAX_BYTES: usize =
        80 + MAX_MODULES * ModuleVersion::MAX_BYTES + MAX_VALIDATORS * GenesisValidator::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            time_ms: r.u64()?,
            epoch_ms: r.u64()?,
            validators: r.list(MAX_VALIDATORS, "validators")?,
            modules: r.list(MAX_MODULES, "modules")?,
            zone: r.option()?,
        })
    }
}
