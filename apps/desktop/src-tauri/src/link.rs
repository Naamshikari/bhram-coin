//! The few places where the app meets the rest of BHRAM.
use crate::settings::{write_atomic, Settings};
use bhram_core::{Decode, GenesisHash};
use bhram_ledger::Genesis;
use std::path::{Path, PathBuf};

pub const NETWORK: &str = bhram_core::params::NETWORK_ID;
/// Own ports, so a node someone runs by hand on 8644 and 8645 is left alone.
pub const PORT: u16 = 8655;
pub const PEER_PORT: u16 = 8654;
pub const MIN_BOND: u64 = bhram_ledger::params::MIN_BOND;
pub const UNBOND_EPOCHS: u64 = bhram_ledger::params::UNBONDING_EPOCHS;
/// Test coins per request. Zero on a network without a faucet.
pub const FAUCET: u64 = 100 * bhram_core::params::MICRO_PER_BHRAM;
/// The network's first block, as a file. Everyone on one network has the
/// same one; it is what makes two networks different.
pub const GENESIS: &str = "genesis.bhram";
/// Unlocks the node's own keys where the system has no key store. They
/// name this computer and, on a validator, vote; they never move coins.
const UNLOCK: &str = "unlock";
/// Address of the wallet whose voting key this node holds. Public.
const VOTES_FOR: &str = "votes-for";

/// Check a genesis file and return what identifies its network.
pub fn read_genesis(bytes: &[u8]) -> Result<GenesisHash, String> {
    const BAD: &str = "That is not a network file for this version of BHRAM.";
    let g = Genesis::from_bytes(bytes).map_err(|_| BAD)?;
    g.validate().map_err(|_| BAD)?;
    Ok(g.hash())
}

/// The network this installation belongs to: the file in the data folder,
/// or, on the first start, the one that came with the app.
pub fn genesis(node_dir: &Path, shipped: Option<&Path>) -> Result<Option<GenesisHash>, String> {
    let own = node_dir.join(GENESIS);
    match std::fs::read(&own) {
        Ok(b) => return read_genesis(&b).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("The network file could not be read: {e}")),
    }
    let Some(b) = shipped.and_then(|p| std::fs::read(p).ok()) else { return Ok(None) };
    let hash = read_genesis(&b)?;
    write_atomic(&own, &b).map_err(|e| format!("The network file could not be saved: {e}"))?;
    Ok(Some(hash))
}

/// Where to listen. Many computers have IPv6 switched off, and a node told
/// to use it there would not start at all. A port taken by another
/// program is replaced by a free one.
fn listen(port: u16) -> String {
    let free = |host: &str| std::net::UdpSocket::bind(format!("{host}:{port}")).is_ok();
    let port = if free("0.0.0.0") { port } else { 0 };
    let six = std::net::UdpSocket::bind("[::]:0").is_ok();
    format!("\"0.0.0.0:{port}\"{}", if six { format!(", \"[::]:{port}\"") } else { String::new() })
}

/// `config.toml` for the node program. The app owns this file.
pub fn node_config(s: &Settings) -> String {
    // Every peer text was checked by `settings`: letters, digits and @.:-[],
    let seeds: Vec<String> = s.peers.iter().map(|p| format!("\"{p}\"")).collect();
    // Not helping: still a full node for this wallet, but it takes no calls.
    let (port, inbound) = if s.helping { (PEER_PORT, 32) } else { (0, 0) };
    let listen = listen(port);
    format!(
        "# Written by the BHRAM app at every start.\n\
         [network]\nlisten = [{listen}]\nseeds = [{}]\nmax_inbound = {inbound}\n\
         [api]\nlisten = \"127.0.0.1:{PORT}\"\n",
        seeds.join(", ")
    )
}

fn unlock_file(dir: &Path) -> Option<PathBuf> {
    let p = dir.join(UNLOCK);
    p.is_file().then_some(p)
}

