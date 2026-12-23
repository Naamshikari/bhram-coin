//! The node's side: answer visitors that come through Tor or Nym.
//!
//! They get the node's public API and nothing else. Pass a router made
//! with public access, never the one for this computer: visitors must
//! not reach what only the owner may do.
use crate::carrier::{Fault, Later, Stream};
use crate::route::Target;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::Router;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::Request;
use hyper_util::rt::{TokioIo, TokioTimer};
use std::collections::HashMap;
use std::net::{Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::Semaphore;
use tower_service::Service;

pub struct Visitor {
    pub io: Stream,
    /// Visits with the same number came by the same circuit. It is all
    /// a node can know about who is asking.
    pub circuit: u64,
}

/// An address where visitors arrive.
pub trait Door: Send + 'static {
    /// `None` when closed for good.
    fn next(&mut self) -> Later<'_, Option<Visitor>>;
}

#[derive(Clone, Copy, Debug)]
pub struct HostLimits {
    pub visitors: usize,
    pub per_circuit: usize,
    /// Whole visit: request and answer.
    pub visit: Duration,
}
impl Default for HostLimits {
    fn default() -> Self {
        Self {
            visitors: 64,
            per_circuit: 8,
            visit: Duration::from_secs(180),
        }
    }
}

/// Serve until the door closes. Drop the future to stop at once.
pub async fn serve(mut door: impl Door, app: Router, limits: HostLimits) {
    let room = Arc::new(Semaphore::new(limits.visitors));
    let busy: Arc<Mutex<HashMap<u64, usize>>> = Arc::default();
    let mut visits = tokio::task::JoinSet::new();
    loop {
        // Wait for room first, so a crowd waits in the network, not here.
        let Ok(slot) = room.clone().acquire_owned().await else { return };
        while visits.try_join_next().is_some() {}
        let Some(v) = door.next().await else { break };
        let Some(seat) = Seat::take(&busy, v.circuit, limits.per_circuit) else {
            continue;
        };
        let app = app.clone();
        visits.spawn(async move {
            let _keep = (slot, seat);
            let _ = tokio::time::timeout(limits.visit, visit(v, app)).await;
        });
    }
    while visits.join_next().await.is_some() {}
}

/// Serve for as long as the node runs: when a door closes or cannot be
/// opened, try again. `opened` hears every address and every failure.
pub async fn keep_serving<D, F>(
    mut open: impl FnMut() -> F,
    app: Router,
    limits: HostLimits,
    mut opened: impl FnMut(Result<Target, Fault>),
) where
    D: Door,
    F: std::future::Future<Output = Result<(Target, D), Fault>>,
{
    let first = Duration::from_secs(5);
    let mut pause = first;
    loop {
        match open().await {
            Ok((to, door)) => {
                opened(Ok(to));
                let since = tokio::time::Instant::now();
                serve(door, app.clone(), limits).await;
                if since.elapsed() > Duration::from_secs(60) {
                    pause = first;
                }
            }
            Err(e) => opened(Err(e)),
        }
        tokio::time::sleep(pause).await;
        pause = pause.saturating_mul(2).min(Duration::from_secs(300));
    }
}

async fn visit(v: Visitor, app: Router) {
    // The API limits how often one address may ask. A circuit gets a
    // private-range address of its own: the upper 64 bits are what the
    // limiter looks at.
    let n = v.circuit;
    let s = |shift: u32| u16::try_from((n >> shift) & 0xffff).unwrap_or(0);
    let from = SocketAddr::from((Ipv6Addr::new(0xfd00, s(32), s(16), s(0), 0, 0, 0, 1), 1));
    let app = service_fn(move |req: Request<Incoming>| {
        let mut app = app.clone();
        let mut req = req.map(Body::new);
        req.extensions_mut().insert(ConnectInfo(from));
        async move { app.call(req).await }
    });
    let r = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(30))
        // The clock's error would tell which public node this is.
        .auto_date_header(false)
        .keep_alive(false)
        .max_buf_size(64 * 1024)
        .serve_connection(TokioIo::new(v.io), app)
        .await;
    if let Err(e) = r {
        tracing::debug!(error = %e, "visit ended early");
    }
}

struct Seat(Arc<Mutex<HashMap<u64, usize>>>, u64);
impl Seat {
    fn take(all: &Arc<Mutex<HashMap<u64, usize>>>, id: u64, max: usize) -> Option<Self> {
        let mut m = all.lock().unwrap_or_else(PoisonError::into_inner);
        let n = m.entry(id).or_default();
        if *n >= max {
            return None;
        }
        *n = n.saturating_add(1);
        Some(Self(all.clone(), id))
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        let mut m = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = m.get_mut(&self.1) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(&self.1);
            }
        }
    }
}
