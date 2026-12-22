use crate::carrier::{Carrier, Fault, Isolation, Later, State, Stream};
use crate::route::{Route, Target};
use tokio::sync::watch;

/// Straight to a node by its number address. The only place in this
/// crate that opens a connection to a node outside Tor and Nym.
pub struct Direct(watch::Sender<State>);

impl Default for Direct {
    fn default() -> Self {
        Self(watch::Sender::new(State::Off))
    }
}
impl Carrier for Direct {
    fn route(&self) -> Route {
        Route::Normal
    }
    fn state(&self) -> watch::Receiver<State> {
        self.0.subscribe()
    }
    fn start(&self) -> Later<'_, Result<(), Fault>> {
        self.0.send_replace(State::Ready);
        Box::pin(async { Ok(()) })
    }
    fn dial<'a>(&'a self, to: &'a Target, _: Isolation) -> Later<'a, Result<Stream, Fault>> {
        Box::pin(async move {
            let Target::Direct(at) = to else {
                return Err(Fault::NotSent("that address belongs to another route".into()));
            };
            match tokio::net::TcpStream::connect(at).await {
                Ok(s) => Ok(Box::new(s) as Stream),
                Err(e) => Err(Fault::NotSent(e.to_string())),
            }
        })
    }
    fn stop(&self) -> Later<'_, ()> {
        self.0.send_replace(State::Off);
        Box::pin(async {})
    }
}
