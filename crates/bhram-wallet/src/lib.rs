//! All wallet logic, once. Screens and the command line only call this.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic,
    clippy::indexing_slicing, clippy::arithmetic_side_effects, clippy::string_slice))]

pub mod amount;
pub mod armed;
pub mod bhram;
pub mod coins;
pub mod error;
pub mod host;
pub mod island;
pub mod joint;
pub mod light;
pub mod model;
pub mod network;
pub mod node;
pub mod offline;
pub mod password;
pub mod policy;
pub mod pool;
pub mod programs;
pub mod request;
pub mod savings;
pub mod says;
pub mod selftest;
pub mod vault;
pub mod wallet;
pub mod words;

pub use error::{Result, WalletError};
pub use model::{Action, Id, Payment, Status, Template, Unlock};
pub use says::{Line, LineKind, Says};
pub use wallet::{Balance, ImportReport, Info, JointSigner, JointView, PaidBefore, RestoreWait, LockedNote, Presence, Preview, RecoveryState, RecoveryView, SyncReport, Wallet};
pub use words::{word_list, Secret};
