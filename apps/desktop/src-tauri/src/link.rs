//! The few places where the app meets the rest of BHRAM.
use crate::settings::{write_atomic, Settings};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use bhram_core::{Decode, GenesisHash};
use bhram_ledger::{Genesis, ModuleId};
use std::path::{Path, PathBuf};

pub const NETWORK: &str = bhram_core::params::NETWORK_ID;
/// Own ports, so a node someone runs by hand on 8644 and 8645 is left
/// alone. Another free one is taken when this one is busy, for example
/// because a second person is signed in to this computer.
pub const PORT: u16 = 8655;
pub const PEER_PORT: u16 = 8654;
/// The least a newcomer must bond once this much exists. It grows with the
/// network. The network itself goes by newly made coins without the
/// faucet's, so this is never too little.
pub fn min_bond(issued: u64) -> u64 {
    bhram_ledger::params::min_bond(issued).max(bhram_ledger::params::START_BOND)
}
/// From asking for a bond back to having it: both must have passed.
pub fn unbond_ms(epoch_ms: u64) -> u64 {
    bhram_ledger::params::unbonding_ms(epoch_ms).max(epoch_ms.saturating_mul(bhram_ledger::params::UNBONDING_EPOCHS))
}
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

/// An invitation: the network's first block and where to find someone.
const JOIN: &str = "bhram-join:";
const BAD_INVITE: &str = "This is not an invitation for this version of BHRAM. Copy all of it and try again.";

/// Which network this is, and the parts its first block names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub hash: GenesisHash,
    pub parts: Vec<ModuleId>,
}

/// Check a genesis file and return what identifies its network.
pub fn read_genesis(bytes: &[u8]) -> Result<Network, String> {
    const BAD: &str = "That is not a network file for this version of BHRAM.";
    let g = Genesis::from_bytes(bytes).map_err(|_| BAD)?;
    g.validate().map_err(|_| BAD)?;
    Ok(Network { hash: g.hash(), parts: g.modules.iter().map(|m| m.id).collect() })
}

/// The text to give to someone who should join. Nothing in it is secret.
pub fn invite(genesis: &[u8], me: Option<&str>) -> String {
    format!("{JOIN}{}.{}", B64.encode(genesis), B64.encode(me.unwrap_or_default()))
}

/// Read an invitation, as text or from a file, or a plain network file.
/// Returns the network's first block and the inviting computer's address.
pub fn read_invite(bytes: &[u8]) -> Result<(Vec<u8>, Option<String>), String> {
    let text: String = String::from_utf8_lossy(bytes).chars().filter(|c| !c.is_whitespace()).collect();
    let Some(body) = text.strip_prefix(JOIN) else {
        return match read_genesis(bytes) {
            Ok(_) => Ok((bytes.to_vec(), None)),
            Err(_) => Err(BAD_INVITE.into()),
        };
    };
    let (genesis, me) = body.split_once('.').ok_or(BAD_INVITE)?;
    let genesis = B64.decode(genesis).map_err(|_| BAD_INVITE)?;
    read_genesis(&genesis).map_err(|_| BAD_INVITE)?;
    let me = B64.decode(me).ok().and_then(|b| String::from_utf8(b).ok()).ok_or(BAD_INVITE)?;
    if me.is_empty() {
        return Ok((genesis, None));
    }
    crate::settings::check_peer(&me).map_err(|_| BAD_INVITE)?;
    Ok((genesis, Some(me)))
}

/// The network this installation belongs to: the file in the data folder,
/// or, on the first start, the one that came with the app.
pub fn genesis(node_dir: &Path, shipped: Option<&Path>) -> Result<Option<Network>, String> {
    let own = node_dir.join(GENESIS);
    match std::fs::read(&own) {
        Ok(b) => return read_genesis(&b).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("The network file could not be read: {e}")),
    }
    let Some(b) = shipped.and_then(|p| std::fs::read(p).ok()) else { return Ok(None) };
    let net = read_genesis(&b)?;
    write_atomic(&own, &b).map_err(|e| format!("The network file could not be saved: {e}"))?;
    Ok(Some(net))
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

/// The port for questions from this computer: the wanted one, or any other
/// free one. 0 only if the system gives none, and then the node says so.
pub fn api_port(want: u16) -> u16 {
    let bind = |p: u16| std::net::TcpListener::bind(("127.0.0.1", p)).ok()?.local_addr().ok();
    bind(want).or_else(|| bind(0)).map_or(want, |a| a.port())
}

/// `config.toml` for the node program. The app owns this file.
pub fn node_config(s: &Settings, api: u16) -> String {
    // Every peer text was checked by `settings`: letters, digits and @.:-[],
    let seeds: Vec<String> = s.peers.iter().map(|p| format!("\"{p}\"")).collect();
    // Not helping: still a full node for this wallet, on a port nobody was
    // told, with room for a few. With no room at all, a computer in the same
    // home that calls first is turned away, and each such call puts off our
    // own call to it: the two would never meet.
    let (port, inbound) = if s.helping { (PEER_PORT, 32) } else { (0, 4) };
    let listen = listen(port);
    format!(
        "# Written by the BHRAM app at every start.\n\
         [network]\nlisten = [{listen}]\nseeds = [{}]\nmax_inbound = {inbound}\n\
         [api]\nlisten = \"127.0.0.1:{api}\"\n\
         [route]\nopen_waiting = {}\nvisitors = {}\n",
        seeds.join(", "),
        s.open_waiting,
        // Written as TOML writes them too: ["tor","nym"].
        serde_json::json!(s.visitors)
    )
}

