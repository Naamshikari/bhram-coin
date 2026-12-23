//! How this phone reaches a node: directly through the app's own
//! connection, or through Tor inside the app (`bhram-privnet`). One way at a
//! time. If Tor fails, requests fail: nothing falls back to the open way.
use crate::{broken, DeviceError, NodeLink, NodeReply, PhoneError, PhoneWallet, Result};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RouteState {
    /// The app's own connection. The node and the internet provider see it.
    Direct,
    Connecting { percent: u8, what: String },
    Ready,
    Failed { why: String },
}

enum Way {
    /// `hold`: the list of payments given to Tor. None of them is sent in
    /// the open unless the person said so.
    Direct { hold: Option<PathBuf> },
    #[cfg(feature = "tor")]
    Tor(tor::Tor),
}
pub(crate) struct Ways { direct: Arc<dyn NodeLink>, way: Mutex<Way> }
#[derive(Clone)]
pub(crate) struct Link(pub Arc<Ways>);
impl Link { pub(crate) fn new(direct: Arc<dyn NodeLink>) -> Self { Self(Arc::new(Ways { direct, way: Mutex::new(Way::Direct { hold: None }) })) } }

fn no(reason: impl Into<String>) -> DeviceError { DeviceError::Failed { reason: reason.into() } }
type Reply = core::result::Result<NodeReply, DeviceError>;

