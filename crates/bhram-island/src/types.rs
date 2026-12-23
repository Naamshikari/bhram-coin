//! What is signed, stored and sent.

use crate::error::{ensure, Error, Result};
use crate::params::{KEEPERS, QUORUM};
use bhram_core::encoding::{put_bytes, put_list, Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::{
    Amount, CoreError, GenesisHash, Hash32, HybridSig, KeyPair, KeyRole, OwnerCommit, PublicKeys,
    SigPurpose,
};

type Decoded<T> = core::result::Result<T, CoreError>;

/// Checks a signature. [`Real`] is the only implementation outside tests.
pub trait Check {
    fn check(&self, keys: &PublicKeys, digest: &[u8; 32], sig: &HybridSig) -> bool;
}
/// Ed25519 and ML-DSA, both.
#[derive(Debug, Clone, Copy, Default)]
pub struct Real;
impl Check for Real {
    fn check(&self, keys: &PublicKeys, digest: &[u8; 32], sig: &HybridSig) -> bool {
        // The digests below have tags of their own, so nothing signed
        // here is valid as an offline hop or the other way round.
        keys.verify(SigPurpose::Offline, digest, sig).is_ok()
    }
}
pub trait Sign: Send {
    fn keys(&self) -> &PublicKeys;
    /// The same digest must always give the same bytes.
    fn sign_digest(&self, digest: &[u8; 32]) -> Result<HybridSig>;
}
impl Sign for KeyPair {
    fn keys(&self) -> &PublicKeys {
        self.public()
    }
    fn sign_digest(&self, digest: &[u8; 32]) -> Result<HybridSig> {
        Ok(self.sign(SigPurpose::Offline, digest)?)
    }
}

macro_rules! codec {
    ($t:ident, $max:expr, { $($f:ident),* }) => {
        impl Encode for $t {
            fn encode(&self, o: &mut Vec<u8>) { $(self.$f.encode(o);)* }
        }
        impl Decode for $t {
            const MAX_BYTES: usize = $max;
            fn decode(r: &mut Reader<'_>) -> Decoded<Self> {
                Ok(Self { $($f: Decode::decode(r)?),* })
            }
        }
    };
}

/// A note locked to an island. Never changes, so its place in a final
/// block can be proven to phones without internet. Times are the chain's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lock {
    pub id: Hash32,
    pub island: Hash32,
    /// The keepers who count for this note, for as long as it lives.
    pub roster: u32,
    /// Wallet that locked it and gets back what nobody claims.
    pub owner: OwnerCommit,
    /// Key that pays it, once.
    pub spend_key: OwnerCommit,
    /// Hash of a secret that every payment shows. Under the emergency lock
    /// it stands for the signature: whoever breaks signatures still does
    /// not know it before the note is paid.
    pub seal: Hash32,
    pub value: Amount,
    /// Zero: this note has no fallback.
    pub bond: Amount,
    pub locked_ms: u64,
    /// The fallback may be accepted until here.
    pub bonded_until_ms: u64,
    /// t1: keepers sign until here.
    pub spend_until_ms: u64,
    /// t2: the payee must be online before.
    pub claim_until_ms: u64,
}
codec!(Lock, 512, { id, island, roster, owner, spend_key, seal, value, bond, locked_ms,
    bonded_until_ms, spend_until_ms, claim_until_ms });

/// Seven keepers. A replacement makes a new roster; old notes keep theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roster {
    pub island: Hash32,
    pub version: u32,
    pub keys: [PublicKeys; KEEPERS],
}
impl Roster {
    pub fn key(&self, seat: u8) -> Result<&PublicKeys> {
        self.keys
            .get(usize::from(seat))
            .ok_or(Error::Rule("no such seat"))
    }
    pub fn seat_of(&self, key: &OwnerCommit) -> Option<u8> {
        let i = self.keys.iter().position(|k| k.commit() == *key)?;
        u8::try_from(i).ok()
    }
}
impl Encode for Roster {
    fn encode(&self, o: &mut Vec<u8>) {
        self.island.encode(o);
        self.version.encode(o);
        for k in &self.keys {
            k.encode(o);
        }
    }
}
impl Decode for Roster {
    const MAX_BYTES: usize = 36 + KEEPERS * PublicKeys::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Decoded<Self> {
        let (island, version) = (Decode::decode(r)?, r.u32()?);
        let mut keys = Vec::with_capacity(KEEPERS);
        for _ in 0..KEEPERS {
            keys.push(PublicKeys::decode(r)?);
        }
        Ok(Self {
            island,
            version,
            keys: keys.try_into().map_err(|_| CoreError::Invalid("roster"))?,
        })
    }
}

