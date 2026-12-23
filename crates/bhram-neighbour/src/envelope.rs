//! What the helper carries: sealed to one door, padded to a size class,
//! nothing in it that he could recognise a second time.
//!
//! Door: a member's node that takes envelopes. Its sealing key is signed
//! by the member's vote key and changes every few days, so that a stolen
//! key opens little.

use crate::light::{Answer, Light, CLOCK_MS};
use bhram_core::encoding::{put_bytes, Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, GenesisHash, HybridSig, KeyPair, OwnerCommit, Result, SigPurpose};
use bhram_vote::types::{Epoch, PaymentId};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;
use ml_kem::{Decapsulate, KeyExport, MlKem768};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

const EK: usize = 1184;
const CT: usize = 1088;
const TAG: usize = 16;
/// In front of the sealed part: door, X25519, ML-KEM.
const HEAD: usize = 8 + 32 + CT;
const SALT: usize = 32;

/// Every envelope and every answer has one of these sizes. A public
/// payment fits the second, a private one with its proof the fourth.
pub const SIZES: [usize; 5] = [4 << 10, 16 << 10, 64 << 10, 320 << 10, 1 << 20];
/// The last of them.
pub const LARGEST: usize = 1 << 20;

const BROKEN: CoreError = CoreError::Rule("this envelope does not open");

/// A door as the phone learns it while online.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Door {
    pub member: OwnerCommit,
    pub until_ms: u64,
    x: [u8; 32],
    ek: Box<[u8; EK]>,
    sig: HybridSig,
}
impl Door {
    fn digest(&self, genesis: &GenesisHash) -> [u8; 32] {
        let mut b = Vec::new();
        self.body(&mut b);
        tagged_hash("neighbour-door", &[&genesis.0, &b])
    }
    fn body(&self, o: &mut Vec<u8>) {
        self.member.encode(o);
        self.until_ms.encode(o);
        o.extend_from_slice(&self.x);
        o.extend_from_slice(self.ek.as_slice());
    }
    /// Only doors of members that `light` knows, and only while they last.
    pub fn check(&self, genesis: &GenesisHash, light: &Light, now: u64) -> Result<()> {
        if self.until_ms.saturating_add(CLOCK_MS) < now {
            return Err(CoreError::Rule("this door is closed"));
        }
        let keys = light.member(&self.member);
        let keys = keys.ok_or(CoreError::Rule("this door belongs to no member"))?;
        keys.verify(SigPurpose::Handshake, &self.digest(genesis), &self.sig)
    }
    /// Stands on the envelope, so that the helper knows where to go. The
    /// same for all who use this door.
    pub fn name(&self) -> [u8; 8] {
        name(&self.x, &self.ek)
    }
}
fn name(x: &[u8; 32], ek: &[u8; EK]) -> [u8; 8] {
    let [a, b, c, d, e, f, g, h, ..] = tagged_hash("neighbour-door-name", &[x, ek]);
    [a, b, c, d, e, f, g, h]
}
impl Encode for Door {
    fn encode(&self, o: &mut Vec<u8>) {
        self.body(o);
        self.sig.encode(o);
    }
}
impl Decode for Door {
    const MAX_BYTES: usize = 40 + 32 + EK + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            member: Decode::decode(r)?,
            until_ms: r.u64()?,
            x: r.array()?,
            ek: Box::new(r.array()?),
            sig: Decode::decode(r)?,
        })
    }
}

