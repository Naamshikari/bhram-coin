//! Checking blocks without trusting the node that sends them.
//!
//! The wallet knows the genesis hash. From there it only accepts a block if
//! more than two thirds of a validator set it already accepted signed it. A
//! certified header names the set after it, and that set is accepted too.
//! Sets change, so it looks for the last block of a set between what it
//! knows and what it wants, near the middle: usually most of a newer set was
//! already in the old one, and many changes can be skipped at once.
//!
//! Nodes may drop the signatures of old blocks, except those of the last
//! block of each set. A block without them is shown by its place under the
//! state root of a newer, certified block.
use crate::error::{Result, WalletError};
use bhram_core::{Block, Commit, Decode, Encode, GenesisHash, Hash32};
use bhram_ledger::{BlockProof, Genesis, ValidatorSet};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const KEEP: usize = 32;

/// The raw material, straight from a node.
#[allow(async_fn_in_trait)]
pub trait Blocks {
    /// Block bytes and, if the node still has it, the commit that finalised
    /// it.
    async fn block(&self, height: u64) -> Result<(Vec<u8>, Option<Vec<u8>>)>;
    /// `BlockProof` bytes for a block of a finished epoch, and the height
    /// of the block whose state root they lead to.
    async fn block_proof(&self, height: u64) -> Result<(u64, Vec<u8>)>;
    /// The set that decides `height`.
    async fn validators(&self, height: u64) -> Result<Vec<u8>>;
    async fn genesis(&self) -> Result<Vec<u8>>;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// height -> set that decides it, hex.
    sets: BTreeMap<u64, String>,
}

/// `sets` are verdicts kept between starts: "this set decides from this
/// height on". They hold for one network; a file of another network gives
/// sets whose signatures do not count here, because every vote names the
/// genesis hash that is checked against `genesis`.
pub struct Light { genesis: GenesisHash, sets: BTreeMap<u64, ValidatorSet> }

fn bad(why: &str) -> WalletError { WalletError::BadNode(why.into()) }

fn parse_set(b: &[u8]) -> Result<ValidatorSet> {
    ValidatorSet::from_bytes(b).map_err(|_| bad("a validator list that cannot be read"))
}

/// Hashes of the sets a node claims for some heights. Used only to find
/// where to look.
#[derive(Default)]
struct Claimed(BTreeMap<u64, Hash32>);
impl Claimed {
    async fn at(&mut self, src: &impl Blocks, h: u64) -> Result<Hash32> {
        if let Some(x) = self.0.get(&h) { return Ok(*x); }
        let x = parse_set(&src.validators(h).await?)?.hash();
        self.0.insert(h, x);
        Ok(x)
    }
    /// The last block of some set, in `from..to`, near the middle.
    async fn end_between(&mut self, src: &impl Blocks, from: u64, to: u64) -> Result<u64> {
        let mid = from.saturating_add(to.saturating_sub(from).div_euclid(2));
        let (a, m, z) = (self.at(src, from).await?, self.at(src, mid).await?, self.at(src, to).await?);
        // `low` and `high` always have different sets.
        let (mut low, mut high) = if m != z { (mid, to) } else if a != m { (from, mid) }
            else { return Err(bad("a block without enough signatures")) };
        while high.saturating_sub(low) > 1 {
            let x = low.saturating_add(high.saturating_sub(low).div_euclid(2));
            if self.at(src, x).await? == self.at(src, low).await? { low = x; } else { high = x; }
        }
        Ok(low)
    }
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

    /// No block was ever proven to this wallet.
    pub fn is_new(&self) -> bool { self.sets.is_empty() }

