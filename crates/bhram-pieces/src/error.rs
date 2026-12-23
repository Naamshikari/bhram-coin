use bhram_core::CoreError;
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Fewer than 32 different columns of the right length.
    TooFew { have: usize },
    /// The columns do not give what was sealed: at least one is false.
    NotSealed,
    NoSuchColumn,
    NoSuchCell,
    /// A cell or path that does not belong under the seal.
    BadProof,
    /// What came back is not a list of items.
    BadContent,
    Core(CoreError),
}
impl From<CoreError> for Error {
    fn from(e: CoreError) -> Self {
        Self::Core(e)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFew { have } => write!(f, "{have} columns, 32 are needed"),
            Self::NotSealed => f.write_str("these columns are not what was sealed"),
            Self::NoSuchColumn => f.write_str("no such column"),
            Self::NoSuchCell => f.write_str("no such cell"),
            Self::BadProof => f.write_str("the piece does not match the seal"),
            Self::BadContent => f.write_str("the restored bytes are not a list of items"),
            Self::Core(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for Error {}
