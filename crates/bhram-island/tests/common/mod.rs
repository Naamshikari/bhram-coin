//! A ledger in memory, toy signatures for long runs, disks that fail.
#![allow(dead_code)]
pub mod radio;
use bhram_core::hash::tagged_hash;
use bhram_core::keys::KeyRole;
use bhram_core::{
    Amount, Decode, Encode, GenesisHash, Hash32, HybridSig, KeyPair, OwnerCommit, PublicKeys,
};
use bhram_island::journal::Persist;
use bhram_island::keeper::Keeper;
use bhram_island::module::*;
use bhram_island::*;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const G: GenesisHash = GenesisHash([7; 32]);
pub const BHR: u64 = 1_000_000;
pub const MIN: u64 = 60_000;
pub const HOUR: u64 = 60 * MIN;
pub const DAY: u64 = 24 * HOUR;
pub const T0: u64 = 1_800_000_000_000;
/// The secret of every note in these tests.
pub const OPENING: Hash32 = Hash32([9; 32]);

/// Anybody can forge these; only the simulator's own rules say who signs
/// what. Real signatures are used in tests/real.rs.
#[derive(Clone, Copy, Debug)]
pub struct Toy;
fn toy(keys: &PublicKeys, digest: &[u8; 32]) -> [u8; 32] {
    // First 32 bytes of the Ed25519 key: enough to tell keys apart.
    tagged_hash("toy", &[keys.ed25519(), digest])
}
impl Check for Toy {
    fn check(&self, keys: &PublicKeys, digest: &[u8; 32], sig: &HybridSig) -> bool {
        sig.role() == keys.role() && sig.to_bytes()[1..33] == toy(keys, digest)
    }
}
#[derive(Clone)]
pub struct Key(pub Arc<KeyPair>, pub bool);
impl Key {
    pub fn toy(n: u64) -> Self {
        Self(Arc::new(seeded(n, KeyRole::Wallet)), true)
    }
    pub fn keeper(n: u64) -> Self {
        Self(Arc::new(seeded(n, KeyRole::Validator)), true)
    }
    pub fn real(n: u64) -> Self {
        Self(Arc::new(seeded(n, KeyRole::Wallet)), false)
    }
    pub fn id(&self) -> OwnerCommit {
        self.0.commit()
    }
}
fn seeded(n: u64, role: KeyRole) -> KeyPair {
    KeyPair::from_seed(&tagged_hash("test-key", &[&n.to_le_bytes()]), role).unwrap()
}
impl Sign for Key {
    fn keys(&self) -> &PublicKeys {
        self.0.public()
    }
    fn sign_digest(&self, digest: &[u8; 32]) -> Result<HybridSig> {
        if !self.1 {
            return self.0.sign_digest(digest);
        }
        let (tag, len) = match self.0.public().role() {
            KeyRole::Wallet => (0, HybridSig::WALLET_BYTES),
            KeyRole::Validator => (1, HybridSig::VALIDATOR_BYTES),
        };
        let mut b = vec![0; len];
        b[0] = tag;
        b[1..33].copy_from_slice(&toy(self.0.public(), digest));
        Ok(HybridSig::from_bytes(&b)?)
    }
}

