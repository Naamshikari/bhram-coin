//! A ledger in memory and phones to go with it, for the tests, the
//! economic simulator and the phone app's own tests. Not for a network:
//! keys here come from small numbers.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::attest::{Attestor, Evidence, Subject};
use crate::chain::{verify_chain, Chain};
use crate::error::{Error, Result};
use crate::journal::{Invitation, Persist};
use crate::module::{self, held, Call, Host, Offline};
use crate::number::{slot_at, Ladder};
use crate::params::*;
use crate::types::*;
use bhram_core::hash::tagged_hash;
use bhram_core::keys::KeyRole;
use bhram_core::params::MICRO_PER_BHRAM;
use bhram_core::{Amount, GenesisHash, Hash32, KeyPair, OwnerCommit};
use std::collections::BTreeMap;

pub const GENESIS: GenesisHash = GenesisHash([7; 32]);
pub const HOUR: u64 = 3_600_000;
pub const START: u64 = 1_800_000_000_000;

pub fn bhr(n: u64) -> Amount {
    Amount::from_micro(n * MICRO_PER_BHRAM).unwrap()
}

/// The rules with up to four hops. The owner's rule is one; the code for
/// more is kept working so that he can change his mind.
pub const FOUR_HOPS: Params = Params {
    max_hops: 4,
    ..Params::V1
};

