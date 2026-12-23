use bhram_core::CoreError;
use core::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Core(CoreError),
    /// A rule of island notes was broken.
    Rule(&'static str),
    /// The journal could not be written or does not read back.
    Journal(&'static str),
    /// The ledger refused.
    Host(String),
}
pub type Result<T> = core::result::Result<T, Error>;

impl From<CoreError> for Error {
    fn from(e: CoreError) -> Self {
        Self::Core(e)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(e) => write!(f, "{e}"),
            Self::Rule(w) => f.write_str(w),
            Self::Journal(w) => write!(f, "journal: {w}"),
            Self::Host(w) => f.write_str(w),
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
