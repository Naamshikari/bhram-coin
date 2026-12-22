use crate::route::{Route, Target};
use std::future::Future;
use std::pin::Pin;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;

pub type Later<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Wire: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Wire for T {}
pub type Stream = Box<dyn Wire>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    /// 0 to 100, and what is being waited for.
    Connecting { percent: u8, what: String },
    Ready,
    Failed(String),
}

/// Streams with equal values may share a circuit; others must not.
/// Random, so it says nothing about the account behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Isolation(pub(crate) u128);
impl Isolation {
    /// Fails only if the system has no randomness, and then nothing may
    /// be sent.
    pub fn fresh() -> Result<Self, Fault> {
        let mut b = [0u8; 16];
        getrandom::fill(&mut b).map_err(|_| Fault::NotSent("no randomness".into()))?;
        Ok(Self(u128::from_le_bytes(b)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Fault {
    /// Certain: no byte of the request left this computer towards the node.
    #[error("not sent: {0}")]
    NotSent(String),
    /// The node may or may not have it.
    #[error("no answer: {0}")]
    NoAnswer(String),
    /// Sending this payment here would undo the privacy it was given.
    #[error("this payment was first sent by {0}; sending it another way needs your consent")]
    NeedsConsent(Route),
}
impl Fault {
    pub fn maybe_sent(&self) -> bool {
        matches!(self, Fault::NoAnswer(_))
    }
}

/// One way to reach nodes.
///
/// An implementation must open connections to nothing but its own
/// network, never look up a name taken from a [`Target`], and give
/// streams of different [`Isolation`] separate circuits.
pub trait Carrier: Send + Sync + 'static {
    fn route(&self) -> Route;
    fn state(&self) -> watch::Receiver<State>;
    /// Get ready. Calling it again while ready does nothing, and after a
    /// failure tries again.
    fn start(&self) -> Later<'_, Result<(), Fault>>;
    fn dial<'a>(&'a self, to: &'a Target, apart: Isolation) -> Later<'a, Result<Stream, Fault>>;
    /// Close everything, for example when another route is chosen.
    fn stop(&self) -> Later<'_, ()>;
}