/// What a payee asks to be paid with. `number` is fresh random bytes for
/// every request of every till: two tills of one shop must never ask for
/// the same thing, or one certificate would satisfy both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub payee: OwnerCommit,
    pub number: Hash32,
}
codec!(Request, 64, { payee, number });
impl Request {
    /// All that payer and keepers sign and see. Hides the payee.
    pub fn challenge(&self) -> Hash32 {
        Hash32(tagged_hash(
            "island/request",
            &[&self.payee.0, &self.number.0],
        ))
    }
}

/// The payer pays `lock` to `challenge`. Irrevocable: whoever has it can
/// claim the note, so an app must treat signing as paying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spend {
    pub lock: Hash32,
    pub challenge: Hash32,
    /// The secret under [`Lock::seal`].
    pub opening: Hash32,
    pub keys: PublicKeys,
    pub sig: HybridSig,
}
codec!(Spend, 96 + PublicKeys::MAX_BYTES + HybridSig::WALLET_BYTES, { lock, challenge, opening, keys, sig });
/// What goes on chain for a secret.
pub fn seal_of(opening: &Hash32) -> Hash32 {
    Hash32(tagged_hash("island/seal", &[&opening.0]))
}
impl Spend {
    fn digest(genesis: &GenesisHash, lock: &Hash32, challenge: &Hash32) -> [u8; 32] {
        tagged_hash("island/spend", &[&genesis.0, &lock.0, &challenge.0])
    }
    /// Only [`crate::payer::Purse`] calls this; it signs once per note.
    pub(crate) fn sign(
        key: &dyn Sign,
        genesis: &GenesisHash,
        lock: Hash32,
        challenge: Hash32,
        opening: Hash32,
    ) -> Result<Self> {
        Ok(Self {
            lock,
            challenge,
            opening,
            keys: key.keys().clone(),
            sig: key.sign_digest(&Self::digest(genesis, &lock, &challenge))?,
        })
    }
    pub fn verify(&self, check: &dyn Check, genesis: &GenesisHash, lock: &Lock) -> Result<()> {
        ensure(self.lock == lock.id, "this payment is for another note")?;
        ensure(
            self.keys.commit() == lock.spend_key,
            "signed by someone else",
        )?;
        ensure(self.keys.role() == KeyRole::Wallet, "not a wallet key")?;
        ensure(
            seal_of(&self.opening) == lock.seal,
            "the secret of the note is wrong",
        )?;
        let d = Self::digest(genesis, &self.lock, &self.challenge);
        ensure(
            check.check(&self.keys, &d, &self.sig),
            "the payer's signature is not valid",
        )
    }
}

/// Keepers sign with keys of the validator kind (Ed25519 and ML-DSA-65):
/// five votes travel by radio, and a vote only has to hold for as long as
/// its note, at most ten days. Money moves only with wallet keys.
pub fn is_keeper(keys: &PublicKeys) -> bool {
    keys.role() == KeyRole::Validator
}

/// A [`Spend`] without the payer's public keys, for phones that got them
/// with the lock: a third shorter on slow radio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortSpend {
    pub lock: Hash32,
    pub challenge: Hash32,
    pub opening: Hash32,
    pub sig: HybridSig,
}
codec!(ShortSpend, 96 + HybridSig::WALLET_BYTES, { lock, challenge, opening, sig });
impl From<&Spend> for ShortSpend {
    fn from(s: &Spend) -> Self {
        Self {
            lock: s.lock,
            challenge: s.challenge,
            opening: s.opening,
            sig: s.sig.clone(),
        }
    }
}
impl ShortSpend {
    /// `keys` may come from anybody: [`Spend::verify`] compares them with
    /// the lock.
    pub fn with(self, keys: PublicKeys) -> Spend {
        Spend {
            lock: self.lock,
            challenge: self.challenge,
            opening: self.opening,
            keys,
            sig: self.sig,
        }
    }
}

