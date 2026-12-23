//! `bhram devnet --check`: proves on this computer, with real separate
//! programs, that a network of seven does what it should when parts of
//! it fail. Prints every step and ends with PASSED or FAILED.
use crate::bonding::{submit_and_wait, Wallet};
use crate::client::Client;
use crate::config::{Config, FILE};
use crate::devnet::{launch, local, prepare, Children, Made};
use crate::keys::{self, PassphraseSource, Secrets};
use crate::node::GENESIS;
use crate::private_check::{self, Secret};
use bhram_core::{Amount, Encode, GenesisHash, Hash32, KeyPair, KeyRole, Payload, Tx};
use bhram_rpc::{Block, EventKind, Events, Notes, Peers, Status, Submitted, Supply, TxState, Validators};
use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, Instant};

type Res<T = ()> = Result<T, String>;
fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Check {
    made: Vec<Made>,
    running: Children,
    step: u32,
}
impl Check {
    fn api(&self, i: usize) -> Res<Client> {
        self.made.get(i).map(|m| Client::new(m.api)).ok_or_else(|| "no such node".into())
    }
    fn status(&self, i: usize) -> Option<Status> {
        self.api(i).ok()?.get("/v1/status").ok()
    }
    fn start(&mut self, i: usize) -> Res {
        let m = self.made.get(i).ok_or("no such node")?;
        let child = launch(m)?;
        match self.running.0.get_mut(i) {
            Some(slot) => *slot = Some(child),
            None => self.running.0.push(Some(child)),
        }
        Ok(())
    }
    /// As if the power went: no chance to tidy up.
    fn kill(&mut self, i: usize) {
        if let Some(mut c) = self.running.0.get_mut(i).and_then(Option::take) {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn done(&mut self, what: &str) {
        self.step = self.step.saturating_add(1);
        println!("  ok  {}. {what}", self.step);
    }
    fn until<T>(&mut self, what: &str, secs: u64, f: impl Fn(&Self) -> Option<T>) -> Res<T> {
        let begin = Instant::now();
        loop {
            if let Some(v) = f(self) {
                return Ok(v);
            }
            if begin.elapsed() > Duration::from_secs(secs) {
                return Err(format!("waited {secs} s in vain: {what}"));
            }
            for (i, c) in self.running.0.iter_mut().enumerate() {
                if let Some(Ok(Some(code))) = c.as_mut().map(|c| c.try_wait()) {
                    return Err(format!("node {} ended by itself ({code})", i.saturating_add(1)));
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    fn height(&self, i: usize) -> Option<u64> {
        self.status(i).map(|s| s.height)
    }
    fn balance(&self, i: usize, who: &KeyPair) -> Option<u64> {
        let path = format!("/v1/address/{}/notes?limit=200", who.address());
        let n: Notes = self.api(i).ok()?.get(&path).ok()?;
        Some(n.notes.iter().fold(0, |t, n| t.saturating_add(n.value.0)))
    }
    /// Pay through node `i`; returns how long it took to be final.
    fn pay(&self, i: usize, from: &KeyPair, to: &KeyPair, micro: u64) -> Res<Duration> {
        let begin = Instant::now();
        let c = self.api(i)?;
        let w = Wallet {
            client: &c,
            owner: from,
        };
        let tx = w.payment(to.commit(), Amount::from_micro(micro).map_err(text)?)?;
        let s = submit_and_wait(&c, &tx.to_bytes(), Duration::from_secs(120))?;
        match s.state {
            TxState::Final => Ok(begin.elapsed()),
            other => Err(format!("a payment is {other:?}: {}", s.reason.unwrap_or_default())),
        }
    }
    /// Everything the event feed of node `i` still has.
    fn watched(&self, i: usize) -> Res<Vec<EventKind>> {
        let e: Events = self.api(i)?.get("/v1/events").map_err(text)?;
        Ok(e.events.into_iter().map(|e| e.what).collect())
    }
    fn block(&self, i: usize, h: u64) -> Option<Block> {
        self.api(i).ok()?.get(&format!("/v1/block/{h}")).ok()
    }
}

fn person() -> Res<KeyPair> {
    let mut s = [0u8; 32];
    getrandom::fill(&mut s).map_err(text)?;
    KeyPair::from_seed(&s, KeyRole::Wallet).map_err(text)
}

pub fn run(root: &Path, epoch: u64, port: u16) -> Res {
    let begin = Instant::now();
    println!("Seven validators as seven programs on this computer.");
    let made = prepare(root, 7, epoch, port)?;
    let mut c = Check {
        made,
        running: Children(vec![]),
        step: 0,
    };
    let r = scenario(&mut c, root);
    drop(c);
    match r {
        Ok(()) => {
            println!("PASSED in {} s", begin.elapsed().as_secs());
            // Its keys and coins are worth nothing to anyone.
            let _ = std::fs::remove_dir_all(root);
            Ok(())
        }
        Err(e) => {
            println!("FAILED: {e}");
            Err(format!("the logs are in {}", root.display()))
        }
    }
}

const COIN: u64 = 1_000_000;

fn scenario(c: &mut Check, root: &Path) -> Res {
    for i in 0..7 {
        c.start(i)?;
    }
    c.until("every node is linked to the six others", 120, |c| {
        (0..7).all(|i| c.status(i).is_some_and(|s| s.peers == 6)).then_some(())
    })?;
    c.done("all seven are linked to each other");

    let (ann, bob) = (person()?, person()?);
    let genesis = c.status(0).ok_or("node 1 does not answer")?.genesis;
    let genesis = GenesisHash::from_str(&genesis).map_err(text)?;
    let gift = Payload::Faucet {
        to: ann.commit(),
        amount: Amount::from_micro(100 * COIN).map_err(text)?,
        nonce: 0,
    };
    let mut tx = Tx::new(genesis, gift, vec![], vec![], Amount::ZERO, 0);
    tx.sign(&ann).map_err(text)?;
    let s = submit_and_wait(&c.api(0)?, &tx.to_bytes(), Duration::from_secs(120))?;
    if s.state != TxState::Final {
        return Err(format!("the first coins were not issued: {:?}", s.reason));
    }
    let took = c.pay(3, &ann, &bob, 40 * COIN)?;
    c.until("all seven show the payment", 30, |c| {
        (0..7).all(|i| c.balance(i, &bob) == Some(40 * COIN)).then_some(())
    })?;
    c.done(&format!("a payment is final on all seven ({} ms)", took.as_millis()));

    let seen = c.watched(3)?;
    let handed = seen.iter().find_map(|e| match e {
        EventKind::TxHanded { tx, .. } => Some(tx.clone()),
        _ => None,
    });
    let handed = handed.ok_or("the event feed does not show the payment leaving")?;
    let ended = seen.iter().any(|e| {
        matches!(e, EventKind::Final { txs, took_ms: Some(_), .. } if txs.contains(&handed))
            || matches!(e, EventKind::TxPaid { tx, .. } if *tx == handed)
    });
    let votes = seen.iter().filter(|e| matches!(e, EventKind::Vote { .. })).count();
    let quorum = seen.iter().any(|e| matches!(e, EventKind::Quorum { .. }));
    if !ended || votes == 0 || !quorum {
        return Err(format!("the event feed is not complete: {seen:?}"));
    }
    if format!("{:?}", c.watched(5)?).contains(&handed) {
        return Err("a node names a payment that was handed in at another one".into());
    }
    c.done(&format!(
        "the payer's node showed it live: handed over, {votes} single votes so far, final; \
         no other node knows where it came from"
    ));

    let (mut hers, mut his) = (Secret::new()?, Secret::new()?);
    let begin = Instant::now();
    private_check::enter(&c.api(1)?, &ann, &hers, &hers, 10 * COIN)?;
    hers.sync(&c.api(2)?)?;
    hers.pay(&c.api(3)?, &his, 4 * COIN)?;
    hers.sync(&c.api(4)?)?;
    his.sync(&c.api(5)?)?;
    if hers.balance()? != 6 * COIN - private_check::FEE || his.balance()? != 4 * COIN {
        return Err("private balances are wrong".into());
    }
    c.done(&format!(
        "money went into the private pool and from one to another in it, both final ({} ms, \
         proofs included)",
        begin.elapsed().as_millis()
    ));

    c.kill(5);
    c.kill(6);
    let took = c.pay(1, &ann, &bob, 5 * COIN)?;
    c.done(&format!("two killed: payments still become final ({} ms)", took.as_millis()));

    c.kill(4);
    std::thread::sleep(Duration::from_secs(4));
    let stuck = c.height(0).ok_or("node 1 does not answer")?;
    let api = c.api(0)?;
    let waits = Wallet {
        client: &api,
        owner: &ann,
    }
    .payment(bob.commit(), Amount::from_micro(3 * COIN).map_err(text)?)?;
    let body = format!("{{\"raw\":\"{}\"}}", hex::encode(waits.to_bytes()));
    let s: Submitted = api.post("/v1/tx", &body).map_err(text)?;
    std::thread::sleep(Duration::from_secs(12));
    let still = (0..4).all(|i| c.height(i).is_some_and(|h| h <= stuck));
    if s.state != TxState::Pending || !still {
        return Err("three were killed and something became final all the same".into());
    }
    c.done("three killed: nothing becomes final, the payment waits");

    c.start(4)?;
    let begin = Instant::now();
    let s = submit_and_wait(&api, &waits.to_bytes(), Duration::from_secs(120))?;
    if s.state != TxState::Final {
        return Err(format!("the waiting payment did not go through: {:?}", s.state));
    }
    c.done(&format!(
        "one is back: the waiting payment is final ({} ms after its start)",
        begin.elapsed().as_millis()
    ));

    c.start(5)?;
    c.start(6)?;
    newcomer(c, root)?;
    let (h, want) = c.until("everyone has caught up", 120, |c| {
        let h = (0..7).filter_map(|i| c.height(i)).max().filter(|h| *h > 0)?;
        let all: Option<Vec<Block>> = (0..8).map(|i| c.block(i, h)).collect();
        let all = all?;
        let first = all.first()?;
        all.iter()
            .all(|b| (&b.hash, &b.state_root) == (&first.hash, &first.state_root))
            .then(|| (h, first.state_root.clone()))
    })?;
    if c.balance(7, &bob) != Some(48 * COIN) {
        return Err("the new node shows another balance".into());
    }
    let root_hash = Hash32::from_str(&want).map_err(text)?;
    c.done(&format!(
        "a new node with nothing copied everything; all eight have state {root_hash} at block {h}"
    ));

    // The payee asks the new node only, which has checked every proof.
    his.sync(&c.api(7)?)?;
    his.leave(&c.api(7)?, &bob, 3 * COIN)?;
    c.until("the private money is public again", 30, |c| {
        (c.balance(7, &bob) == Some(51 * COIN)).then_some(())
    })?;
    let s: Supply = c.api(7)?.get("/v1/supply").map_err(text)?;
    let left = 10 * COIN - 3 * COIN - 2 * private_check::FEE;
    if s.in_private_pool.0 != left {
        return Err(format!("the pool holds {} instead of {left}", s.in_private_pool.0));
    }
    if !c.watched(7)?.iter().any(|e| matches!(e, EventKind::Vote { .. })) {
        return Err("a node without a vote does not hear the votes live".into());
    }
    c.done("the payee took private money out again through the new node, which heard the votes live");

    let s: Supply = c.api(7)?.get("/v1/supply").map_err(text)?;
    let v: Validators = c.api(7)?.get("/v1/validators").map_err(text)?;
    if !s.balanced || v.validators.iter().any(|v| v.banned) {
        return Err("the coins do not add up, or an honest validator was punished".into());
    }
    c.done("every coin is accounted for and no honest validator was punished");
    Ok(())
}

/// A follower that has the genesis file and one address, nothing else.
fn newcomer(c: &mut Check, root: &Path) -> Res {
    let first = c.made.first().ok_or("no nodes")?;
    let seed: Peers = c.api(1)?.get("/v1/peers").map_err(text)?;
    let dir = root.join("newcomer");
    keys::private_dir(&dir).map_err(text)?;
    let pass = dir.join("passphrase");
    keys::write_private(&pass, b"only for this check").map_err(text)?;
    let from = PassphraseSource {
        file: Some(pass.clone()),
        ..PassphraseSource::default()
    };
    keys::create(&dir, &Secrets::new(false).map_err(text)?, &from).map_err(text)?;
    std::fs::copy(first.dir.join(GENESIS), dir.join(GENESIS)).map_err(text)?;
    let port = first.api.port().saturating_add(7);
    let mut cfg = Config::load(&first.dir)?;
    cfg.api.listen = local(port);
    cfg.network.listen = vec![local(port.saturating_add(1000))];
    cfg.network.seeds = vec![seed.me.ok_or("node 2 does not say where it is")?];
    std::fs::write(dir.join(FILE), cfg.to_text()?).map_err(text)?;
    c.made.push(Made {
        dir,
        pass,
        api: local(port),
    });
    c.start(7)
}
