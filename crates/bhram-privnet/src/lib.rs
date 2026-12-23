//! How a wallet reaches a BHRAM node without showing where it is: by Tor
//! or by Nym, both inside this program (`bhram-route`).
//!
//! Rules this crate keeps, each with a test:
//! * One route, chosen at the start. If it fails, requests fail. Nothing
//!   here can reach a node in any other way.
//! * Every payment gets a circuit of its own, and so does every account.
//! * No names are looked up: a node is an onion address or a Nym address.
//!   Requests carry no time, version or name.
//! * "No answer" is never reported as "not sent".
#![forbid(unsafe_code)]

mod carrier;
/// The same file as in `bhram-rpc`; this crate has a lock file of its own.
#[cfg(feature = "host")]
#[path = "../../bhram-rpc/src/door.rs"]
pub mod door;
mod http;
mod net;
mod route;

#[cfg(feature = "host")]
pub mod front;
#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "nym")]
pub mod nym;
#[cfg(feature = "tor")]
pub mod tor;

pub use carrier::{Carrier, Fault, Isolation, Later, State, Stream, Wire};
pub use http::Reply;
pub use net::{Limits, OpenError, Privnet, Session};
pub use route::{BadTarget, Route, Target};

/// Replace a file so that a crash leaves the old or the new one, whole.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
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
