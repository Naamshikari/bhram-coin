//! `bhram devnet`: a complete network of separate processes on this
//! computer. Its keys are for playing only.
use crate::config::{Config, RelaySetting};
use crate::keys::{self, PassphraseSource, Secrets};
use crate::node;
use bhram_core::{KeyPair, KeyRole, Mnemonic};
use bhram_ledger::{Genesis, GenesisValidator};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use zeroize::Zeroizing;

type Res<T = ()> = Result<T, String>;

pub struct Made {
    pub dir: PathBuf,
    pub pass: PathBuf,
    pub api: SocketAddr,
}
pub fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}
/// Run one of them as its own program.
pub fn launch(m: &Made) -> Res<Child> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(m.dir.join("node.log"))
        .map_err(|e| e.to_string())?;
    Command::new(&exe)
        .arg("run")
        .arg("--stop-with-stdin")
        .arg("--dir")
        .arg(&m.dir)
        .arg("--passphrase-file")
        .arg(&m.pass)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|e| e.to_string())
}

/// Make the folders of a network, unless they are there already.
pub fn prepare(root: &Path, nodes: u8, epoch: u64, port: u16) -> Res<Vec<Made>> {
    let e = |e: std::io::Error| e.to_string();
    let made: Vec<Made> = (0..nodes)
        .map(|i| {
            let dir = root.join(format!("node-{}", i.saturating_add(1)));
            Made {
                pass: dir.join("passphrase"),
                api: local(port.saturating_add(u16::from(i))),
                dir,
            }
        })
        .collect();
    let have = made.iter().filter(|m| m.dir.join(node::GENESIS).exists()).count();
    if have == made.len() {
        return Ok(made);
    }
    if have > 0 {
        return Err(format!(
            "{} holds a network of another size; use another --dir",
            root.display()
        ));
    }
    keys::private_dir(root).map_err(e)?;
    let time_ms = crate::api::now_ms();
    let mut validators = Vec::new();
    let mut secrets = Vec::new();
    for _ in &made {
        let s = Secrets::new(true).map_err(|e| e.to_string())?;
        let k = s
            .voting_key()
            .map_err(|e| e.to_string())?
            .ok_or("no voting key")?;
        let mut entropy = Zeroizing::new([0u8; 32]);
        bhram_random::fill(entropy.as_mut()).map_err(|e| e.to_string())?;
        let words = Mnemonic::from_entropy(&entropy).map_err(|e| e.to_string())?;
        let owner = KeyPair::from_mnemonic(&words, "", KeyRole::Wallet, 0)
            .map_err(|e| e.to_string())?;
        validators.push(GenesisValidator {
            keys: k.public().clone(),
            chain: *k.leader_chain(bhram_ledger::params::chain_number(time_ms), 1).public(),
            owner: owner.commit(),
        });
        secrets.push((s, words));
    }
    let g = Genesis {
        time_ms,
        epoch_ms: epoch.saturating_mul(1000),
        validators,
        modules: crate::modules::versions(),
        zone: None,
        outside: 0,
    };
    g.validate().map_err(|e| e.to_string())?;
    let seeds: Vec<String> = secrets
        .iter()
        .zip(&made)
        .map(|((s, _), m)| {
            let p2p = m.api.port().saturating_add(1000);
            format!("{}@127.0.0.1:{p2p}", bhram_net::peer_id(&s.node))
        })
        .collect();
    for ((s, words), m) in secrets.iter().zip(&made) {
        keys::private_dir(&m.dir).map_err(e)?;
        let mut p = [0u8; 16];
        bhram_random::fill(&mut p).map_err(|e| e.to_string())?;
        let ke = |e: keys::KeyError| e.to_string();
        keys::write_private(&m.pass, hex::encode(p).as_bytes()).map_err(ke)?;
        keys::write_private(&m.dir.join("owner-words"), words.phrase().as_bytes()).map_err(ke)?;
        let from = PassphraseSource {
            file: Some(m.pass.clone()),
            ..PassphraseSource::default()
        };
        keys::create(&m.dir, s, &from).map_err(ke)?;
        let mut c = Config::default();
        c.network.listen = vec![local(m.api.port().saturating_add(1000))];
        c.network.seeds = seeds.clone();
        c.network.relays = RelaySetting::Word("off".into());
        c.network.lan = false;
        c.network.max_outbound = 20;
        c.network.max_per_neighbourhood = 200;
        c.api.listen = m.api;
        std::fs::write(m.dir.join(crate::config::FILE), c.to_text()?).map_err(e)?;
        // Last: its presence means the folder is complete.
        node::write_genesis(&m.dir.join(node::GENESIS), &g)?;
    }
    Ok(made)
}

/// Stops the other processes however this one ends: their input is a pipe
/// from here, and they finish and leave when it closes. That is the same
/// on every system, and works also if this process is killed.
pub struct Children(pub Vec<Option<Child>>);
impl Children {
    /// Ask all, then give them time to save.
    fn stop(&mut self) {
        for c in self.0.iter_mut().flatten() {
            drop(c.stdin.take());
        }
        for _ in 0..200 {
            if self.0.iter_mut().flatten().all(|c| matches!(c.try_wait(), Ok(Some(_)))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
impl Drop for Children {
    fn drop(&mut self) {
        self.stop();
        for c in self.0.iter_mut().flatten() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

pub fn run(dir: &Path, nodes: u8, epoch: u64, port: u16, only_prepare: bool, stop_with_stdin: bool) -> Res {
    if port.checked_add(1000 + u16::from(nodes)).is_none() {
        return Err("that port is too high".into());
    }
    let root = dir.join("devnet");
    let made = prepare(&root, nodes, epoch, port)?;
    if only_prepare {
        println!("ready in {}", root.display());
        return Ok(());
    }
    let mut running = Children(vec![]);
    for m in &made {
        let child = launch(m)?;
        running.0.push(Some(child));
        println!("node {}  http://{}  {}", running.0.len(), m.api, m.dir.display());
    }
    println!("Test keys only. Ctrl-C stops everything; run again to continue.");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let stop = crate::told_to_stop(stop_with_stdin);
        tokio::pin!(stop);
        loop {
            tokio::select! {
                _ = &mut stop => break,
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
            for (i, c) in running.0.iter_mut().flatten().enumerate() {
                if let Ok(Some(code)) = c.try_wait() {
                    return Err(format!(
                        "node {} ended ({code}); see its node.log",
                        i.saturating_add(1)
                    ));
                }
            }
        }
        running.stop();
        Ok(())
    })
}
