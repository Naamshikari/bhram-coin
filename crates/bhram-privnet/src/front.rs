//! The two sides that programs on this computer see.
//!
//! [`router`] is a node's API for the wallet, or for this computer's own
//! node: every question goes to somebody's node by the private route.
//! [`onward`] is for a node with visitors: it hands them to the node's
//! public API on this computer.
use crate::carrier::{Fault, State};
use crate::door::{self, Key};
use crate::http::{self, Reply};
use crate::net::Privnet;
use crate::route::Route;
use axum::body::{to_bytes, Bytes};
use axum::extract::{ConnectInfo, Request};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

/// Largest request: a transaction in hex, and a little.
const MAX_ASKED: usize = 512 * 1024;
/// Largest answer handed to a visitor.
const MAX_TOLD: usize = 24 * 1024 * 1024;
/// By which circuit a visitor came; the node's limits go by it.
pub const CIRCUIT: &str = "x-bhram-circuit";

/// `GET /route`: how the connection is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub way: Route,
    pub state: Phase,
    pub percent: u8,
    /// What is waited for, or why it failed.
    pub message: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Connecting,
    Ready,
    Failed,
}
impl Shown {
    fn of(net: &Privnet) -> Self {
        let (state, percent, message) = match net.state() {
            State::Off => (Phase::Connecting, 0, "starting".into()),
            State::Connecting { percent, what } => (Phase::Connecting, percent, what),
            State::Ready => (Phase::Ready, 100, String::new()),
            State::Failed(why) => (Phase::Failed, 0, why),
        };
        Self { way: net.route(), state, percent, message }
    }
}

