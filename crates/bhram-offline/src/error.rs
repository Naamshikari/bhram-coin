use bhram_core::CoreError;
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// Why something was refused. The texts are fixed; they never repeat
/// what an attacker sent.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    Core(CoreError),
    /// A rule of offline cash was broken.
    Rule(&'static str),
    /// Attestation evidence was not good enough.
    Attest(&'static str),
    /// Transfer session or framing.
    Session(&'static str),
    /// The ledger below refused.
    Host(String),
}
impl From<CoreError> for Error {
    fn from(e: CoreError) -> Self {
        Self::Core(e)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(e) => e.fmt(f),
            Self::Rule(s) | Self::Attest(s) | Self::Session(s) => f.write_str(s),
            Self::Host(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for Error {}

pub(crate) fn ensure(ok: bool, why: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Rule(why))
    }
}
