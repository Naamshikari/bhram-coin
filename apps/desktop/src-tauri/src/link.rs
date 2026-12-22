//! The few places where the app meets the rest of BHRAM.
use crate::settings::Settings;
use bhram_core::GenesisHash;
use std::path::Path;

pub const NETWORK: &str = bhram_core::params::NETWORK_ID;
/// Own port, so a node started by hand on 8645 is not disturbed.
pub const PORT: u16 = 8655;
pub const MIN_BOND: u64 = 1_000 * bhram_core::params::MICRO_PER_BHRAM;
pub const UNBOND_EPOCHS: u64 = 4;
/// Test coins per request. Zero on a network without a faucet.
pub const FAUCET: u64 = 100 * bhram_core::params::MICRO_PER_BHRAM;

pub fn genesis() -> Result<GenesisHash, String> {
    Ok(GenesisHash([0; 32]))
}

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