/// One keeper's word that `challenge` is the first payment he saw for
/// `lock`. `at_ms` is his clock and only helps payees judge the time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vote {
    pub lock: Hash32,
    pub challenge: Hash32,
    pub seat: u8,
    pub at_ms: u64,
    pub sig: HybridSig,
}
codec!(Vote, 73 + HybridSig::VALIDATOR_BYTES, { lock, challenge, seat, at_ms, sig });
impl Vote {
    /// The seat is left out: a key has one seat in its life, and who
    /// turns a vote round must not be able to change its meaning.
    fn digest(genesis: &GenesisHash, lock: &Hash32, challenge: &Hash32, at_ms: u64) -> [u8; 32] {
        tagged_hash(
            "island/vote",
            &[&genesis.0, &lock.0, &challenge.0, &at_ms.to_le_bytes()],
        )
    }
    pub(crate) fn sign(
        key: &dyn Sign,
        genesis: &GenesisHash,
        lock: Hash32,
        challenge: Hash32,
        seat: u8,
        at_ms: u64,
    ) -> Result<Self> {
        Ok(Self {
            lock,
            challenge,
            seat,
            at_ms,
            sig: key.sign_digest(&Self::digest(genesis, &lock, &challenge, at_ms))?,
        })
    }
    pub fn verify(&self, check: &dyn Check, genesis: &GenesisHash, key: &PublicKeys) -> Result<()> {
        ensure(is_keeper(key), "not a keeper's key")?;
        let d = Self::digest(genesis, &self.lock, &self.challenge, self.at_ms);
        ensure(
            check.check(key, &d, &self.sig),
            "the keeper's signature is not valid",
        )
    }
}

/// Exactly five votes of different seats, ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    pub lock: Hash32,
    pub challenge: Hash32,
    votes: Vec<(u8, u64, HybridSig)>,
}
impl Certificate {
    /// From any votes on one payment; `None` while there are too few.
    pub fn of(votes: &[Vote]) -> Option<Self> {
        let first = votes.first()?;
        let mut v: Vec<_> = votes
            .iter()
            .filter(|v| v.lock == first.lock && v.challenge == first.challenge)
            .map(|v| (v.seat, v.at_ms, v.sig.clone()))
            .collect();
        v.sort_by_key(|v| v.0);
        v.dedup_by_key(|v| v.0);
        v.truncate(QUORUM);
        (v.len() == QUORUM).then_some(Self {
            lock: first.lock,
            challenge: first.challenge,
            votes: v,
        })
    }
    pub fn seats(&self) -> Vec<u8> {
        self.votes.iter().map(|v| v.0).collect()
    }
    pub fn votes(&self) -> Vec<Vote> {
        let vote = |(seat, at_ms, sig): &(u8, u64, HybridSig)| Vote {
            lock: self.lock,
            challenge: self.challenge,
            seat: *seat,
            at_ms: *at_ms,
            sig: sig.clone(),
        };
        self.votes.iter().map(vote).collect()
    }
    /// Third smallest of five signed times. With at most two bad
    /// keepers it lies between two honest clocks.
    pub fn median_ms(&self) -> u64 {
        let mut t: Vec<u64> = self.votes.iter().map(|v| v.1).collect();
        t.sort_unstable();
        t.get(QUORUM / 2).copied().unwrap_or(u64::MAX)
    }
    /// Against the roster the note was locked to, never a newer one.
    pub fn verify(
        &self,
        check: &dyn Check,
        genesis: &GenesisHash,
        lock: &Lock,
        roster: &Roster,
    ) -> Result<()> {
        ensure(self.lock == lock.id, "certificate for another note")?;
        ensure(
            roster.island == lock.island && roster.version == lock.roster,
            "not the keepers of this note",
        )?;
        let seats = self.seats();
        ensure(
            seats.len() == QUORUM && seats.is_sorted_by(|a, b| a < b),
            "not five different keepers",
        )?;
        for v in self.votes() {
            v.verify(check, genesis, roster.key(v.seat)?)?;
        }
        Ok(())
    }
}
impl Encode for Certificate {
    fn encode(&self, o: &mut Vec<u8>) {
        self.lock.encode(o);
        self.challenge.encode(o);
        for (seat, at, sig) in &self.votes {
            seat.encode(o);
            at.encode(o);
            sig.encode(o);
        }
    }
}
impl Decode for Certificate {
    const MAX_BYTES: usize = 64 + QUORUM * (9 + HybridSig::VALIDATOR_BYTES);
    fn decode(r: &mut Reader<'_>) -> Decoded<Self> {
        let (lock, challenge) = (Decode::decode(r)?, Decode::decode(r)?);
        let mut votes: Vec<(u8, u64, HybridSig)> = Vec::with_capacity(QUORUM);
        for _ in 0..QUORUM {
            let v = (r.u8()?, r.u64()?, HybridSig::decode(r)?);
            if usize::from(v.0) >= KEEPERS || votes.last().is_some_and(|l| l.0 >= v.0) {
                return Err(CoreError::Invalid("certificate"));
            }
            votes.push(v);
        }
        Ok(Self {
            lock,
            challenge,
            votes,
        })
    }
}

