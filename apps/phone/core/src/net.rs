//! What a node says about the network, for the pages Core, Nodes and
//! Staking. None of it touches the person's money: that the wallet proves.
use crate::live::micro;
use crate::{PhoneWallet, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct NetworkView {
    /// One sentence of the node about itself. None: no answer.
    pub message: Option<String>,
    pub height: u64,
    /// Computers the node is connected to.
    pub peers: u32,
    pub validators: u32,
    pub issued: Option<u64>,
    pub cap: Option<u64>,
    pub burned: Option<u64>,
    /// Set aside by everyone, and when the present round ends.
    pub staked: Option<u64>,
    pub round_ends_ms: Option<u64>,
    /// The two checks of the private pool disagreed. Nobody can use it now.
    pub pool_stopped: bool,
    /// The emergency lock is decided. Claim offline money before then.
    pub locks_at_ms: Option<u64>,
    /// Some validators voted for it, or somebody opened a canary.
    pub lock_asked: bool,
}
#[derive(Deserialize)]
struct Status { message: String, height: u64, peers: u32, private_pool_stopped: Option<serde::de::IgnoredAny>, lock_notice: Option<Notice> }
#[derive(Deserialize)]
struct Notice { locks_at_ms: Option<u64> }
#[derive(Deserialize)]
struct Validators { validators: Vec<Validator> }
#[derive(Deserialize)]
struct Validator { #[serde(deserialize_with = "micro")] weight: u64 }
#[derive(Deserialize)]
struct Supply { #[serde(deserialize_with = "micro")] cap: u64, #[serde(deserialize_with = "micro")] issued: u64, #[serde(deserialize_with = "micro")] burned: u64 }
#[derive(Deserialize)]
struct Epoch { ends_ms: u64, #[serde(deserialize_with = "micro")] staked: u64 }

#[uniffi::export]
impl PhoneWallet {
    /// Asks the node; the wallet may work at the same time.
    pub fn look_at_network(&self) -> Result<NetworkView> {
        let mut v = NetworkView::default();
        let Some(s) = self.ask::<Status>("/v1/status") else { return Ok(v) };
        v.message = Some(s.message); v.height = s.height; v.peers = s.peers;
        v.pool_stopped = s.private_pool_stopped.is_some();
        v.lock_asked = s.lock_notice.is_some(); v.locks_at_ms = s.lock_notice.and_then(|n| n.locks_at_ms);
        if let Some(x) = self.ask::<Validators>("/v1/validators") { v.validators = u32::try_from(x.validators.iter().filter(|m| m.weight > 0).count()).unwrap_or(u32::MAX); }
        if let Some(x) = self.ask::<Supply>("/v1/supply") { v.issued = Some(x.issued); v.cap = Some(x.cap); v.burned = Some(x.burned); }
        if let Some(x) = self.ask::<Epoch>("/v1/epoch") { v.staked = Some(x.staked); v.round_ends_ms = Some(x.ends_ms); }
        Ok(v)
    }
}
impl PhoneWallet {
    fn ask<T: DeserializeOwned>(&self, path: &str) -> Option<T> {
        let r = self.link.0.get(path.into()).ok().filter(|r| r.status == 200)?;
        serde_json::from_slice(&r.body).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers_of_a_node_are_read() {
        let s: Status = serde_json::from_str(r#"{"network":"x","message":"Up to date.","height":9,"peers":3,"private_pool_stopped":{"why":"x"},"lock_notice":{"locks_at_ms":null,"asks":[]}}"#).unwrap();
        assert!(s.private_pool_stopped.is_some() && s.lock_notice.unwrap().locks_at_ms.is_none());
        let s: Status = serde_json::from_str(r#"{"message":"","height":9,"peers":3,"private_pool_stopped":null,"lock_notice":null}"#).unwrap();
        assert!(s.private_pool_stopped.is_none() && s.lock_notice.is_none());
        let s: Supply = serde_json::from_str(r#"{"cap":"21","issued":"5","burned":"1","balanced":true}"#).unwrap();
        assert_eq!((s.cap, s.issued, s.burned), (21, 5, 1));
        assert!(serde_json::from_str::<Epoch>(r#"{"ends_ms":5,"staked":7}"#).is_err(), "amounts are text");
    }
}