/// A file with `fsync`, and a power cut on demand.
#[derive(Default, Clone)]
pub struct Disk {
    pub bytes: Vec<u8>,
    /// The next write stops after so many bytes and reports an error.
    pub cut: Option<usize>,
    /// The number kept outside of backups.
    pub mark: u64,
}
impl Persist for Disk {
    fn append(&mut self, b: &[u8]) -> Result<()> {
        if let Some(n) = self.cut.take() {
            self.bytes.extend_from_slice(&b[..n.min(b.len())]);
            return Err(Error::Journal("power cut"));
        }
        self.bytes.extend_from_slice(b);
        Ok(())
    }
    fn mark(&mut self, n: u64) -> Result<()> {
        self.mark = n;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Mem {
    pub time_ms: u64,
    pub records: BTreeMap<Hash32, Vec<u8>>,
    pub bucket: u64,
    pub wallets: BTreeMap<OwnerCommit, u64>,
    pub insurance: u64,
    pub burned: u64,
    pub signers: Vec<OwnerCommit>,
    /// The emergency lock holds.
    pub locked: bool,
}
impl Read for Mem {
    fn get(&self, k: &Hash32) -> Option<Vec<u8>> {
        self.records.get(k).cloned()
    }
}
impl Mem {
    fn take(&mut self, a: Amount) -> Result<()> {
        self.bucket = self
            .bucket
            .checked_sub(a.micro())
            .ok_or(Error::Host("bucket is empty".into()))?;
        Ok(())
    }
}
impl Host for Mem {
    fn time_ms(&self) -> u64 {
        self.time_ms
    }
    fn genesis(&self) -> GenesisHash {
        G
    }
    fn signed_by(&self, w: &OwnerCommit) -> bool {
        self.signers.contains(w)
    }
    fn first_from(&self, k: &Hash32) -> Option<(Hash32, Vec<u8>)> {
        self.records
            .range(*k..)
            .next()
            .map(|(k, v)| (*k, v.clone()))
    }
    fn put(&mut self, k: Hash32, v: Vec<u8>) -> Result<()> {
        assert!(v.len() <= 64 * 1024);
        self.records.insert(k, v);
        Ok(())
    }
    fn delete(&mut self, k: &Hash32) {
        self.records.remove(k);
    }
    fn pay(&mut self, to: OwnerCommit, a: Amount) -> Result<()> {
        assert!(!a.is_zero() && !to.is_zero(), "the ledger refuses this");
        self.take(a)?;
        *self.wallets.entry(to).or_default() += a.micro();
        Ok(())
    }
    fn burn(&mut self, a: Amount) -> Result<()> {
        self.take(a)?;
        self.burned += a.micro();
        Ok(())
    }
    fn to_insurance(&mut self, a: Amount) -> Result<()> {
        self.take(a)?;
        self.insurance += a.micro();
        Ok(())
    }
    fn insurance(&self) -> u64 {
        self.insurance
    }
    fn locked(&self) -> bool {
        self.locked
    }
}

pub struct World<C: Check + Copy> {
    pub rules: Islands<C>,
    pub host: Mem,
    pub keepers: Vec<Key>,
    pub owners: Vec<Key>,
    pub island: Hash32,
    pub roster: u32,
    total: u64,
}
pub fn amt(n: u64) -> Amount {
    Amount::from_micro(n).unwrap()
}
pub fn bhr(n: u64) -> Amount {
    amt(n * BHR)
}
pub fn key_of(k: &Key) -> impl FnOnce(&[u8; 32]) -> Result<Box<dyn Sign>> {
    let k = k.clone();
    move |_| Ok(Box::new(k) as Box<dyn Sign>)
}
/// A keeper with a journal of its own; two of them with one key are a
/// cheat.
pub fn keeper(k: &Key, island: Hash32, seat: u8, disk: &mut Disk) -> Keeper {
    let secret = k.id().0;
    Keeper::create(G, island, seat, &secret, key_of(k), disk).unwrap()
}

impl<C: Check + Copy> World<C> {
    /// Seven keepers in office.
    pub fn new(p: Params, check: C, keepers: Vec<Key>, bond: u64, fee_ppm: u32) -> Self {
        let host = Mem {
            time_ms: T0,
            records: BTreeMap::new(),
            bucket: 0,
            wallets: BTreeMap::new(),
            insurance: 0,
            burned: 0,
            signers: vec![],
            locked: false,
        };
        let owners: Vec<Key> = (0..7)
            .map(|i| Key(Key::toy(900 + i).0, keepers[0].1))
            .collect();
        let mut w = Self {
            rules: Islands { p, check },
            host,
            keepers,
            owners,
            island: Hash32::ZERO,
            roster: 1,
            total: 0,
        };
        w.rules.on_block(&mut w.host).unwrap();
        let open = Call::Open {
            salt: Hash32::ZERO,
            seats: std::array::from_fn(|i| w.keepers[i].id()),
            bond: bhr(bond),
            cap: bhr(bond * p.cap_ratio),
            fee_ppm,
        };
        w.island = island_id(&G, &open.body());
        w.run(&[], &open).unwrap();
        for i in 0..7u8 {
            let (k, o) = (w.keepers[i as usize].clone(), w.owners[i as usize].clone());
            w.fund(o.id(), bond);
            w.join(i, &k, &o, vec![]).unwrap();
        }
        w
    }
    pub fn join(&mut self, seat: u8, k: &Key, o: &Key, approvals: Vec<Approval>) -> Result<()> {
        let c = Call::Join {
            island: self.island,
            seat,
            keys: Box::new(k.keys().clone()),
            owner: o.id(),
            approvals,
        };
        self.run_from(&[k.id(), o.id()], o.id(), &c)
    }
    pub fn fund(&mut self, who: OwnerCommit, n: u64) {
        *self.host.wallets.entry(who).or_default() += n * BHR;
        self.total += n * BHR;
    }
    pub fn balance(&self, who: &OwnerCommit) -> u64 {
        self.host.wallets.get(who).copied().unwrap_or(0)
    }
    pub fn run(&mut self, by: &[OwnerCommit], c: &Call) -> Result<()> {
        self.run_from(by, by.first().copied().unwrap_or_default(), c)
    }
    /// Like the ledger: through bytes, all or nothing, then the audit.
    pub fn run_from(&mut self, by: &[OwnerCommit], from: OwnerCommit, c: &Call) -> Result<()> {
        let c = Call::parse(c.kind(), &c.body()).expect("own bytes decode");
        let (deposit, release) = self.rules.quote(&self.host, &c, Amount::ZERO)?;
        assert!(release.is_zero());
        let before = self.host.clone();
        let have = self.balance(&from);
        if !deposit.is_zero() {
            let left = have.checked_sub(deposit.micro());
            let left = left.ok_or(Error::Rule("cannot pay"))?;
            self.host.wallets.insert(from, left);
            self.host.bucket += deposit.micro();
        }
        self.host.signers = by.to_vec();
        let r = self.rules.apply(&mut self.host, &c, Amount::ZERO);
        self.host.signers.clear();
        if r.is_err() {
            self.host = before;
        }
        self.audit();
        r
    }
    pub fn audit(&self) {
        let h = &self.host;
        let sum = held(h.records.iter().map(|(k, v)| (k, v.as_slice()))).unwrap();
        assert_eq!(sum, u128::from(h.bucket), "records and bucket differ");
        let all = h.bucket + h.insurance + h.burned + h.wallets.values().sum::<u64>();
        assert_eq!(all, self.total, "money appeared or vanished");
        let i: IslandRec = read(h, &island_key(&self.island)).unwrap().unwrap();
        assert!(i.locked <= i.cap, "over the island's cap");
    }
    /// Blocks every minute for `ms`.
    pub fn wait(&mut self, ms: u64) {
        let end = self.host.time_ms + ms;
        while self.host.time_ms < end {
            self.host.time_ms = end.min(self.host.time_ms + MIN);
            self.rules.on_block(&mut self.host).unwrap();
        }
        self.audit();
    }
    /// The chain stands still for `ms`, then makes one block.
    pub fn halt(&mut self, ms: u64) {
        self.host.time_ms += ms;
        self.rules.on_block(&mut self.host).unwrap();
        self.audit();
    }
    pub fn lock(
        &mut self,
        who: &Key,
        value: Amount,
        fallback: bool,
        spend_ms: u64,
    ) -> Result<Lock> {
        let c = Call::Lock {
            owner: who.id(),
            island: self.island,
            roster: self.roster,
            spend_key: who.id(),
            seal: seal_of(&OPENING),
            value,
            fallback,
            spend_ms,
        };
        self.run(&[who.id()], &c)?;
        let p: PayerRec = read(&self.host, &payer_key(&who.id()))?.unwrap();
        Ok(read(&self.host, &lock_key(&lock_id(&G, &who.id(), p.locks)))?.unwrap())
    }
    pub fn roster_now(&self) -> Roster {
        read(&self.host, &roster_key(&self.island, self.roster))
            .unwrap()
            .unwrap()
    }
    pub fn note(&self, l: &Lock) -> Option<NoteRec> {
        read(&self.host, &note_key(&l.id)).unwrap()
    }
    pub fn claim(&mut self, s: &Spend, r: &Request, c: Option<&Certificate>) -> Result<()> {
        let c = Call::Claim {
            spend: Box::new(s.clone()),
            request: *r,
            certificate: c.map(|c| Box::new(c.clone())),
        };
        self.run(&[], &c)
    }
    /// Votes of these seats for one payment, whatever else they signed.
    pub fn votes(&self, l: &Lock, s: &Spend, seats: &[u8]) -> Vec<Vote> {
        let r = read(&self.host, &roster_key(&l.island, l.roster))
            .unwrap()
            .unwrap();
        seats
            .iter()
            .map(|i| {
                let mut d = Disk::default();
                let mut k = keeper(&self.keepers[*i as usize], l.island, *i, &mut d);
                let a = k.answer(&self.rules.check, l, &r, s, l.locked_ms, &mut d);
                match a.unwrap() {
                    bhram_island::keeper::Answer::Vote(v) => *v,
                    x => panic!("{x:?}"),
                }
            })
            .collect()
    }
}
/// A payment by a wallet that forgets what it signed before.
pub fn spend(who: &Key, l: &Lock, payee: OwnerCommit, number: u8) -> (Spend, Request) {
    let r = Request {
        payee,
        number: Hash32([number; 32]),
    };
    let mut d = Disk::default();
    let mut p = bhram_island::payer::Purse::create(G, &mut d).unwrap();
    (p.pay(who, l, r.challenge(), OPENING, &mut d).unwrap(), r)
}
