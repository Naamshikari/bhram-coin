//! Talking to a running node from the command line: plain HTTP to this
//! computer, so no HTTP library is needed.
use serde::de::DeserializeOwned;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const MAX_ANSWER: u64 = 64 * 1024 * 1024;

pub struct Client {
    pub at: SocketAddr,
    /// How long an answer may take.
    pub patience: Duration,
}
#[derive(Debug)]
pub enum Fail {
    /// Nothing answers there.
    NotRunning,
    /// The node said no, in its own words.
    Said { code: String, message: String },
    Broken(String),
}
impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::NotRunning => f.write_str("the node is not running (start it with `bhram run`)"),
            Fail::Said { message, .. } => f.write_str(message),
            Fail::Broken(m) => write!(f, "the node's answer was not usable: {m}"),
        }
    }
}
impl std::error::Error for Fail {}

impl Client {
    pub fn new(at: SocketAddr) -> Self {
        Self { at, patience: Duration::from_secs(30) }
    }
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Fail> {
        self.call("GET", path, "")
    }
    pub fn post<T: DeserializeOwned>(&self, path: &str, body: &str) -> Result<T, Fail> {
        self.call("POST", path, body)
    }
    fn call<T: DeserializeOwned>(&self, method: &str, path: &str, body: &str) -> Result<T, Fail> {
        let broken = |e: std::io::Error| Fail::Broken(e.to_string());
        let mut s = TcpStream::connect_timeout(&self.at, Duration::from_secs(3))
            .map_err(|_| Fail::NotRunning)?;
        s.set_read_timeout(Some(self.patience))
            .map_err(broken)?;
        let head = format!(
            "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\
             content-type: application/json\r\ncontent-length: {}\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).map_err(broken)?;
        s.write_all(body.as_bytes()).map_err(broken)?;
        let mut all = Vec::new();
        s.take(MAX_ANSWER).read_to_end(&mut all).map_err(broken)?;
        let split = all
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| Fail::Broken("no headers".into()))?;
        let (head, rest) = all.split_at(split);
        let body = rest.get(4..).unwrap_or(&[]);
        let ok = head.get(9..12) == Some(b"200");
        let not_json = |e: serde_json::Error| Fail::Broken(e.to_string());
        if ok {
            serde_json::from_slice(body).map_err(not_json)
        } else {
            // `bhram-route` has its own form.
            #[derive(serde::Deserialize)]
            struct Lost {
                why: String,
            }
            if let Ok(l) = serde_json::from_slice::<Lost>(body) {
                return Err(Fail::Said { code: "LOST".into(), message: l.why });
            }
            let e: bhram_rpc::ErrorBody = serde_json::from_slice(body).map_err(not_json)?;
            Err(Fail::Said {
                code: e.error.code,
                message: e.error.message,
            })
        }
    }
}