/// Where the node keeps what belongs to Tor and Nym; the same folder with
/// the node and without it, so that neither forgets what was private.
fn route_dir(dir: &Path) -> PathBuf {
    dir.join("route")
}
/// Options and settings to run `bhram-route` in the node's place.
pub fn prepare_route(dir: &Path, s: &Settings, api: u16) -> Result<Vec<String>, String> {
    let c = serde_json::json!({ "ask": { "way": s.route, "nodes": [s.remote], "api": format!("127.0.0.1:{api}") } });
    let at = route_dir(dir);
    write_atomic(&at.join("config.json"), c.to_string().as_bytes()).map_err(|e| format!("The settings for Tor and Nym could not be saved: {e}"))?;
    Ok(vec!["run".into(), "--dir".into(), at.display().to_string(), "--stop-with-stdin".into()])
}

/// Where others reach this node by the ways that are on; the same for as
/// long as the node's folder lasts. Empty until Tor or Nym is ready.
pub fn hidden_addresses(dir: &Path, s: &Settings) -> Vec<(String, String)> {
    let read = |way: &str| std::fs::read_to_string(route_dir(dir).join(format!("{way}-address"))).ok().map(|t| t.trim().to_string());
    [(crate::settings::Route::Tor, "tor"), (crate::settings::Route::Nym, "nym")].into_iter()
        .filter(|(r, _)| s.visitors.contains(r) && !s.away())
        .filter_map(|(_, way)| Some((way.to_string(), read(way).filter(|t| !t.is_empty() && t.len() < 300)?))).collect()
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
pub fn prepare(program: &Path, dir: &Path, s: &Settings, api: u16) -> Result<(), String> {
    write_atomic(&dir.join("config.toml"), node_config(s, api).as_bytes())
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
    bhram_random::fill(&mut b).map_err(|e| e.to_string())?;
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

/// Make the first block of a new network. This node, which already holds
/// the voting key of `owner`, is its first validator.
pub fn found(program: &Path, dir: &Path, owner: &str) -> Result<Vec<u8>, String> {
    let (card, out) = (dir.join("card.json"), dir.join("genesis.made"));
    let _ = std::fs::remove_file(&out);
    let run = |args: &mut dyn FnMut(&mut std::process::Command)| {
        let mut c = std::process::Command::new(program);
        args(&mut c);
        c.stdin(std::process::Stdio::null());
        crate::runner::no_console(&mut c);
        let o = c.output().map_err(|e| format!("The node program could not be started: {e}"))?;
        if o.status.success() { Ok(()) } else { Err(format!("The network could not be started: {}", short(&o.stderr))) }
    };
    run(&mut |c| {
        c.args(["keys", "card", "--owner", owner, "--out"]).arg(&card).arg("--dir").arg(dir);
        if let Some(p) = unlock_file(dir) {
            c.arg("--passphrase-file").arg(p);
        }
    })?;
    run(&mut |c| {
        c.args(["genesis", "new", "--card"]).arg(&card).arg("--out").arg(&out).arg("--dir").arg(dir);
    })?;
    let made = std::fs::read(&out).map_err(|e| format!("The network could not be started: {e}"));
    let _ = std::fs::remove_file(&card);
    let _ = std::fs::remove_file(&out);
    made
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
        let off = node_config(&s, 8655);
        assert!(off.contains("max_inbound = 4") && off.contains("0.0.0.0:0"));
        assert!(off.contains(r#"seeds = ["ab@h.example:1", "cd@[::1]:2"]"#));
        assert!(off.contains(r#"listen = "127.0.0.1:8655""#), "never reachable from outside");
        assert!(off.contains("visitors = []"));
        s.visitors = vec![crate::settings::Route::Tor, crate::settings::Route::Nym];
        assert!(node_config(&s, 1).contains("visitors = [\"tor\",\"nym\"]"));
        s.helping = true;
        assert!(node_config(&s, 1).contains("max_inbound = 32"));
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

    #[test]
    fn a_busy_port_is_not_taken_from_the_other_program() {
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = other.local_addr().unwrap().port();
        let got = api_port(busy);
        assert!(got != busy && got > 0);
        drop(other);
        assert_eq!(api_port(busy), busy);
    }

    #[test]
    fn rubbish_is_not_an_invitation() {
        for bad in ["", "hello", "bhram-join:", "bhram-join:.", "bhram-join:AAAA", "bhram-join:AAAA.AAAA", "bhram-join:é.é"] {
            assert_eq!(read_invite(bad.as_bytes()).unwrap_err(), BAD_INVITE, "{bad}");
        }
    }
}
