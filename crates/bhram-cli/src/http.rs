//! The connection to a node.
use bhram_wallet::host::{Node, Reply, Unreachable};
use std::io::Read;
use std::time::Duration;

const MAX_ANSWER: u64 = 24 * 1024 * 1024;

pub struct Http { base: String, agent: Option<ureq::Agent> }

impl Http {
    /// With `socks` everything goes through that proxy, names included. A
    /// proxy that cannot be used means no connection, never a direct one.
    pub fn new(base: &str, socks: Option<&str>) -> Self {
        let slow = Duration::from_secs(if socks.is_some() { 60 } else { 15 });
        let mut c = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).proxy(None)
            .timeout_global(Some(slow));
        let mut usable = true;
        if let Some(at) = socks {
            match ureq::Proxy::new(&format!("socks5://{at}")) { Ok(p) => c = c.proxy(Some(p)), Err(_) => usable = false }
        }
        Self { base: base.trim_end_matches('/').into(), agent: usable.then(|| c.build().into()) }
    }
    fn ask(&self, path: &str, body: Option<&str>) -> Result<Reply, Unreachable> {
        let agent = self.agent.as_ref().ok_or(Unreachable)?;
        let url = format!("{}{path}", self.base);
        let r = match body {
            None => agent.get(&url).call(),
            Some(b) => agent.post(&url).header("content-type", "application/json").send(b),
        }.map_err(|_| Unreachable)?;
        let status = r.status().as_u16();
        let mut out = Vec::new();
        r.into_body().into_reader().take(MAX_ANSWER.saturating_add(1)).read_to_end(&mut out).map_err(|_| Unreachable)?;
        if out.len() as u64 > MAX_ANSWER { return Err(Unreachable); }
        Ok(Reply { status, body: out })
    }
}
impl Node for Http {
    async fn get(&self, path: &str) -> Result<Reply, Unreachable> { self.ask(path, None) }
    async fn post(&self, path: &str, json: &str) -> Result<Reply, Unreachable> { self.ask(path, Some(json)) }
    fn own(&self) -> bool { ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|h| self.base.strip_prefix(h).is_some_and(|r| r.is_empty() || r.starts_with(':'))) }
}
