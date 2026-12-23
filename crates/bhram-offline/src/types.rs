//! What is signed, stored and carried.

use crate::error::{ensure, Error, Result};
use crate::params::*;
use bhram_core::encoding::{put_bytes, put_length, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::keys::{HybridSig, KeyPair, KeyRole, PublicKeys, SigPurpose, ML65_PUB, ML65_SIG};
use bhram_core::{Amount, CoreError, Decode, Encode, GenesisHash, Hash32, OwnerCommit, Reader};
use ml_dsa::MlDsa65;
use p256::ecdsa::signature::Verifier;

type CoreResult<T> = std::result::Result<T, CoreError>;

/// Class of a phone key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// No chip, or no chip that could be checked.
    Plain,
    /// Key made in a security chip, with evidence about chip and app.
    Chip,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LotKind {
    /// Carries value: an offline note and the bond of its issuer.
    Note,
    /// Bond only: lets its owner pass on one note he received.
    Relay,
}

macro_rules! two_way {
    ($t:ident, $a:ident, $b:ident, $what:literal) => {
        impl Encode for $t {
            fn encode(&self, out: &mut Vec<u8>) {
                out.push(u8::from(*self == Self::$b));
            }
        }
        impl Decode for $t {
            const MAX_BYTES: usize = 1;
            fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
                match r.u8()? {
                    0 => Ok(Self::$a),
                    1 => Ok(Self::$b),
                    _ => Err(CoreError::Invalid($what)),
                }
            }
        }
    };
}
two_way!(Tier, Plain, Chip, "tier");
two_way!(LotKind, Note, Relay, "lot kind");

/// Public key of a security chip.
///
/// The chip's signature is always an extra one: every hop carries the
/// holder's Ed25519 and ML-DSA-87 signatures as well. If P-256 falls to a
/// quantum computer, its chips no longer show that a payment came from
/// that one phone, so the chip limits lose their reason; but nobody can
/// make a payment, a claim or a copy proof in another person's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChipKey {
    /// Compressed point. All chips have this.
    P256([u8; 33]),
    /// Post-quantum, preferred where the platform has it (Secure Enclave
    /// from iOS 26). Boxed for size.
    MlDsa65(Box<[u8; ML65_PUB]>),
}
const BAD_SIG: Error = Error::Core(CoreError::BadSignature);
impl ChipKey {
    pub(crate) fn from_sec1(bytes: &[u8]) -> Option<Self> {
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(bytes).ok()?;
        let point = key.to_sec1_point(true);
        point.as_bytes().try_into().ok().map(Self::P256)
    }
    /// ECDSA with SHA-256, or pure ML-DSA with an empty context, as the
    /// phones sign. Both signature types must match the registered key.
    pub fn verify(&self, digest: &[u8; 32], sig: &ChipSig) -> Result<()> {
        let message = chip_message(digest);
        match (self, sig) {
            (Self::P256(k), ChipSig::P256(s)) => {
                let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(k).map_err(|_| BAD_SIG)?;
                let sig = p256::ecdsa::Signature::from_slice(s).map_err(|_| BAD_SIG)?;
                key.verify(&message, &sig).map_err(|_| BAD_SIG)
            }
            (Self::MlDsa65(k), ChipSig::MlDsa65(s)) => {
                let key = ml_dsa::EncodedVerifyingKey::<MlDsa65>::try_from(k.as_slice())
                    .map_err(|_| BAD_SIG)?;
                let key = ml_dsa::VerifyingKey::<MlDsa65>::decode(&key);
                let sig =
                    ml_dsa::Signature::<MlDsa65>::try_from(s.as_slice()).map_err(|_| BAD_SIG)?;
                if key.verify_with_context(&message, &[], &sig) {
                    Ok(())
                } else {
                    Err(BAD_SIG)
                }
            }
            _ => Err(Error::Rule("wrong kind of chip signature")),
        }
    }
}
impl Encode for ChipKey {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::P256(k) => {
                out.push(0);
                out.extend_from_slice(k);
            }
            Self::MlDsa65(k) => {
                out.push(1);
                out.extend_from_slice(k.as_slice());
            }
        }
    }
}
impl Decode for ChipKey {
    const MAX_BYTES: usize = 1 + ML65_PUB;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        match r.u8()? {
            0 => Self::from_sec1(&r.array::<33>()?).ok_or(CoreError::BadPublicKey),
            1 => Ok(Self::MlDsa65(Box::new(r.array()?))),
            _ => Err(CoreError::Invalid("chip key")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChipSig {
    /// `r || s`. Phones hand out DER; the app converts.
    P256([u8; 64]),
    MlDsa65(Box<[u8; ML65_SIG]>),
}
impl Encode for ChipSig {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::P256(s) => {
                out.push(0);
                out.extend_from_slice(s);
            }
            Self::MlDsa65(s) => {
                out.push(1);
                out.extend_from_slice(s.as_slice());
            }
        }
    }
}
impl Decode for ChipSig {
    const MAX_BYTES: usize = 1 + ML65_SIG;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        match r.u8()? {
            0 => r.array().map(Self::P256),
            1 => Ok(Self::MlDsa65(Box::new(r.array()?))),
            _ => Err(CoreError::Invalid("chip signature")),
        }
    }
}