/// The node's half. Forget it when the door's time is over.
pub struct DoorKey {
    x: StaticSecret,
    dk: Box<ml_kem::DecapsulationKey<MlKem768>>,
    ek: Box<[u8; EK]>,
}
impl DoorKey {
    /// `random`: fresh from the system's generator.
    pub fn new(random: &Zeroizing<[u8; 96]>) -> Result<Self> {
        let mut r = Reader::new(random.as_slice());
        let x = StaticSecret::from(r.array::<32>()?);
        let seed: [u8; 64] = r.array()?;
        let dk = Box::new(ml_kem::DecapsulationKey::<MlKem768>::from_seed(seed.into()));
        let ek = dk.encapsulation_key().to_bytes();
        let ek = Box::new(ek.as_slice().try_into().map_err(|_| BROKEN)?);
        Ok(Self { x, dk, ek })
    }
    pub fn publish(
        &self,
        genesis: &GenesisHash,
        vote_key: &KeyPair,
        until_ms: u64,
    ) -> Result<Door> {
        let mut d = Door {
            member: vote_key.commit(),
            until_ms,
            x: *PublicKey::from(&self.x).as_bytes(),
            ek: self.ek.clone(),
            // Replaced below; the digest does not cover it.
            sig: vote_key.sign(SigPurpose::Handshake, &[0; 32])?,
        };
        d.sig = vote_key.sign(SigPurpose::Handshake, &d.digest(genesis))?;
        Ok(d)
    }
    /// What a helper brought. An error: rubbish, or for another door.
    pub fn open(&self, bytes: &[u8]) -> Result<Request> {
        if !SIZES.contains(&bytes.len()) {
            return Err(BROKEN);
        }
        let mut r = Reader::new(bytes);
        let to: [u8; 8] = r.array()?;
        let (x, ct): ([u8; 32], [u8; CT]) = (r.array()?, r.array()?);
        if to != name(PublicKey::from(&self.x).as_bytes(), &self.ek) {
            return Err(BROKEN);
        }
        let dh = self.x.diffie_hellman(&PublicKey::from(x));
        let kem = self.dk.decapsulate(&ct.into());
        let (head, sealed) = bytes.split_at_checked(HEAD).ok_or(BROKEN)?;
        let key = request_key(&dh, kem.as_slice(), head)?;
        Request::from_bytes(&unpad(&open(&key, head, sealed)?)?)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum What {
    /// The payment as the node's `POST /v1/tx` takes it, with its proof.
    /// The door puts it to the vote and answers with the count.
    Pay(Vec<u8>),
    /// What became of this payment? Also asked long after.
    Ask(PaymentId),
    /// P4: keep the count of this payment and show it when a record shows
    /// a quarrel.
    Keep(PaymentId),
    /// Only the newest page.
    Page,
}
/// Inside the envelope. No `Debug`: it holds a key.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub what: What,
    /// Newest record the phone has checked.
    pub known: Epoch,
    /// Seals the answer. Fresh for every envelope.
    reply: Zeroizing<[u8; 32]>,
}
impl Encode for Request {
    fn encode(&self, o: &mut Vec<u8>) {
        match &self.what {
            What::Pay(b) => {
                o.push(0);
                put_bytes(o, b);
            }
            What::Ask(id) => {
                o.push(1);
                id.encode(o);
            }
            What::Keep(id) => {
                o.push(2);
                id.encode(o);
            }
            What::Page => o.push(3),
        }
        self.known.encode(o);
        o.extend_from_slice(self.reply.as_slice());
    }
}
impl Decode for Request {
    const MAX_BYTES: usize = LARGEST;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            what: match r.u8()? {
                0 => What::Pay(r.bytes(LARGEST, "payment")?),
                1 => What::Ask(Decode::decode(r)?),
                2 => What::Keep(Decode::decode(r)?),
                3 => What::Page,
                _ => return Err(CoreError::Invalid("request")),
            },
            known: r.u64()?,
            reply: Zeroizing::new(r.array()?),
        })
    }
}
impl Request {
    /// The door's answer. `salt`: 32 fresh random bytes for each answer;
    /// the same envelope may be answered more than once.
    pub fn answer(&self, answer: &Answer, salt: &[u8; SALT]) -> Result<Vec<u8>> {
        let key = answer_key(&self.reply, salt)?;
        let mut out = salt.to_vec();
        let plain = pad(&answer.to_bytes(), SALT + TAG)?;
        out.extend(seal(&key, salt, &plain)?);
        Ok(out)
    }
}

/// Opens the answer to one envelope. The two phones of a payment share
/// it, so either can take the answer from the air.
#[derive(Clone)]
pub struct ReplyKey(Zeroizing<[u8; 32]>);
impl ReplyKey {
    pub fn open(&self, bytes: &[u8]) -> Result<Answer> {
        if !SIZES.contains(&bytes.len()) {
            return Err(BROKEN);
        }
        let (salt, sealed) = bytes.split_at_checked(SALT).ok_or(BROKEN)?;
        let key = answer_key(&self.0, salt)?;
        Answer::from_bytes(&unpad(&open(&key, salt, sealed)?)?)
    }
}

