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

/// Prefix of the text that names a contract people pay into, as `bhr` names
/// an owner. A program that knows only owners refuses it.
pub const CONTRACT_HRP: &str = "bhrv";

/// Bech32m text of a contract's number.
pub fn contract_text(id: &[u8; 32]) -> Result<String> {
    let hrp = Hrp::parse(CONTRACT_HRP).map_err(|_| CoreError::BadAddress("prefix"))?;
    let mut data = [VERSION; 33];
    for (slot, b) in data.iter_mut().skip(1).zip(id) {
        *slot = *b;
    }
    bech32::encode::<Bech32m>(hrp, &data).map_err(|_| CoreError::BadAddress("length"))
}
pub fn contract_from_text(s: &str) -> Result<[u8; 32]> {
    if s.len() > 100 {
        return Err(CoreError::BadAddress("length"));
    }
    let parsed =
        CheckedHrpstring::new::<Bech32m>(s).map_err(|_| CoreError::BadAddress("checksum"))?;
    let mut id = [0u8; 32];
    for (slot, b) in id.iter_mut().zip(parsed.byte_iter().skip(1)) {
        *slot = b;
    }
    // One text form: this refuses another prefix, version or length too.
    if !contract_text(&id)?.eq_ignore_ascii_case(s) {
        return Err(CoreError::BadAddress("not the address of a contract"));
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contract_and_an_owner_are_never_mixed_up() {
        let id = [7u8; 32];
        let (c, o) = (contract_text(&id).unwrap(), Address(OwnerCommit(id)).text().unwrap());
        assert!(c.starts_with("bhrv1") && o.starts_with("bhr1"));
        assert_eq!(contract_from_text(&c).unwrap(), id);
        assert_eq!(contract_from_text(&c.to_ascii_uppercase()).unwrap(), id);
        assert!(contract_from_text(&o).is_err() && c.parse::<Address>().is_err());
        assert!(contract_from_text(&c[..c.len() - 1]).is_err());
    }
}
