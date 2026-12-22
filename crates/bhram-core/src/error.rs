use core::fmt;

pub type Result<T> = core::result::Result<T, CoreError>;

/// Why bytes, keys, signatures or a transaction were refused. The text
/// is fixed: errors never repeat attacker-chosen input or secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CoreError {
    /// Input ended early.
    Truncated,
    /// Bytes left over after a complete value.
    TrailingBytes,
    /// A length or total size over its limit.
    TooLarge(&'static str),
    /// Well-formed length, but not a value of this type.
    Invalid(&'static str),
    /// Transaction kind that does not exist, is reserved, or is not in
    /// this build.
    UnknownTxKind(u8),
    /// Amount over the supply cap, or arithmetic that would leave it.
    AmountRange,
    BadPublicKey,
    BadSignature,
    BadMnemonic,
    BadAddress(&'static str),
    /// A stateless transaction or block rule was broken.
    Rule(&'static str),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("input ended early"),
            Self::TrailingBytes => f.write_str("extra bytes after the value"),
            Self::TooLarge(what) => write!(f, "{what} is over its size limit"),
            Self::Invalid(what) => write!(f, "invalid {what}"),
            Self::UnknownTxKind(k) => write!(f, "transaction kind {k} is not accepted"),
            Self::AmountRange => f.write_str("amount outside 0..=supply cap"),
            Self::BadPublicKey => f.write_str("public key refused"),
            Self::BadSignature => f.write_str("signature does not verify"),
            Self::BadMnemonic => f.write_str("recovery phrase is not valid"),
            Self::BadAddress(why) => write!(f, "address refused: {why}"),
            Self::Rule(why) => f.write_str(why),
        }
    }
}

impl core::error::Error for CoreError {}
