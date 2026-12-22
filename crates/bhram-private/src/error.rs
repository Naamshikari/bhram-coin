use bhram_core::CoreError;
use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PoolError {
    /// The bytes are not a pool transaction.
    Encoding(CoreError),
    /// Breaks a rule that needs no proof to see.
    Rule(&'static str),
    /// A value is outside 0..=supply cap.
    ValueRange,
    /// The tree root is unknown or too old.
    UnknownRoot,
    /// A note has been spent already.
    Spent,
    /// The proof does not verify.
    BadProof,
    /// The pool would pay out more than was paid in.
    Turnstile,
    /// The block already holds as many pool transactions as it may.
    BlockFull,
    /// Stored pool state is damaged.
    State,
    /// The prover could not finish.
    Prover,
    /// Secret or address bytes are not valid.
    BadKey,
    NotEnough,
}
impl fmt::Display for PoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encoding(e) => write!(f, "pool data refused: {e}"),
            Self::Rule(why) => f.write_str(why),
            Self::ValueRange => f.write_str("value outside 0..=supply cap"),
            Self::UnknownRoot => {
                f.write_str("the pool state this payment was made from is too old")
            }
            Self::Spent => f.write_str("a private note is spent already"),
            Self::BadProof => f.write_str("the private proof does not verify"),
            Self::Turnstile => f.write_str("the pool never pays out more than was paid in"),
            Self::BlockFull => f.write_str("no room for another private payment in this block"),
            Self::State => f.write_str("stored pool state is damaged"),
            Self::Prover => f.write_str("the private proof could not be made"),
            Self::BadKey => f.write_str("private address or key refused"),
            Self::NotEnough => f.write_str("not enough private money"),
        }
    }
}
impl core::error::Error for PoolError {}
impl From<CoreError> for PoolError {
    fn from(e: CoreError) -> Self {
        Self::Encoding(e)
    }
}
