//! `bhram`: one program that is a BHRAM node.
#![forbid(unsafe_code)]

mod api;
mod app;
mod bonding;
mod check;
mod client;
mod config;
mod core;
mod devnet;
mod events;
mod keys;
mod modules;
mod node;
mod pieces;
mod pool;
mod private_check;
mod route;
mod shared;
mod warnings;

use bhram_core::{Address, Decode, Encode, NETWORK_ID};
use bhram_ledger::params::chain_number;
use bhram_ledger::{Genesis, GenesisValidator};
use bhram_store::{ArchiveWriter, StoreError, StoredBlock};
use clap::{Args, Parser, Subcommand, ValueEnum};
use client::Client;
use config::Config;
use keys::{PassphraseSource, Secrets, Unlock};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::time::Duration;
use zeroize::Zeroizing;

type Res<T = ()> = Result<T, String>;
fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Parser)]
#[command(name = "bhram", version, about = "BHRAM node. A test network: its coins have no value.")]
struct Cli {
    /// Folder with this node's data.
    #[arg(long, global = true, env = "BHRAM_DIR", value_name = "FOLDER")]
    dir: Option<PathBuf>,
    /// Address and port of the node's API, instead of the one in
    /// config.toml.
    #[arg(long, global = true, env = "BHRAM_API", value_name = "ADDRESS:PORT")]
    api: Option<SocketAddr>,
    #[command(subcommand)]
    cmd: Cmd,
}
/// Settings for one run, instead of those in config.toml.
#[derive(Args, Clone, Default)]
struct Only {
    /// Listen for other nodes here; may be given several times.
    #[arg(long, env = "BHRAM_LISTEN", value_delimiter = ',', value_name = "ADDRESS:PORT")]
    listen: Vec<SocketAddr>,
    /// A peer to start from; may be given several times. In the
    /// environment they are separated by commas.
    #[arg(long, env = "BHRAM_SEEDS", value_delimiter = ',', value_name = "KEY@HOST:PORT")]
    seed: Vec<String>,
    /// A web site that may use this node, like https://wallet.example;
    /// may be given several times.
    #[arg(long, env = "BHRAM_ORIGINS", value_delimiter = ',', value_name = "ORIGIN")]
    origin: Vec<String>,
    /// Let nobody connect to this node; it connects to others only.
    #[arg(long, env = "BHRAM_NO_INBOUND")]
    no_inbound: bool,
    /// Stop cleanly when standard input is closed, for a program that
    /// starts the node and must not leave it behind.
    #[arg(long)]
    stop_with_stdin: bool,
    /// For the same program: the next line of standard input is a key of 64
    /// hexadecimal digits, and the API answers only questions marked with it.
    /// The first line of standard output then says where the API is.
    #[arg(long)]
    key_stdin: bool,
}
impl Only {
    fn apply(&self, c: &mut Config) {
        if !self.listen.is_empty() {
            c.network.listen = self.listen.clone();
        }
        if !self.seed.is_empty() {
            c.network.seeds = whole_peers(&self.seed);
        }
        if !self.origin.is_empty() {
            c.api.origins = self.origin.clone();
        }
        if self.no_inbound {
            c.network.max_inbound = 0;
        }
    }
}
#[derive(Args, Clone, Default)]
struct Pass {
    /// Read the passphrase of the key file from this file.
    #[arg(long, value_name = "FILE")]
    passphrase_file: Option<PathBuf>,
    /// Read the passphrase from the first line of standard input.
    #[arg(long, conflicts_with = "passphrase_file")]
    passphrase_stdin: bool,
}
impl Pass {
    /// Call it once: it may take a line from standard input.
    fn source(&self) -> Res<PassphraseSource> {
        use std::io::IsTerminal;
        Ok(PassphraseSource {
            given: self.passphrase_stdin.then(stdin_line).transpose()?,
            file: self.passphrase_file.clone(),
            ask: std::io::stdin().is_terminal(),
        })
    }
}
/// The next line of standard input. What follows stays there.
fn stdin_line() -> Res<Zeroizing<String>> {
    use std::io::{BufRead, Read};
    const MAX: u64 = 4096;
    let mut line = Zeroizing::new(String::with_capacity(MAX as usize));
    let n = std::io::stdin().lock().take(MAX).read_line(&mut line).map_err(text)?;
    if n == 0 {
        return Err("standard input ended before the line that was expected".into());
    }
    if n as u64 == MAX {
        return Err("the line on standard input is too long".into());
    }
    Ok(Zeroizing::new(line.trim_end_matches(['\r', '\n']).to_owned()))
}
#[derive(Subcommand)]
enum Cmd {
    /// Prepare a new node: folder, keys, settings.
    Init {
        /// The network's genesis file.
        #[arg(long, value_name = "FILE")]
        genesis: Option<PathBuf>,
        /// Also make a voting key.
        #[arg(long)]
        validator: bool,
        /// A peer to start from; may be given several times.
        #[arg(long, value_name = "KEY@HOST:PORT")]
        seed: Vec<String>,
        #[command(flatten)]
        pass: Pass,
    },
    /// Run the node until it is stopped (Ctrl-C).
    Run {
        #[command(flatten)]
        only: Only,
        #[command(flatten)]
        pass: Pass,
    },
    /// Ask the running node how it is.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// This node's own keys.
    Keys {
        #[command(subcommand)]
        cmd: KeysCmd,
    },
    /// Bond coins to vote, or take them back.
    Validator {
        #[command(subcommand)]
        cmd: ValidatorCmd,
    },
    /// Write every block, with its proof, to one file. Works while the
    /// node runs. Contains no keys.
    Backup { file: PathBuf },
    /// Fill a new node from a backup. Every block is verified.
    Restore { file: PathBuf },
    /// Start a new network.
    Genesis {
        #[command(subcommand)]
        cmd: GenesisCmd,
    },
    /// Run a complete private network on this computer, for trying out.
    Devnet {
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u8).range(1..=20))]
        nodes: u8,
        /// Epoch length in seconds.
        #[arg(long, default_value_t = 300, value_parser = clap::value_parser!(u64).range(60..=86400))]
        epoch: u64,
        /// API port of the first node; the others follow.
        #[arg(long, default_value_t = 18_645)]
        port: u16,
        /// Make the folders and stop; start the nodes yourself.
        #[arg(long)]
        prepare: bool,
        /// Test a network of seven: pay, kill two, kill three, bring
        /// them back, let a new node join. Ends with PASSED or FAILED.
        #[arg(long, conflicts_with_all = ["prepare", "nodes"])]
        check: bool,
        /// Stop the whole network cleanly when standard input is closed.
        #[arg(long)]
        stop_with_stdin: bool,
    },
    /// Print a service file that starts the node with the computer.
    Service { kind: ServiceKind },
}
#[derive(Clone, Copy, ValueEnum)]
enum ServiceKind {
    Systemd,
    Launchd,
    Windows,
}
#[derive(Subcommand)]
enum KeysCmd {
    /// Public names only; secrets are never shown.
    Show {
        #[command(flatten)]
        pass: Pass,
    },
    /// Take the voting key from your wallet, so that this node votes
    /// with the key you bonded. Use one key on one computer only: a key
    /// that votes twice loses its bond.
    Import {
        /// Read the seed (64 hex characters) from standard input, after
        /// the passphrase if that comes from there too.
        #[arg(long, required = true)]
        stdin: bool,
        /// Give up the voting key this node has now.
        #[arg(long)]
        replace: bool,
        #[command(flatten)]
        pass: Pass,
    },
    /// Write the public card a genesis is made from.
    Card {
        /// Address that owns the bond and receives the earnings.
        #[arg(long)]
        owner: String,
        /// When the network starts, in minutes since 1970. All cards of one
        /// network need the same. Without it: now, for a network of one.
        #[arg(long, value_name = "MINUTES")]
        start: Option<u32>,
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        #[command(flatten)]
        pass: Pass,
    },
}
#[derive(Args)]
struct Owner {
    /// File with the owner's 24 words. Without it you are asked.
    #[arg(long, value_name = "FILE")]
    words_file: Option<PathBuf>,
}
#[derive(Subcommand)]
enum ValidatorCmd {
    /// Lock coins behind this node's voting key.
    Bond {
        /// In BHRAM, for example 1000 or 12.5.
        amount: String,
        #[command(flatten)]
        owner: Owner,
        #[command(flatten)]
        pass: Pass,
    },
    /// Ask for locked coins back. They are free a few epochs later.
    Unbond {
        amount: String,
        #[command(flatten)]
        owner: Owner,
        #[command(flatten)]
        pass: Pass,
    },
    /// Vote for the network's emergency lock: for the case that somebody
    /// can forge signatures. From the lock on nobody can pay as before.
    LockVote {
        /// Hours until the lock, 25 to 719. Without this the vote joins
        /// the time most others voted for, or names one two days ahead.
        #[arg(long, value_parser = clap::value_parser!(u64).range(25..=719))]
        hours: Option<u64>,
        /// Do not ask; the word that you would have to type.
        #[arg(long, value_name = "WORD")]
        confirm: Option<String>,
        #[command(flatten)]
        pass: Pass,
    },
    /// Vote for new rules that somebody published, by their hash. They come
    /// only if more than two thirds of all bonds want them for long enough
    /// and are ready on the day. This program never says yes by itself.
    RulesVote {
        /// 64 hex digits; 64 zeros take every vote on rules back.
        rules: String,
        /// This program has the new rules, or they only change settings.
        #[arg(long)]
        ready: bool,
        /// Do not ask; the word that you would have to type.
        #[arg(long, value_name = "WORD")]
        confirm: Option<String>,
        #[command(flatten)]
        pass: Pass,
    },
    /// Take this validator's vote for the emergency lock back. Possible
    /// once an epoch, while the lock is not decided.
    LockWithdraw {
        #[command(flatten)]
        pass: Pass,
    },
    /// Take out everything whose waiting time is over.
    Withdraw {
        #[command(flatten)]
        owner: Owner,
    },
}
#[derive(Subcommand)]
enum GenesisCmd {
    /// Make a genesis file from validators' cards.
    New {
        /// A card made by `bhram keys card`; one for each validator.
        #[arg(long = "card", required = true, value_name = "FILE")]
        cards: Vec<PathBuf>,
        #[arg(long, default_value_t = 24 * 3600, value_parser = clap::value_parser!(u64).range(60..=86400))]
        epoch_seconds: u64,
        #[arg(long, default_value = "genesis.bhram", value_name = "FILE")]
        out: PathBuf,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Card {
    network: String,
    /// Both public keys, hex.
    keys: String,
    /// Its first leader chain, for the daily draw, hex.
    chain: String,
    owner: String,
}

/// The node's keys are in this memory: no copy of it on the disk after a crash, and
/// on Linux none that another program of the same person asks for.
#[cfg(unix)]
fn keep_memory_here() {
    use rustix::process::{setrlimit, Resource, Rlimit};
    let _ = setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) });
    #[cfg(target_os = "linux")]
    let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable);
}

