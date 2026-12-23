use bhram_core::CoreError;
use core::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    Encoding(CoreError),
    /// Breaks a rule that needs no proof to see.
    Rule(&'static str),
    BadProof,
    BadOpening,
    /// The request is not signed by the note's own key.
    BadTapKey,
    /// This storage is older than the hardware's record of it.
    RolledBack,
    /// The note's one-use hardware key is gone and no request is on file
    /// for it: an older copy of the disk, or a crash at the wrong moment.
    /// The note is given up; its value returns after the claim time.
    Spent,
    /// The wallet refuses to open a note for a second challenge.
    Reserved,
    /// Storage failed; nothing was opened.
    Storage,
    Prover,
    Unknown,
    Flagged,
    /// One verifier accepts the arming proof, the other does not. See
    /// [`crate::second::Dispute`].
    Disagreement(bhram_private::second::Accepted),
    /// Arming has been stopped after such a proof.
    Stopped,
    /// The evidence about the hardware was refused.
    Hardware(bhram_offline::Error),
    /// The ledger refused to do something.
    Ledger(bhram_ledger::Error),
}
/// What a node sees of [`Error::Disagreement`] through the ledger.
pub const DISAGREEMENT: &str =
    "ALARM: the two verifiers of the self-naming note disagree about this proof";

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encoding(e) => write!(f, "encoding: {e:?}"),
            Self::Rule(r) => write!(f, "{r}"),
            Self::BadProof => write!(f, "the arming proof does not verify"),
            Self::BadOpening => write!(f, "the opening does not fit the note"),
            Self::BadTapKey => write!(f, "the payment is not signed with the note's key"),
            Self::RolledBack => write!(f, "this storage is an old copy; its armed notes can only be refunded"),
            Self::Spent => write!(f, "this note can no longer be paid from here; its value comes back after the claim time"),
            Self::Reserved => write!(f, "this note is reserved for another payee; finish there or wait for the refund"),
            Self::Storage => write!(f, "storage failed; nothing was opened"),
            Self::Prover => write!(f, "the prover could not finish"),
            Self::Unknown => write!(f, "unknown record"),
            Self::Hardware(e) => write!(f, "needs a device with a hardware lock: {e}"),
            Self::Ledger(e) => write!(f, "{e}"),
            Self::Disagreement(_) => f.write_str(DISAGREEMENT),
            Self::Stopped => f.write_str("no note is armed any more: the two verifiers disagreed about a proof"),
            Self::Flagged => write!(f, "the payer's bond is flagged"),
        }
    }
}
impl std::error::Error for Error {}
impl From<CoreError> for Error {
    fn from(e: CoreError) -> Self {
        Self::Encoding(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;