/// The bytes a chip is asked to sign for a hop.
pub fn chip_message(digest: &[u8; 32]) -> Vec<u8> {
    [b"BHRAM offline hop v1".as_slice(), digest].concat()
}

/// The phone's security chip.
pub trait ChipSigner: Send {
    fn sign(&self, message: &[u8]) -> Result<ChipSig>;
}

/// One bond lock on chain. The bond of a lot answers for exactly one
/// signature: the hop that names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    pub id: Hash32,
    pub kind: LotKind,
    pub tier: Tier,
    /// The wallet behind it; this is who gets flagged.
    pub owner: OwnerCommit,
    /// The one phone that may sign. Its key never leaves the phone, so
    /// two honest phones of one owner cannot sign for the same lot.
    pub device: OwnerCommit,
    pub chip: Option<ChipKey>,
    /// Note: its value. Relay: the largest note it may pass on.
    pub value: Amount,
    pub bond: Amount,
    pub issued_ms: u64,
    /// Chain value at issue, part of the moving number.
    pub beacon: Hash32,
    pub ladder: Hash32,
}
impl Encode for Lot {
    fn encode(&self, o: &mut Vec<u8>) {
        self.id.encode(o);
        self.kind.encode(o);
        self.tier.encode(o);
        self.owner.encode(o);
        self.device.encode(o);
        put_option(o, &self.chip);
        self.value.encode(o);
        self.bond.encode(o);
        self.issued_ms.encode(o);
        self.beacon.encode(o);
        self.ladder.encode(o);
    }
}
impl Decode for Lot {
    const MAX_BYTES: usize = 32 + 2 + 64 + 1 + ChipKey::MAX_BYTES + 24 + 64;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        Ok(Self {
            id: Decode::decode(r)?,
            kind: Decode::decode(r)?,
            tier: Decode::decode(r)?,
            owner: Decode::decode(r)?,
            device: Decode::decode(r)?,
            chip: r.option()?,
            value: Decode::decode(r)?,
            bond: Decode::decode(r)?,
            issued_ms: r.u64()?,
            beacon: Decode::decode(r)?,
            ladder: Decode::decode(r)?,
        })
    }
}

/// "Only if that online payment does not come true": what a note says that
/// is given after a slip was signed whose answer did not come back
/// (docs/NEIGHBOUR.md, section 4). Part of what the giver signs. The bytes
/// are those of `Instead` in bhram-neighbour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promise {
    /// Id of the payment.
    pub payment: Hash32,
    /// Its last epoch.
    pub last: u64,
    /// The notes it spends, with their versions, in ascending order.
    pub spends: Vec<(Hash32, u32)>,
}
impl Promise {
    pub(crate) fn check(&self) -> Result<()> {
        ensure(
            (1..=MAX_INSTEAD_NOTES).contains(&self.spends.len())
                && self.spends.is_sorted_by(|a, b| a.0 < b.0),
            "the payment this note stands in for is not named well",
        )
    }
}
impl Encode for Promise {
    fn encode(&self, o: &mut Vec<u8>) {
        self.payment.encode(o);
        self.last.encode(o);
        put_length(o, self.spends.len());
        for (note, version) in &self.spends {
            note.encode(o);
            version.encode(o);
        }
    }
}
impl Decode for Promise {
    const MAX_BYTES: usize = 44 + MAX_INSTEAD_NOTES * 36;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        let (payment, last) = (Decode::decode(r)?, r.u64()?);
        let n = r.length(MAX_INSTEAD_NOTES, "spent notes")?;
        let mut spends = Vec::with_capacity(n);
        for _ in 0..n {
            spends.push((Decode::decode(r)?, r.u32()?));
        }
        Ok(Self {
            payment,
            last,
            spends,
        })
    }
}
/// What the records of the vote say about the payment in a [`Promise`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// Its last epoch is so far ahead that no member would vote for it.
    Early,
    /// Nobody knows yet.
    Waits,
    /// It came true, so the note is void. Never changes.
    Final,
    /// It can never come true, so the note is good. Never changes.
    Dead,
    /// The records do not know it, and its last epoch lies further back
    /// than they reach. It may have come true; nobody will ever know.
    Gone,
}

