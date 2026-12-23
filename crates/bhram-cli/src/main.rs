//! BHRAM wallet for the command line. All rules are in `bhram-wallet`.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod http;

use bhram_core::hash::from_hex;
use bhram_core::GenesisHash;
use bhram_wallet::policy::{Level, Values};
use bhram_wallet::bhram::{secret_hash, Bhram, FAUCET_MICRO};
use bhram_wallet::host::files::{Files, MarkFile, SystemClock};
use bhram_wallet::host::Node;
use bhram_wallet::model::{PositionKind, Protocol, TxFact};
use bhram_wallet::node::HttpChain;
use bhram_wallet::island::{Sale, SaleState, Step as IslandStep};
use bhram_wallet::offline::Step;
use bhram_wallet::programs::{format_units, parse_units, ActionView, CallPreview, CodeChange};
use bhram_wallet::savings::{Act, VaultView};
use bhram_wallet::request::{qr, PaymentRequest};
use bhram_wallet::{amount, Action, Id, JointView, Payment, Presence, Preview, RecoveryState, RecoveryView, Secret, Status, Template, Unlock, Wallet, WalletError};
use clap::{Parser, Subcommand};
use http::Http;
use pollster::block_on;
use serde::Serialize;
use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

#[derive(Parser)]
#[command(name = "bhram-wallet", version, about = "BHRAM wallet. A test network: the coins have no value.")]
struct Args {
    /// Folder with the wallet file.
    #[arg(long, global = true, env = "BHRAM_WALLET_DIR", default_value = "bhram-wallet-data")]
    dir: PathBuf,
    /// Address of a node.
    #[arg(long, global = true, env = "BHRAM_NODE", default_value = "http://127.0.0.1:8645")]
    node: String,
    /// Reach the node only through this SOCKS5 proxy, such as Tor: 127.0.0.1:9050.
    #[arg(long, global = true, env = "BHRAM_SOCKS")]
    socks: Option<String>,
    /// Genesis hash of the network. Remembered after the first time.
    #[arg(long, global = true, env = "BHRAM_GENESIS")]
    genesis: Option<String>,
    /// Read passwords from this file, one per line in the order asked.
    #[arg(long, global = true)]
    password_file: Option<PathBuf>,
    /// Island keepers only: count what the keeper has signed in this file and
    /// not in the computer's security chip (TPM). It must be in a place that
    /// no backup, sync or system restore touches, or this keeper can be made
    /// to sign twice and lose its bond.
    #[arg(long, global = true, env = "BHRAM_COUNTER_FILE")]
    counter_file: Option<PathBuf>,
    /// Answer in JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Make a new wallet and show its 24 words.
    Create,
    /// Restore from 24 words, read from the keyboard or standard input.
    Restore { /** Shares instead of words, one per line. */ #[arg(long)] shares: bool },
    /// Address, network and backup state.
    Info,
    /// Show the 24 words again.
    Words { /** Split them: this many shares are needed. */ #[arg(long, requires = "total")] needed: Option<u8>,
        #[arg(long, requires = "needed")] total: Option<u8> },
    /// Prove that the words are written down: `confirm-words 3=word 11=word 20=word`.
    ConfirmWords { answers: Vec<String> },
    /// Print the seed of this wallet's voting key, to be piped into
    /// `bhram keys import --stdin`. Give it to one node only.
    ValidatorSeed,
    /// Change the password.
    Password,
    /// Ask the node for news and send unfinished payments again.
    Sync { /** Read everything from the start. */ #[arg(long)] all: bool },
    /// Money by kind.
    Balance,
    /// Transactions in blocks, newest first.
    History { #[arg(long, default_value_t = 20)] limit: usize, #[arg(long, default_value_t = 0)] skip: usize },
    /// Payments made here and what became of them.
    Payments,
    /// Stakes, bond and money on its way back.
    Positions,
    /// Notes in a lock.
    Locks,
    /// Pay an address or a payment request.
    Send { to: String, /** Not needed if the request names it. */ amount: Option<String>,
        /** Kept on this device only. */ #[arg(long)] note: Option<String>, #[command(flatten)] go: Go },
    /// Free test coins.
    Faucet { #[arg(default_value = "100")] amount: String, #[command(flatten)] go: Go },
    Stake { amount: String, #[command(flatten)] go: Go },
    Unstake { position: Id2, #[command(flatten)] go: Go },
    /// Put money behind the validator of these words.
    Bond { amount: String, #[command(flatten)] go: Go },
    Unbond { amount: String, /** A bond of a recovered wallet. */ #[arg(long)] position: Option<Id2>, #[command(flatten)] go: Go },
    /// Take over another wallet with its 24 words (read from the keyboard
    /// or standard input). It passes to this wallet after seven days,
    /// unless that wallet stops it.
    Recover { #[command(flatten)] go: Go },
    /// Wallets this one takes over, and whether somebody takes over this one.
    Recoveries,
    /// Stop somebody from taking this wallet over.
    CancelRecovery { #[command(flatten)] go: Go },
    /// Bring the money of a recovered wallet here.
    Collect { from: String, #[command(flatten)] go: Go },
    /// Look for rights that this wallet passed to us earlier.
    Adopt { address: String },
    /// The pocket: what can leave in 24 hours without a wait. A stricter
    /// setting counts at once, a looser one after 24 hours; before the
    /// wallet ever had coins, any counts at once.
    Pocket { #[arg(long)] limit: Option<String>, /** More than this to somebody never paid before waits. */ #[arg(long)] large: Option<String>,
        /** Minutes such a payment waits. */ #[arg(long)] minutes: Option<u64> },
    /// What the wallet does by itself: put coins into its safe, pay out what
    /// was asked for, a sign of life. Run it now and then.
    Chores,
    /// Payments that wait. Nothing of them is signed.
    Waits,
    /// Stop a waiting payment. This never waits.
    WaitStop { id: Id2 },
    /// Make a waiting payment whose time is over.
    WaitSend { id: Id2, #[command(flatten)] go: Go },
    /// Take out a stake or bond whose waiting time is over.
    Withdraw { position: Id2, #[command(flatten)] go: Go },
    /// Join small notes.
    Combine { #[command(flatten)] go: Go },
    /// Take back an unfinished payment by spending the same money first.
    Cancel { payment: Id2, #[command(flatten)] go: Go },
    /// Pay into a lock.
    Lock { #[command(subcommand)] how: LockCmd },
    /// Take money out of a lock.
    Release { note: Id2, #[command(subcommand)] how: ReleaseCmd },
    /// Payments out of a group's money.
    Shared { #[command(subcommand)] what: SharedCmd },
    /// Contract calls that another wallet has to sign too. Make one with
    /// `contract call --with <address>`.
    Joint { #[command(subcommand)] what: JointCmd },
    /// Savings with two keys: an owner's and a recovery wallet's.
    Vault { #[command(subcommand)] what: VaultCmd },
    /// Contracts: `publish`, `code`, `start`, `call`, `show`, `list`.
    Contract { #[command(subcommand)] what: ContractCmd },
    /// Assets made by contracts. Names can be copied: compare the ids.
    Assets,
    /// Pay an asset; `asset` is its id.
    AssetSend { asset: Id2, amount: String, to: String, #[command(flatten)] go: Go },
    /// Private money: `in`, `send`, `out`, `combine`, `address`.
    Private { #[command(subcommand)] what: PrivateCmd },
    /// Cash without internet, from device to device.
    Offline { #[command(subcommand)] what: OfflineCmd },
    /// Payments without internet that seven neighbours (keepers) witness.
    Island { #[command(subcommand)] what: IslandCmd },
    /// Also look at the locked notes of this address.
    Watch { address: String },
    /// Make a payment request, as text and QR code.
    Request { amount: Option<String>, #[arg(long)] note: Option<String> },
    /// Write an encrypted backup file.
    Export { file: PathBuf },
    /// Read a backup file.
    Import { file: PathBuf },
    /// Hash for a hashlock, from its secret: 32 random bytes in hex.
    SecretHash { preimage: String },
    /// Compute known answers on this machine.
    SelfTest,
}

#[derive(clap::Args, Clone, Copy)]
struct Go {
    /// Do not ask before paying.
    #[arg(long)]
    yes: bool,
    /// Wait until the payment is decided, at most this many seconds.
    #[arg(long, value_name = "SECONDS", num_args = 0..=1, default_missing_value = "120")]
    wait: Option<u64>,
}

#[derive(Subcommand)]
enum LockCmd {
    /// Usable by `to` after some seconds.
    Time { to: String, amount: String, #[arg(long)] seconds: u64, #[command(flatten)] go: Go },
    /// For whoever at `to` knows the secret; back to you afterwards.
    Hash { to: String, amount: String, hash: Id2, #[arg(long)] refund_seconds: u64, #[command(flatten)] go: Go },
    /// For a group, any `needed` of which can pay.
    Group { amount: String, needed: u8, members: Vec<String>, #[command(flatten)] go: Go },
    /// `to` may take up to `limit` per period.
    Allowance { to: String, amount: String, limit: String, #[arg(long)] period_seconds: u64,
        /** You cannot take it back before it ends. */ #[arg(long)] fixed: bool,
        /** The budget ends after this many seconds. */ #[arg(long)] expires_seconds: Option<u64>,
        /** It can only pay this address. May be given several times. */ #[arg(long)] payee: Vec<String>, #[command(flatten)] go: Go },
}
#[derive(Subcommand)]
enum ReleaseCmd {
    Key { #[command(flatten)] go: Go },
    Claim { preimage: String, #[command(flatten)] go: Go },
    Refund { #[command(flatten)] go: Go },
    Draw { amount: String, /** Pay this address instead of yourself. */ #[arg(long)] to: Option<String>, #[command(flatten)] go: Go },
}
#[derive(Subcommand)]
enum SharedCmd {
    Start { note: Id2, to: String },
    Show { text: String },
    /// Shows what it pays, then asks, then signs.
    Approve { text: String, /** Do not ask. */ #[arg(long)] yes: bool },
    Send { text: String },
}

#[derive(Subcommand)]
enum JointCmd {
    /// The text for the other wallet again.
    Text { payment: Id2 },
    /// What it does, before you sign it.
    Show { text: String },
    /// Shows what it does, asks, then adds this wallet's signature. It
    /// sends nothing.
    Sign { text: String, /** Do not ask. */ #[arg(long)] yes: bool },
    /// Send it once everybody has signed.
    Send { text: String },
}

#[derive(Subcommand)]
enum VaultCmd {
    /// Every vault this wallet has a key of, as owner or as recovery wallet.
    List,
    /// A new vault. RECOVERY is the address of another wallet, kept elsewhere.
    Start { amount: String, recovery: String, #[command(flatten)] go: Go },
    In { vault: Id2, amount: String, #[command(flatten)] go: Go },
    /// The safe of this wallet: LIMIT leaves in 24 hours at once, the rest
    /// waits a day. AMOUNT is everything but the fees if left out.
    Pocket { limit: String, recovery: String, #[arg(long)] amount: Option<String>, #[arg(long)] heir: Option<String>, #[command(flatten)] go: Go },
    /// A new recovery wallet as 24 words to write down; asks for three.
    SecondWords,
    /// Pay out of the pocket at once. `send` does it by itself.
    Spend { vault: Id2, amount: String, to: String, #[command(flatten)] go: Go },
    /// Lower counts at once, higher after 24 hours.
    Limit { vault: Id2, limit: String, #[command(flatten)] go: Go },
    /// Who gets it after a year of silence. Without an address: nobody.
    Heir { vault: Id2, heir: Option<String>, #[command(flatten)] go: Go },
    /// A sign of life; sends an heir away who came too early.
    Alive { vault: Id2, #[command(flatten)] go: Go },
    /// Heir: look at the safe with this bhrv1... address.
    Follow { address: String },
    /// Heir: ask for everything. It takes 30 days.
    Inherit { vault: Id2, #[command(flatten)] go: Go },
    FinishInherit { vault: Id2, #[command(flatten)] go: Go },
    /// Ask for some of it; it leaves after 24 hours.
    Ask { vault: Id2, amount: String, #[arg(long)] to: Option<String>, #[command(flatten)] go: Go },
    /// Owner: take the own request back.
    TakeBack { vault: Id2, #[command(flatten)] go: Go },
    /// Owner: everything to the recovery address at once. Only while nobody
    /// else can have that wallet.
    Rescue { vault: Id2, #[command(flatten)] go: Go },
    /// Owner: no to the recovery key.
    RefuseFetch { vault: Id2, #[command(flatten)] go: Go },
    /// Recovery wallet: no to the owner's key.
    Refuse { vault: Id2, #[command(flatten)] go: Go },
    /// Recovery wallet: everything, after 7 days, or 30 after a no.
    Fetch { vault: Id2, #[command(flatten)] go: Go },
    /// Everything to any address after 24 hours. Both wallets sign.
    Agree { vault: Id2, to: String, #[command(flatten)] go: Go },
    /// Pay out what was asked for once its wait is over.
    Finish { vault: Id2, #[command(flatten)] go: Go },
    /// Send the recovery wallet a few coins, so that it can pay its fees.
    Feed { vault: Id2, #[command(flatten)] go: Go },
}

#[derive(Subcommand)]
enum ContractCmd {
    /// Publish code for good: a package, or a `.bhs` source file.
    Publish { file: PathBuf, #[command(flatten)] go: Go },
    /// What published code promises, needs and costs.
    Code { package: Id2 },
    /// Start a contract. One value for each parameter, as in the language:
    /// `10.0 BHRAM`, `@bhr1...`, `5`.
    Start { package: Id2, values: Vec<String>, /** For each asset the code leaves open. */ #[arg(long)] asset: Vec<Id2>,
        /** BHRAM the call may touch; the rest comes back. */ #[arg(long)] budget: Option<String>,
        /** Another wallet that has to sign too, by its address in the contract. */ #[arg(long)] with: Vec<String>, #[command(flatten)] go: Go },
    Call { contract: Id2, action: String, values: Vec<String>, #[arg(long)] budget: Option<String>,
        /** Hundredths of a percent it may turn out worse than shown. */ #[arg(long, default_value_t = 0)] slip: u16,
        /** Another wallet that has to sign too, by its address in the contract. */ #[arg(long)] with: Vec<String>, #[command(flatten)] go: Go },
    Show { contract: Id2 },
    /// Contracts this wallet started or called.
    List,
    /// Announce new code for a contract that allows it.
    Announce { contract: Id2, package: Id2, #[command(flatten)] go: Go },
    /// Take the announcement back.
    Withdraw { contract: Id2, #[command(flatten)] go: Go },
    /// Switch to the announced code after its waiting time.
    Activate { contract: Id2, #[command(flatten)] go: Go },
}
#[derive(Subcommand)]
enum PrivateCmd {
    /// Your private address. Long: send it as a file or a link.
    Address,
    In { amount: String, #[command(flatten)] go: Go },
    /// `to` is a private address, or `@file` with one in it.
    Send { to: String, amount: String, #[arg(long)] note: Option<String>, #[command(flatten)] go: Go },
    Out { amount: String, #[arg(long)] to: Option<String>, #[command(flatten)] go: Go },
    /// Join the two smallest private notes.
    Combine { #[command(flatten)] go: Go },
}
#[derive(Subcommand)]
enum IslandCmd {
    /// An island as the chain has it.
    Show { island: Id2 },
    /// Islands you approved.
    List,
    /// Say that you know these seven people. Payments there count as final
    /// for you only after that.
    Approve { island: Id2, /** Take it back. */ #[arg(long)] no: bool },
    /// Open an island with seven named keeper keys.
    Open { keepers: Vec<String>, /** Each keeper puts this up. */ #[arg(long)] bond: String,
        /** All its notes together, at most three bonds. */ #[arg(long)] cap: String,
        /** For the keepers, millionths of each note. */ #[arg(long, default_value_t = 0)] fee_ppm: u32, #[command(flatten)] go: Go },
    /// This device's keeper key.
    KeeperKey { /** Replace a key that is done. */ #[arg(long)] new: bool },
    /// This device's keeper.
    Keeper,
    /// Take a seat with this device's keeper key.
    Join { island: Id2, seat: u8, /** Of a sitting keeper; five after the first seven. */ #[arg(long)] approval: Vec<String>, #[command(flatten)] go: Go },
    /// As a keeper, say yes to a newcomer for an empty seat.
    Admit { seat: u8, key: String, owner: String },
    /// Give the seat up. Default: this device's.
    Leave { keeper: Option<String>, #[command(flatten)] go: Go },
    /// Take out earnings, and the bond when it is free.
    Collect { keeper: Option<String>, #[command(flatten)] go: Go },
    /// Lock a note to an island, to be paid later with this device.
    Lock { island: Id2, amount: String, /** How long it can be paid. */ #[arg(long)] minutes: u32,
        /** Put up five times the value, so that fewer than five keepers can do for half an hour. */ #[arg(long)] fallback: bool, #[command(flatten)] go: Go },
    /// Notes this device can pay with.
    Notes,
    /// Sales on this device.
    Sales,
    /// Ask to be paid exactly this amount; the hex goes to the payer.
    Sell { amount: String },
    /// Pay a sale. SIGNING IS PAYING; the hex goes to the seller.
    Pay { /** Hex, or `-` for a line on standard input. */ sale: String, #[arg(long)] note: Option<Id2>, #[arg(long)] yes: bool },
    /// Hex for the keepers, so that a later payment with this note is short.
    Meet { note: Id2 },
    /// Whom to ask about a sale, and the hex to send them.
    Round { sale: Id2 },
    /// Take the payer's bond instead of five keepers.
    Accept { sale: Id2 },
    /// Read a message from another device; prints the reply, if any.
    Receive { /** Hex, or `-` for a line on standard input. */ message: String },
    /// Show a received payment to the chain.
    Claim { sale: Id2, #[command(flatten)] go: Go },
    /// Show the chain that a payer signed a note away twice.
    Report { sale: Id2, #[command(flatten)] go: Go },
}
#[derive(Subcommand)]
enum OfflineCmd {
    /// What this device holds.
    Notes,
    /// The deposit and whether this device may pay offline.
    Account,
    Deposit { amount: String, #[command(flatten)] go: Go },
    Withdraw { amount: String, #[command(flatten)] go: Go },
    /// Let this device pay offline.
    Register { #[command(flatten)] go: Go },
    /// Make a note while online, to be given later.
    Make { amount: String, #[command(flatten)] go: Go },
    /// Show a received note to the chain, or take back an own one.
    Claim { note: Id2, #[command(flatten)] go: Go },
    /// Hand over a note. Messages are lines of hex on standard input and
    /// output, to be piped or pasted between the two devices.
    Give { #[arg(long)] yes: bool },
    /// Take a note of exactly this amount, the same way.
    Take { amount: String, #[arg(long)] yes: bool },
}

#[derive(Clone, Copy)]
struct Id2(Id);
impl std::str::FromStr for Id2 {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> { s.parse().map(Self).map_err(|()| "64 hex characters expected") }
}

enum Fail { Wallet(WalletError), Other(String), /** The payment was made but is still undecided. */ Undecided }
impl From<WalletError> for Fail { fn from(e: WalletError) -> Self { Self::Wallet(e) } }
impl From<std::io::Error> for Fail { fn from(e: std::io::Error) -> Self { Self::Other(e.to_string()) } }
impl From<serde_json::Error> for Fail { fn from(e: serde_json::Error) -> Self { Self::Other(e.to_string()) } }
type Res<T> = Result<T, Fail>;
fn other<T>(s: impl Into<String>) -> Res<T> { Err(Fail::Other(s.into())) }

type W = Wallet<Files, HttpChain<Http>, Bhram, SystemClock>;

struct App { json: bool, passwords: Option<std::vec::IntoIter<Zeroizing<String>>>, w: W, network: String }

fn main() -> ExitCode {
    let a = Args::parse();
    let json = a.json;
    match run(a) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fail::Undecided) => ExitCode::from(3),
        Err(f) => {
            let (code, text) = match f {
                Fail::Wallet(e) => (e.code(), e.to_string()),
                Fail::Other(s) => ("FAILED", s),
                Fail::Undecided => ("UNDECIDED", String::new()),
            };
            if json { eprintln!("{}", serde_json::json!({ "error": { "code": code, "message": text } })); }
            else { eprintln!("{text}"); }
            ExitCode::from(1)
        }
    }
}

fn hash(text: &str) -> Option<GenesisHash> { from_hex(text.trim(), 32).ok()?.try_into().ok().map(GenesisHash) }

/// The network this folder belongs to. A node is asked only the first time,
/// and then a person has to agree.
fn genesis(a: &Args) -> Res<GenesisHash> {
    let file = a.dir.join("genesis");
    let saved = match std::fs::read_to_string(&file) {
        Ok(t) => Some(hash(&t).ok_or_else(|| Fail::Other(format!("{} is damaged", file.display())))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let given = a.genesis.as_deref().map(|g| hash(g).ok_or_else(|| Fail::Other("--genesis is not 64 hex characters".into()))).transpose()?;
    match (saved, given) {
        (Some(s), Some(g)) if s != g => other("this wallet folder belongs to another network"),
        (Some(s), _) => Ok(s),
        (None, Some(g)) => { remember(&a.dir, &file, &g)?; Ok(g) }
        (None, None) => {
            let r = block_on(Http::new(&a.node, a.socks.as_deref()).get("/v1/status")).map_err(|_| WalletError::Offline)?;
            let v: serde_json::Value = serde_json::from_slice(&r.body)?;
            let g = v.get("genesis").and_then(|g| g.as_str()).and_then(hash)
                .ok_or_else(|| Fail::Other("the node does not say which network it is on".into()))?;
            if !std::io::stdin().is_terminal() || a.json {
                return other(format!("which network? The node says {g}. If that is right, add --genesis {g}"));
            }
            if !ask(&format!("The node is on the network {g}. Compare this with a source you trust. Use it?"))? {
                return other("stopped");
            }
            remember(&a.dir, &file, &g)?;
            Ok(g)
        }
    }
}
fn remember(dir: &Path, file: &Path, g: &GenesisHash) -> Res<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(file, g.to_string())?;
    Ok(())
}

fn ask(q: &str) -> Res<bool> {
    eprint!("{q} [y/N] ");
    std::io::stderr().flush()?;
    let mut s = String::new();
    std::io::stdin().lock().read_line(&mut s)?;
    Ok(matches!(s.trim(), "y" | "Y" | "yes"))
}

/// Standard input carries the other device's messages here, so a question
/// goes to the terminal itself.
fn ask_terminal(q: &str) -> Res<bool> {
    let a = rpassword::prompt_password(format!("{q} Type yes: "))?;
    Ok(a.trim() == "yes")
}
fn say(m: &[u8]) -> Res<()> {
    let mut o = std::io::stdout();
    writeln!(o, "{}", bhram_core::hash::to_hex(m))?;
    Ok(o.flush()?)
}
fn hear() -> Res<Vec<u8>> {
    let mut s = String::new();
    std::io::stdin().lock().take(4 * 1024 * 1024).read_line(&mut s)?;
    if s.is_empty() { return other("the other device hung up"); }
    from_hex(s.trim(), 2 * 1024 * 1024).map_err(|_| Fail::Other("a line that is not hex".into()))
}

fn read_text(prompt: &str) -> Res<Zeroizing<String>> {
    let mut s = Zeroizing::new(String::new());
    if std::io::stdin().is_terminal() {
        // Not shown while typing: people look over shoulders.
        eprintln!("{prompt}");
        return Ok(Zeroizing::new(rpassword::read_password()?));
    }
    std::io::stdin().lock().take(16 * 1024).read_to_string(&mut s)?;
    Ok(s)
}

fn coins(t: &str) -> Res<u64> {
    match amount::parse(t)? { 0 => Err(WalletError::BadAmount("must be more than zero").into()), v => Ok(v) }
}

fn after(seconds: u64) -> u64 {
    use bhram_wallet::host::Clock;
    SystemClock.now_ms().saturating_add(seconds.saturating_mul(1000))
}

impl App {
    fn password(&mut self, prompt: &str) -> Res<Zeroizing<String>> {
        if let Some(p) = &mut self.passwords { return p.next().ok_or_else(|| Fail::Other("the password file has too few lines".into())); }
        Ok(Zeroizing::new(rpassword::prompt_password(format!("{prompt}: "))?))
    }
    fn new_password(&mut self, prompt: &str) -> Res<Zeroizing<String>> {
        let p = self.password(prompt)?;
        if self.passwords.is_none() && self.password("Again")? != p { return other("the two passwords differ"); }
        Ok(p)
    }
    fn open(&mut self) -> Res<Zeroizing<String>> {
        if block_on(self.w.presence())? == Presence::None { return Err(WalletError::NoWallet.into()); }
        let p = self.password("Password")?;
        block_on(self.w.open(&p))?;
        self.alarm();
        Ok(p)
    }
    fn show<T: Serialize>(&self, v: &T, people: impl FnOnce(&T) -> String) -> Res<()> {
        let s = if self.json { serde_json::to_string(v)? } else { people(v) };
        writeln!(std::io::stdout(), "{s}")?;
        Ok(())
    }

    fn pay(&mut self, a: Action, go: Go) -> Res<()> {
        self.open()?;
        self.news()?;
        let p = block_on(self.w.prepare(a))?;
        self.agree(p, go)
    }
    /// A fresh view; without a node the last one may still do.
    fn news(&mut self) -> Res<()> {
        match block_on(self.w.sync()) {
            Ok(r) => {
                if let Some(e) = r.recovery_error { eprintln!("Whether somebody takes this wallet over could not be checked: {e}"); }
                self.alarm();
                Ok(())
            }
            Err(WalletError::Offline) => { self.alarm(); Ok(()) }
            Err(e) => Err(e.into()),
        }
    }
    /// On standard error, so it is seen even when the answer goes elsewhere.
    fn alarm(&self) {
        let Ok(Some(t)) = self.w.info().map(|i| i.taken_over) else { return };
        let who = t.new_owner.unwrap_or_default();
        if t.state == RecoveryState::InForce {
            eprintln!("!!! This wallet was taken over with its backup key. Its public money now belongs to {who}.");
        } else {
            eprintln!("!!! SOMEBODY IS TAKING THIS WALLET OVER with its backup key.\n!!! New owner: {who}\n!!! It happens at {} (ms since 1970). If this is not you, stop it now: bhram-wallet cancel-recovery", t.at_ms.unwrap_or(0));
        }
    }

    fn agree(&mut self, p: Preview, go: Go) -> Res<()> {
        if let Some(b) = p.asked.as_ref().filter(|a| a.from_safe) {
            eprintln!("{} to {}, out of your safe{}.", amount::format(b.amount), b.to, if b.waits { ": more than the pocket has left, so it leaves after 24 hours. `vault take-back` stops it until then" } else { ", at once" });
        }
        for n in &p.notices { eprintln!("{}", n.text); }
        if p.notices.iter().any(|n| n.level == Level::Wait) && p.notices.iter().all(|n| n.level != Level::Block) {
            let w = block_on(self.w.wait_start(&p.draft))?;
            return other(format!("Nothing was paid. It waits until {} (ms since 1970). Then: bhram-wallet wait-send {}\nTo stop it: bhram-wallet wait-stop {}", w.until_ms, w.id, w.id));
        }
        if !go.yes {
            if !std::io::stdin().is_terminal() { return other("add --yes to pay without being asked"); }
            eprintln!("{}", preview(&p));
            if !ask("Pay?")? { return other("nothing was paid"); }
        }
        let x = block_on(self.w.confirm(&p.draft))?;
        if x.joint.is_some() {
            let t = self.w.joint_text(x.id)?;
            return self.show(&t, |t| format!("Nothing was sent. The other wallet has to sign it within 23 hours:\n{t}"));
        }
        self.follow(x.id, go)
    }

    fn island(&mut self, what: IslandCmd) -> Res<()> {
        let message = |t: &str| if t == "-" { hear() } else { from_hex(t, 2 * 1024 * 1024).map_err(|_| Fail::Other("not hex".into())) };
        match what {
            IslandCmd::Open { keepers, bond, cap, fee_ppm, go } => return self.pay(Action::IslandOpen { keepers, bond: coins(&bond)?, cap: coins(&cap)?, fee_ppm }, go),
            IslandCmd::Join { island, seat, approval, go } => return self.pay(Action::IslandJoin { island: island.0, seat, approvals: approval }, go),
            IslandCmd::Lock { island, amount, minutes, fallback, go } => return self.pay(Action::IslandLock { island: island.0, amount: coins(&amount)?, fallback, minutes }, go),
            IslandCmd::Claim { sale, go } => return self.pay(Action::IslandClaim { sale: sale.0 }, go),
            IslandCmd::Report { sale, go } => return self.pay(Action::IslandReport { sale: sale.0 }, go),
            _ => {}
        }
        self.open()?;
        let hex = |b: &[u8]| bhram_core::hash::to_hex(b);
        match what {
            IslandCmd::Leave { keeper, go } => { let keeper = self.own_keeper(keeper)?; self.pay(Action::IslandLeave { keeper }, go) }
            IslandCmd::Collect { keeper, go } => { let keeper = self.own_keeper(keeper)?; self.pay(Action::IslandCollect { keeper }, go) }
            IslandCmd::Show { island } => {
                let v = block_on(self.w.island(island.0))?;
                self.show(&v, |v| format!("Bond of each keeper: {}\nNotes: {} of {}\nOpen for notes: {}\nApproved by you: {}\n{}", amount::format(v.bond),
                    amount::format(v.locked), amount::format(v.cap), v.open, v.approved,
                    lines(v.seats.iter().map(|s| format!("Seat {}: {}{}", s.seat, s.keeper, if s.taken { "" } else { " (empty)" })))))
            }
            IslandCmd::List => { let v = block_on(self.w.islands())?; self.show(&v, |v| lines(v.iter().map(Id::to_string))) }
            IslandCmd::Approve { island, no } => {
                block_on(self.w.island_approve(island.0, !no))?;
                self.show(&!no, |y| if *y { "Approved." } else { "No longer approved." }.into())
            }
            IslandCmd::KeeperKey { new } => { let k = block_on(self.w.island_keeper_key(new))?; self.show(&k, String::clone) }
            IslandCmd::Keeper => {
                let v = block_on(self.w.island_keeper())?;
                self.show(&v, |v| v.as_ref().map_or("This device is not a keeper.".into(), |v| format!("Key: {}\nSeat: {}\nPayments signed: {}\nJournal used: {} of 1000\n{}",
                    v.key, v.seat.map_or("none yet".into(), |s| s.to_string()), v.notes, v.used_permille,
                    v.office.as_ref().map_or("Not on the chain, or no node.".into(), |o| format!("Bond: {}\nEarned: {}\nCaught cheating: {}\nBond free at: {}",
                        amount::format(o.bond), amount::format(o.earned), o.slashed, o.free_ms)))))
            }
            IslandCmd::Admit { seat, key, owner } => { let t = block_on(self.w.island_admit(seat, &key, &owner))?; self.show(&t, String::clone) }
            IslandCmd::Notes => {
                let v = block_on(self.w.island_notes())?;
                self.show(&v, |v| lines(v.iter().map(|n| format!("{} {} {:?}, until {}", n.id, amount::format(n.value), n.state, n.usable_until_ms))))
            }
            IslandCmd::Sales => { let v = block_on(self.w.island_sales())?; self.show(&v, |v| lines(v.iter().map(sale))) }
            IslandCmd::Sell { amount: a } => {
                let (s, m) = block_on(self.w.island_sell(coins(&a)?))?;
                self.show(&serde_json::json!({ "sale": s, "send": hex(&m) }), |_| format!("{}\n{}", sale(&s), hex(&m)))
            }
            IslandCmd::Pay { sale, note, yes } => {
                let m = message(&sale)?;
                let v = block_on(self.w.island_look(&m))?;
                if !yes && !ask_terminal(&format!("Pay {}? Signing is paying and cannot be undone.", amount::format(v)))? { return other("nothing was paid"); }
                let (p, send) = block_on(self.w.island_pay(&m, note.map(|n| n.0)))?;
                self.show(&serde_json::json!({ "note": p.note, "amount": v.to_string(), "send": hex(&send) }), |_| hex(&send))
            }
            IslandCmd::Meet { note } => { let m = block_on(self.w.island_meet(note.0))?; self.show(&hex(&m), String::clone) }
            IslandCmd::Round { sale } => {
                let r = block_on(self.w.island_round(sale.0))?;
                self.show(&serde_json::json!({ "seats": r.seats, "send": hex(&r.short) }), |_| format!("{}\n{}", lines(r.seats.iter().map(|s| format!("Seat {}: {}", s.seat, s.keeper))), hex(&r.short)))
            }
            IslandCmd::Accept { sale: s } => { let s = block_on(self.w.island_accept(s.0))?; self.show(&s, sale) }
            IslandCmd::Receive { message: m } => {
                let (step, reply) = block_on(self.w.island_receive(&message(&m)?))?;
                self.show(&serde_json::json!({ "step": step, "send": reply.as_deref().map(hex) }), |_| {
                    let what = if let IslandStep::Sale(s) = &step { sale(s) } else { format!("{step:?}") };
                    match &reply { Some(r) => format!("{what}\n{}", hex(r)), None => what }
                })
            }
            _ => Ok(()),
        }
    }
    fn own_keeper(&mut self, named: Option<String>) -> Res<String> {
        if let Some(k) = named { return Ok(k); }
        block_on(self.w.island_keeper())?.map(|k| k.key).ok_or_else(|| Fail::Other("this device is not a keeper; name the key".into()))
    }

    fn give(&mut self, yes: bool) -> Res<()> {
        self.open()?;
        let (v, send) = block_on(self.w.offline_join(&hear()?))?;
        for m in &send { say(m)?; }
        eprintln!("Pay {} offline to {}. Both screens must show {:06}.", amount::format(v.amount), v.to, v.words);
        loop {
            match block_on(self.w.offline_receive(&hear()?))?.0 {
                Step::Accepted => {
                    if !yes && !ask_terminal("Hand it over? This cannot be undone.")? { self.w.offline_stop(); return other("nothing was given"); }
                    say(&block_on(self.w.offline_give())?)?;
                }
                Step::Delivered => { eprintln!("Delivered."); return Ok(()); }
                Step::Refused => return other("the other side said no"),
                _ => {}
            }
        }
    }
    fn take(&mut self, value: u64, yes: bool) -> Res<()> {
        self.open()?;
        say(&block_on(self.w.offline_invite(value))?)?;
        loop {
            let (step, reply) = block_on(self.w.offline_receive(&hear()?))?;
            if let Some(r) = reply { say(&r)?; }
            match step {
                Step::Connected { words } => eprintln!("Both screens must show {words:06}."),
                Step::Offered(o) => {
                    let q = format!("{} from {}{}. Take it?", amount::format(o.amount), o.from, if o.warned { ", WARNED: maybe a copy" } else { "" });
                    let ok = yes || ask_terminal(&q)?;
                    say(&block_on(self.w.offline_answer(ok))?)?;
                    if !ok { return other("refused"); }
                }
                Step::Received(n) => {
                    eprintln!("Received {}. It is bonded, not final: be online within a day and run offline claim {}.", amount::format(n.value), n.id);
                    return Ok(());
                }
                _ => {}
            }
        }
    }

    fn follow(&mut self, id: Id, go: Go) -> Res<()> {
        let mut trouble = String::new();
        let end = go.wait.map(|s| Instant::now().checked_add(Duration::from_secs(s)));
        loop {
            let p = self.w.payment(id)?;
            let time_left = matches!(end, Some(Some(e)) if Instant::now() < e);
            if p.status != Status::Pending || !time_left {
                let open = p.status == Status::Pending && go.wait.is_some();
                self.show(&p, payment)?;
                return if open { Err(Fail::Undecided) } else { Ok(()) };
            }
            std::thread::sleep(Duration::from_millis(500));
            // Trouble on the way decides nothing; keep asking.
            if let Err(e) = block_on(self.w.sync()) {
                let text = e.to_string();
                if text != trouble { eprintln!("{text} Still waiting."); }
                trouble = text;
            } else { trouble.clear(); }
        }
    }
}

fn run(a: Args) -> Res<()> {
    if let Cmd::SelfTest = a.cmd {
        let done = bhram_wallet::selftest::run()?;
        println!("{}", if a.json { serde_json::to_string(&done)? } else { format!("all correct: {}", done.join(", ")) });
        return Ok(());
    }
    if let Cmd::SecretHash { preimage } = &a.cmd {
        println!("{}", secret_hash(&from_hex(preimage, 1024).map_err(|e| Fail::Other(e.to_string()))?)?);
        return Ok(());
    }
    let passwords = a.password_file.as_ref().map(|f| {
        let t = Zeroizing::new(std::fs::read_to_string(f)?);
        Ok::<_, Fail>(t.lines().map(|l| Zeroizing::new(l.to_string())).collect::<Vec<_>>().into_iter())
    }).transpose()?;
    let g = genesis(&a)?;
    let rules = Bhram::new(g);
    let network = rules.network().to_string();
    let files = match &a.counter_file {
        Some(f) => Files::new(&a.dir).with_mark(Box::new(MarkFile(f.clone()))),
        None => Files::new(&a.dir),
    };
    let w = Wallet::new(files, HttpChain::new(Http::new(&a.node, a.socks.as_deref()), g), rules, SystemClock);
    let mut app = App { json: a.json, passwords, w, network };
    app.run(a.cmd)
}

impl App {
    fn run(&mut self, cmd: Cmd) -> Res<()> {
        match cmd {
            Cmd::Create => {
                if block_on(self.w.presence())? != Presence::None { return Err(WalletError::WalletExists.into()); }
                let p = self.new_password("New password")?;
                let i = block_on(self.w.create(&p))?;
                let words = block_on(self.w.reveal(&p))?;
                if self.json { println!("{}", serde_json::json!({ "address": i.address, "words": words.as_str() })); }
                else {
                    println!("Address: {}\n\nWrite these 24 words on paper. Whoever has them has the money.\n{}", i.address, numbered(&words));
                    println!("\nThen run confirm-words with three of them.");
                }
            }
            Cmd::Restore { shares } => {
                if block_on(self.w.presence())? != Presence::None { return Err(WalletError::WalletExists.into()); }
                let t = if shares && std::io::stdin().is_terminal() {
                    let mut all = Zeroizing::new(String::new());
                    loop {
                        let s = read_text("Next share, or an empty line when done (not shown):")?;
                        if s.trim().is_empty() { break; }
                        all.push_str(&s);
                        all.push('\n');
                    }
                    all
                } else { read_text(if shares { "" } else { "The 24 words, in order (not shown):" })? };
                let s = if shares {
                    let list: Vec<&str> = t.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                    Secret::from_shares(&list)?
                } else { Secret::from_words(&t)? };
                let p = self.new_password("New password")?;
                let i = block_on(self.w.restore(&p, s))?;
                self.show(&i, |i| format!("Restored {}. Run sync to read its history.", i.address))?;
            }
            Cmd::Info => {
                self.open()?;
                let i = self.w.info()?;
                self.show(&i, |i| format!("Address: {}\nNetwork: {}\nWords backed up: {}\nSeen up to block {}", i.address,
                    i.network, if i.backed_up { "yes" } else { "NO. If this device breaks, the money is gone." }, i.synced_height))?;
            }
            Cmd::Words { needed, total } => {
                let p = self.open()?;
                if let (Some(n), Some(t)) = (needed, total) {
                    let s = block_on(self.w.reveal_shares(&p, n, t))?;
                    let list: Vec<&str> = s.iter().map(|x| x.as_str()).collect();
                    self.show(&list, |l| format!("Any {n} of these restore the wallet. Keep them in different places.\n\n{}", l.join("\n\n")))?;
                } else {
                    let w = block_on(self.w.reveal(&p))?;
                    self.show(&w.as_str(), |w| numbered(w))?;
                }
            }
            Cmd::ConfirmWords { answers } => {
                self.open()?;
                let list: Vec<(usize, &str)> = answers.iter().map(|a| a.split_once('=')
                    .and_then(|(n, w)| Some((n.parse().ok()?, w))).ok_or_else(|| Fail::Other("write them like 3=word".into())))
                    .collect::<Res<_>>()?;
                block_on(self.w.confirm_backup(&list))?;
                self.show(&true, |_| "Correct. The words are marked as backed up.".into())?;
            }
            Cmd::ValidatorSeed => {
                if std::io::stdout().is_terminal() {
                    return other("this would put a secret on the screen; pipe it: bhram-wallet validator-seed | bhram keys import --stdin");
                }
                let p = self.open()?;
                let s = block_on(self.w.reveal_validator_seed(&p))?;
                let mut o = std::io::stdout();
                o.write_all(s.as_bytes())?;
                o.write_all(b"\n")?;
            }
            Cmd::Password => {
                let old = self.open()?;
                let new = self.new_password("New password")?;
                block_on(self.w.change_password(&old, &new))?;
                self.show(&true, |_| "The password was changed. Older copies of the file still open with the old one.".into())?;
            }
            Cmd::Sync { all } => {
                self.open()?;
                let r = block_on(async { if all { self.w.resync().await } else { self.w.sync().await } })?;
                self.alarm();
                self.show(&r, |r| format!("Block {}. {} new, {} payments decided, {} sent again.", r.height, r.new_transactions,
                    r.finished.len(), r.resent))?;
            }
            Cmd::Balance => {
                self.open()?;
                let b = self.w.balance()?;
                self.show(&b, |b| [("Available", b.available), ("Private", b.private), ("Pending", b.pending), ("Staked", b.staked), ("Bonded", b.bonded),
                    ("Coming back", b.unbonding), ("Locked", b.locked), ("In recovered wallets", b.recovered), ("Passed to a new owner", b.passed_on), ("Rewards, as the node reports them", b.reported)]
                    .iter().filter(|(n, v)| *v > 0 || *n == "Available")
                    .map(|(n, v)| format!("{n}: {}", amount::format(*v))).collect::<Vec<_>>().join("\n"))?;
            }
            Cmd::History { limit, skip } => {
                self.open()?;
                let h = self.w.history(skip, limit)?;
                self.show(&h, |h| lines(h.iter().map(history)))?;
            }
            Cmd::Payments => { self.open()?; let p = self.w.payments()?; self.show(&p, |p| lines(p.iter().map(payment)))?; }
            Cmd::Positions => {
                self.open()?;
                let p = self.w.positions()?;
                self.show(&p, |p| lines(p.iter().map(|p| format!("{} {} {}", p.id, match p.kind {
                    PositionKind::Stake => "stake", PositionKind::Bond => "bond", PositionKind::Unbonding => "coming back" },
                    amount::format(p.amount)))))?;
            }
            Cmd::Locks => {
                self.open()?;
                let l = self.w.locks()?;
                let json = self.json;
                self.show(&l, |l| lines(l.iter().map(|x| format!("{} {} {}{}", x.id, amount::format(x.value),
                    serde_json::to_string(&x.lock).unwrap_or_default(), if x.mine || json { "" } else { " (not yours alone)" }))))?;
            }
            Cmd::Send { to, amount: value, note, go } => {
                let a = if to.starts_with("bhram:") {
                    let r = PaymentRequest::from_text(&to, &self.network, |a| self.w.protocol().valid_address(a))?;
                    let typed = value.as_deref().map(coins).transpose()?;
                    let amount = match (r.amount, typed) {
                        (Some(a), Some(b)) if a != b => return other("the request asks for a different amount"),
                        (Some(a), _) | (None, Some(a)) => a,
                        (None, None) => return other("the request names no amount; add one"),
                    };
                    Action::Send { to: r.address, amount, note: note.or(r.note) }
                } else {
                    let v = value.ok_or_else(|| Fail::Other("how much?".into()))?;
                    Action::Send { to, amount: coins(&v)?, note }
                };
                self.pay(a, go)?;
            }
            Cmd::Faucet { amount, go } => self.pay(Action::Faucet { amount: coins(&amount)?.min(FAUCET_MICRO) }, go)?,
            Cmd::Stake { amount, go } => self.pay(Action::Stake { amount: coins(&amount)? }, go)?,
            Cmd::Unstake { position, go } => self.pay(Action::Unstake { position: position.0 }, go)?,
            Cmd::Bond { amount, go } => self.pay(Action::Bond { amount: coins(&amount)? }, go)?,
            Cmd::Unbond { amount, position, go } => self.pay(Action::Unbond { amount: coins(&amount)?, position: position.map(|p| p.0) }, go)?,
            Cmd::Recover { go } => {
                let t = read_text("The 24 words of the wallet to take over, in order (not shown):")?;
                let lost = Secret::from_words(&t)?;
                self.open()?;
                self.news()?;
                let p = block_on(self.w.prepare_recovery(lost))?;
                self.agree(p, go)?;
            }
            Cmd::Recoveries => {
                self.open()?;
                self.news()?;
                let (own, r) = (self.w.info()?.taken_over, self.w.recoveries()?);
                #[derive(Serialize)]
                struct Both { this_wallet: Option<RecoveryView>, others: Vec<RecoveryView> }
                self.show(&Both { this_wallet: own, others: r }, |b| lines(b.others.iter().map(recovery)))?;
            }
            Cmd::CancelRecovery { go } => self.pay(Action::CancelRecovery {}, go)?,
            Cmd::Collect { from, go } => self.pay(Action::Collect { from }, go)?,
            Cmd::Adopt { address } => {
                self.open()?;
                block_on(self.w.adopt(&address))?;
                self.show(&true, |_| "Added. Run sync.".into())?;
            }
            Cmd::Withdraw { position, go } => self.pay(Action::Withdraw { position: position.0 }, go)?,
            Cmd::Combine { go } => self.pay(Action::Combine {}, go)?,
            Cmd::Cancel { payment, go } => self.pay(Action::Cancel { payment: payment.0 }, go)?,
            Cmd::Lock { how } => {
                let (template, value, go) = match how {
                    LockCmd::Time { to, amount, seconds, go } => (Template::Timelock { to, unlock_at_ms: after(seconds) }, amount, go),
                    LockCmd::Hash { to, amount, hash, refund_seconds, go } => (Template::Hashlock { to, hash: hash.0, refund_to: None,
                        refund_at_ms: after(refund_seconds) }, amount, go),
                    LockCmd::Group { amount, needed, members, go } => (Template::MultiKey { needed, members }, amount, go),
                    LockCmd::Allowance { to, amount, limit, period_seconds, fixed, expires_seconds, payee, go } => (Template::Allowance { to, limit: coins(&limit)?,
                        period_ms: period_seconds.saturating_mul(1000), revocable: !fixed, expires_at_ms: expires_seconds.map(after), payees: payee }, amount, go),
                };
                self.pay(Action::LockUp { template, amount: coins(&value)?, note: None }, go)?;
            }
            Cmd::Release { note, how } => {
                let (how, to, go) = match how {
                    ReleaseCmd::Key { go } => (Unlock::Key, None, go),
                    ReleaseCmd::Claim { preimage, go } => (Unlock::Claim { preimage }, None, go),
                    ReleaseCmd::Refund { go } => (Unlock::Refund, None, go),
                    ReleaseCmd::Draw { amount, to, go } => (Unlock::Draw { amount: coins(&amount)? }, to, go),
                };
                self.pay(Action::Release { note: note.0, how, to }, go)?;
            }
            Cmd::Shared { what } => {
                self.open()?;
                match what {
                    SharedCmd::Start { note, to } => { let t = block_on(self.w.shared_start(note.0, &to))?; self.show(&t, String::clone)?; }
                    SharedCmd::Show { text } => {
                        let v = self.w.shared_view(&text)?;
                        self.show(&v, shared)?;
                    }
                    SharedCmd::Approve { text, yes } => { seen_first(&shared(&self.w.shared_view(&text)?), yes)?; let t = block_on(self.w.shared_approve(&text))?; self.show(&t, String::clone)?; }
                    SharedCmd::Send { text } => { let p = block_on(self.w.shared_send(&text))?; self.show(&p, payment)?; }
                }
            }
            Cmd::Joint { what } => {
                self.open()?;
                match what {
                    JointCmd::Text { payment } => { let t = self.w.joint_text(payment.0)?; self.show(&t, String::clone)?; }
                    JointCmd::Show { text } => { let v = block_on(self.w.joint_view(&text))?; self.show(&v, joint)?; }
                    JointCmd::Sign { text, yes } => { seen_first(&joint(&block_on(self.w.joint_view(&text))?), yes)?; let t = block_on(self.w.joint_sign(&text))?; self.show(&t, String::clone)?; }
                    JointCmd::Send { text } => { let p = block_on(self.w.joint_send(&text))?; self.show(&p, payment)?; }
                }
            }
            Cmd::Vault { what } => {
                self.open()?;
                self.news()?;
                let (act, go) = match what {
                    VaultCmd::List => { let v = self.w.vaults()?; return self.show(&v, |v| lines(v.iter().map(vault))); }
                    VaultCmd::Pocket { limit, recovery, amount, heir, go } => {
                        let amount = match amount { Some(a) => coins(&a)?, None => self.w.first_amount()? };
                        (Act::StartPocket { amount, recovery, limit: coins(&limit)?, heir }, go)
                    }
                    VaultCmd::SecondWords => {
                        if !std::io::stdin().is_terminal() { return other("the words are only shown to a person at a terminal"); }
                        let w = self.w.second_words()?;
                        eprintln!("Write these down, on paper, and keep them somewhere else than this device:\n");
                        for (i, x) in w.split(' ').enumerate() { eprintln!("{:>2} {x}", i.saturating_add(1)); }
                        eprintln!("\nThen type word 3, word 11 and word 20.");
                        let mut said = Vec::new();
                        for n in [3usize, 11, 20] {
                            eprint!("{n}: ");
                            let mut l = String::new();
                            std::io::stdin().lock().read_line(&mut l)?;
                            said.push((n, l.trim().to_string()));
                        }
                        let said: Vec<(usize, &str)> = said.iter().map(|(n, t)| (*n, t.as_str())).collect();
                        let a = self.w.second_words_written(&said)?;
                        return self.show(&a, |a| format!("The recovery address:\n{a}"));
                    }
                    VaultCmd::Follow { address } => { block_on(self.w.follow_safe(&address))?; return self.show(&true, |_| "Added. Run sync.".into()); }
                    VaultCmd::Spend { vault, amount, to, go } => (Act::Spend { vault: vault.0, amount: coins(&amount)?, to }, go),
                    VaultCmd::Limit { vault, limit, go } => (Act::SetLimit { vault: vault.0, limit: coins(&limit)? }, go),
                    VaultCmd::Heir { vault, heir, go } => (Act::SetHeir { vault: vault.0, heir }, go),
                    VaultCmd::Alive { vault, go } => (Act::Alive { vault: vault.0 }, go),
                    VaultCmd::Inherit { vault, go } => (Act::Inherit { vault: vault.0 }, go),
                    VaultCmd::FinishInherit { vault, go } => (Act::FinishInherit { vault: vault.0 }, go),
                    VaultCmd::Start { amount, recovery, go } => {
                        if block_on(self.w.vault_recovery_poor(&recovery))? {
                            eprintln!("The recovery wallet has no coins. It pays a small fee for each no and each fetch, so without coins it cannot protect the vault. \
                                Once the vault is there, `vault feed` sends it {} BHRAM.", amount::format(bhram_wallet::savings::FEE_COINS));
                        }
                        (Act::Start { amount: coins(&amount)?, recovery }, go)
                    }
                    VaultCmd::In { vault, amount, go } => (Act::PutIn { vault: vault.0, amount: coins(&amount)? }, go),
                    VaultCmd::Ask { vault, amount, to, go } => (Act::Ask { vault: vault.0, amount: coins(&amount)?, to }, go),
                    VaultCmd::TakeBack { vault, go } => (Act::TakeBack { vault: vault.0 }, go),
                    VaultCmd::Rescue { vault, go } => (Act::Rescue { vault: vault.0 }, go),
                    VaultCmd::RefuseFetch { vault, go } => (Act::RefuseFetch { vault: vault.0 }, go),
                    VaultCmd::Refuse { vault, go } => (Act::Refuse { vault: vault.0 }, go),
                    VaultCmd::Fetch { vault, go } => (Act::Fetch { vault: vault.0 }, go),
                    VaultCmd::Agree { vault, to, go } => (Act::Agree { vault: vault.0, to }, go),
                    VaultCmd::Feed { vault, go } => (Act::Feed { vault: vault.0 }, go),
                    VaultCmd::Finish { vault, go } => (Act::Finish { vault: vault.0 }, go),
                };
                let p = block_on(self.w.prepare_vault(&act))?;
                self.agree(p, go)?;
            }
            Cmd::Contract { what } => {
                let budget = |b: Option<String>| b.as_deref().map(coins).transpose();
                let list = |v: Vec<Id2>| v.into_iter().map(|i| i.0).collect::<Vec<Id>>();
                match what {
                    ContractCmd::Publish { file, go } => {
                        let mut bytes = Vec::new();
                        std::fs::File::open(&file)?.take(1024 * 1024).read_to_end(&mut bytes)?;
                        if file.extension().is_some_and(|e| e == "bhs") {
                            let s = String::from_utf8(bytes).map_err(|_| Fail::Other("the source is not text".into()))?;
                            bytes = bhram_lang::compile(&s).map_err(|e| Fail::Other(e.show(&s)))?.bytes;
                        }
                        self.pay(Action::ProgramPublish { package: bhram_core::hash::to_hex(&bytes) }, go)?;
                    }
                    ContractCmd::Start { package, values, asset, budget: b, with, go } =>
                        self.pay(Action::ProgramStart { package: package.0, assets: list(asset), values, budget: budget(b)?, with }, go)?,
                    ContractCmd::Call { contract, action, values, budget: b, slip, with, go } =>
                        self.pay(Action::ProgramCall { contract: contract.0, call: action, values, budget: budget(b)?, slip_bps: slip, with }, go)?,
                    ContractCmd::Code { package } => {
                        self.open()?;
                        let v = block_on(self.w.package(package.0))?;
                        self.show(&v, |v| format!("{} ({} bytes){}\n{}\nstarts with {}", v.name, v.bytes, change(v.can_change), actions(&v.promises, &v.actions), action(&v.create)))?;
                    }
                    ContractCmd::Show { contract } => {
                        self.open()?;
                        let v = block_on(self.w.contract(contract.0))?;
                        self.show(&v, |v| format!("{}{}\n{}\n{}", v.name, change(v.can_change),
                            lines(v.terms.iter().chain(&v.state).chain(&v.holds).map(|n| format!("  {} = {}", n.name, n.value.as_deref().unwrap_or("?")))), actions(&v.promises, &v.actions)))?;
                    }
                    ContractCmd::List => { self.open()?; let v = self.w.contracts()?; self.show(&v, |v| lines(v.iter().map(Id::to_string)))?; }
                    ContractCmd::Announce { contract, package, go } => self.pay(Action::ProgramUpgrade { contract: contract.0, change: CodeChange::Announce { package: package.0 } }, go)?,
                    ContractCmd::Withdraw { contract, go } => self.pay(Action::ProgramUpgrade { contract: contract.0, change: CodeChange::Withdraw }, go)?,
                    ContractCmd::Activate { contract, go } => self.pay(Action::ProgramUpgrade { contract: contract.0, change: CodeChange::Activate }, go)?,
                }
            }
            Cmd::Assets => {
                self.open()?;
                let a = self.w.assets()?;
                self.show(&a, |a| lines(a.iter().map(|a| format!("{} {} {}", format_units(a.units, a.decimals), a.symbol, a.asset))))?;
            }
            Cmd::AssetSend { asset, amount, to, go } => {
                self.open()?;
                self.news()?;
                let a = self.w.assets()?.into_iter().find(|a| a.asset == asset.0).ok_or_else(|| Fail::Other("this wallet has none of that asset".into()))?;
                let p = block_on(self.w.prepare(Action::AssetSend { asset: a.asset, units: parse_units(&amount, a.decimals)?, to }))?;
                self.agree(p, go)?;
            }
            Cmd::Private { what } => match what {
                PrivateCmd::Address => {
                    self.open()?;
                    let a = self.w.info()?.private_address.ok_or_else(|| Fail::Other("this network has no private pool".into()))?;
                    let n = bhram_wallet::pool::check_number(&a)?;
                    self.show(&a, |a| format!("{a}\n\nCheck number, to compare with what the payer sees: {n}"))?;
                }
                PrivateCmd::In { amount, go } => self.pay(Action::PrivateIn { amount: coins(&amount)? }, go)?,
                PrivateCmd::Send { to, amount, note, go } => {
                    let to = match to.strip_prefix('@') { Some(f) => std::fs::read_to_string(f)?.trim().to_string(), None => to };
                    self.pay(Action::PrivateSend { to, amount: coins(&amount)?, note }, go)?;
                }
                PrivateCmd::Out { amount, to, go } => self.pay(Action::PrivateOut { amount: coins(&amount)?, to }, go)?,
                PrivateCmd::Combine { go } => self.pay(Action::PrivateCombine {}, go)?,
            },
            Cmd::Offline { what } => match what {
                OfflineCmd::Notes => {
                    self.open()?;
                    let i = block_on(self.w.offline_info())?;
                    self.show(&i, |i| lines(i.notes.iter().map(|n| format!("{} {} {:?} {}", n.id, amount::format(n.value), n.role,
                        serde_json::to_string(&n.status).unwrap_or_default()))))?;
                }
                OfflineCmd::Account => {
                    self.open()?;
                    let a = block_on(self.w.offline_account())?;
                    self.show(&a, |a| format!("Free deposit: {}\nThis device may pay: {}\nSecurity chip: {}\nFlagged as copier: {}",
                        amount::format(a.free), a.device_registered, a.chip, a.flagged))?;
                }
                OfflineCmd::Deposit { amount, go } => self.pay(Action::OfflineDeposit { amount: coins(&amount)? }, go)?,
                OfflineCmd::Withdraw { amount, go } => self.pay(Action::OfflineWithdraw { amount: coins(&amount)? }, go)?,
                OfflineCmd::Register { go } => self.pay(Action::OfflineRegister { evidence: None }, go)?,
                OfflineCmd::Make { amount, go } => self.pay(Action::OfflineMake { amount: coins(&amount)? }, go)?,
                OfflineCmd::Claim { note, go } => self.pay(Action::OfflineClaim { note: note.0 }, go)?,
                OfflineCmd::Give { yes } => self.give(yes)?,
                OfflineCmd::Take { amount, yes } => { let v = coins(&amount)?; self.take(v, yes)? }
            },
            Cmd::Island { what } => self.island(what)?,
            Cmd::Pocket { limit, large, minutes } => {
                self.open()?;
                self.news()?;
                let p = self.w.pocket()?;
                let p = if limit.is_none() && large.is_none() && minutes.is_none() { p } else {
                    let r = p.rules;
                    block_on(self.w.set_pocket(Values { limit: limit.as_deref().map(coins).transpose()?.unwrap_or(r.limit),
                        large: large.as_deref().map(coins).transpose()?.unwrap_or(r.large),
                        stranger_wait_ms: minutes.map_or(r.stranger_wait_ms, |m| m.saturating_mul(60_000)) }))?
                };
                self.show(&p, |p| {
                    let v = |v: &Values| format!("{} in 24 hours; more than {} to somebody new waits {} minutes", amount::format(v.limit), amount::format(v.large), v.stranger_wait_ms.div_ceil(60_000));
                    format!("Pocket: {}\nLeft now: {}\nSomebody with this device and its key can take now: {}{}{}", v(&p.rules), amount::format(p.left), amount::format(p.reach),
                        p.next.as_ref().map(|(n, t)| format!("\nFrom {t} (ms since 1970): {}", v(n))).unwrap_or_default(),
                        p.spare.map(|n| format!("\nAbove the pocket, better in a vault: {}", amount::format(n))).unwrap_or_default())
                })?;
            }
            Cmd::Chores => {
                self.open()?;
                self.news()?;
                let done = block_on(self.w.chores())?;
                self.show(&done, |l| if l.is_empty() { "Nothing to do.".into() } else { lines(l.iter().map(payment)) })?;
            }
            Cmd::Waits => {
                self.open()?;
                self.news()?;
                let l = self.w.waits()?;
                self.show(&l, |l| lines(l.iter().map(|w| format!("{} {} to {}: {}", w.id, amount::format(w.amount), w.to,
                    if w.over { "can be made now".into() } else { format!("waits until {} (ms since 1970)", w.until_ms) }))))?;
            }
            Cmd::WaitStop { id } => {
                self.open()?;
                block_on(self.w.wait_stop(id.0))?;
                self.show(&true, |_| "Stopped. Nothing was paid.".into())?;
            }
            Cmd::WaitSend { id, go } => {
                self.open()?;
                self.news()?;
                let p = block_on(self.w.wait_send(id.0))?;
                self.agree(p, go)?;
            }
            Cmd::Watch { address } => {
                self.open()?;
                block_on(self.w.watch(&address))?;
                self.show(&true, |_| "Added. Run sync.".into())?;
            }
            Cmd::Request { amount: value, note } => {
                self.open()?;
                let r = PaymentRequest { address: self.w.info()?.address, network: self.network.clone(),
                    amount: value.as_deref().map(coins).transpose()?, note };
                let t = r.to_text()?;
                let code = qr(&t)?;
                self.show(&t, |t| format!("{}\n{t}", squares(&code)))?;
            }
            Cmd::Export { file } => {
                let p = self.open()?;
                let b = self.new_password("Password for the backup file")?;
                let bytes = block_on(self.w.export_backup(&p, &b))?;
                let mut o = std::fs::OpenOptions::new();
                o.write(true).create_new(true);
                #[cfg(unix)]
                { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); }
                let mut f = o.open(&file)?;
                f.write_all(&bytes)?;
                f.sync_all()?;
                self.show(&true, |_| format!("Backup written to {}", file.display()))?;
            }
            Cmd::Import { file } => {
                let mut bytes = Vec::new();
                let max = bhram_wallet::vault::MAX_FILE_BYTES as u64;
                std::fs::File::open(&file)?.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
                let exists = block_on(self.w.presence())? != Presence::None;
                if exists { self.open()?; }
                let b = self.password("Password of the backup file")?;
                let n = if exists { Zeroizing::new(String::new()) } else { self.new_password("New password for this device")? };
                let r = block_on(self.w.import_backup(&bytes, &b, &n))?;
                self.show(&r, |r| format!("Restored {}\nPayments added: {}\nPayments already here: {}\nUnfinished: {}\nHistory entries: {}",
                    r.address, r.payments_added, r.payments_already_here, r.unfinished_payments, r.history_entries))?;
            }
            Cmd::SelfTest | Cmd::SecretHash { .. } => {}
        }
        Ok(())
    }
}

fn lines(i: impl Iterator<Item = String>) -> String {
    let v: Vec<String> = i.collect();
    if v.is_empty() { "None.".into() } else { v.join("\n") }
}
fn numbered(words: &str) -> String {
    let w: Vec<String> = words.split(' ').enumerate().map(|(i, w)| format!("{:>2} {w:<9}", i.saturating_add(1))).collect();
    w.chunks(4).map(|r| r.join(" ")).collect::<Vec<_>>().join("\n")
}
fn change(can: bool) -> &'static str { if can { ". Its code can be replaced after a public waiting time" } else { ". Its code can never change" } }
fn action(a: &ActionView) -> String {
    format!("{}({}), fee at most {}", a.name, a.params.iter().map(|p| format!("{}: {}", p.name, p.kind)).collect::<Vec<_>>().join(", "), amount::format(a.fee))
}
fn actions(promises: &[String], a: &[ActionView]) -> String {
    format!("Promises, checked at every call:\n{}\nActions:\n{}", lines(promises.iter().map(|p| format!("  {p}"))), lines(a.iter().map(|a| format!("  {}", action(a)))))
}
fn call_preview(c: &CallPreview) -> String {
    let mut s = format!("Contract code: {} {}\n", c.name, c.package);
    for x in &c.changes {
        s.push_str(&format!("{} {} {}{}\n", if x.gives { "You give at most" } else { "You receive at least" }, format_units(x.units, x.decimals), x.symbol,
            x.asset.map(|a| format!(" (asset {a})")).unwrap_or_default()));
    }
    if !c.fee_note.is_empty() { s.push_str(c.fee_note); s.push('\n'); }
    s.push_str(&doors(&c.into));
    if c.signs_inside { s.push_str("The contract gets your signature for this one call.\n"); }
    s
}
fn doors(all: &[bhram_wallet::programs::OtherContract]) -> String {
    all.iter().map(|o| format!("Coins may go into the contract {} \"{}\", which is\n{}\n", o.contract, o.name,
        lines(o.terms.iter().map(|n| format!("  {} = {}", n.name, n.value.as_deref().unwrap_or("?")))))).collect()
}
fn preview(p: &Preview) -> String {
    let to = match &p.action { Action::Send { to, .. } => format!("To: {to}\n"),
        Action::Recover { from } => format!("Take over {from}\nIt can be stopped from there for seven days. That wallet pays the fee.\n"),
        Action::AssetSend { asset, units, to } => format!("{units} smallest units of the asset {asset}\nTo: {to}\n"),
        Action::IslandLock { amount: a, fallback, .. } => format!("Island note of {}{}\nThe amount below also has the keepers' fee.\n", amount::format(*a),
            if *fallback { ", with five times its value as bond until it is settled" } else { "" }),
        _ => p.call.as_ref().map(call_preview).unwrap_or_default() };
    let again = if p.same_as_pending.is_some() { "\nA payment like this one is still unfinished. This would be a second one." } else { "" };
    let before = if p.paid_before.is_empty() { "" } else { "\nBEFORE THIS WALLET WAS RESTORED it already made a payment of this amount. See `history`: was it this one?" };
    if p.receives > 0 { return format!("{to}You receive: {} (fee {}){again}{before}", amount::format(p.receives), amount::format(p.fee)); }
    format!("{to}Amount: {}\nFee: {}\nTotal: {}{again}{before}", amount::format(p.amount), amount::format(p.fee), amount::format(p.total))
}
fn sale(s: &Sale) -> String {
    let what = match &s.state {
        SaleState::Open => "nobody has paid yet".into(),
        SaleState::Waiting => format!("NOT PAID YET: {} of 5 keepers answered", s.votes),
        SaleState::IslandFinal => "island-final: be online and claim in time".into(),
        SaleState::Bonded => "backed by the payer's bond, not final".into(),
        SaleState::UnknownIsland => "NOT SAFE: five keepers signed, but you never approved this island".into(),
        SaleState::Copied => "THE PAYER COPIED THIS NOTE. Hand nothing over; report it".into(),
        SaleState::Settling { until_ms } => format!("shown to the chain, decided at {until_ms} (ms since 1970)"),
        SaleState::Paid => "paid".into(),
        SaleState::Closed => "closed by the chain; look at the balance".into(),
    };
    let until = s.claim_before_ms.map(|t| format!(", claim before {t}")).unwrap_or_default();
    format!("{} {}: {what}{until}", s.id, amount::format(s.amount))
}
fn recovery(r: &RecoveryView) -> String {
    let what = match r.state { RecoveryState::None => "nothing on chain (not yet, or it was cancelled)".into(),
        RecoveryState::Waiting => format!("waiting until {} (ms since 1970)", r.at_ms.unwrap_or(0)),
        RecoveryState::InForce if r.mine => format!("ours; {} to collect", amount::format(r.left)),
        RecoveryState::InForce => "went to somebody else".into() };
    format!("{} {what}", r.address)
}
fn payment(p: &Payment) -> String {
    let s = match &p.status {
        Status::Draft => "draft".into(),
        Status::Pending => "pending: not decided yet, the same payment is sent again until it is".into(),
        Status::Final { height, .. } => format!("final in block {height}"),
        Status::Bonded => "handed over offline: backed by the giver's bond, not final".into(),
        Status::Settling { until_ms } => format!("shown to the chain: paid at {until_ms} (ms since 1970) unless a copy turns up"),
        Status::Refused { by: Some(b) } => format!("refused: the money was used by {b}"),
        Status::Refused { by: None } => "refused: its time ran out, nothing was paid".into(),
    };
    let said = p.node_said.as_ref().map(|n| format!(" (the node says: {n})")).unwrap_or_default();
    format!("{} {} fee {} {s}{said}", p.id, amount::format(p.action.amount()), amount::format(p.fee))
}
fn vault(v: &VaultView) -> String {
    let role = match (v.is_owner, v.is_recovery) { (true, true) => "both keys", (true, _) => "owner", (_, true) => "recovery", _ => "heir" };
    let leaving = v.leaving.as_ref().map(|l| format!("\n  {} leave for {} in {} hours{}", amount::format(l.amount), l.into.as_ref().unwrap_or(&l.to), l.left_ms.div_ceil(3_600_000), if !l.shut { String::new() } else {
        format!("\n  THAT SAFE IS CLOSED OR STOPPED: they would go to its recovery address {} instead. Ask the receiver. `vault take-back` stops them, `vault finish` lets them go.", l.to) })).unwrap_or_default();
    let empty = if v.recovery_empty { "\n  THE RECOVERY WALLET HAS NO COINS: it cannot say no or fetch. `vault feed` sends it a few." } else { "" };
    let pocket = v.pocket.as_ref().map(|p| format!("\n  pocket {} in 24 hours, {} left now{}{}", amount::format(p.limit), amount::format(p.left),
        p.heir.as_ref().map(|h| format!("\n  heir {h}, from {} (ms since 1970)", p.heir_from_ms)).unwrap_or_default(),
        p.heir_ready_ms.map(|t| format!("\n  THE HEIR ASKED and gets everything at {t}. `vault alive` stops it.")).unwrap_or_default())).unwrap_or_default();
    format!("{} {} ({role}, {:?}){leaving}{pocket}{empty}", v.vault, amount::format(v.amount), v.stage)
}
/// Nobody signs what was not on the screen a moment before: Bybit lost
/// $1.5 billion in 2025 through signers who approved what they could not read.
fn seen_first(what: &str, yes: bool) -> Res<()> {
    eprintln!("{what}");
    if yes { return Ok(()); }
    if !std::io::stdin().is_terminal() { return other("add --yes to sign without being asked"); }
    if ask("Sign this?")? { Ok(()) } else { other("not signed") }
}
fn shared(v: &bhram_wallet::bhram::SharedView) -> String {
    format!("Pays {} to {} (fee {}), until {} (ms since 1970). Signed by {} of {} needed:\n{}", amount::format(v.receives), v.to,
        amount::format(v.fee), v.until_ms, v.signed_by.len(), v.needed, v.signed_by.join("\n"))
}
fn joint(v: &JointView) -> String {
    let named = |l: &[bhram_wallet::programs::Named]| lines(l.iter().map(|n| format!("  {} = {}", n.name, n.value.as_deref().unwrap_or("?"))));
    let who = lines(v.signers.iter().map(|s| format!("  {} {}{}", if s.signed { "signed " } else { "missing" }, s.address, if s.mine { " (this wallet)" } else { "" })));
    format!("{} of {}\n{}\n{}in the contract now:\n{}\nsigners:\n{who}\npaid by {}{}{}", v.call, v.name, named(&v.values), doors(&v.into),
        [named(&v.terms), named(&v.state), named(&v.holds)].join("\n"), v.payer, if v.expired { "\nits time is over" } else { "" },
        v.refused_now.as_ref().map(|r| format!("\nthe network would refuse it now: {r}")).unwrap_or_default())
}
fn history(t: &TxFact) -> String {
    let (sign, v) = if t.received >= t.sent { ("+", t.received.saturating_sub(t.sent)) } else { ("-", t.sent.saturating_sub(t.received)) };
    format!("block {} {} {sign}{} {}", t.height, t.kind, amount::format(v), t.id)
}
/// Two rows of squares per line of text, light on dark terminals included.
fn squares(q: &[Vec<bool>]) -> String {
    let n = q.len();
    let dark = |y: usize, x: usize| y.checked_sub(2).and_then(|y| q.get(y)).and_then(|r| x.checked_sub(2).and_then(|x| r.get(x))).copied().unwrap_or(false);
    let side = n.saturating_add(4);
    (0..side).step_by(2).map(|y| (0..side).map(|x| match (dark(y, x), dark(y.saturating_add(1), x)) {
        (false, false) => '\u{2588}', (false, true) => '\u{2580}', (true, false) => '\u{2584}', (true, true) => ' ' }).collect::<String>())
        .collect::<Vec<_>>().join("\n")
}