fn main() -> ExitCode {
    #[cfg(unix)]
    keep_memory_here();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bhram: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The name of the node's own folder. Windows and macOS do not tell BHRAM
/// from Bhram, so a short name could be another program's.
const FOLDER: &str = "org.bhram.node";

/// Where each system keeps a program's data.
fn default_dir() -> Res<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || var("HOME");
    let base = if cfg!(windows) {
        var("LOCALAPPDATA").map(|d| d.join(FOLDER))
    } else if cfg!(target_os = "macos") {
        home().map(|d| d.join("Library/Application Support").join(FOLDER))
    } else {
        var("XDG_DATA_HOME")
            .or_else(|| home().map(|d| d.join(".local/share")))
            .map(|d| d.join(FOLDER))
    };
    base.ok_or_else(|| "cannot find your data folder; give one with --dir".into())
}

fn run(cli: Cli) -> Res {
    let dir = match cli.dir {
        Some(d) => d,
        None => default_dir()?,
    };
    let api = cli.api;
    match cli.cmd {
        Cmd::Init {
            genesis,
            validator,
            seed,
            pass,
        } => init(&dir, genesis.as_deref(), validator, seed, api, &pass),
        Cmd::Run { only, pass } => run_node(&dir, api, &only, &pass),
        Cmd::Status { json } => status(&dir, &client(&dir, api)?, json),
        Cmd::Keys { cmd } => match cmd {
            KeysCmd::Show { pass } => {
                let s = keys::load(&dir, &pass.source()?).map_err(text)?;
                let id = bhram_net::peer_id(&s.node);
                println!("node       {id}");
                match s.voting_key().map_err(text)? {
                    Some(k) => println!("validator  {}", k.commit()),
                    None => println!("validator  none (this node only follows)"),
                }
                Ok(())
            }
            KeysCmd::Import {
                stdin: _,
                replace,
                pass,
            } => {
                let from = pass.source()?;
                let seed = stdin_line()?;
                keys::private_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                // A running node keeps its old key until it starts again.
                keys::import(&dir, &seed, replace, &from).map_err(text)?;
                let k = keys::load(&dir, &from).map_err(text)?.voting_key().map_err(text)?;
                println!("validator  {}", k.ok_or("the key was not saved")?.commit());
                Ok(())
            }
            KeysCmd::Card { owner, start, out, pass } => {
                let start = start.unwrap_or_else(|| chain_number(api::now_ms()));
                let owner = Address::from_str(&owner).map_err(text)?;
                let k = voting_key(&dir, &pass)?;
                let card = Card {
                    network: NETWORK_ID.into(),
                    keys: hex::encode(k.public().to_bytes()),
                    chain: hex::encode(k.leader_chain(start, 1).public().to_bytes()),
                    owner: owner.to_string(),
                };
                let json = serde_json::to_vec_pretty(&card).map_err(text)?;
                std::fs::write(&out, json).map_err(|e| format!("{}: {e}", out.display()))?;
                println!("wrote {} (public, safe to share), for a start at minute {start}", out.display());
                Ok(())
            }
        },
        Cmd::Validator { cmd } => validator(&dir, &client(&dir, api)?, cmd),
        Cmd::Backup { file } => backup(&dir, api, &file),
        Cmd::Restore { file } => restore(&dir, &file),
        Cmd::Genesis {
            cmd:
                GenesisCmd::New {
                    cards,
                    epoch_seconds,
                    out,
                },
        } => new_genesis(&cards, epoch_seconds, &out),
        Cmd::Devnet {
            epoch,
            port,
            check: true,
            ..
        } => check::run(&dir.join(format!("check-{}", api::now_ms())), epoch, port),
        Cmd::Devnet {
            nodes,
            epoch,
            port,
            prepare,
            check: false,
            stop_with_stdin,
        } => devnet::run(&dir, nodes, epoch, port, prepare, stop_with_stdin),
        Cmd::Service { kind } => service(&dir, kind),
    }
}

