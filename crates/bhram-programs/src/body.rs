//! What the three transaction kinds carry. All canonical.

use bhram_core::encoding::{put_bytes, put_list, put_option};
use bhram_core::{Amount, CoreError, Decode, Encode, Hash32, OwnerCommit, Reader, Result};

pub const PUBLISH: u8 = 56;
pub const RUN: u8 = 57;
pub const UPGRADE: u8 = 58;

pub const MAX_STEPS: usize = 8;
pub const MAX_ASSET_NOTES: usize = 64;
pub const MAX_LENT: usize = 16;
/// Map entries one step removes.
pub const MAX_CLEARED: usize = bhram_vm::MAX_WRITES;
pub const MAX_GUARANTEES: usize = 8;
pub const MAX_LIMITS: usize = 16;
pub const MAX_ARGS_BYTES: usize = 32 * 1024;

/// The asset id of BHRAM itself.
pub const NATIVE: Hash32 = Hash32::ZERO;

macro_rules! record {
    ($(#[$doc:meta])* $name:ident, $max:expr, { $($(#[$fd:meta])* $f:ident : $t:ty = $enc:expr, $dec:expr;)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name { $($(#[$fd])* pub $f: $t),* }
        impl Encode for $name {
            fn encode(&self, o: &mut Vec<u8>) {
                $({
                    let put: fn(&mut Vec<u8>, &$t) = $enc;
                    put(o, &self.$f);
                })*
            }
        }
        impl Decode for $name {
            const MAX_BYTES: usize = $max;
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                Ok(Self { $($f: {
                    let get: fn(&mut Reader<'_>) -> Result<$t> = $dec;
                    get(r)?
                }),* })
            }
        }
    };
}
pub(crate) use record;
pub(crate) fn put<T: Encode>(o: &mut Vec<u8>, v: &T) {
    v.encode(o);
}
pub(crate) fn get<T: Decode>(r: &mut Reader<'_>) -> Result<T> {
    T::decode(r)
}

/// "At most" or "at least" this much of an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub asset: Hash32,
    pub units: u64,
}
impl Encode for Limit {
    fn encode(&self, o: &mut Vec<u8>) {
        self.asset.encode(o);
        self.units.encode(o);
    }
}
impl Decode for Limit {
    const MAX_BYTES: usize = 40;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            asset: get(r)?,
            units: r.u64()?,
        })
    }
}

record!(
    /// "Whatever these programs do, `account` gives at most this and
    /// receives at least that." Counted over the whole transaction, fee
    /// and storage included. What is not listed may not be given at all.
    Guarantee, 32 + 2 * (4 + MAX_LIMITS * 40), {
        account: OwnerCommit = put, get;
        /// Ascending by asset.
        gives: Vec<Limit> = |o, v| put_list(o, v), |r| r.list(MAX_LIMITS, "limits");
        gets: Vec<Limit> = |o, v| put_list(o, v), |r| r.list(MAX_LIMITS, "limits");
    }
);

/// One thing a run does. Steps happen in order and share one purse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Start a contract.
    Create {
        package: Hash32,
        /// For each asset the package leaves open, in order.
        assets: Vec<Hash32>,
        /// Signers whose signature counts inside this step.
        lend: Vec<OwnerCommit>,
        /// The parameters' values, one after the other; for a coin the
        /// amount to take from the purse.
        args: Vec<u8>,
    },
    Call {
        instance: Hash32,
        /// The code this call was signed for.
        package: Hash32,
        action: u8,
        /// If given, refused when the contract changed in between.
        seq: Option<u64>,
        lend: Vec<OwnerCommit>,
        args: Vec<u8>,
    },
    /// From the purse to somebody.
    Send {
        asset: Hash32,
        units: u64,
        to: OwnerCommit,
    },
    /// Remove map entries a contract left behind when it ended. The
    /// storage money goes to who paid it.
    Clear {
        instance: Hash32,
        /// Places in the module's table.
        entries: Vec<Hash32>,
    },
}
impl Encode for Step {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Create {
                package,
                assets,
                lend,
                args,
            } => {
                o.push(0);
                package.encode(o);
                put_list(o, assets);
                put_list(o, lend);
                put_bytes(o, args);
            }
            Self::Call {
                instance,
                package,
                action,
                seq,
                lend,
                args,
            } => {
                o.push(1);
                instance.encode(o);
                package.encode(o);
                o.push(*action);
                put_option(o, seq);
                put_list(o, lend);
                put_bytes(o, args);
            }
            Self::Send { asset, units, to } => {
                o.push(2);
                asset.encode(o);
                units.encode(o);
                to.encode(o);
            }
            Self::Clear { instance, entries } => {
                o.push(3);
                instance.encode(o);
                put_list(o, entries);
            }
        }
    }
}
impl Decode for Step {
    const MAX_BYTES: usize = 1024 + MAX_ARGS_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Create {
                package: get(r)?,
                assets: r.list(bhram_vm::MAX_ASSETS, "assets")?,
                lend: r.list(MAX_LENT, "lent signatures")?,
                args: r.bytes(MAX_ARGS_BYTES, "arguments")?,
            },
            1 => Self::Call {
                instance: get(r)?,
                package: get(r)?,
                action: r.u8()?,
                seq: r.option()?,
                lend: r.list(MAX_LENT, "lent signatures")?,
                args: r.bytes(MAX_ARGS_BYTES, "arguments")?,
            },
            2 => Self::Send {
                asset: get(r)?,
                units: r.u64()?,
                to: get(r)?,
            },
            3 => Self::Clear {
                instance: get(r)?,
                entries: r.list(MAX_CLEARED, "entries")?,
            },
            _ => return Err(CoreError::Invalid("step")),
        })
    }
}

/// Version of [`Run`].
pub const RUN_VERSION: u8 = 1;
record!(
    /// Kind 57.
    Run, bhram_core::params::MAX_TX_BYTES, {
        version: u8 = put, get;
        /// Signs, and gets whatever is left in the purse. Payments of
        /// programs to this key go into the purse too, so a later step
        /// can use them.
        owner: OwnerCommit = put, get;
        /// BHRAM from the inputs into the purse.
        deposit: Amount = put, get;
        /// Asset notes to spend into the purse; their owners sign.
        notes: Vec<Hash32> = |o, v| put_list(o, v), |r| r.list(MAX_ASSET_NOTES, "asset notes");
        steps: Vec<Step> = |o, v| put_list(o, v), |r| r.list(MAX_STEPS, "steps");
        guarantees: Vec<Guarantee> = |o, v| put_list(o, v), |r| r.list(MAX_GUARANTEES, "guarantees");
        /// Only valid in a block before this time, at most 7 days ahead.
        before_ms: u64 = put, get;
    }
);

/// Kind 58.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    pub instance: Hash32,
    pub change: Change,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// By the key named at birth.
    Announce(Hash32),
    /// By the same key.
    Withdraw,
    /// By anyone, after the delay.
    Activate,
}
impl Encode for Upgrade {
    fn encode(&self, o: &mut Vec<u8>) {
        self.instance.encode(o);
        match &self.change {
            Change::Announce(p) => {
                o.push(0);
                p.encode(o);
            }
            Change::Withdraw => o.push(1),
            Change::Activate => o.push(2),
        }
    }
}
impl Decode for Upgrade {
    const MAX_BYTES: usize = 65;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            instance: get(r)?,
            change: match r.u8()? {
                0 => Change::Announce(get(r)?),
                1 => Change::Withdraw,
                2 => Change::Activate,
                _ => return Err(CoreError::Invalid("upgrade")),
            },
        })
    }
}
