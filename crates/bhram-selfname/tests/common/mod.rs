#![allow(dead_code)]
use bhram_core::OwnerCommit;
use bhram_selfname::circuit::Statement;
use bhram_selfname::error::Result;
use bhram_selfname::hash::Digest;
use bhram_selfname::note::{NoteRecord, PAIRS};
use bhram_selfname::proof::Proof;
use bhram_selfname::state::{Funding, Host, ProofCheck};
use bhram_selfname::wallet::Anchor;
use std::collections::{BTreeMap, BTreeSet};

/// Deterministic stand-in for the operating system's random generator.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn digest(&mut self) -> Digest {
        let mut d = [0u8; 32];
        for c in d.chunks_mut(8) {
            c.copy_from_slice(&self.next().to_le_bytes());
        }
        d
    }
    pub fn x0(&mut self) -> Vec<Digest> {
        (0..PAIRS).map(|_| self.digest()).collect()
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

pub fn who(n: u8) -> OwnerCommit {
    OwnerCommit([n; 32])
}
pub fn who_digest(d: &Digest) -> OwnerCommit {
    OwnerCommit(*d)
}

#[derive(Default)]
pub struct TestHost {
    pub genesis: [u8; 32],
    pub signers: BTreeSet<OwnerCommit>,
    pub taken: u128,
    pub paid: BTreeMap<OwnerCommit, u128>,
    pub pooled: u128,
    pub burned: u128,
    pub insurance: u64,
}
impl Host for TestHost {
    fn genesis(&self) -> [u8; 32] {
        self.genesis
    }
    fn signed_by(&self, who: &OwnerCommit) -> bool {
        self.signers.contains(who)
    }
    fn take(&mut self, _: Funding, amount: u64) -> Result<()> {
        self.taken += u128::from(amount);
        Ok(())
    }
    fn pay(&mut self, to: &OwnerCommit, amount: u64) {
        *self.paid.entry(*to).or_default() += u128::from(amount);
    }
    fn to_pool(&mut self, _: &Digest, amount: u64) {
        self.pooled += u128::from(amount);
    }
    fn burn(&mut self, amount: u64) {
        self.burned += u128::from(amount);
    }
    fn to_insurance(&mut self, amount: u64) {
        self.insurance += amount;
    }
    fn insurance(&self) -> u64 {
        self.insurance
    }
}
impl TestHost {
    pub fn out(&self) -> u128 {
        self.paid.values().sum::<u128>() + self.pooled + self.burned + u128::from(self.insurance)
    }
}

/// Accepts every arming proof. Only for tests of storage, claims and
/// money, which do not depend on the proof; the proof has its own tests.
pub struct NoProofs;
impl ProofCheck for NoProofs {
    fn check(&self, _: &Statement, _: &Proof) -> Result<()> {
        Ok(())
    }
}

/// Stands for the finality certificate: the note ids final on chain.
#[derive(Default)]
pub struct Final(pub BTreeSet<Digest>);
impl Anchor for Final {
    fn check(&self, record: &NoteRecord, _: &[u8]) -> Result<()> {
        if self.0.contains(&record.id()) {
            Ok(())
        } else {
            Err(bhram_selfname::Error::Rule("not final"))
        }
    }
}