impl Ways {
    pub(crate) fn get(&self, path: String) -> Reply {
        #[cfg(feature = "tor")]
        if let Some(t) = self.tor()? { return t.get(&path); }
        self.direct.get(path)
    }
    pub(crate) fn post(&self, path: String, json: String) -> Reply {
        #[cfg(feature = "tor")]
        if let Some(t) = self.tor()? { return t.post(&path, &json); }
        if path == "/v1/tx" {
            let hold = match &*self.way.lock().map_err(|_| no("restart the app"))? { Way::Direct { hold } => hold.clone(), #[cfg(feature = "tor")] Way::Tor(_) => None };
            if hold.is_some_and(|f| given_to_tor(&f, &json)) { return Err(no("this payment was given to Tor and is not sent in the open")); }
        }
        self.direct.post(path, json)
    }
    #[cfg(feature = "tor")]
    fn tor(&self) -> core::result::Result<Option<tor::Tor>, DeviceError> {
        Ok(match &*self.way.lock().map_err(|_| no("restart the app"))? { Way::Tor(t) => Some(t.clone()), Way::Direct { .. } => None })
    }
}

/// Entries of `bhram-privnet`: hash of the payment's hex, and the route.
fn sent(file: &std::path::Path) -> Option<Vec<(String, String)>> {
    match std::fs::read(file) {
        Ok(b) => serde_json::from_slice(&b).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}
/// Also true if the list cannot be read: better late than in the open.
fn given_to_tor(file: &std::path::Path, json: &str) -> bool {
    #[derive(serde::Deserialize)] struct Raw { raw: String }
    let Ok(r) = serde_json::from_str::<Raw>(json) else { return true };
    let mark = bhram_core::hash::to_hex(&crate::sha3_256(r.raw.to_ascii_lowercase().into_bytes()));
    sent(file).is_none_or(|l| l.iter().any(|(h, _)| *h == mark))
}
fn list(dir: &str) -> PathBuf { PathBuf::from(dir).join("sent.json") }

/// False: this build has no Tor inside.
#[uniffi::export]
pub fn can_use_tor() -> bool { cfg!(feature = "tor") }

#[uniffi::export]
impl PhoneWallet {
    /// `dir`: a folder for Tor alone, in no backup. `onion`: the node's
    /// address, 56 letters and ".onion". Returns at once; see `route_state`.
    pub fn use_tor(&self, dir: String, onion: String) -> Result<()> {
        #[cfg(feature = "tor")]
        {
            let t = tor::Tor::open(&dir, onion.trim()).map_err(|text| PhoneError::Transfer { text })?;
            *self.link.0.way.lock().map_err(broken)? = Way::Tor(t);
            Ok(())
        }
        #[cfg(not(feature = "tor"))]
        { let _ = (dir, onion); Err(PhoneError::Transfer { text: "This build cannot reach Tor. Your connection was not changed.".into() }) }
    }
    /// Back to the app's own connection. What was given to Tor and is not
    /// final stays unsent unless `send_openly`.
    pub fn use_direct(&self, dir: String, send_openly: bool) -> Result<()> {
        let f = list(&dir);
        *self.link.0.way.lock().map_err(broken)? = Way::Direct { hold: Some(f.clone()) };
        if send_openly { if let Err(e) = std::fs::remove_file(&f) { if e.kind() != std::io::ErrorKind::NotFound { return Err(PhoneError::Transfer { text: "The list of payments given to Tor could not be cleared.".into() }); } } }
        Ok(())
    }
    pub fn route_state(&self) -> Result<RouteState> {
        Ok(match &*self.link.0.way.lock().map_err(broken)? {
            Way::Direct { .. } => RouteState::Direct,
            #[cfg(feature = "tor")]
            Way::Tor(t) => t.state(),
        })
    }
}

#[cfg(feature = "tor")]
mod tor {
    use super::{list, no, Reply, RouteState};
    use crate::NodeReply;
    use bhram_privnet::{Limits, Privnet, Route, State, Target};
    use std::sync::Arc;

    struct Live { net: Privnet, run: Option<tokio::runtime::Runtime> }
    impl Drop for Live { fn drop(&mut self) { if let Some(r) = self.run.take() { r.shutdown_background(); } } }
    #[derive(Clone)]
    pub struct Tor(Arc<Live>);
    impl Tor {
        pub fn open(dir: &str, onion: &str) -> core::result::Result<Self, String> {
            let to: Target = onion.parse().map_err(|_| "This is not an onion address. It has 56 letters and digits and ends in .onion.".to_string())?;
            if to.route() != Route::Tor { return Err("This is not an onion address.".into()); }
            let run = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().thread_name("tor").build().map_err(|e| e.to_string())?;
            let carrier = { let _in = run.enter(); bhram_privnet::tor::Tor::open(std::path::Path::new(dir))? };
            let net = Privnet::open(Some(list(dir)), vec![to], Arc::new(carrier), Limits::default()).map_err(|e| e.to_string())?;
            let n = net.clone();
            // Tries again by itself for as long as this way is chosen.
            run.spawn(async move { n.keep().await; });
            Ok(Self(Arc::new(Live { net, run: Some(run) })))
        }
        pub fn state(&self) -> RouteState {
            match self.0.net.state() {
                State::Off => RouteState::Connecting { percent: 0, what: "starting".into() },
                State::Connecting { percent, what } => RouteState::Connecting { percent, what },
                State::Ready => RouteState::Ready,
                State::Failed(why) => RouteState::Failed { why },
            }
        }
        fn ask<F: std::future::Future<Output = core::result::Result<bhram_privnet::Reply, bhram_privnet::Fault>>>(&self, f: impl FnOnce(bhram_privnet::Session) -> F) -> Reply {
            let run = self.0.run.as_ref().ok_or_else(|| no("Tor is stopped"))?;
            // One wallet, one account: all its questions share a circuit,
            // each payment gets its own.
            let s = self.0.net.account("wallet").map_err(|e| no(e.to_string()))?;
            let r = run.block_on(f(s)).map_err(|e| no(e.to_string()))?;
            Ok(NodeReply { status: r.status, body: r.body.to_vec() })
        }
        pub fn get(&self, path: &str) -> Reply { self.ask(|s| async move { s.get(path).await }) }
        pub fn post(&self, path: &str, json: &str) -> Reply { self.ask(|s| async move { s.post(path, json.as_bytes()).await }) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Open(Mutex<Vec<String>>);
    impl NodeLink for Open {
        fn get(&self, _: String) -> Reply { Ok(NodeReply { status: 200, body: vec![] }) }
        fn post(&self, _: String, json: String) -> Reply { self.0.lock().unwrap().push(json); Ok(NodeReply { status: 200, body: vec![] }) }
    }
    #[test]
    fn what_tor_has_is_never_sent_in_the_open() {
        let dir = std::env::temp_dir().join(format!("bhram-route-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = list(dir.to_str().unwrap());
        let mark = bhram_core::hash::to_hex(&crate::sha3_256(b"ab01".to_vec()));
        std::fs::write(&f, format!(r#"[["{mark}","tor"]]"#)).unwrap();
        let open = Arc::new(Open(Mutex::default()));
        let l = Link::new(open.clone());
        *l.0.way.lock().unwrap() = Way::Direct { hold: Some(f.clone()) };
        assert!(l.0.post("/v1/tx".into(), r#"{"raw":"AB01"}"#.into()).is_err());
        assert!(l.0.post("/v1/tx".into(), r#"{"raw":"ab02"}"#.into()).is_ok() && l.0.post("/v1/fee".into(), "{}".into()).is_ok());
        assert_eq!(open.0.lock().unwrap().len(), 2);
        std::fs::write(&f, "broken").unwrap();
        assert!(l.0.post("/v1/tx".into(), r#"{"raw":"ab02"}"#.into()).is_err());
        std::fs::remove_file(&f).unwrap();
        assert!(l.0.post("/v1/tx".into(), r#"{"raw":"ab01"}"#.into()).is_ok());
        std::fs::remove_dir(&dir).unwrap();
    }
}
