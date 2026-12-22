#![allow(dead_code)]
use bhram_core::keys::{KeyPair, KeyRole};
use bhram_core::OwnerCommit;
use bhram_selfname::circuit::Statement;
use bhram_selfname::error::Result;
use bhram_selfname::hash::Digest;
use bhram_selfname::note::{NoteRecord, PAIRS};
use bhram_selfname::proof::Proof;
use bhram_selfname::rules;
use bhram_selfname::state::State;
use bhram_selfname::state::{Funding, Host, ProofCheck};
use bhram_selfname::wallet::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

/// Deterministic stand-in for the operating system's random generator.
pub struct Rng(pub u64);

/// Key pairs are slow to make. Long runs take them in turn from a few;
/// nothing they test depends on a key being new.
fn some_key(n: u64) -> Arc<KeyPair> {
    static KEYS: OnceLock<Vec<Arc<KeyPair>>> = OnceLock::new();
    let all = KEYS.get_or_init(|| (0..32).map(|i| new_key(&[i; 32])).collect());
    all[(n % 32) as usize].clone()
}
fn new_key(seed: &[u8; 32]) -> Arc<KeyPair> {
    Arc::new(KeyPair::from_seed(seed, KeyRole::Wallet).unwrap())
}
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
    pub fn fresh(&mut self) -> Fresh {
        Fresh {
            x0: self.x0(),
            tap_key: some_key(self.next()),
            refund_owner: self.digest(),
        }
    }
    /// As a wallet does it, with a new key pair.
    pub fn really_fresh(&mut self) -> Fresh {
        let seed = self.digest();
        Fresh {
            tap_key: new_key(&seed),
            ..self.fresh()
        }
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

pub fn who(n: u8) -> OwnerCommit {
    OwnerCommit([n; 32])
}

#[derive(Default)]
pub struct TestHost {
    pub genesis: [u8; 32],
    /// Who signed the transaction being applied.
    pub signer: Option<OwnerCommit>,
    pub no_hardware: BTreeSet<OwnerCommit>,
    pub taken: u128,
    pub paid: BTreeMap<OwnerCommit, u128>,
    /// What the pool was told to pay in: owner, value, blinding.
    pub refunds: Vec<(Digest, u64, [u8; 24])>,
    pub burned: u128,
    pub insurance: u64,
}
impl Host for TestHost {
    fn genesis(&self) -> [u8; 32] {
        self.genesis
    }
    fn signed_by(&self, who: &OwnerCommit) -> bool {
        self.signer == Some(*who)
    }
    fn hardware_bound(&self, owner: &OwnerCommit) -> bool {
        !self.no_hardware.contains(owner)
    }
    fn take(&mut self, _: Funding, amount: u64) -> Result<()> {
        self.taken += u128::from(amount);
        Ok(())
    }
    fn pay(&mut self, to: &OwnerCommit, amount: u64) {
        *self.paid.entry(*to).or_default() += u128::from(amount);
    }
    fn refund_to_pool(&mut self, owner: &Digest, amount: u64, blinding: &[u8; 24]) {
        self.refunds.push((*owner, amount, *blinding));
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
        self.paid.values().sum::<u128>()
            + self.refunds.iter().map(|r| u128::from(r.1)).sum::<u128>()
            + self.burned
            + u128::from(self.insurance)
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

/// Stands for the finality certificate: notes on chain and since when.
#[derive(Default)]
pub struct Final(pub BTreeMap<Digest, u64>);
impl Anchor for Final {
    fn issued_ms(&self, record: &NoteRecord, _: &[u8]) -> Result<u64> {
        self.0
            .get(&record.id())
            .copied()
            .ok_or(bhram_selfname::Error::Rule("not final"))
    }
}

/// Hardware that remembers.
#[derive(Default, Clone)]
pub struct Chip(pub Digest);
impl Guard for Chip {
    fn head(&self) -> Digest {
        self.0
    }
    fn advance(&mut self, from: &Digest, to: Digest) -> Result<()> {
        if self.0 != *from {
            return Err(bhram_selfname::Error::Storage);
        }
        self.0 = to;
        Ok(())
    }
}

/// Hardware keys that work once, as Android's.
#[derive(Default, Clone)]
pub struct Keystore(pub BTreeSet<Digest>);
impl OneUseKeys for Keystore {
    fn make(&mut self, name: &Digest) -> Result<()> {
        self.0.insert(*name);
        Ok(())
    }
    fn use_up(&mut self, name: &Digest) -> Result<()> {
        if self.0.remove(name) {
            Ok(())
        } else {
            Err(bhram_selfname::Error::Spent)
        }
    }
}

pub const HOUR: u64 = 3_600_000;
pub const COIN: u64 = bhram_core::params::MICRO_PER_BHRAM;

/// A ledger with some mature bonds, time already past the seven days.
pub struct World {
    pub rng: Rng,
    pub host: TestHost,
    pub state: State<NoProofs>,
    pub now: u64,
    /// Give every note a key pair of its own, as wallets do.
    pub new_keys: bool,
}
pub type Wallet = Payer<MemStore, Chip>;
impl World {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng(seed),
            host: TestHost::default(),
            state: State::new(rules::Params::V1, NoProofs),
            now: 1_000 * HOUR,
            new_keys: false,
        }
    }
    /// The same with a bond tree of `2^depth` places.
    pub fn small(seed: u64, depth: usize) -> Self {
        let mut w = Self::new(seed);
        w.state = State::with_depth(rules::Params::V1, NoProofs, depth);
        w
    }
    pub fn wallet(&mut self) -> Wallet {
        Payer {
            s: self.rng.digest(),
            journal: MemStore::default(),
            guard: Chip::default(),
            vault: Vault::default(),
        }
    }
    pub fn bonded(&mut self) -> Wallet {
        let w = self.wallet();
        let owner = OwnerCommit(self.rng.digest());
        self.host.signer = Some(owner);
        self.state
            .deposit(
                &mut self.host,
                bhram_selfname::hash::bond_id(&w.s),
                owner,
                self.now,
            )
            .unwrap();
        self.pass(7 * 24 * HOUR);
        w
    }
    /// Time passes, a block a minute at most.
    pub fn pass(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + (ms / 50).max(60_000)).min(end);
            self.tick();
        }
    }
    pub fn tick(&mut self) {
        self.state.tick(&mut self.host, self.now);
        self.audit();
    }
    pub fn audit(&self) {
        assert_eq!(self.state.balance, self.state.held());
        assert_eq!(self.host.taken, self.host.out() + self.state.held());
    }
    pub fn try_arm<G: Lock<MemStore>>(
        &mut self,
        w: &mut Payer<MemStore, G>,
        value: u64,
        slot: u32,
    ) -> Result<NoteRecord> {
        let root = self.state.root();
        self.arm_under(w, value, slot, root)
    }
    pub fn arm_under<G: Lock<MemStore>>(
        &mut self,
        w: &mut Payer<MemStore, G>,
        value: u64,
        slot: u32,
        bond_root: Digest,
    ) -> Result<NoteRecord> {
        let fresh = if self.new_keys {
            self.rng.really_fresh()
        } else {
            self.rng.fresh()
        };
        let record = w.prepare(value, (rules::epoch_of(self.now), slot), fresh)?;
        let arming = Arming {
            record: record.clone(),
            bond_root,
            proof: Proof(Vec::new()),
        };
        self.state.arm(&mut self.host, &arming, self.now)?;
        Ok(record)
    }
    pub fn arm<G: Lock<MemStore>>(
        &mut self,
        w: &mut Payer<MemStore, G>,
        value: u64,
        slot: u32,
    ) -> NoteRecord {
        self.try_arm(w, value, slot).unwrap()
    }
    pub fn request(&mut self, payee: OwnerCommit) -> bhram_selfname::note::Request {
        bhram_selfname::note::Request {
            payee,
            nonce: self.rng.digest(),
            time_ms: self.now,
        }
    }
    pub fn claim(
        &mut self,
        signer: OwnerCommit,
        id: &Digest,
        req: &bhram_selfname::note::Request,
        tap: &bhram_selfname::note::Tap,
    ) -> Result<()> {
        self.host.signer = Some(signer);
        let r = self.state.claim(&mut self.host, id, req, tap, self.now);
        self.audit();
        r
    }
    pub fn paid(&self, who: OwnerCommit) -> u64 {
        self.host.paid.get(&who).copied().unwrap_or(0) as u64
    }
}

/// What a cheat makes on purpose: another device with the same secrets, a
/// journal without a word about earlier payments, and hardware that has
/// seen nothing. It takes every note for one of its own.
pub fn copy_of(w: &Wallet) -> Wallet {
    let mut copy = Payer {
        s: w.s,
        journal: MemStore::default(),
        guard: Chip::default(),
        vault: clone_vault(&w.vault),
    };
    for note in copy.vault.0.keys() {
        copy.guard.mint(&mut copy.journal, note).unwrap();
    }
    copy
}
pub fn clone_vault(v: &Vault) -> Vault {
    Vault(v.0.iter().map(|(k, n)| (*k, n.clone())).collect())
}