/// Options to run the node. Nothing secret is among them.
pub fn run_args(dir: &Path) -> Vec<String> {
    let mut a = vec!["run".to_string(), "--stop-with-stdin".into(), "--dir".into(), dir.display().to_string()];
    if let Some(p) = unlock_file(dir) {
        a.extend(["--passphrase-file".into(), p.display().to_string()]);
    }
    a
}

/// First start: let the node program make its own keys.
pub fn prepare(program: &Path, dir: &Path, s: &Settings) -> Result<(), String> {
    write_atomic(&dir.join("config.toml"), node_config(s).as_bytes())
        .map_err(|e| format!("The node's settings could not be saved: {e}"))?;
    if dir.join("keys.json").is_file() {
        return Ok(());
    }
    let init = |more: &[String]| {
        let mut c = std::process::Command::new(program);
        c.args(["init", "--dir"]).arg(dir).args(more).stdin(std::process::Stdio::null());
        crate::runner::no_console(&mut c);
        c.output().map_err(|e| format!("The node program could not be started: {e}"))
    };
    if init(&[])?.status.success() {
        return Ok(());
    }
    // No key store here, as on many small Linux systems.
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    let word: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let file = dir.join(UNLOCK);
    write_private(&file, word.as_bytes()).map_err(|e| format!("The node's keys could not be made: {e}"))?;
    let out = init(&["--passphrase-file".into(), file.display().to_string()])?;
    if out.status.success() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&file);
    Err(format!("The node could not be prepared: {}", short(&out.stderr)))
}

/// The wallet this node votes for.
pub fn votes_for(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(VOTES_FOR)).ok()
}

/// Hand the voting key to the node program. It travels through a pipe
/// only: never an option, the environment or a file of ours.
pub fn import_key(program: &Path, dir: &Path, seed: &str, owner: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    let mut c = std::process::Command::new(program);
    c.args(["keys", "import", "--stdin", "--dir"]).arg(dir);
    if let Some(p) = unlock_file(dir) {
        c.arg("--passphrase-file").arg(p);
    }
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    crate::runner::no_console(&mut c);
    let mut child = c.spawn().map_err(|e| format!("The node program could not be started: {e}"))?;
    let sent = match child.stdin.take() {
        Some(mut i) => i.write_all(seed.as_bytes()).and_then(|()| i.write_all(b"\n")),
        None => Ok(()),
    };
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() || sent.is_err() {
        return Err(format!("The node did not take the voting key: {}", short(&out.stderr)));
    }
    write_atomic(&dir.join(VOTES_FOR), owner.as_bytes()).map_err(|e| e.to_string())
}

fn short(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim().chars().filter(|c| !c.is_control()).take(200).collect()
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nodes_settings_follow_the_switch() {
        let mut s = Settings { peers: vec!["ab@h.example:1".into(), "cd@[::1]:2".into()], ..Default::default() };
        let off = node_config(&s);
        assert!(off.contains("max_inbound = 0") && off.contains("0.0.0.0:0"));
        assert!(off.contains(r#"seeds = ["ab@h.example:1", "cd@[::1]:2"]"#));
        assert!(off.contains(r#"listen = "127.0.0.1:8655""#), "never reachable from outside");
        s.helping = true;
        assert!(node_config(&s).contains("max_inbound = 32"));
        let six = std::net::UdpSocket::bind("[::]:0").is_ok();
        assert_eq!(off.contains("\"[::]:0\""), six, "IPv6 only where the computer has it");
    }

    #[test]
    fn a_wrong_network_file_is_refused() {
        assert!(read_genesis(b"").is_err());
        assert!(read_genesis(&[7; 500]).is_err());
        let d = tempfile::tempdir().unwrap();
        assert_eq!(genesis(d.path(), None).unwrap(), None);
        std::fs::write(d.path().join(GENESIS), b"junk").unwrap();
        assert!(genesis(d.path(), None).is_err(), "never replaced silently");
    }
}