    async fn start(&mut self, src: &impl Blocks) -> Result<()> {
        if self.sets.contains_key(&1) { return Ok(()); }
        let g = Genesis::from_bytes(&src.genesis().await?).map_err(|_| bad("a genesis file that cannot be read"))?;
        if g.hash() != self.genesis { return Err(WalletError::WrongNetwork(g.hash().to_string())); }
        // The hash above covers the whole file. The founding validators do not
        // depend on its modules, whose code a wallet does not carry.
        let l = bhram_ledger::Ledger::genesis(&Genesis { modules: Vec::new(), ..g }).map_err(|_| bad("an impossible genesis file"))?;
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

    async fn fetch(&self, src: &impl Blocks, height: u64) -> Result<(Block, Option<Commit>)> {
        let (b, c) = src.block(height).await?;
        let b = Block::from_bytes(&b).map_err(|_| bad("a block that cannot be read"))?;
        let c = c.map(|c| Commit::from_bytes(&c).map_err(|_| bad("a commit that cannot be read"))).transpose()?;
        if b.header.height != height || b.header.genesis != self.genesis
            || c.as_ref().is_some_and(|c| c.height != height || c.block != b.hash()) {
            return Err(bad("a different block than asked for"));
        }
        // Signatures cover the header; this ties the transactions to it.
        b.check_shape().map_err(|_| bad("a block whose contents do not match its header"))?;
        Ok((b, c))
    }

    /// What the node says about a block's time. Proven by nobody.
    pub async fn time_of(&self, src: &impl Blocks, height: u64) -> Result<u64> {
        Ok(self.fetch(src, height).await?.0.header.time_ms)
    }

    /// The block at `height`, proven final.
    pub async fn block(&mut self, src: &impl Blocks, height: u64) -> Result<Block> {
        let (b, c) = self.fetch(src, height).await?;
        if let Some(c) = c {
            if let Some(set) = self.set_of(height) {
                if set.verify_commit(&self.genesis, &c).is_ok() { return Ok(b); }
            }
            return self.certified(src, height).await.map(|(b, _)| b);
        }
        let (at, p) = src.block_proof(height).await?;
        let p = BlockProof::from_bytes(&p).map_err(|_| bad("a proof that cannot be read"))?;
        let root = self.certified(src, at).await?.0.header.state_root;
        if p.height != height || p.verify(&root).map_err(|_| bad("a proof that proves nothing"))? != b.hash() {
            return Err(bad("an old block that is not part of the chain"));
        }
        Ok(b)
    }

    /// The same with the commit that proves it. Not for old blocks.
    pub async fn certified(&mut self, src: &impl Blocks, height: u64) -> Result<(Block, Commit)> {
        self.start(src).await?;
        let mut seen = Claimed::default();
        let mut want = vec![height];
        let mut proven = BTreeSet::new();
        // Every round proves the lowest wanted block or adds a lower one.
        for _ in 0..4096 {
            let Some(h) = want.last().copied() else { break };
            let (from, set) = self.sets.range(..=h).next_back().map(|(h, s)| (*h, s.clone()))
                .ok_or_else(|| bad("block 0 does not exist"))?;
            let (b, c) = self.fetch(src, h).await?;
            let c = c.ok_or_else(|| bad("a block without its signatures"))?;
            if set.verify_commit(&self.genesis, &c).is_ok() {
                want.pop();
                proven.insert(h);
                let next = b.header.next_validators;
                if want.is_empty() { return Ok((b, c)); }
                if next != set.hash() {
                    let after = h.saturating_add(1);
                    let new = parse_set(&src.validators(after).await?)?;
                    if new.hash() != next { return Err(bad("validators the block before does not name")); }
                    self.remember(after, new);
                } else { self.remember(h, set); }
                continue;
            }
            // Someone else signed. Whoever it was, a set ends before.
            let end = seen.end_between(src, from, h).await?;
            // A proven one led nowhere: the change is made up.
            if want.contains(&end) || proven.contains(&end) { return Err(bad("a change of validators nobody vouches for")); }
            want.push(end);
        }
        Err(bad("too many changes of validators"))
    }

    /// The set known to have decided `height`, after `block` proved it.
    pub fn set_of(&self, height: u64) -> Option<&ValidatorSet> { self.sets.range(..=height).next_back().map(|(_, s)| s) }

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
