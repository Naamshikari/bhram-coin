//! How a wallet reaches a BHRAM node without showing where it is.
//!
//! The person picks one of three routes. [`Route::Normal`] connects
//! straight to the node, which then walks the payment quietly through
//! other nodes (stem routing, in `bhram-net`). [`Route::Tor`] and
//! [`Route::Nym`] hide the wallet's internet address from the node too.
//!
//! Rules this crate keeps, each with a test:
//! * One route is in use at a time. If it fails, requests fail. Nothing
//!   here ever tries another route; only [`Privnet::switch`] changes it.
//! * Every payment gets a circuit of its own, and so does every account.
//! * No names are looked up: a node is an onion address, a Nym address
//!   or a number address. Requests carry no time, version or name.
//! * A payment is retried only with the identical bytes, and "no answer"
//!   is never reported as "not sent".
#![forbid(unsafe_code)]

mod carrier;
mod direct;
mod http;
mod net;
mod route;

#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "nym")]
pub mod nym;
#[cfg(feature = "tor")]
pub mod tor;

pub use carrier::{Carrier, Fault, Isolation, Later, State, Stream, Wire};
pub use direct::Direct;
pub use net::{Consent, Limits, OpenError, Outcome, Privnet, Session, SwitchError};
pub use route::{BadTarget, Disclosure, Route, Target};

pub use http::Reply;

/// Replace a file so that a crash leaves the old or the new one, whole.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("new");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}