/// Ledger with one module. Money only moves through the bucket.
#[derive(Clone)]
pub struct MemHost {
    pub time_ms: u64,
    pub height: u64,
    pub epoch: u64,
    pub signers: Vec<OwnerCommit>,
    pub records: BTreeMap<Hash32, Vec<u8>>,
    pub bucket: u64,
    pub burned: u64,
    pub insurance: u64,
    pub wallets: BTreeMap<OwnerCommit, u64>,
    /// Recoveries that took effect.
    pub heirs: BTreeMap<OwnerCommit, OwnerCommit>,
    /// The emergency lock holds.
    pub locked: bool,
    /// Answers for the vote; without it the network has none.
    pub votes: Option<Votes>,
}
pub type Votes = std::sync::Arc<dyn Fn(&Promise) -> Option<Fate> + Send + Sync>;
impl Host for MemHost {
    fn locked(&self) -> bool {
        self.locked
    }
    fn votes(&self) -> bool {
        self.votes.is_some()
    }
    fn fate(&self, p: &Promise) -> Option<Fate> {
        self.votes.as_ref().and_then(|v| v(p))
    }
    fn heir(&self, who: &OwnerCommit) -> OwnerCommit {
        let mut at = *who;
        while let Some(next) = self.heirs.get(&at) {
            at = *next;
        }
        at
    }
    fn height(&self) -> u64 {
        self.height
    }
    fn time_ms(&self) -> u64 {
        self.time_ms
    }
    fn epoch(&self) -> u64 {
        self.epoch
    }
    fn genesis(&self) -> GenesisHash {
        GENESIS
    }
    fn signed_by(&self, who: &OwnerCommit) -> bool {
        self.signers.contains(who)
    }
    fn get(&self, k: &Hash32) -> Option<Vec<u8>> {
        self.records.get(k).cloned()
    }
    fn put(&mut self, k: Hash32, v: Vec<u8>) -> Result<()> {
        self.records.insert(k, v);
        Ok(())
    }
    fn delete(&mut self, k: &Hash32) {
        self.records.remove(k);
    }
    fn pay(&mut self, to: OwnerCommit, a: Amount) -> Result<()> {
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
}
impl MemHost {
    fn take(&mut self, a: Amount) -> Result<()> {
        assert!(!a.is_zero(), "the module moves nothing");
        self.bucket = self
            .bucket
            .checked_sub(a.micro())
            .ok_or(Error::Host("bucket is empty".into()))?;
        Ok(())
    }
    /// Every unit there is.
    pub fn total(&self) -> u128 {
        let w: u128 = self.wallets.values().map(|v| u128::from(*v)).sum();
        w + u128::from(self.bucket) + u128::from(self.burned) + u128::from(self.insurance)
    }
}

/// Believes every phone. Shows the chip rules without real phones.
pub struct FakeChips;
impl Attestor for FakeChips {
    fn check(&self, _: &Subject, e: &Evidence) -> Result<ChipKey> {
        match e {
            Evidence::Android { .. } => Err(Error::Attest("not in tests")),
            Evidence::Apple { key, .. } => Ok(key.clone()),
        }
    }
}

/// A chip in memory, of either kind.
pub enum SoftChip {
    P256(p256::ecdsa::SigningKey),
    MlDsa65(Box<ml_dsa::SigningKey<ml_dsa::MlDsa65>>),
}
impl SoftChip {
    pub fn new(n: u64) -> Self {
        let b = tagged_hash("test/chip", &[&n.to_le_bytes()]);
        Self::P256(p256::ecdsa::SigningKey::from_slice(&b).unwrap())
    }
    pub fn post_quantum(n: u64) -> Self {
        let b = tagged_hash("test/chip", &[&n.to_le_bytes()]);
        Self::MlDsa65(Box::new(ml_dsa::SigningKey::from_seed(&b.into())))
    }
    pub fn key(&self) -> ChipKey {
        match self {
            Self::P256(k) => {
                ChipKey::from_sec1(k.verifying_key().to_sec1_point(true).as_bytes()).unwrap()
            }
            Self::MlDsa65(k) => {
                use ml_dsa::Keypair;
                let k = k.verifying_key().encode();
                ChipKey::MlDsa65(Box::new(k.as_slice().try_into().unwrap()))
            }
        }
    }
}
impl ChipSigner for SoftChip {
    fn sign(&self, m: &[u8]) -> Result<ChipSig> {
        use p256::ecdsa::signature::Signer;
        Ok(match self {
            Self::P256(k) => {
                let s: p256::ecdsa::Signature = k.sign(m);
                ChipSig::P256(s.to_bytes().into())
            }
            Self::MlDsa65(k) => {
                let s = k.expanded_key().sign_deterministic(m, &[]).unwrap();
                ChipSig::MlDsa65(Box::new(s.encode().as_slice().try_into().unwrap()))
            }
        })
    }
}

/// Storage that can fail.
#[derive(Default)]
pub struct Disk {
    pub bytes: Vec<u8>,
    pub broken: bool,
}
impl Persist for Disk {
    fn save(&mut self, b: &[u8]) -> Result<()> {
        if self.broken {
            return Err(Error::Host("disk".into()));
        }
        self.bytes = b.to_vec();
        Ok(())
    }
}

/// Trusts every lot. Real phones check a proof.
pub struct TrustAll;
impl Anchor for TrustAll {
    fn check(&self, _: &ProvenLot) -> Result<()> {
        Ok(())
    }
}

pub struct Phone {
    pub owner: OwnerCommit,
    pub key: KeyPair,
    pub chip: Option<SoftChip>,
}
impl Phone {
    /// Wallet names are only names here; the ledger in memory does not
    /// check wallet signatures.
    pub fn new(n: u64, chip: bool) -> Self {
        Self {
            owner: OwnerCommit(tagged_hash("test/wallet", &[&n.to_le_bytes()])),
            key: KeyPair::from_seed(
                &tagged_hash("test/phone", &[&n.to_le_bytes()]),
                KeyRole::Wallet,
            )
            .unwrap(),
            chip: chip.then(|| SoftChip::new(n)),
        }
    }
    pub fn id(&self) -> OwnerCommit {
        self.key.commit()
    }
    pub fn signer(&self) -> Option<&dyn ChipSigner> {
        self.chip.as_ref().map(|c| c as &dyn ChipSigner)
    }
}
pub fn ladder_of(n: u64) -> Ladder {
    Ladder::new(tagged_hash("test/ladder", &[&n.to_le_bytes()]))
}

pub struct World {
    pub host: MemHost,
    pub rules: Offline,
    pub fee: u64,
}
impl World {
    pub fn new(params: Params) -> Self {
        Self {
            host: MemHost {
                time_ms: START,
                height: 1,
                epoch: 1,
                signers: Vec::new(),
                records: BTreeMap::new(),
                bucket: 0,
                burned: 0,
                insurance: 0,
                wallets: BTreeMap::new(),
                heirs: BTreeMap::new(),
                locked: false,
                votes: None,
            },
            rules: Offline {
                params,
                attestor: Box::new(FakeChips),
                settings: Vec::new(),
            },
            fee: 0,
        }
    }
    /// One transaction: all or nothing, like the ledger.
    pub fn run(&mut self, signers: &[OwnerCommit], payer: &OwnerCommit, call: &Call) -> Result<()> {
        // Through the encoding, as it would arrive.
        let call = &Call::parse(call.kind(), &call.body())?;
        let before = self.host.clone();
        let mut go = || {
            let (deposit, release, _) = call.quote();
            let h = &mut self.host;
            h.signers = signers.to_vec();
            let purse = h.wallets.entry(*payer).or_default();
            *purse = purse
                .checked_sub(deposit.micro())
                .ok_or(Error::Host("too poor".into()))?;
            h.bucket += deposit.micro();
            self.rules.apply(h, call)?;
            h.bucket = h
                .bucket
                .checked_sub(release.micro())
                .ok_or(Error::Host("bucket is empty".into()))?;
            *h.wallets.entry(*payer).or_default() += release.micro();
            Ok(())
        };
        let r = go();
        if r.is_err() {
            self.host = before;
        }
        self.audit();
        r
    }
    /// The records explain the bucket to the last unit.
    pub fn audit(&self) {
        let h = held(self.host.records.values().map(Vec::as_slice)).unwrap();
        assert_eq!(h, u128::from(self.host.bucket), "records and bucket differ");
    }
    pub fn block(&mut self) {
        self.host.height += 1;
        self.rules.on_block(&mut self.host).unwrap();
    }
    /// Lets time pass with a block a minute, and enough blocks at the end
    /// to finish what is due.
    pub fn wait(&mut self, ms: u64) {
        let end = self.host.time_ms + ms;
        while self.host.time_ms < end {
            // Steps of ten minutes keep long waits quick.
            self.host.time_ms = (self.host.time_ms + 600_000).min(end);
            self.block();
        }
        for _ in 0..100 {
            self.block();
        }
        self.audit();
    }
    pub fn fund(&mut self, who: &OwnerCommit, a: Amount) {
        *self.host.wallets.entry(*who).or_default() += a.micro();
    }
    pub fn balance(&self, who: &OwnerCommit) -> u64 {
        self.host.wallets.get(who).copied().unwrap_or(0)
    }
    /// Opens the account and names the phone.
    pub fn join(&mut self, p: &Phone, deposit: Amount) {
        self.fund(&p.owner, deposit);
        self.run(
            &[p.owner],
            &p.owner,
            &Call::Deposit {
                owner: p.owner,
                amount: deposit,
            },
        )
        .unwrap();
        let evidence = p.chip.as_ref().map(|c| Evidence::Apple {
            attestation: Vec::new(),
            key: c.key(),
        });
        self.run(
            &[p.owner, p.id()],
            &p.owner,
            &Call::Device {
                owner: p.owner,
                device: p.id(),
                evidence,
            },
        )
        .unwrap();
    }
    pub fn issue(&mut self, p: &Phone, kind: LotKind, value: Amount, secret: u64) -> Result<Lot> {
        let before: Vec<Hash32> = self.lots();
        self.run(
            &[p.owner],
            &p.owner,
            &Call::Issue {
                owner: p.owner,
                device: p.id(),
                kind,
                value,
                ladder: ladder_of(secret).top(),
            },
        )?;
        let id = self
            .lots()
            .into_iter()
            .find(|l| !before.contains(l))
            .unwrap();
        Ok(module::lot(&self.host, &id)?.unwrap())
    }
    fn lots(&self) -> Vec<Hash32> {
        self.host
            .records
            .iter()
            .filter_map(|(k, v)| {
                let l = <Lot as bhram_core::Decode>::from_bytes(v).ok()?;
                (module::lot_key(&l.id) == *k).then_some(l.id)
            })
            .collect()
    }
    pub fn redeem(
        &mut self,
        note: &Hash32,
        hops: &[SignedHop],
        claim: Option<SignedHop>,
    ) -> Result<()> {
        let nobody = OwnerCommit([1; 32]);
        self.run(
            &[],
            &nobody,
            &Call::Redeem {
                note: *note,
                hops: hops.to_vec(),
                claim: claim.map(Box::new),
            },
        )
    }
    pub fn flagged(&self, who: &OwnerCommit) -> bool {
        module::is_flagged(&self.host, who)
    }
}

/// Signs a hop with no journal in the way, as a thief's app would.
#[allow(clippy::too_many_arguments)]
pub fn steal_sign(
    from: &Phone,
    at: &Chain,
    note: &Lot,
    lot: &Lot,
    secret: u64,
    to: OwnerCommit,
    nonce: u64,
    now_ms: u64,
) -> SignedHop {
    steal_instead(from, at, note, lot, secret, to, nonce, now_ms, None)
}
/// The same with a condition.
#[allow(clippy::too_many_arguments)]
pub fn steal_instead(
    from: &Phone,
    at: &Chain,
    note: &Lot,
    lot: &Lot,
    secret: u64,
    to: OwnerCommit,
    nonce: u64,
    now_ms: u64,
    instead: Option<Promise>,
) -> SignedHop {
    let slot = slot_at(lot.issued_ms, now_ms).unwrap();
    let hop = Hop {
        note: note.id,
        index: at.next,
        prev: at.tip,
        to: Target::Pay {
            receiver: to,
            nonce: tagged_hash("test/nonce", &[&nonce.to_le_bytes()]),
            from_ms: now_ms,
            until_ms: now_ms + 60_000,
            session: Hash32::ZERO,
            lot: lot.id,
            slot,
            rung: ladder_of(secret).rung(slot).unwrap(),
            instead,
        },
    };
    SignedHop::sign_unchecked(&GENESIS, hop, &from.key, from.signer()).unwrap()
}
pub fn claim_sign(p: &Phone, at: &Chain, note: &Hash32) -> SignedHop {
    let hop = Hop {
        note: *note,
        index: at.next,
        prev: at.tip,
        to: Target::Redeem { payout: p.owner },
    };
    SignedHop::sign_unchecked(&GENESIS, hop, &p.key, p.signer()).unwrap()
}
pub fn chain_of(note: &Lot, hops: &[SignedHop], relays: &[&Lot]) -> Chain {
    verify_chain(&FOUR_HOPS, &GENESIS, note, hops, |id| {
        relays.iter().copied().find(|l| l.id == *id)
    })
    .unwrap()
}
pub fn invitation(to: &Phone, nonce: u64, now_ms: u64) -> Invitation {
    Invitation {
        receiver: to.id(),
        nonce: tagged_hash("test/nonce", &[&nonce.to_le_bytes()]),
        from_ms: now_ms,
        until_ms: now_ms + 120_000,
        session: Hash32(tagged_hash("test/session", &[&nonce.to_le_bytes()])),
    }
}

/// Outcome in micro-BHRAM.
#[derive(Debug, Clone, Copy)]
pub struct Outcome {
    pub gang: i128,
    /// What the real victims are still missing, together.
    pub victims_lost: i128,
}

/// What a gang does with one note.
#[derive(Debug, Clone, Copy, Default)]
pub struct Plan {
    /// Copies to real people, for goods.
    pub real: u64,
    /// Copies to its own names, to get back what is paid to "harmed
    /// receivers". The gang is online first.
    pub own: u64,
    /// So many of the real ones come online only seven hours later.
    pub late: u64,
    /// The first own name claims alone and is paid before anybody else is
    /// online; all real ones are late then.
    pub first_paid: bool,
}

/// What a gang earns with one note, on the real rules.
pub fn gang(p: &Params, tier: Tier, value: u64, plan: Plan) -> Outcome {
    let Plan {
        real: k,
        own: s,
        first_paid,
        ..
    } = plan;
    assert!(s > 0 || !first_paid, "the first needs a name");
    let late = if first_paid { k } else { plan.late };
    let mut w = World::new(*p);
    let thief = Phone::new(1, tier == Tier::Chip);
    let v = Amount::from_micro(value).unwrap();
    let bond = v.mul_div(p.tier(tier).bond_ratio, 1).unwrap();
    w.join(&thief, bond);
    w.fund(&thief.owner, v);
    w.wait(p.wallet_age_ms);
    let start = w.host.total();
    let note = w.issue(&thief, LotKind::Note, v, 1).unwrap();
    let from = chain_of(&note, &[], &[]);
    let friend = Phone::new(2, false);
    let name = |i: u64| OwnerCommit(tagged_hash("sim", &[&i.to_le_bytes()]));
    let now = w.host.time_ms;
    let give = |w: &mut World, i: u64| {
        let hop = steal_sign(&thief, &from, &note, &note, 1, name(i), i, now);
        w.redeem(&note.id, &[hop], None).is_ok()
    };
    let mut names = 1_000_000..1_000_000 + s;
    if first_paid {
        names.next();
        let hop = steal_sign(&thief, &from, &note, &note, 1, friend.id(), 7, now);
        let at = chain_of(&note, std::slice::from_ref(&hop), &[]);
        w.redeem(&note.id, &[hop], Some(claim_sign(&friend, &at, &note.id)))
            .unwrap();
        w.wait(7 * HOUR);
        if p.settle_ms <= 6 * HOUR {
            assert_eq!(w.balance(&friend.owner), value, "paid after six hours");
        }
    }
    for i in names {
        give(&mut w, i);
    }
    for i in 0..k - late {
        give(&mut w, i);
    }
    if !first_paid {
        w.wait(7 * HOUR);
    }
    for i in k - late..k {
        give(&mut w, i);
    }
    w.wait(96 * HOUR);
    assert_eq!(w.host.total(), start, "money appeared or vanished");
    let got = |i| i128::from(w.balance(&name(i)));
    let free = crate::module::account(&w.host, &thief.owner)
        .unwrap()
        .unwrap()
        .free;
    let own: i128 = (0..s).map(|i| got(1_000_000 + i)).sum();
    let own = own + i128::from(w.balance(&friend.owner));
    let real: i128 = (0..k).map(got).sum();
    let goods = i128::from(k) * i128::from(value);
    Outcome {
        gang: goods + own + i128::from(free.micro()) - i128::from((value) + bond.micro()),
        victims_lost: goods - real,
    }
}