fn plain(status: StatusCode, what: impl Serialize) -> Response {
    let no_store = [(header::CACHE_CONTROL, "no-store")];
    (status, no_store, axum::Json(what)).into_response()
}
/// Not in the form of a node's own errors, so that no wallet takes a lost
/// connection for a node's decision about a payment.
fn failed(way: Route, e: Fault) -> Response {
    let status = if e.maybe_sent() { StatusCode::GATEWAY_TIMEOUT } else { StatusCode::SERVICE_UNAVAILABLE };
    plain(status, serde_json::json!({ "way": way, "maybe_sent": e.maybe_sent(), "why": e.to_string() }))
}
fn told(r: Reply) -> Response {
    let status = StatusCode::from_u16(r.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let kind = [(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")];
    (status, kind, r.body).into_response()
}

/// Programs name this computer and no web site. A page names its site when
/// it sends, but not when it only loads a picture; browsers then still say
/// `sec-fetch-…`, which a page cannot leave out. Only a key keeps out all
/// other programs as well.
fn from_here(h: &HeaderMap) -> bool {
    let host = h.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let name = match host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        Some((six, _)) => six,
        None => host.split(':').next().unwrap_or_default(),
    };
    let local = name.eq_ignore_ascii_case("localhost") || name.parse::<IpAddr>().is_ok_and(|a| a.is_loopback());
    local && !h.contains_key(header::ORIGIN) && !h.keys().any(|k| k.as_str().starts_with("sec-fetch-"))
}

/// Whose question it is: the address in `/v1/…/address/<address>/…`.
fn account(path: &str) -> &str {
    let mut parts = path.split(['/', '?']);
    if parts.any(|p| p == "address") { parts.next().unwrap_or_default() } else { "" }
}

async fn body(req: Request) -> Result<Bytes, Response> {
    to_bytes(req.into_body(), MAX_ASKED)
        .await
        .map_err(|_| plain(StatusCode::PAYLOAD_TOO_LARGE, serde_json::json!({ "why": "too long" })))
}

/// A node's API, answered by another node over the private route. With a
/// key only for the program that has it too: whatever else on this computer
/// asked here would share circuits with the wallet, and a mark in its
/// question would tell the far node whose wallet that is.
pub fn router(net: Privnet, key: Option<Key>) -> Router {
    Router::new().fallback(move |req: Request| {
        let (net, key) = (net.clone(), key.clone());
        async move {
            let Some(key) = key else { return answer(&net, req).await.unwrap_or_else(|r| r) };
            let path = req.uri().path_and_query().map(|p| p.as_str()).unwrap_or_default();
            let ask = req.headers().get(door::ASK).and_then(|a| a.to_str().ok()).unwrap_or_default();
            let Some(number) = key.asked(ask, req.method().as_str(), path) else {
                return plain(StatusCode::FORBIDDEN, serde_json::json!({ "why": "only for the program that started this one" }));
            };
            let (mut head, body) = answer(&net, req).await.unwrap_or_else(|r| r).into_parts();
            let Ok(body) = to_bytes(body, usize::MAX).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
            if let Ok(v) = HeaderValue::from_str(&key.told(&number, head.status.as_u16(), &body)) {
                head.headers.insert(HeaderName::from_static(door::TOLD), v);
            }
            Response::from_parts(head, body.into())
        }
    })
}
async fn answer(net: &Privnet, req: Request) -> Result<Response, Response> {
    if !from_here(req.headers()) {
        return Err(plain(StatusCode::FORBIDDEN, serde_json::json!({ "why": "only for programs on this computer" })));
    }
    let path = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default();
    if path == "/route" {
        return Ok(plain(StatusCode::OK, Shown::of(net)));
    }
    if !path.starts_with("/v1/") {
        return Err(plain(StatusCode::NOT_FOUND, serde_json::json!({ "why": "no such path" })));
    }
    let lost = |e| failed(net.route(), e);
    let ask = net.account(account(&path)).map_err(lost)?;
    let r = match *req.method() {
        Method::GET => ask.get(&path).await,
        Method::POST => ask.post(&path, &body(req).await?).await,
        _ => return Err(plain(StatusCode::METHOD_NOT_ALLOWED, serde_json::json!({ "why": "wrong method" }))),
    };
    r.map(told).map_err(lost)
}

/// Hand visitors to the node's public API at `to`. Of what they sent, only
/// the path and the contents go on.
pub fn onward(to: SocketAddr) -> Router {
    Router::new().fallback(move |ConnectInfo(from): ConnectInfo<SocketAddr>, req: Request| async move {
        visit(to, from.ip(), req).await.unwrap_or_else(|r| r)
    })
}
async fn visit(to: SocketAddr, circuit: IpAddr, req: Request) -> Result<Response, Response> {
    let gone = |_| {
        // The same shape as the node's own errors: the visitor's wallet
        // reads it, and it is no decision about a payment.
        let e = serde_json::json!({ "error": { "code": "UNAVAILABLE", "message": "this node is not running" } });
        plain(StatusCode::SERVICE_UNAVAILABLE, e)
    };
    let path = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default();
    let json = match *req.method() {
        Method::GET => None,
        Method::POST => Some(body(req).await?),
        _ => return Err(StatusCode::METHOD_NOT_ALLOWED.into_response()),
    };
    let work = async {
        let io = tokio::net::TcpStream::connect(to).await.map_err(|e| Fault::NotSent(e.to_string()))?;
        let circuit = Some((CIRCUIT, circuit.to_string()));
        http::ask_as(Box::new(io), &path, json, MAX_TOLD, circuit).await
    };
    match tokio::time::timeout(Duration::from_secs(60), work).await {
        Ok(r) => r.map(told).map_err(gone),
        Err(_) => Err(gone(Fault::NoAnswer(String::new()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_told_apart_by_account() {
        for (path, whose) in [
            ("/v1/address/bhr1me/notes?limit=2", "bhr1me"), ("/v1/offline/address/bhr1me", "bhr1me"),
            ("/v1/programs/address/bhr1me/notes", "bhr1me"), ("/v1/offline/address/bhr1me?x=1", "bhr1me"),
            ("/v1/status", ""), ("/v1/block/3", ""), ("/v1/address", ""),
        ] {
            assert_eq!(account(path), whose, "{path}");
        }
    }
}