/// Two payments of one note, ordered, so that a proof has one form.
/// Every honest wallet signs once per note, whoever the payee is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyProof {
    a: Spend,
    b: Spend,
}
impl CopyProof {
    pub fn new(a: Spend, b: Spend) -> Result<Self> {
        let (a, b) = if a.challenge <= b.challenge {
            (a, b)
        } else {
            (b, a)
        };
        let p = Self { a, b };
        p.shape()?;
        Ok(p)
    }
    fn shape(&self) -> Result<()> {
        ensure(
            self.a.lock == self.b.lock && self.a.challenge < self.b.challenge,
            "these payments do not contradict each other",
        )
    }
    pub fn lock(&self) -> &Hash32 {
        &self.a.lock
    }
    pub fn verify(&self, check: &dyn Check, genesis: &GenesisHash, lock: &Lock) -> Result<()> {
        self.shape()?;
        self.a.verify(check, genesis, lock)?;
        self.b.verify(check, genesis, lock)
    }
}
impl Encode for CopyProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.a.encode(o);
        self.b.encode(o);
    }
}
impl Decode for CopyProof {
    const MAX_BYTES: usize = 2 * Spend::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Decoded<Self> {
        let p = Self {
            a: Decode::decode(r)?,
            b: Decode::decode(r)?,
        };
        p.shape().map_err(|_| CoreError::Invalid("copy proof"))?;
        Ok(p)
    }
}

/// Two votes of one keeper for different payments of one note. An honest
/// keeper writes before he signs and refuses the second, so nobody else
/// can make this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeeperProof {
    pub keeper: OwnerCommit,
    a: Vote,
    b: Vote,
}
impl KeeperProof {
    pub fn new(keeper: OwnerCommit, a: Vote, b: Vote) -> Result<Self> {
        let (a, b) = if a.challenge <= b.challenge {
            (a, b)
        } else {
            (b, a)
        };
        let p = Self { keeper, a, b };
        p.shape()?;
        Ok(p)
    }
    fn shape(&self) -> Result<()> {
        ensure(
            self.a.lock == self.b.lock
                && self.a.challenge < self.b.challenge
                && self.a.seat == self.b.seat,
            "these votes do not contradict each other",
        )
    }
    pub fn verify(&self, check: &dyn Check, genesis: &GenesisHash, key: &PublicKeys) -> Result<()> {
        self.shape()?;
        ensure(key.commit() == self.keeper, "another keeper's key")?;
        self.a.verify(check, genesis, key)?;
        self.b.verify(check, genesis, key)
    }
}
impl Encode for KeeperProof {
    fn encode(&self, o: &mut Vec<u8>) {
        self.keeper.encode(o);
        self.a.encode(o);
        self.b.encode(o);
    }
}
impl Decode for KeeperProof {
    const MAX_BYTES: usize = 32 + 2 * Vote::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Decoded<Self> {
        let p = Self {
            keeper: Decode::decode(r)?,
            a: Decode::decode(r)?,
            b: Decode::decode(r)?,
        };
        p.shape().map_err(|_| CoreError::Invalid("keeper proof"))?;
        Ok(p)
    }
}

