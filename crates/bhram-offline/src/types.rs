//! What is signed, stored and carried.

use crate::error::{ensure, Error, Result};
use crate::params::*;
use bhram_core::encoding::{put_bytes, put_list, put_option};
use bhram_core::hash::tagged_hash;
use bhram_core::keys::{HybridSig, KeyPair, PublicKeys, SigPurpose};
use bhram_core::{Amount, CoreError, Decode, Encode, GenesisHash, Hash32, OwnerCommit, Reader};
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

/// Compressed P-256 point of a chip key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChipKey(pub [u8; 33]);
impl ChipKey {
    pub(crate) fn from_sec1(bytes: &[u8]) -> Option<Self> {
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(bytes).ok()?;
        key.to_sec1_point(true).as_bytes().try_into().ok().map(Self)
    }
    /// ECDSA P-256 with SHA-256, as both phone families sign.
    pub fn verify(&self, digest: &[u8; 32], sig: &ChipSig) -> Result<()> {
        let bad = Error::Core(CoreError::BadSignature);
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(&self.0).map_err(|_| bad.clone())?;
        let sig = p256::ecdsa::Signature::from_slice(&sig.0).map_err(|_| bad.clone())?;
        key.verify(&chip_message(digest), &sig).map_err(|_| bad)
    }
}
impl Encode for ChipKey {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}
impl Decode for ChipKey {
    const MAX_BYTES: usize = 33;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        Self::from_sec1(&r.array::<33>()?).ok_or(CoreError::BadPublicKey)
    }
}

/// `r || s`. Phones hand out DER; the app converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChipSig(pub [u8; 64]);
impl Encode for ChipSig {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}
impl Decode for ChipSig {
    const MAX_BYTES: usize = 64;
    fn decode(r: &mut Reader<'_>) -> CoreResult<Self> {
        r.array().map(Self)
    }
}

/// The bytes a chip is asked to sign for a hop.
pub fn chip_message(digest: &[u8; 32]) -> Vec<u8> {
    [b"BHRAM offline hop v1".as_slice(), digest].concat()
}

/// The phone's security chip.
pub trait ChipSigner {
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
    const MAX_BYTES: usize = 32 + 2 + 64 + 34 + 24 + 64;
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
    },
    /// To the chain. The holder says: I have not passed this on.
    Redeem { payout: OwnerCommit },
}
impl Target {
    /// Who receives. Claiming a note on chain counts as giving it to the
    /// chain, so claiming and also spending it is a copy like any other.
    /// Everything else about a hop may differ between two signatures
    /// without meaning anything.
    pub fn receiver(&self) -> OwnerCommit {
        match self {
            Self::Pay { receiver, .. } => *receiver,
            Self::Redeem { .. } => OwnerCommit(tagged_hash("offline/the-chain", &[])),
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
            }
            Target::Redeem { payout } => {
                o.push(1);
                payout.encode(o);
            }
        }
    }
}
impl Decode for Hop {
    const MAX_BYTES: usize = 65 + 1 + 32 * 5 + 18;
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
    const MAX_BYTES: usize = Hop::MAX_BYTES + PublicKeys::MAX_BYTES + HybridSig::BYTES + 65;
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
