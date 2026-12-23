//! Who gets a connection, and for how long. Limits on requests do not see
//! a caller that connects and never finishes a request, so they are here.
use axum::Router;
use axum::extract::connect_info::ConnectInfo;
use axum::Extension;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{watch, Semaphore};

#[derive(Clone, Copy, Debug)]
pub struct ConnLimits {
    /// Open connections, all callers together. Far below the number of
    /// files the node may open, which its database and vote log need too.
    pub total: usize,
    /// Of one address.
    pub per_address: usize,
    /// For the head of a request, the first one or the next one on a
    /// connection kept open.
    pub head: Duration,
    /// The whole life of a connection; ends it also for a caller that
    /// does not take its answer.
    pub life: Duration,
}
impl Default for ConnLimits {
    fn default() -> Self {
        Self {
            total: 256,
            per_address: 32,
            head: Duration::from_secs(10),
            life: Duration::from_secs(300),
        }
    }
}

/// One home or server usually holds a whole IPv6 /64.
pub(crate) fn neighbourhood(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(a) => IpAddr::V6((u128::from(a) >> 64 << 64).into()),
        v4 => v4,
    }
}

type Counts = Arc<Mutex<HashMap<IpAddr, usize>>>;
/// A place of one address, given back when dropped.
struct Place(Counts, IpAddr);
impl Place {
    fn take(counts: &Counts, ip: IpAddr, most: usize) -> Option<Self> {
        let mut c = counts.lock().unwrap_or_else(PoisonError::into_inner);
        let n = c.entry(ip).or_insert(0);
        if *n >= most {
            return None;
        }
        *n = n.saturating_add(1);
        Some(Self(counts.clone(), ip))
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let mut c = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = c.get_mut(&self.1) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.remove(&self.1);
            }
        }
    }
}

/// Answer connections until `stop` resolves, then let requests in progress
/// finish. This computer itself has no limit of its own: behind a proxy
/// or an onion service everybody comes from here.
pub(crate) async fn run(
    listener: TcpListener,
    app: Router,
    limits: ConnLimits,
    stop: impl Future<Output = ()> + Send + 'static,
) {
    let slots = Arc::new(Semaphore::new(limits.total));
    let counts = Counts::default();
    let (stopping, stopped) = watch::channel(false);
    tokio::pin!(stop);
    loop {
        let (stream, from) = tokio::select! {
            _ = &mut stop => break,
            a = listener.accept() => match a {
                Ok(a) => a,
                Err(e) => {
                    // Out of files, or the caller left already.
                    tracing::debug!(error = %e, "no connection");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let ip = from.ip().to_canonical();
        let most = if ip.is_loopback() { usize::MAX } else { limits.per_address };
        // Dropping the stream closes it.
        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
        let Some(place) = Place::take(&counts, neighbourhood(ip), most) else { continue };
        let service = TowerToHyperService::new(app.clone().layer(Extension(ConnectInfo::<SocketAddr>(from))));
        let mut stopped = stopped.clone();
        tokio::spawn(async move {
            let _held = (slot, place);
            let conn = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(limits.head)
                .serve_connection(TokioIo::new(stream), service);
            tokio::pin!(conn);
            let life = tokio::time::sleep(limits.life);
            tokio::pin!(life);
            tokio::select! {
                _ = conn.as_mut() => return,
                _ = &mut life => return,
                _ = stopped.wait_for(|s| *s) => conn.as_mut().graceful_shutdown(),
            }
            tokio::select! {
                _ = conn => {}
                _ = life => {}
            }
        });
    }
    drop(listener);
    stopping.send_replace(true);
    // Every connection holds one slot.
    let all = u32::try_from(limits.total).unwrap_or(u32::MAX);
    let _ = slots.acquire_many(all).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_of_one_address_are_counted_and_given_back() {
        let c = Counts::default();
        let ip = |s: &str| neighbourhood(s.parse().unwrap());
        assert_eq!(ip("2001:db8::1"), ip("2001:db8::ffff:2"));
        assert_ne!(ip("2001:db8::1"), ip("2001:db8:0:1::1"));
        assert_eq!(ip("::ffff:9.9.9.9"), ip("9.9.9.9"));
        let a = Place::take(&c, ip("9.9.9.9"), 2);
        let b = Place::take(&c, ip("9.9.9.9"), 2);
        assert!(a.is_some() && b.is_some());
        assert!(Place::take(&c, ip("9.9.9.9"), 2).is_none());
        assert!(Place::take(&c, ip("9.9.9.8"), 2).is_some(), "another address");
        drop(a);
        assert!(Place::take(&c, ip("9.9.9.9"), 2).is_some());
        drop(b);
        assert!(c.lock().unwrap().is_empty(), "nothing is remembered");
    }
}