/// Where a hop goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// To one phone, within the window it offered.
    Pay {
        receiver: OwnerCommit,
        nonce: [u8; 32],
        from_ms: u64,
        until_ms: u64,
        /// Hash of the transfer session this was made in.
        session: Hash32,
        /// The signer's own lot.
        lot: Hash32,
        slot: u16,
        rung: [u8; 32],
        /// Good only if this payment does not come true.
        instead: Option<Promise>,
    },
    /// To the chain. The holder says: I have not passed this on.
    Redeem { payout: OwnerCommit },
}
impl Target {
    /// Who receives, and under which condition. Claiming a note on chain
    /// counts as giving it to the chain, so claiming and also spending it is
    /// a copy like any other. So is giving it to one phone with two
    /// conditions: else the giver could name a payment that came true long
    /// ago and make his own note void. Everything else about a hop may
    /// differ between two signatures without meaning anything.
    pub fn receiver(&self) -> OwnerCommit {
        match self {
            Self::Pay {
                receiver,
                instead: Some(p),
                ..
            } => OwnerCommit(tagged_hash("offline/instead", &[&receiver.0, &p.to_bytes()])),
            Self::Pay { receiver, .. } => *receiver,
            Self::Redeem { .. } => OwnerCommit(tagged_hash("offline/the-chain", &[])),
        }
    }
    pub fn instead(&self) -> Option<&Promise> {
        match self {
            Self::Pay { instead, .. } => instead.as_ref(),
            Self::Redeem { .. } => None,
        }
    }
    /// The bond that answers for this hop.
    pub fn lot(&self) -> Option<Hash32> {
        match self {
            Self::Pay { lot, .. } => Some(*lot),
            Self::Redeem { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hop {
    pub note: Hash32,
    /// 0 for the issuer's own payment.
    pub index: u8,
    /// Digest of the hop before, or the note id.
    pub prev: Hash32,
    pub to: Target,
}
impl Encode for Hop {
    fn encode(&self, o: &mut Vec<u8>) {
        self.note.encode(o);
        self.index.encode(o);
        self.prev.encode(o);
        match &self.to {
            Target::Pay {
                receiver,
                nonce,
                from_ms,
                until_ms,
                session,
                lot,
                slot,
                rung,
                instead,
            } => {
                o.push(0);
                receiver.encode(o);
                o.extend_from_slice(nonce);
                from_ms.encode(o);
                until_ms.encode(o);
                session.encode(o);
                lot.encode(o);
                slot.encode(o);
                o.extend_from_slice(rung);
                put_option(o, instead);
            }
            Target::Redeem { payout } => {
                o.push(1);
                payout.encode(o);
            }
        }
    }
}
impl Decode for Hop {
    const MAX_BYTES: usize = 65 + 1 + 32 * 5 + 18 + 1 + Promise::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        Ok(Self {
            note: Decode::decode(r)?,
            index: r.u8()?,
            prev: Decode::decode(r)?,
            to: match r.u8()? {
                0 => Target::Pay {
                    receiver: Decode::decode(r)?,
                    nonce: r.array()?,
                    from_ms: r.u64()?,
                    until_ms: r.u64()?,
                    session: Decode::decode(r)?,
                    lot: Decode::decode(r)?,
                    slot: r.u16()?,
                    rung: r.array()?,
                    instead: r.option()?,
                },
                1 => Target::Redeem {
                    payout: Decode::decode(r)?,
                },
                _ => return Err(CoreError::Invalid("hop target")),
            },
        })
    }
}
impl Hop {
    /// What is signed. Names the chain, so nothing carries over.
    pub fn digest(&self, genesis: &GenesisHash) -> Hash32 {
        Hash32(tagged_hash("offline/hop", &[&genesis.0, &self.to_bytes()]))
    }
}

/// A hop with both signatures of its giver, and the chip's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedHop {
    pub hop: Hop,
    pub keys: PublicKeys,
    pub sig: HybridSig,
    pub chip: Option<ChipSig>,
}
impl SignedHop {
    /// Signs without asking any journal. Wallets use
    /// [`crate::Journal`], which refuses to sign twice.
    pub fn sign_unchecked(
        genesis: &GenesisHash,
        hop: Hop,
        key: &KeyPair,
        chip: Option<&dyn ChipSigner>,
    ) -> Result<Self> {
        let digest = hop.digest(genesis);
        Ok(Self {
            keys: key.public().clone(),
            sig: key.sign(SigPurpose::Offline, &digest.0)?,
            chip: chip.map(|c| c.sign(&chip_message(&digest.0))).transpose()?,
            hop,
        })
    }
    pub fn signer(&self) -> OwnerCommit {
        self.keys.commit()
    }
    /// Both signatures, and the chip's if the signer has one.
    pub fn verify(&self, genesis: &GenesisHash, chip: Option<&ChipKey>) -> Result<Hash32> {
        let digest = self.hop.digest(genesis);
        check_wallet_keys(&self.keys)?;
        self.keys
            .verify(SigPurpose::Offline, &digest.0, &self.sig)?;
        match (chip, &self.chip) {
            (Some(key), Some(sig)) => key.verify(&digest.0, sig)?,
            (Some(_), None) => return Err(Error::Rule("the chip did not sign")),
            (None, None) => {}
            (None, Some(_)) => return Err(Error::Rule("unexpected chip signature")),
        }
        Ok(digest)
    }
}
impl Encode for SignedHop {
    fn encode(&self, o: &mut Vec<u8>) {
        self.hop.encode(o);
        self.keys.encode(o);
        self.sig.encode(o);
        put_option(o, &self.chip);
    }
}
impl Decode for SignedHop {
    const MAX_BYTES: usize =
        Hop::MAX_BYTES + PublicKeys::MAX_BYTES + HybridSig::MAX_BYTES + 1 + ChipSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        Ok(Self {
            hop: Decode::decode(r)?,
            keys: Decode::decode(r)?,
            sig: Decode::decode(r)?,
            chip: r.option()?,
        })
    }
}

/// A lot with the proof that it is final on chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenLot {
    pub lot: Lot,
    pub proof: Vec<u8>,
}
impl Encode for ProvenLot {
    fn encode(&self, o: &mut Vec<u8>) {
        self.lot.encode(o);
        put_bytes(o, &self.proof);
    }
}
impl Decode for ProvenLot {
    const MAX_BYTES: usize = Lot::MAX_BYTES + 4 + MAX_LOT_PROOF_BYTES;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        Ok(Self {
            lot: Decode::decode(r)?,
            proof: r.bytes(MAX_LOT_PROOF_BYTES, "lot proof")?,
        })
    }
}