/// Largest proof that a lock or roster is final. Up to 67 of 100
/// witnesses sign a block, about 3.4 KB each.
pub const MAX_PROOF_BYTES: usize = 512 * 1024;

/// What phones on an island say to each other. `proof` is empty if the
/// other side already knows the lock; see [`crate::ledger`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Ask {
        spend: Box<Spend>,
        proof: Vec<u8>,
    },
    Vote(Box<Vote>),
    /// The keeper saw another payment first. Together with one's own it
    /// is a [`CopyProof`].
    Conflict(Box<Spend>),
    /// The receiver does not know this lock or its keys: send [`Message::Ask`].
    Unknown(Hash32),
    /// Like `Ask`, to somebody who knows the lock and the payer's keys.
    Short(Box<ShortSpend>),
    /// A payer shows a note and its keys before he pays with it, so that
    /// the payment itself can be [`Message::Short`]. Nothing is answered.
    Meet {
        keys: Box<PublicKeys>,
        proof: Vec<u8>,
    },
}
impl Encode for Message {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Ask { spend, proof } => {
                o.push(0);
                spend.encode(o);
                put_bytes(o, proof);
            }
            Self::Vote(v) => {
                o.push(1);
                v.encode(o);
            }
            Self::Conflict(s) => {
                o.push(2);
                s.encode(o);
            }
            Self::Unknown(l) => {
                o.push(3);
                l.encode(o);
            }
            Self::Short(s) => {
                o.push(4);
                s.encode(o);
            }
            Self::Meet { keys, proof } => {
                o.push(5);
                keys.encode(o);
                put_bytes(o, proof);
            }
        }
    }
}
impl Decode for Message {
    const MAX_BYTES: usize = 5 + Spend::MAX_BYTES + MAX_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> Decoded<Self> {
        Ok(match r.u8()? {
            0 => Self::Ask {
                spend: Box::new(Decode::decode(r)?),
                proof: r.bytes(MAX_PROOF_BYTES, "proof")?,
            },
            1 => Self::Vote(Box::new(Decode::decode(r)?)),
            2 => Self::Conflict(Box::new(Decode::decode(r)?)),
            3 => Self::Unknown(Decode::decode(r)?),
            4 => Self::Short(Box::new(Decode::decode(r)?)),
            5 => Self::Meet {
                keys: Box::new(Decode::decode(r)?),
                proof: r.bytes(MAX_PROOF_BYTES, "proof")?,
            },
            _ => return Err(CoreError::Invalid("message")),
        })
    }
}

/// Approval of a new keeper for an empty seat by one of the last seven.
/// It counts until `until_ms`, by the chain's clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub seat: u8,
    pub until_ms: u64,
    pub sig: HybridSig,
}
codec!(Approval, 9 + HybridSig::VALIDATOR_BYTES, { seat, until_ms, sig });
impl Approval {
    pub fn digest(
        genesis: &GenesisHash,
        roster: &Roster,
        seat: u8,
        key: &OwnerCommit,
        owner: &OwnerCommit,
        until_ms: u64,
    ) -> [u8; 32] {
        tagged_hash(
            "island/approve",
            &[
                &genesis.0,
                &roster.island.0,
                &roster.version.to_le_bytes(),
                &[seat],
                &key.0,
                &owner.0,
                &until_ms.to_le_bytes(),
            ],
        )
    }
}
pub(crate) fn put_approvals(o: &mut Vec<u8>, a: &[Approval]) {
    put_list(o, a);
}