/// One peer may have several places: KEY@HOST:PORT,HOST:PORT. The commas
/// between peers were cut the same way, so a piece without a key belongs
/// to the peer before it.
fn whole_peers(pieces: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in pieces {
        match out.last_mut().filter(|_| !p.contains('@') && p.contains(':')) {
            Some(last) => {
                last.push(',');
                last.push_str(p);
            }
            None => out.push(p.clone()),
        }
    }
    out
}

fn voting_key(dir: &Path, pass: &Pass) -> Res<bhram_core::KeyPair> {
    keys::load(dir, &pass.source()?)
        .map_err(text)?
        .voting_key()
        .map_err(text)?
        .ok_or_else(|| "this node has no voting key; make one with `bhram init --validator`".into())
}

fn init(
    dir: &Path,
    genesis: Option<&Path>,
    validator: bool,
    seeds: Vec<String>,
    api: Option<SocketAddr>,
    pass: &Pass,
) -> Res {
    let g = genesis
        .map(|p| {
            let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let g = Genesis::from_bytes(&b).map_err(|e| format!("{}: {e}", p.display()))?;
            g.validate().map_err(text)?;
            Ok::<_, String>(g)
        })
        .transpose()?;
    let mut cfg = Config::load(dir)?;
    if !seeds.is_empty() {
        cfg.network.seeds = seeds;
    }
    cfg.api.listen = api.unwrap_or(cfg.api.listen);
    cfg.check()?;
    keys::private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let unlock = keys::create(dir, &Secrets::new(validator).map_err(text)?, &pass.source()?)
        .map_err(text)?;
    let conf = dir.join(config::FILE);
    std::fs::write(&conf, cfg.to_text()?).map_err(|e| format!("{}: {e}", conf.display()))?;
    if let Some(g) = &g {
        node::write_genesis(&dir.join(node::GENESIS), g)?;
        println!("network    {NETWORK_ID}, genesis {}", g.hash());
    }
    println!("folder     {}", dir.display());
    println!(
        "keys       encrypted, unlocked by {}",
        match unlock {
            Unlock::OsKeyStore => "this computer's key store",
            Unlock::Passphrase => "your passphrase",
        }
    );
    if g.is_none() {
        println!("next       put the network's genesis file at {}", dir.join(node::GENESIS).display());
    } else {
        println!("next       bhram run");
    }
    Ok(())
}

