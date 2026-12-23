//! One error type. `code()` is stable for programs, the text is for people.
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WalletError {
    #[error("Wrong password.")]
    WrongPassword,
    #[error("Too many wrong passwords. Try again in {wait_seconds} seconds.")]
    TryLater { wait_seconds: u64 },
    #[error("The password must have at least {min} characters.")]
    PasswordTooShort { min: usize },
    #[error("This password is easy to guess. Use four or more words that have nothing to do with each other, or something longer that is not a word, a name, a date or a run on the keyboard.")]
    PasswordCommon,
    #[error("There is no wallet on this device yet.")]
    NoWallet,
    #[error("A wallet already exists on this device. It was not replaced.")]
    WalletExists,
    #[error("The wallet is locked.")]
    Locked,
    #[error("This file is not a BHRAM wallet, or it is damaged: {0}")]
    BadFile(&'static str),
    #[error("This wallet file was made by a newer version (format {0}). Update the app.")]
    NewerFormat(u32),
    #[error("These recovery words are not valid: {0}")]
    BadWords(String),
    #[error("These recovery shares do not work: {0}")]
    BadShares(String),
    #[error("The wallet file was changed by another window or program. Nothing was overwritten.")]
    ChangedElsewhere,
    #[error("The wallet file could not be saved: {0}")]
    Storage(String),
    #[error("Not a valid amount: {0}")]
    BadAmount(&'static str),
    #[error("Not a valid address: {0}")]
    BadAddress(String),
    #[error("Not a valid payment request: {0}")]
    BadRequest(&'static str),
    #[error("This request is for another network ({0}).")]
    WrongNetwork(String),
    #[error("Not enough money: {available} available, {needed} needed including the fee.")]
    Insufficient { available: String, needed: String },
    #[error("This amount needs too many small notes at once. The most you can send now is {max}. Combine notes first.")]
    TooManyNotes { max: String },
    #[error("This money is already used by another payment.")]
    NoteUsed,
    #[error("This preview is no longer valid: {0}")]
    StaleDraft(&'static str),
    #[error("No such payment.")]
    UnknownPayment,
    #[error("Could not reach the node.")]
    Offline,
    #[error("The node gave an answer that does not check out: {0}")]
    BadNode(String),
    #[error("The node refused the request: {code}: {message}")]
    Node { code: String, message: String },
    /// Restored from the words; see `restore_wait`.
    #[error("{0}")]
    RestoredWait(String),
    /// See `wait_start`. Nothing was signed.
    #[error("{text}")]
    Waits { text: String, until_ms: u64 },
    #[error("{0}")]
    AgainstRules(String),
    #[error("Not possible: {0}")]
    NotAllowed(String),
    #[error("Internal check failed: {0}")]
    Internal(&'static str),
}

impl WalletError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::WrongPassword => "WRONG_PASSWORD",
            Self::TryLater { .. } => "TRY_LATER",
            Self::PasswordTooShort { .. } => "PASSWORD_TOO_SHORT",
            Self::PasswordCommon => "PASSWORD_COMMON",
            Self::NoWallet => "NO_WALLET",
            Self::WalletExists => "WALLET_EXISTS",
            Self::Locked => "LOCKED",
            Self::BadFile(_) => "BAD_FILE",
            Self::NewerFormat(_) => "NEWER_FORMAT",
            Self::BadWords(_) => "BAD_WORDS",
            Self::BadShares(_) => "BAD_SHARES",
            Self::ChangedElsewhere => "CHANGED_ELSEWHERE",
            Self::Storage(_) => "STORAGE",
            Self::BadAmount(_) => "BAD_AMOUNT",
            Self::BadAddress(_) => "BAD_ADDRESS",
            Self::BadRequest(_) => "BAD_REQUEST",
            Self::WrongNetwork(_) => "WRONG_NETWORK",
            Self::Insufficient { .. } => "INSUFFICIENT",
            Self::TooManyNotes { .. } => "TOO_MANY_NOTES",
            Self::NoteUsed => "NOTE_USED",
            Self::StaleDraft(_) => "STALE_DRAFT",
            Self::UnknownPayment => "UNKNOWN_PAYMENT",
            Self::Offline => "OFFLINE",
            Self::BadNode(_) => "BAD_NODE",
            Self::Node { .. } => "NODE",
            Self::RestoredWait(_) => "RESTORED_WAIT",
            Self::Waits { .. } => "WAITS",
            Self::AgainstRules(_) => "AGAINST_RULES",
            Self::NotAllowed(_) => "NOT_ALLOWED",
            Self::Internal(_) => "INTERNAL",
        }
    }
}

pub type Result<T> = core::result::Result<T, WalletError>;
