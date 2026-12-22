//! One request on one stream. hyper adds no date, version or program
//! name on the client side, and neither do we.
use crate::carrier::{Fault, Stream};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{header, Method, Request};
use hyper_util::rt::TokioIo;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Only paths this program writes: no way to smuggle a header or a host.
fn plain(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 2048
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/?&=._-~:,%".contains(&b))
}

pub(crate) async fn ask(io: Stream, path: &str, json: Option<Bytes>, max: usize) -> Result<Reply, Fault> {
    ask_as(io, path, json, max, None).await
}
/// With a header of ours, for the node on this computer.
pub(crate) async fn ask_as(
    io: Stream,
    path: &str,
    json: Option<Bytes>,
    max: usize,
    more: Option<(&'static str, String)>,
) -> Result<Reply, Fault> {
    if !plain(path) {
        return Err(Fault::NotSent("unusable request path".into()));
    }
    let post = json.is_some();
    let mut req = Request::builder()
        .method(if post { Method::POST } else { Method::GET })
        .uri(path)
        // The same for everyone; a node refuses to read more into it.
        .header(header::HOST, "localhost")
        .header(header::CONNECTION, "close");
    if post {
        req = req.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some((name, value)) = more {
        req = req.header(name, value);
    }
    let req = req
        .body(Full::new(json.unwrap_or_default()))
        .map_err(|e| Fault::NotSent(e.to_string()))?;
    let (mut send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io))
        .await
        .map_err(|e| Fault::NotSent(e.to_string()))?;
    let lost = |e: String| Fault::NoAnswer(e);
    let work = async {
        let r = send.send_request(req).await.map_err(|e| lost(e.to_string()))?;
        let status = r.status().as_u16();
        let body = Limited::new(r.into_body(), max)
            .collect()
            .await
            .map_err(|e| lost(e.to_string()))?
            .to_bytes()
            .to_vec();
        Ok(Reply { status, body })
    };
    tokio::pin!(work, conn);
    tokio::select! {
        r = &mut work => r,
        end = &mut conn => match end {
            // Closed in the same moment the answer became complete.
            Ok(()) => work.await,
            Err(e) => Err(lost(e.to_string())),
        },
    }
}
