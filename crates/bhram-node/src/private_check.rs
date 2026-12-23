//! The private part of `bhram devnet --check`: a payer and a payee who
//! know nothing but what the nodes' API tells them, and believe none of
//! it without proof.
use crate::bonding::{submit_and_wait, Wallet};
use crate::client::Client;
use bhram_core::{
    Amount, Block, Commit, Decode, Encode, GenesisHash, KeyPair, Mnemonic, Tx,
    TxOut,
};
use bhram_ledger::ModuleId;
use bhram_private::body::MIN_POOL_FEE_MICRO;
use bhram_private::state::{meta_key, Meta};
use bhram_private::{shield, Compact, PoolWallet, SpendingKey, Terms};
use bhram_rpc::{ModuleProof, PrivateFeed, Status, TxState};
use std::collections::BTreeSet;
use std::str::FromStr;
use std::time::Duration;

type Res<T = ()> = Result<T, String>;
fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn random() -> Res<[u8; 32]> {
    let mut b = [0u8; 32];
    bhram_random::fill(&mut b).map_err(text)?;
    Ok(b)
}
fn amount(micro: u64) -> Res<Amount> {
    Amount::from_micro(micro).map_err(text)
}

pub const FEE: u64 = MIN_POOL_FEE_MICRO;

pub struct Secret {
    key: SpendingKey,
    wallet: PoolWallet,
}
impl Secret {
    pub fn new() -> Res<Self> {
        let words = Mnemonic::from_entropy(&random()?).map_err(text)?;
        let key = SpendingKey::from_mnemonic(&words, "", 0);
        let wallet = PoolWallet::for_new_keys(key.viewing_key().clone());
        Ok(Self { key, wallet })
    }
    pub fn balance(&self) -> Res<u64> {
        self.wallet.balance().map(|a| a.micro()).map_err(text)
    }

    /// Read on in the list of private payments until it is exactly what
    /// the chain's own record says, proved up to a block's state root.
    pub fn sync(&mut self, c: &Client) -> Res {
        for _ in 0..60 {
            let mut w = self.wallet.clone();
            loop {
                let path = format!("/v1/private/feed?after={}&limit=50", w.payments());
                let page: PrivateFeed = c.get(&path).map_err(text)?;
                for i in &page.items {
                    let raw = hex::decode(&i.raw).map_err(text)?;
                    w.apply_compact(&Compact::from_bytes(&raw).map_err(text)?);
                }
                if page.items.is_empty() {
                    break;
                }
            }
            if w.settle(&record(c)?) {
                self.wallet = w;
                return Ok(());
            }
            // A payment became final between the two questions.
            std::thread::sleep(Duration::from_millis(500));
        }
        Err("the list of private payments does not match the chain's record".into())
    }

    /// Notes worth that much. What just came in can be spent about a minute
    /// later, and on a quiet network every block takes a minute.
    fn notes(&mut self, c: &Client, micro: u64) -> Res<Vec<[u8; 32]>> {
        for _ in 0..90 {
            self.sync(c)?;
            if let Some(n) = self.wallet.choose(amount(micro)?, &BTreeSet::new()) {
                return Ok(n.iter().map(|n| n.nullifier).collect());
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        Err("no private notes worth that much".into())
    }
    /// Privately to someone else.
    pub fn pay(&mut self, c: &Client, to: &Secret, micro: u64) -> Res {
        let notes = self.notes(c, micro.saturating_add(FEE))?;
        let terms = terms(c)?;
        let to = to.key.address();
        let tx = self
            .wallet
            .transfer(&self.key, &terms, &to, amount(micro)?, &notes, &random()?)
            .map_err(text)?;
        if !tx.inputs.is_empty() || !tx.outputs.is_empty() || !tx.signers.is_empty() {
            return Err("a private payment shows who takes part in it".into());
        }
        send(c, &tx)
    }
    /// Out of the pool, to an ordinary address.
    pub fn leave(&mut self, c: &Client, to: &KeyPair, micro: u64) -> Res {
        let notes = self.notes(c, micro.saturating_add(FEE))?;
        let out = TxOut {
            value: amount(micro)?,
            owner: to.commit(),
            lock: None,
        };
        let tx = self
            .wallet
            .unshield(&self.key, &terms(c)?, vec![out], &notes, &random()?)
            .map_err(text)?;
        send(c, &tx)
    }
}

/// Ordinary coins of `from` into the pool, for `to`.
pub fn enter(c: &Client, from: &KeyPair, by: &Secret, to: &Secret, micro: u64) -> Res {
    let need = micro.saturating_add(FEE);
    let w = Wallet {
        client: c,
        owner: from,
    };
    let (inputs, total) = w.coins(need)?;
    let change = total.saturating_sub(need);
    let mut outputs = Vec::new();
    if change > 0 {
        outputs.push(TxOut {
            value: amount(change)?,
            owner: from.commit(),
            lock: None,
        });
    }
    let to = to.key.address();
    let mut tx = shield(
        &by.key,
        &terms(c)?,
        inputs,
        outputs,
        &to,
        amount(micro)?,
        &random()?,
    )
    .map_err(text)?;
    tx.sign(from).map_err(text)?;
    send(c, &tx)
}

fn terms(c: &Client) -> Res<Terms> {
    let s: Status = c.get("/v1/status").map_err(text)?;
    let network = GenesisHash::from_str(&s.genesis).map_err(text)?;
    Ok(Terms::at(network, amount(FEE)?, s.block_time_ms))
}
fn send(c: &Client, tx: &Tx) -> Res {
    let s = submit_and_wait(c, &tx.to_bytes(), Duration::from_secs(180))?;
    match s.state {
        TxState::Final => Ok(()),
        other => Err(format!(
            "a private payment is {other:?}: {}",
            s.reason.unwrap_or_default()
        )),
    }
}

/// The pool's record, proved against the state root of a block that a
/// certificate exists for.
fn record(c: &Client) -> Res<Meta> {
    let path = format!("/v1/module/{}/record/{}/proof", ModuleId::PrivatePool as u8, meta_key());
    let p: ModuleProof = c.get(&path).map_err(text)?;
    let b: bhram_rpc::Block = c.get(&format!("/v1/block/{}", p.height)).map_err(text)?;
    let block = Block::from_bytes(&hex::decode(&b.raw).map_err(text)?).map_err(text)?;
    let commit = b.commit.ok_or("a recent block without its certificate")?;
    let commit = Commit::from_bytes(&hex::decode(commit).map_err(text)?).map_err(text)?;
    if commit.block != block.hash() {
        return Err("a certificate for another block".into());
    }
    let proof = bhram_ledger::ModuleProof::from_bytes(&hex::decode(&p.raw).map_err(text)?)
        .map_err(text)?;
    let value = proof.verify(&block.header.state_root).map_err(text)?;
    if proof.key != meta_key() || proof.module != ModuleId::PrivatePool {
        return Err("a proof about something else".into());
    }
    Meta::from_bytes(value).map_err(text)
}