fn start_log(cfg: &Config) -> Res {
    use tracing_subscriber::EnvFilter;
    let filter = std::env::var("BHRAM_LOG").unwrap_or_else(|_| {
        format!(
            "{},arc_malachitebft_core_consensus=warn,arc_malachitebft_core_driver=warn,\
             arc_malachitebft_core_votekeeper=warn,iroh=warn,iroh_relay=warn,noq=warn,noq_proto=warn,noq_udp=error,netwatch=warn,\
             portmapper=warn,swarm_discovery=error,hickory=error,zbus=warn",
            cfg.log.level
        )
    });
    let filter = EnvFilter::try_new(filter).map_err(|e| format!("log level: {e}"))?;
    let b = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    let r = if cfg.log.json {
        b.json().flatten_event(true).try_init()
    } else {
        b.try_init()
    };
    r.map_err(text)
}

async fn asked_to_stop() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
            return;
        }
        ctrl_c.await;
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_close, ctrl_shutdown};
        if let (Ok(mut a), Ok(mut b)) = (ctrl_close(), ctrl_shutdown()) {
            tokio::select! { _ = ctrl_c => {}, _ = a.recv() => {}, _ = b.recv() => {} }
            return;
        }
        ctrl_c.await;
    }
    #[cfg(not(any(unix, windows)))]
    ctrl_c.await;
}