/// A new envelope. Make one for **each** helper, also for the same
/// question. `random`: fresh from the system's generator.
pub fn envelope(
    door: &Door,
    what: What,
    known: Epoch,
    random: &Zeroizing<[u8; 96]>,
) -> Result<(Vec<u8>, ReplyKey)> {
    let mut r = Reader::new(random.as_slice());
    let x = StaticSecret::from(r.array::<32>()?);
    let m = Zeroizing::new(r.array::<32>()?);
    let reply = Zeroizing::new(r.array::<32>()?);
    let ek = ml_kem::EncapsulationKey::<MlKem768>::new(&(*door.ek).into())
        .map_err(|_| CoreError::BadPublicKey)?;
    let (ct, kem) = ek.encapsulate_deterministic(&(*m).into());
    let dh = x.diffie_hellman(&PublicKey::from(door.x));
    let mut out = door.name().to_vec();
    out.extend_from_slice(PublicKey::from(&x).as_bytes());
    out.extend_from_slice(ct.as_slice());
    let key = request_key(&dh, kem.as_slice(), &out)?;
    let request = Request {
        what,
        known,
        reply: reply.clone(),
    };
    let plain = pad(&Zeroizing::new(request.to_bytes()), HEAD + TAG)?;
    let sealed = seal(&key, &out, &plain)?;
    out.extend(sealed);
    Ok((out, ReplyKey(reply)))
}

/// What a caller sends into the room. New random bytes for every call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Call {
    pub nonce: [u8; 8],
    pub door: [u8; 8],
    /// Place in [`SIZES`] of the envelope.
    pub size: u8,
}
impl Call {
    pub fn bytes(&self) -> Option<usize> {
        SIZES.get(usize::from(self.size)).copied()
    }
    /// For an envelope that is ready.
    pub fn of(envelope: &[u8], nonce: [u8; 8]) -> Option<Self> {
        let size = SIZES.iter().position(|s| *s == envelope.len())?;
        Some(Self {
            nonce,
            door: *envelope.first_chunk()?,
            size: u8::try_from(size).ok()?,
        })
    }
}
impl Encode for Call {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.nonce);
        o.extend_from_slice(&self.door);
        o.push(self.size);
    }
}
impl Decode for Call {
    const MAX_BYTES: usize = 17;
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let c = Self {
            nonce: r.array()?,
            door: r.array()?,
            size: r.u8()?,
        };
        c.bytes().ok_or(CoreError::Invalid("size"))?;
        Ok(c)
    }
}

type Key = Zeroizing<[u8; 32]>;
fn derive(salt: &[u8], secret: &[u8], info: &[u8]) -> Result<Key> {
    let mut k = Zeroizing::new([0; 32]);
    hkdf::Hkdf::<sha2::Sha256>::new(Some(salt), secret)
        .expand(info, k.as_mut_slice())
        .map_err(|_| BROKEN)?;
    Ok(k)
}
fn request_key(dh: &x25519_dalek::SharedSecret, kem: &[u8], head: &[u8]) -> Result<Key> {
    if !dh.was_contributory() {
        return Err(BROKEN);
    }
    let secret = Zeroizing::new([dh.as_bytes().as_slice(), kem].concat());
    derive(head, &secret, b"BHRAM neighbour request")
}
fn answer_key(reply: &[u8; 32], salt: &[u8]) -> Result<Key> {
    derive(salt, reply, b"BHRAM neighbour answer")
}
/// Each key seals one message, so the nonce may be fixed.
fn seal(key: &Key, aad: &[u8], msg: &[u8]) -> Result<Vec<u8>> {
    ChaCha20Poly1305::new(&(**key).into())
        .encrypt(&[0; 12].into(), Payload { msg, aad })
        .map_err(|_| BROKEN)
}
fn open(key: &Key, aad: &[u8], msg: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    ChaCha20Poly1305::new(&(**key).into())
        .decrypt(&[0; 12].into(), Payload { msg, aad })
        .map(Zeroizing::new)
        .map_err(|_| BROKEN)
}
/// Length, content, zeros: together with `around` one of [`SIZES`].
fn pad(content: &[u8], around: usize) -> Result<Zeroizing<Vec<u8>>> {
    let need = content.len().saturating_add(4).saturating_add(around);
    let size = SIZES.iter().find(|s| **s >= need);
    let size = size.ok_or(CoreError::TooLarge("envelope"))?;
    let mut out = Zeroizing::new(Vec::with_capacity(*size));
    put_bytes(&mut out, content);
    out.resize(size.saturating_sub(around), 0);
    Ok(out)
}
fn unpad(padded: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let mut r = Reader::new(padded);
    Ok(Zeroizing::new(r.bytes(LARGEST, "envelope")?))
}
