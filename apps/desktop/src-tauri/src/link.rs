//! The few places where the app meets the rest of BHRAM.
use crate::settings::Settings;
use std::path::Path;

pub const NETWORK: &str = bhram_core::params::NETWORK_ID;

/// Options for the node program.
pub fn node_args(dir: &Path, port: u16, s: &Settings) -> Vec<String> {
    let mut a = vec![
        "run".to_string(),
        "--data".into(),
        dir.display().to_string(),
        "--api".into(),
        format!("127.0.0.1:{port}"),
    ];
    for p in &s.peers {
        a.push("--seed".into());
        a.push(p.clone());
    }
    a
}