/// Asked by the system or the keyboard or, if wanted, by the end of its
/// input.
async fn told_to_stop(with_stdin: bool) {
    if with_stdin {
        tokio::select! { _ = asked_to_stop() => {}, _ = stdin_closed() => {} }
    } else {
        asked_to_stop().await;
    }
}

/// Resolves when standard input is closed. Anything still in it is
/// dropped.
async fn stdin_closed() {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // Its own thread: a blocked read must not hold up the shutdown.
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = tx.send(());
    });
    if rx.await.is_err() {
        std::future::pending::<()>().await;
    }
}

fn run_node(dir: &Path, api: Option<SocketAddr>, only: &Only, pass: &Pass) -> Res {
    let mut cfg = Config::load(dir)?;
    cfg.api.listen = api.unwrap_or(cfg.api.listen);
    only.apply(&mut cfg);
    cfg.check()?;
    start_log(&cfg)?;
    let secrets = keys::load(dir, &pass.source()?).map_err(text)?;
    let key = if only.key_stdin {
        Some(bhram_rpc::door::Key::from_line(&stdin_line()?).ok_or("the key on standard input is not 64 hexadecimal digits")?)
    } else {
        None
    };
    // For tests that check what a wrong clock does.
    let clock_offset_ms = std::env::var("BHRAM_TEST_CLOCK_OFFSET_MS")
        .ok()
        .map(|v| v.parse().map_err(|_| "BHRAM_TEST_CLOCK_OFFSET_MS is not a number"))
        .transpose()?
        .unwrap_or(0);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(text)?;
    rt.block_on(async {
        let stop = told_to_stop(only.stop_with_stdin);
        tokio::pin!(stop);
        loop {
            let node = node::start(node::Start {
                dir: dir.to_path_buf(),
                config: cfg.clone(),
                secrets: secrets.copy(),
                clock_offset_ms,
                key: key.clone(),
            })
            .await?;
            if key.is_some() {
                use std::io::Write;
                let mut out = std::io::stdout().lock();
                writeln!(out, "{}", serde_json::json!({ "api": node.api })).and_then(|()| out.flush()).map_err(text)?;
            }
            let again = loop {
                tokio::select! {
                    _ = &mut stop => break false,
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                }
                if node.broken() {
                    node.shutdown().await;
                    return Err("the voting thread stopped unexpectedly; see the log".into());
                }
                // A write failed for lack of space: the database has to
                // be opened again, once there is some.
                if node.wants_restart() {
                    break true;
                }
            };
            node.shutdown().await;
            if !again {
                return Ok(());
            }
            tracing::info!("opening the data again");
        }
    })
}

fn client(dir: &Path, api: Option<SocketAddr>) -> Res<Client> {
    Ok(Client::new(match api {
        Some(a) => a,
        None => Config::load(dir)?.api.listen,
    }))
}

