use bhram_core::{CoreError, Hash32, NoteId};
use bhram_script::GateError;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A rule that needs no ledger state was broken.
    Core(CoreError),
    Genesis(&'static str),
    UnknownNote(NoteId),
    NotOwner,
    /// Value in does not equal value out plus fee.
    Unbalanced,
    Expired,
    /// It leaves more in the ledger than its fee pays for.
    FeeTooSmall {
        least: u64,
    },
    /// The gate every spend passes said no.
    Spend(GateError),
    UnknownValidator,
    UnknownRecord,
    ValidatorBanned,
    KeyInUse,
    TooSmall,
    TooMany(&'static str),
    /// No room for more of this in one block; try the next one.
    BlockFull(&'static str),
    /// A module refused.
    Module(String),
    /// A proof that is false in every state, not only in this one.
    Proof(String),
    /// The same, counted in time.
    NotYetTime {
        at_ms: u64,
    },
    NotYet {
        epoch: u64,
    },
    AlreadyLeaving,
    Evidence(&'static str),
    Duty(&'static str),
    Faucet(&'static str),
    /// A faucet claim whose predecessor is not in a block yet.
    EarlierClaimMissing,
    /// See `bhram_core::LeaderChain`.
    LeaderChain(&'static str),
    Recovery(&'static str),
    /// The emergency lock, see docs/KEYS.md.
    Emergency(&'static str),
    /// New rules, see docs/LAW-KERNEL.md.
    Rules(&'static str),
    /// The network goes on under rules this program does not have: a change
    /// or, on the way back, a module rule, by hash. The node must stop here
    /// and say so. Its coins are unchanged.
    OtherRules(Hash32),
    /// A module's exits are used up for today, and this one cannot wait.
    ExitRate,
    /// A law of money is broken. No rule can allow the block.
    Law(bhram_law::Breach),
    /// This kind belongs on the main network.
    NotInAZone,
    Block(&'static str),
    Commit(&'static str),
    StateRootMismatch,
    Overflow,
    /// The money no longer adds up. Never expected; the node must stop.
    Supply(&'static str),
    Snapshot(&'static str),
}
impl Error {
    /// The transaction may still be valid in a later block; a mempool
    /// should keep it.
    pub fn is_temporary(&self) -> bool {
        matches!(
            self,
            Error::BlockFull(_)
                | Error::NotYet { .. }
                | Error::NotYetTime { .. }
                | Error::EarlierClaimMissing
                | Error::ExitRate
                | Error::Spend(GateError::TooEarly)
        )
    }
}
impl From<CoreError> for Error {
    fn from(e: CoreError) -> Self {
        Error::Core(e)
    }
}
impl From<GateError> for Error {
    fn from(e: GateError) -> Self {
        Error::Spend(e)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(e) => write!(f, "{e}"),
            Error::Genesis(w) => write!(f, "genesis file refused: {w}"),
            Error::UnknownNote(_) => f.write_str("a note does not exist or was already spent"),
            Error::NotOwner => f.write_str("the owner did not sign"),
            Error::Unbalanced => f.write_str("the money in does not equal the money out"),
            Error::Expired => f.write_str("too late: the time to take it has passed"),
            Error::FeeTooSmall { least } => {
                write!(f, "the fee must be at least {least} micro-BHRAM")
            }
            Error::Spend(e) => write!(f, "{e}"),
            Error::UnknownValidator => f.write_str("unknown validator"),
            Error::UnknownRecord => f.write_str("no such stake or release"),
            Error::ValidatorBanned => f.write_str("this validator was caught cheating"),
            Error::KeyInUse => f.write_str("a validator already used this key"),
            Error::TooSmall => f.write_str("below the minimum amount"),
            Error::BlockFull(w) => write!(f, "this block has no room for more {w}"),
            Error::Module(w) | Error::Proof(w) => f.write_str(w),
            Error::TooMany(w) => write!(f, "too many {w}"),
            Error::NotYetTime { at_ms } => write!(f, "locked until {at_ms} ms after 1970"),
            Error::NotYet { epoch } => write!(f, "locked until epoch {epoch}"),
            Error::AlreadyLeaving => f.write_str("already on its way out"),
            Error::Evidence(w) => write!(f, "evidence refused: {w}"),
            Error::Duty(w) => write!(f, "duty answer refused: {w}"),
            Error::LeaderChain(w) => write!(f, "leader chain refused: {w}"),
            Error::Recovery(w) => write!(f, "recovery refused: {w}"),
            Error::Emergency(w) => write!(f, "emergency lock: {w}"),
            Error::Rules(w) => write!(f, "new rules: {w}"),
            Error::OtherRules(h) => write!(
                f,
                "the network goes on under rules this program does not have ({h}); \
                 your coins are unchanged, install a version that has them"
            ),
            Error::ExitRate => f.write_str("this module's exits are used up for today"),
            Error::Law(b) => write!(f, "A LAW OF MONEY IS BROKEN: {b}"),
            Error::NotInAZone => write!(f, "this belongs on the main network, not in a zone"),
            Error::EarlierClaimMissing => f.write_str("an earlier faucet claim is not final yet"),
            Error::Faucet(w) => write!(f, "faucet: {w}"),
            Error::Block(w) => write!(f, "block refused: {w}"),
            Error::Commit(w) => write!(f, "commit refused: {w}"),
            Error::StateRootMismatch => f.write_str("block refused: wrong state root"),
            Error::Overflow => f.write_str("number out of range"),
            Error::Supply(w) => write!(f, "SUPPLY EQUATION BROKEN: {w}"),
            Error::Snapshot(w) => write!(f, "snapshot refused: {w}"),
        }
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
