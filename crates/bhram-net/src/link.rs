//! What the network needs from whatever carries its bytes.
//!
//! Everything above this file (gossip, limits, scoring, the address
//! book) works on these two traits only, so another carrier, such as Tor
//! or a mixnet, is a new implementation and not a rewrite.
use crate::addr::{PeerAddr, PeerId};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

pub type Later<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type Reader = Box<dyn AsyncRead + Send + Unpin>;
/// `shutdown` ends the stream. A dropped writer may look the same to the
/// reader, so everything sent carries its length.
pub type Writer = Box<dyn AsyncWrite + Send + Unpin>;

/// The link is gone, or could not be made.
#[derive(Clone, Debug, thiserror::Error)]
#[error("link: {0}")]
pub struct LinkError(pub String);

/// One authenticated, encrypted connection carrying many streams.
///
/// An implementation must: prove [`Link::peer`] during the handshake,
/// hide contents from everyone in between, deliver each stream in order
/// and complete, and apply back-pressure when this side reads slowly.
pub trait Link: Send + Sync + 'static {
    fn peer(&self) -> PeerId;
    /// `urgent` streams go first when both have data waiting.
    fn open(&self, urgent: bool) -> Later<'_, Result<Writer, LinkError>>;
    fn accept(&self) -> Later<'_, Result<Reader, LinkError>>;
    fn ask(&self) -> Later<'_, Result<(Writer, Reader), LinkError>>;
    fn asked(&self) -> Later<'_, Result<(Writer, Reader), LinkError>>;
    fn close(&self, code: u32, why: &'static [u8]);
    fn closed(&self) -> Later<'_, ()>;
    /// The other end's address, if this carrier reveals one.
    fn ip(&self) -> Option<SocketAddr>;
    fn rtt(&self) -> Option<Duration>;
}

/// Someone knocking. No work has been spent on them yet.
pub trait Knock: Send + 'static {
    fn ip(&self) -> Option<SocketAddr>;
    /// The sender has shown it can receive at that address.
    fn ip_proven(&self) -> bool;
    fn prove_ip(self: Box<Self>);
    fn ignore(self: Box<Self>);
    fn open(self: Box<Self>) -> Later<'static, Option<Arc<dyn Link>>>;
}

pub trait Transport: Send + Sync + 'static {
    fn name(&self) -> &'static str;
    fn can_dial(&self, a: &PeerAddr) -> bool;
    fn dial(&self, a: PeerAddr) -> Later<'_, Result<Arc<dyn Link>, LinkError>>;
    /// `None` when closed for good.
    fn next(&self) -> Later<'_, Option<Box<dyn Knock>>>;
    /// Add this carrier's own addresses to `me`.
    fn describe(&self, me: &mut PeerAddr);
    /// Is this address, told by a stranger, one we would dial? Used for
    /// address kinds other than IP.
    fn accepts_hint(&self, hint: &str) -> bool;
    /// The computer woke up or changed networks.
    fn wake(&self) -> Later<'_, ()>;
    fn shut(&self) -> Later<'_, ()>;
}