fn status(dir: &Path, c: &Client, json: bool) -> Res {
    let s: bhram_rpc::Status = c.get("/v1/status").map_err(text)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&s).map_err(text)?);
        return Ok(());
    }
    println!("{:?}: {}", s.health, s.message);
    println!("network    {} (genesis {})", s.network, s.genesis);
    println!("block      {} {}", s.height, s.block);
    println!("epoch      {}", s.epoch);
    println!("peers      {}", s.peers);
    println!("waiting    {} payments", s.pending_txs);
    for way in ["tor", "nym"] {
        if let Ok(at) = std::fs::read_to_string(dir.join(route::FOLDER).join(format!("{way}-address"))) {
            println!("{way:<10} {at}");
        }
    }
    if let Some(p) = s.private_pool_stopped {
        println!("private    stopped in block {}: its two checkers disagree ({})", p.height, p.dispute);
    }
    if let Some(p) = s.self_names_stopped {
        println!("notes      no self-naming note is armed since block {}: its two checkers disagree ({})", p.height, p.dispute);
    }
    if let Some(n) = &s.lock_notice {
        println!("lock       {}", warnings::lock_text(n));
    }
    if let Some(v) = s.validator {
        println!("validator  {}", v.key);
        println!("voting     {}", v.silent_because.unwrap_or_else(|| "yes".into()));
        match v.lock_vote {
            Some(0) => println!("lock vote  taken back"),
            Some(t) => println!("lock vote  for {}", warnings::day(t)),
            None => {}
        }
        if let Some(t) = v.need.as_ref().and_then(warnings::bond_text) {
            println!("bond       {t}");
        }
    }
    Ok(())
}

const LOCK_WORD: &str = "LOCK";
const RULES_WORD: &str = "RULES";
const LOCK_WARNING: &str = "\
THE EMERGENCY LOCK STOPS ORDINARY PAYMENTS FOR EVERYBODY.
Vote for it only if signatures can be forged or soon will be.
 - From its time on only backup keys (the 24 words) move money. Ordinary
   payments, stakes, bonds and contracts stand still.
 - Offline and island payments that were received and not claimed before
   are LOST to those who received them.
 - No transaction ends it; only a new release of the program does.
More than two thirds of the validators' weight have to vote for the same
time within one epoch, at least 24 hours before it.";

fn show_votes(c: &Client) -> Res {
    let s: bhram_rpc::Status = c.get("/v1/status").map_err(text)?;
    println!("lock       {}", s.lock_notice.as_ref().map_or("no votes".into(), warnings::lock_text));
    Ok(())
}