/// Everything a holder carries about one note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldNote {
    pub note: ProvenLot,
    pub hops: Vec<SignedHop>,
    /// Lots of those who passed it on, one per hop after the first.
    pub relays: Vec<ProvenLot>,
}
impl HeldNote {
    pub fn lot(&self, id: &Hash32) -> Option<&Lot> {
        std::iter::once(&self.note)
            .chain(&self.relays)
            .map(|p| &p.lot)
            .find(|l| l.id == *id)
    }
}
impl Encode for HeldNote {
    fn encode(&self, o: &mut Vec<u8>) {
        self.note.encode(o);
        put_list(o, &self.hops);
        put_list(o, &self.relays);
    }
}
impl Decode for HeldNote {
    const MAX_BYTES: usize =
        MAX_HOPS * (ProvenLot::MAX_BYTES + SignedHop::MAX_BYTES) + ProvenLot::MAX_BYTES + 8;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        Ok(Self {
            note: Decode::decode(r)?,
            hops: r.list(MAX_HOPS, "hops")?,
            relays: r.list(MAX_HOPS, "relay lots")?,
        })
    }
}

/// Phones sign with wallet keys, which are the stronger kind. Money sent
/// to a validator key could not be spent.
pub(crate) fn check_wallet_keys(keys: &PublicKeys) -> Result<()> {
    ensure(keys.role() == KeyRole::Wallet, "not a wallet key")
}

/// Answers whether a lot is final on chain, without internet.
pub trait Anchor {
    fn check(&self, lot: &ProvenLot) -> Result<()>;
}

pub(crate) fn check_relay_count(held: &HeldNote) -> Result<()> {
    ensure(
        held.relays.len() == held.hops.len().saturating_sub(1),
        "one relay lot per hop after the first",
    )
}
