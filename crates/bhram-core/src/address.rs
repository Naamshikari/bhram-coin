use crate::error::{CoreError, Result};
use crate::hash::OwnerCommit;
use alloc::string::String;
use bech32::primitives::decode::CheckedHrpstring;
use bech32::{Bech32m, Hrp};
use core::{fmt, str::FromStr};

pub const HRP: &str = "bhr";
const VERSION: u8 = 0;

/// Bech32m text form of an [`OwnerCommit`]: prefix `bhr`, a version byte
/// and the 32-byte commitment.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address(pub OwnerCommit);

impl Address {
    pub fn commit(&self) -> OwnerCommit {
        self.0
    }
    fn text(&self) -> Result<String> {
        let hrp = Hrp::parse(HRP).map_err(|_| CoreError::BadAddress("prefix"))?;
        let mut data = [VERSION; 33];
        for (slot, b) in data.iter_mut().skip(1).zip(self.0 .0) {
            *slot = b;
        }
        bech32::encode::<Bech32m>(hrp, &data).map_err(|_| CoreError::BadAddress("length"))
    }
}
impl From<OwnerCommit> for Address {
    fn from(c: OwnerCommit) -> Self {
        Self(c)
    }
}
impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text().map_err(|_| fmt::Error)?)
    }
}
impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl FromStr for Address {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<Self> {
        // Longer than any address: do not feed it to the checksum.
        if s.len() > 100 {
            return Err(CoreError::BadAddress("length"));
        }
        let parsed =
            CheckedHrpstring::new::<Bech32m>(s).map_err(|_| CoreError::BadAddress("checksum"))?;
        if !parsed.hrp().as_str().eq_ignore_ascii_case(HRP) {
            return Err(CoreError::BadAddress("prefix is not bhr"));
        }
        let mut bytes = parsed.byte_iter();
        if bytes.next() != Some(VERSION) {
            return Err(CoreError::BadAddress("unknown version"));
        }
        let mut commit = [0u8; 32];
        for slot in &mut commit {
            *slot = bytes.next().ok_or(CoreError::BadAddress("length"))?;
        }
        let address = Self(OwnerCommit(commit));
        // One text form per address (letter case aside): this also
        // refuses extra characters and non-zero padding bits.
        if !address.text()?.eq_ignore_ascii_case(s) {
            return Err(CoreError::BadAddress("not the standard form"));
        }
        Ok(address)
    }
}