fn validator(dir: &Path, c: &Client, cmd: ValidatorCmd) -> Res {
    use bhram_core::Payload;
    let report = |s: bhram_rpc::Submitted| -> Res {
        match s.state {
            bhram_rpc::TxState::Final => {
                println!("final in block {}: {}", s.height.unwrap_or(0), s.hash);
                Ok(())
            }
            bhram_rpc::TxState::Refused => Err(format!("refused: {}", s.reason.unwrap_or_default())),
            _ => {
                println!("still pending: {}. It becomes final or is refused later; see", s.hash);
                println!("/v1/tx/{}", s.hash);
                Ok(())
            }
        }
    };
    match cmd {
        ValidatorCmd::Bond { amount, owner, pass } => {
            let amount = bonding::parse_amount(&amount)?;
            let key = voting_key(dir, &pass)?;
            let owner = bonding::owner_key(owner.words_file.as_deref())?;
            let w = bonding::Wallet {
                client: c,
                owner: &owner,
            };
            // More for the same validator repeats its chain, also for one
            // from the genesis file that has no bond yet; a new one
            // starts a little ahead, so that the block it lands in is
            // early enough.
            let all: bhram_rpc::Validators = c.get("/v1/validators").map_err(text)?;
            let me = key.commit().to_string();
            let known = all.validators.into_iter().find(|v| v.key == me).and_then(|v| v.chain);
            let (number, first) = match known {
                Some(c) => (c.number, c.first_height),
                None => {
                    let s: bhram_rpc::Status = c.get("/v1/status").map_err(text)?;
                    let ahead = bhram_ledger::params::CHAIN_LEAD_HEIGHTS.saturating_add(120);
                    (chain_number(api::now_ms()), s.height.saturating_add(ahead))
                }
            };
            report(w.send(
                Payload::Bond {
                    validator: key.commit(),
                    owner: owner.commit(),
                    amount,
                    chain: *key.leader_chain(number, first).public(),
                },
                0,
                Some(&key),
            )?)
        }
        ValidatorCmd::Unbond { amount, owner, pass } => {
            let amount = bonding::parse_amount(&amount)?;
            let key = voting_key(dir, &pass)?;
            let owner = bonding::owner_key(owner.words_file.as_deref())?;
            let w = bonding::Wallet {
                client: c,
                owner: &owner,
            };
            report(w.send(
                Payload::Unbond {
                    validator: key.commit(),
                    amount,
                },
                0,
                None,
            )?)
        }
        ValidatorCmd::LockVote { hours, confirm, pass } => {
            let s: bhram_rpc::Status = c.get("/v1/status").map_err(text)?;
            let asks = s.lock_notice.as_ref().map(|n| n.asks.as_slice()).unwrap_or_default();
            let at_ms = bhram_rpc::lock_time(asks, s.block_time_ms, hours);
            println!("{LOCK_WARNING}");
            for a in asks {
                println!("So far {}.", warnings::ask_text(a, s.lock_notice.as_ref().map_or(bhram_rpc::Micro(0), |n| n.total)));
            }
            println!("Your vote: the lock from {}. It counts until this epoch ends.", warnings::day(at_ms));
            let typed = match confirm {
                Some(w) => w,
                None => {
                    println!("Type {LOCK_WORD} to vote.");
                    stdin_line()?.to_string()
                }
            };
            if typed.trim() != LOCK_WORD {
                return Err("nothing was sent".into());
            }
            report(bonding::lock_vote(c, &voting_key(dir, &pass)?, at_ms)?)?;
            show_votes(c)
        }
        ValidatorCmd::RulesVote { rules, ready, confirm, pass } => {
            let rules = bhram_core::Hash32::from_str(&rules).map_err(text)?;
            println!("Your vote is for the rules {rules}. Read what they change before you say yes.");
            let typed = match confirm {
                Some(w) => w,
                None => {
                    println!("Type {RULES_WORD} to vote.");
                    stdin_line()?.to_string()
                }
            };
            if typed.trim() != RULES_WORD {
                return Err("nothing was sent".into());
            }
            report(bonding::rules_vote(c, &voting_key(dir, &pass)?, rules, ready)?)
        }
        ValidatorCmd::LockWithdraw { pass } => {
            report(bonding::lock_vote(c, &voting_key(dir, &pass)?, bhram_ledger::emergency::LOCK_WITHDRAWN)?)?;
            show_votes(c)
        }
        ValidatorCmd::Withdraw { owner } => {
            let owner = bonding::owner_key(owner.words_file.as_deref())?;
            let w = bonding::Wallet {
                client: c,
                owner: &owner,
            };
            let s: bhram_rpc::Status = c.get("/v1/status").map_err(text)?;
            let mut any = false;
            for p in w.positions()?.positions {
                let due = p.ready_ms.is_some_and(|t| t <= s.block_time_ms);
                if due && p.ready_epoch.is_some_and(|e| e <= s.epoch) {
                    any = true;
                    let id = bhram_core::Hash32::from_str(&p.id).map_err(text)?;
                    report(w.send(Payload::Withdraw { id }, p.amount.0, None)?)?;
                }
            }
            if !any {
                println!("nothing is ready to be taken out");
            }
            Ok(())
        }
    }
}

fn backup(dir: &Path, api: Option<SocketAddr>, file: &Path) -> Res {
    if file.exists() {
        return Err(format!("{} exists already; it was not touched", file.display()));
    }
    let g = node::read_genesis(dir)?;
    let sum = match node::open_store(dir, &g, &Config::load(dir)?) {
        Ok(store) => store.export(file).map_err(text)?,
        // The node is running: ask it for the blocks.
        Err(StoreError::InUse) => {
            let c = client(dir, api)?;
            let s: bhram_rpc::Status = c.get("/v1/status").map_err(text)?;
            if s.genesis != g.hash().to_string() {
                return Err("another node is answering on the API port".into());
            }
            if s.first_block != 1 {
                return Err("this node dropped old blocks; back up one that kept them".into());
            }
            let mut w = ArchiveWriter::create(file, NETWORK_ID, &g.hash().0, s.height).map_err(text)?;
            for height in 1..=s.height {
                let b: bhram_rpc::Block = c.get(&format!("/v1/block/{height}")).map_err(text)?;
                let bytes = |h: &str| hex::decode(h).map_err(text);
                w.push(&StoredBlock {
                    height,
                    hash: bytes(&b.hash)?.try_into().map_err(|_| "bad block hash")?,
                    block: bytes(&b.raw)?,
                    commit: b.commit.as_deref().map(bytes).transpose()?,
                })
                .map_err(text)?;
            }
            w.finish().map_err(text)?
        }
        Err(e) => return Err(e.to_string()),
    };
    println!("{} blocks saved to {}", sum.blocks, file.display());
    println!("Keys are not in it. A validator keeps its key file and passphrase apart.");
    Ok(())
}

