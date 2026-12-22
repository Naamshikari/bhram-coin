//! Checking blocks without trusting the node that sends them.
//!
//! The wallet knows the genesis hash. From there it only accepts a block if
//! more than two thirds of a validator set it already accepted signed it,
//! or if a newer set signed it, that set is named by the block before, and
//! more than a third of the weight it already accepted signed too. If the
//! sets differ too much, it steps through the blocks in between.
use crate::error::{Result, WalletError};
use bhram_core::{Block, Commit, Decode, Encode, GenesisHash, OwnerCommit, PublicKeys, Reader};
use bhram_ledger::{Genesis, Member, ValidatorSet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const KEEP: usize = 32;

/// The raw material, straight from a node.
#[allow(async_fn_in_trait)]
pub trait Blocks {
    /// Block bytes and the commit that finalised it.
    async fn block(&self, height: u64) -> Result<(Vec<u8>, Vec<u8>)>;
    /// The set that decides `height`.
    async fn validators(&self, height: u64) -> Result<Vec<u8>>;
    async fn genesis(&self) -> Result<Vec<u8>>;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// height -> set that decides it, hex.
    sets: BTreeMap<u64, String>,
}

pub struct Light { genesis: GenesisHash, sets: BTreeMap<u64, ValidatorSet> }

fn bad(why: &str) -> WalletError { WalletError::BadNode(why.into()) }

pub fn parse_set(b: &[u8]) -> Result<ValidatorSet> {
    let e = |_| bad("a validator list that cannot be read");
    let mut r = Reader::new(b);
    let n = r.length(bhram_core::params::MAX_VALIDATORS, "validators").map_err(e)?;
    let mut m = Vec::new();
    for _ in 0..n {
        m.push(Member { id: OwnerCommit::decode(&mut r).map_err(e)?, keys: PublicKeys::decode(&mut r).map_err(e)?,
            weight: r.u64().map_err(e)? });
    }
    if r.remaining() != 0 { return Err(bad("a validator list that cannot be read")); }
    let set = ValidatorSet::new(m).map_err(|_| bad("an impossible validator list"))?;
    if set.to_bytes() != b { return Err(bad("a validator list in the wrong form")); }
    Ok(set)
}

impl Light {
    pub fn load(genesis: GenesisHash, saved: &str) -> Self {
        // Damaged saved data only means starting from genesis again.
        let s: Saved = serde_json::from_str(saved).unwrap_or_default();
        let sets = s.sets.iter().filter_map(|(h, b)|
            Some((*h, parse_set(&hex::decode(b).ok()?).ok()?))).collect();
        Self { genesis, sets }
    }

    pub fn save(&self) -> String {
        let sets = self.sets.iter().map(|(h, s)| (*h, hex::encode(s.to_bytes()))).collect();
        serde_json::to_string(&Saved { sets }).unwrap_or_default()
    }

    async fn start(&mut self, src: &impl Blocks) -> Result<()> {
        if self.sets.contains_key(&1) { return Ok(()); }
        let g = Genesis::from_bytes(&src.genesis().await?).map_err(|_| bad("a genesis file that cannot be read"))?;
        if g.hash() != self.genesis { return Err(WalletError::WrongNetwork(g.hash().to_string())); }
        let l = bhram_ledger::Ledger::genesis(&g).map_err(|_| bad("an impossible genesis file"))?;
        let set = l.validators_at(1).ok_or(WalletError::Internal("genesis set"))?;
        self.sets.insert(1, (*set).clone());
        Ok(())
    }

    fn remember(&mut self, height: u64, set: ValidatorSet) {
        self.sets.insert(height, set);
        // Keep genesis and the newest; thin out what lies between.
        while self.sets.len() > KEEP {
            let Some(k) = self.sets.keys().copied().filter(|h| *h != 1).step_by(2).next() else { break };
            self.sets.remove(&k);
        }
    }

    async fn fetch(&self, src: &impl Blocks, height: u64) -> Result<(Block, Commit)> {
        let (b, c) = src.block(height).await?;
        let b = Block::from_bytes(&b).map_err(|_| bad("a block that cannot be read"))?;
        let c = Commit::from_bytes(&c).map_err(|_| bad("a commit that cannot be read"))?;
        if b.header.height != height || b.header.genesis != self.genesis || c.height != height || c.block != b.hash() {
            return Err(bad("a different block than asked for"));
        }
        // Signatures cover the header; this ties the transactions to it.
        b.check_shape().map_err(|_| bad("a block whose contents do not match its header"))?;
        Ok((b, c))
    }

    /// The block at `height`, proven final.
    pub async fn block(&mut self, src: &impl Blocks, height: u64) -> Result<Block> {
        self.start(src).await?;
        let mut want = vec![height];
        let mut last = None;
        // Every round either proves the top height or pushes a lower one.
        for _ in 0..4096 {
            let Some(h) = want.last().copied() else { break };
            let (from, set) = self.sets.range(..=h).next_back().map(|(h, s)| (*h, s.clone()))
                .ok_or_else(|| bad("block 0 does not exist"))?;
            let (b, c) = self.fetch(src, h).await?;
            if set.verify_commit(&self.genesis, &c).is_ok() {
                want.pop();
                // A step on the way: start from here next time.
                if !want.is_empty() { self.remember(h, set); }
                last = Some(b);
                continue;
            }
            // Someone else signed: find out who, and whether to believe it.
            let new = parse_set(&src.validators(h).await?)?;
            if new.verify_commit(&self.genesis, &c).is_err() { return Err(bad("a block without enough signatures")); }
            let (before, before_commit) = if h > 1 { self.fetch(src, h.saturating_sub(1)).await? }
                else { return Err(bad("a first block not signed by the genesis validators")) };
            if b.header.parent != before.hash() || before.header.next_validators != new.hash() {
                return Err(bad("validators the block before does not name"));
            }
            let known: u64 = c.sigs.iter().filter_map(|s| set.get(&s.validator)).map(|m| m.weight)
                .fold(0, u64::saturating_add);
            let enough = u128::from(known).saturating_mul(3) > u128::from(set.total());
            if enough || set.verify_commit(&self.genesis, &before_commit).is_ok() {
                self.remember(h, new);
                want.pop();
                last = Some(b);
                continue;
            }
            let mid = from.saturating_add(h.saturating_sub(from).div_euclid(2));
            if mid <= from || mid >= h { return Err(bad("a change of validators nobody vouches for")); }
            want.push(mid);
        }
        last.filter(|b| want.is_empty() && b.header.height == height).ok_or_else(|| bad("too many changes of validators"))
    }

    /// All blocks after `from` up to `to`, newest first: the top one proven
    /// by signatures, the others because each names the one before it.
    pub async fn walk(&mut self, src: &impl Blocks, from: u64, to: u64, mut see: impl FnMut(&Block)) -> Result<()> {
        if to <= from { return Ok(()); }
        let top = self.block(src, to).await?;
        see(&top);
        let mut parent = top.header.parent;
        for h in (from.saturating_add(1)..to).rev() {
            let (b, _) = self.fetch(src, h).await?;
            if b.hash() != parent { return Err(bad("blocks that do not belong together")); }
            see(&b);
            parent = b.header.parent;
        }
        Ok(())
    }
}