fn restore(dir: &Path, file: &Path) -> Res {
    let g = node::read_genesis(dir)?;
    let store = node::open_store(dir, &g, &Config::load(dir)?).map_err(text)?;
    if store.tip().map_err(text)?.is_some() {
        return Err("this node already has blocks; restore into a new folder".into());
    }
    let mut import = shared::Import::new(modules::new_ledger(&g).map_err(text)?, &store);
    let sum = bhram_store::read_archive(file, NETWORK_ID, g.hash().0, |b| {
        import.push(&b.block, b.commit.as_deref()).map_err(|why| {
            StoreError::Refused {
                height: b.height,
                why,
            }
        })
    })
    .map_err(text)?;
    let ledger = import.finish()?;
    if ledger.height() > 0 {
        store
            .save_checkpoint(ledger.height(), &ledger.snapshot())
            .map_err(text)?;
    }
    println!("{} blocks verified and restored", sum.blocks);
    println!("state root {}", ledger.state_root());
    Ok(())
}

fn new_genesis(cards: &[PathBuf], epoch_seconds: u64, out: &Path) -> Res {
    if out.exists() {
        return Err(format!("{} exists already; it was not touched", out.display()));
    }
    let mut validators = Vec::new();
    for p in cards {
        let at = |e: String| format!("{}: {e}", p.display());
        let c: Card = serde_json::from_slice(&std::fs::read(p).map_err(|e| at(text(e)))?)
            .map_err(|e| at(text(e)))?;
        if c.network != NETWORK_ID {
            return Err(at(format!("is for {}", c.network)));
        }
        let raw = hex::decode(&c.keys).map_err(|e| at(text(e)))?;
        validators.push(GenesisValidator {
            keys: bhram_core::PublicKeys::from_bytes(&raw).map_err(|e| at(text(e)))?,
            chain: hex::decode(&c.chain)
                .map_err(|e| at(text(e)))
                .and_then(|b| bhram_core::LeaderChain::from_bytes(&b).map_err(|e| at(text(e))))?,
            owner: Address::from_str(&c.owner).map_err(|e| at(text(e)))?.commit(),
        });
    }
    // The start is in the cards: with old ones a network started again
    // would show the same leaders' values as before.
    let start = validators.first().map_or(0, |v: &GenesisValidator| v.chain.number);
    if start.saturating_add(24 * 60) < chain_number(api::now_ms()) {
        return Err("these cards are more than a day old: make them again".into());
    }
    let g = Genesis {
        time_ms: u64::from(start).saturating_mul(60_000),
        epoch_ms: epoch_seconds.saturating_mul(1000),
        validators,
        modules: modules::versions(),
        zone: None,
        outside: 0,
    };
    g.validate().map_err(text)?;
    node::write_genesis(out, &g)?;
    println!("wrote {}", out.display());
    println!("genesis {}", g.hash());
    println!("{} validators. Every node needs exactly this file.", g.validators.len());
    Ok(())
}

fn service(dir: &Path, kind: ServiceKind) -> Res {
    let exe = std::env::current_exe().map_err(text)?;
    let dir = std::path::absolute(dir).map_err(text)?;
    let xml = |p: &Path| {
        p.to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let (file, exe, dir) = match kind {
        ServiceKind::Systemd => (
            include_str!("../service/bhram.service"),
            exe.to_string_lossy().into_owned(),
            dir.to_string_lossy().into_owned(),
        ),
        ServiceKind::Launchd => (
            include_str!("../service/org.bhram.node.plist"),
            xml(&exe),
            xml(&dir),
        ),
        ServiceKind::Windows => (
            include_str!("../service/bhram-node.xml"),
            xml(&exe),
            xml(&dir),
        ),
    };
    print!("{}", file.replace("@BHRAM@", &exe).replace("@DIR@", &dir));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_default_folder_is_nobody_elses() {
        assert!(super::default_dir().unwrap().ends_with("org.bhram.node"));
    }
    #[test]
    fn a_peer_with_several_places_stays_one_peer() {
        let cut = |t: &str| super::whole_peers(&t.split(',').map(String::from).collect::<Vec<_>>());
        assert_eq!(cut("k@10.0.0.1:1,192.168.1.70:1,[::1]:1,m@h:2"), ["k@10.0.0.1:1,192.168.1.70:1,[::1]:1", "m@h:2"]);
        assert_eq!(cut("k@h:1"), ["k@h:1"]);
        assert_eq!(cut("h:1"), ["h:1"], "refused later, by its own text");
    }
}
