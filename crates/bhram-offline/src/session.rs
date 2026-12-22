//! One transfer between two phones: who talks to whom is fixed before
//! anything is signed, and the signed hop names this very session.
//!
//! Invite (receiver to giver, by QR or NFC tap) -> Hello (giver) ->
//! encrypted: Offer -> Accept or Refuse -> Deliver -> Receipt.
//! Both sides sign the exchange with their hybrid keys; the encryption
//! key comes from X25519 and ML-KEM-768 together.
//!
//! The binding does not depend on the carriers. The hop names the session
//! id, the receiver takes only a hop that names his own open session, and
//! the duplicate check asks a question derived from the session's secret.
//! One radio is enough and five change nothing about it.
//!
//! Relay attack, the honest limits: somebody can forward radio traffic
//! between two far away phones. The session then still ends at exactly
//! the two phones that signed, so the relay can neither redirect nor
//! copy the money; but "the phone in front of me" is not proven. NFC
//! and Bluetooth range is no proof of distance. Only UWB ranging tied
//! to this session measures it; see [`crate::proximity`]. The screens show [`Session::words`] so that two
//! people can compare them.

use crate::error::{Error, Result};
use crate::journal::Invitation;
use crate::params::MAX_WINDOW_MS;
use crate::types::*;
use bhram_core::encoding::{put_bytes, Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::keys::{HybridSig, KeyPair, PublicKeys, SigPurpose};
use bhram_core::{Amount, CoreError, GenesisHash, Hash32, OwnerCommit};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;
use ml_kem::{Decapsulate, KeyExport, MlKem768};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

const EK: usize = 1184;
const CT: usize = 1088;
const BROKEN: Error = Error::Session("the transfer session is broken");

/// What the receiver shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    pub keys: PublicKeys,
    pub nonce: [u8; 32],
    pub from_ms: u64,
    pub until_ms: u64,
    /// Asked for; the giver's note must be worth exactly this.
    pub value: Amount,
    x: [u8; 32],
    ek: Box<[u8; EK]>,
    sig: HybridSig,
}
/// The giver's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub keys: PublicKeys,
    /// Random name of the giver's phone for the nearby check.
    pub phone: [u8; 16],
    x: [u8; 32],
    ct: Box<[u8; CT]>,
    sig: HybridSig,
}

impl Invite {
    fn body(&self, o: &mut Vec<u8>) {
        self.keys.encode(o);
        o.extend_from_slice(&self.nonce);
        self.from_ms.encode(o);
        self.until_ms.encode(o);
        self.value.encode(o);
        o.extend_from_slice(&self.x);
        o.extend_from_slice(self.ek.as_slice());
    }
    fn digest(&self, genesis: &GenesisHash) -> [u8; 32] {
        let mut b = Vec::new();
        self.body(&mut b);
        tagged_hash("offline/invite", &[&genesis.0, &b])
    }
    pub fn receiver(&self) -> OwnerCommit {
        self.keys.commit()
    }
    pub fn verify(&self, genesis: &GenesisHash) -> Result<()> {
        if self.from_ms > self.until_ms || self.until_ms - self.from_ms > MAX_WINDOW_MS {
            return Err(Error::Session("the invitation's window is not valid"));
        }
        check_wallet_keys(&self.keys)?;
        Ok(self
            .keys
            .verify(SigPurpose::Offline, &self.digest(genesis), &self.sig)?)
    }
}
impl Hello {
    fn body(&self, o: &mut Vec<u8>) {
        self.keys.encode(o);
        o.extend_from_slice(&self.phone);
        o.extend_from_slice(&self.x);
        o.extend_from_slice(self.ct.as_slice());
    }
    /// Session id: everything both sides said so far.
    fn transcript(&self, genesis: &GenesisHash, invite: &Invite) -> Hash32 {
        let mut b = Vec::new();
        self.body(&mut b);
        Hash32(tagged_hash(
            "offline/session",
            &[&genesis.0, &invite.to_bytes(), &b],
        ))
    }
}

/// The receiver's half until the hello arrives. One use.
pub struct Waiting {
    invite: Invite,
    x: StaticSecret,
    dk: Box<ml_kem::DecapsulationKey<MlKem768>>,
}

/// `random` must be fresh random bytes from the phone's system generator.
pub fn invite(
    genesis: &GenesisHash,
    key: &KeyPair,
    value: Amount,
    from_ms: u64,
    until_ms: u64,
    random: &Zeroizing<[u8; 128]>,
) -> Result<Waiting> {
    let mut r = Reader::new(random.as_slice());
    let nonce: [u8; 32] = r.array()?;
    let x = StaticSecret::from(r.array::<32>()?);
    let seed: [u8; 64] = r.array()?;
    let dk = Box::new(ml_kem::DecapsulationKey::<MlKem768>::from_seed(seed.into()));
    let ek: [u8; EK] = dk
        .encapsulation_key()
        .to_bytes()
        .as_slice()
        .try_into()
        .map_err(|_| BROKEN)?;
    let mut inv = Invite {
        keys: key.public().clone(),
        nonce,
        from_ms,
        until_ms,
        value,
        x: *PublicKey::from(&x).as_bytes(),
        ek: Box::new(ek),
        // Replaced below; the digest does not cover it.
        sig: key.sign(SigPurpose::Offline, &[0; 32])?,
    };
    inv.sig = key.sign(SigPurpose::Offline, &inv.digest(genesis))?;
    inv.verify(genesis)?;
    Ok(Waiting { invite: inv, x, dk })
}

/// The giver answers a checked invitation.
pub fn hello(
    genesis: &GenesisHash,
    key: &KeyPair,
    invite: &Invite,
    random: &Zeroizing<[u8; 80]>,
) -> Result<(Hello, Session)> {
    invite.verify(genesis)?;
    let mut r = Reader::new(random.as_slice());
    let x = StaticSecret::from(r.array::<32>()?);
    let m: [u8; 32] = r.array()?;
    let phone = r.array()?;
    let ek = ml_kem::EncapsulationKey::<MlKem768>::new(&(*invite.ek).into())
        .map_err(|_| Error::Session("bad key in the invitation"))?;
    let (ct, kem) = ek.encapsulate_deterministic(&m.into());
    let dh = x.diffie_hellman(&PublicKey::from(invite.x));
    let mut h = Hello {
        keys: key.public().clone(),
        phone,
        x: *PublicKey::from(&x).as_bytes(),
        ct: Box::new(ct.as_slice().try_into().map_err(|_| BROKEN)?),
        sig: key.sign(SigPurpose::Offline, &[0; 32])?,
    };
    let id = h.transcript(genesis, invite);
    h.sig = key.sign(SigPurpose::Offline, &id.0)?;
    let s = Session::new(id, invite, &h, dh, kem.as_slice(), true)?;
    Ok((h, s))
}

impl Waiting {
    pub fn invite(&self) -> &Invite {
        &self.invite
    }
    pub fn finish(self, genesis: &GenesisHash, h: &Hello) -> Result<Session> {
        let id = h.transcript(genesis, &self.invite);
        check_wallet_keys(&h.keys)?;
        h.keys.verify(SigPurpose::Offline, &id.0, &h.sig)?;
        let kem = self.dk.decapsulate(&(*h.ct).into());
        let dh = self.x.diffie_hellman(&PublicKey::from(h.x));
        Session::new(id, &self.invite, h, dh, kem.as_slice(), false)
    }
}

/// An open, authenticated session.
pub struct Session {
    id: Hash32,
    pub giver: PublicKeys,
    pub givers_phone: [u8; 16],
    invitation: Invitation,
    value: Amount,
    send: Zeroizing<[u8; 32]>,
    receive: Zeroizing<[u8; 32]>,
    frame: Zeroizing<[u8; 32]>,
    uwb: Zeroizing<[u8; 16]>,
    nearby: Zeroizing<[u8; 32]>,
    sent: u64,
    received: u64,
}

impl Session {
    fn new(
        id: Hash32,
        invite: &Invite,
        hello: &Hello,
        dh: x25519_dalek::SharedSecret,
        kem: &[u8],
        giver: bool,
    ) -> Result<Self> {
        if !dh.was_contributory() {
            return Err(Error::Session("bad key exchange"));
        }
        if invite.keys == hello.keys {
            return Err(Error::Session("both sides are the same phone"));
        }
        let secret = Zeroizing::new([dh.as_bytes().as_slice(), kem].concat());
        let kdf = hkdf::Hkdf::<sha2::Sha256>::new(Some(&id.0), &secret);
        let key = |what: &[u8]| -> Result<Zeroizing<[u8; 32]>> {
            let mut k = Zeroizing::new([0; 32]);
            kdf.expand(what, k.as_mut_slice()).map_err(|_| BROKEN)?;
            Ok(k)
        };
        let (g, r) = (key(b"giver")?, key(b"receiver")?);
        let (send, receive) = if giver { (g, r) } else { (r, g) };
        let mut uwb = Zeroizing::new([0; 16]);
        kdf.expand(b"uwb", uwb.as_mut_slice()).map_err(|_| BROKEN)?;
        Ok(Self {
            id,
            giver: hello.keys.clone(),
            givers_phone: hello.phone,
            invitation: Invitation {
                receiver: invite.receiver(),
                nonce: invite.nonce,
                from_ms: invite.from_ms,
                until_ms: invite.until_ms,
                session: id,
            },
            value: invite.value,
            send,
            receive,
            frame: key(b"frames")?,
            uwb,
            nearby: key(b"nearby")?,
            sent: 0,
            received: 0,
        })
    }
    pub fn id(&self) -> Hash32 {
        self.id
    }
    /// What the hop of this session must say.
    pub fn invitation(&self) -> &Invitation {
        &self.invitation
    }
    pub fn value(&self) -> Amount {
        self.value
    }
    /// Key for [`crate::frames`].
    pub fn frame_key(&self) -> &[u8; 32] {
        &self.frame
    }
    /// Key for secure UWB ranging (scrambled timestamp sequence).
    pub fn uwb_key(&self) -> &[u8; 16] {
        &self.uwb
    }
    /// The question for the duplicate check of this transfer. Both sides
    /// derive the same one, so an answer belongs to this session and to
    /// no other, whichever radio carries it; a listener cannot tell which
    /// session or note it is about.
    pub fn ask(&self, note: &Hash32) -> crate::nearby::Ask {
        crate::nearby::Ask::new(note, *self.nearby)
    }
    /// Six digits both screens show. A middleman with his own session to
    /// each side shows two different numbers.
    pub fn words(&self) -> u32 {
        let [a, b, c, d, ..] = tagged_hash("offline/words", &[&self.id.0]);
        u32::from_le_bytes([a, b, c, d]) % 1_000_000
    }

    /// Messages are numbered; a lost one is sent again with the same
    /// bytes by the frame layer, never sealed again.
    pub fn seal(&mut self, m: &Message) -> Result<Vec<u8>> {
        let out = seal(&self.send, self.sent, &self.id, &m.to_bytes())?;
        self.sent = self.sent.checked_add(1).ok_or(BROKEN)?;
        Ok(out)
    }
    pub fn open(&mut self, bytes: &[u8]) -> Result<Message> {
        let plain = open(&self.receive, self.received, &self.id, bytes)?;
        let m = Message::from_bytes(&plain)?;
        self.received = self.received.checked_add(1).ok_or(BROKEN)?;
        Ok(m)
    }
}

fn nonce(n: u64) -> chacha20poly1305::Nonce {
    let [a, b, c, d, e, f, g, h] = n.to_le_bytes();
    [0, 0, 0, 0, a, b, c, d, e, f, g, h].into()
}
fn seal(key: &[u8; 32], n: u64, id: &Hash32, msg: &[u8]) -> Result<Vec<u8>> {
    ChaCha20Poly1305::new(&(*key).into())
        .encrypt(&nonce(n), Payload { msg, aad: &id.0 })
        .map_err(|_| BROKEN)
}
fn open(key: &[u8; 32], n: u64, id: &Hash32, msg: &[u8]) -> Result<Vec<u8>> {
    ChaCha20Poly1305::new(&(*key).into())
        .decrypt(&nonce(n), Payload { msg, aad: &id.0 })
        .map_err(|_| Error::Session("message refused"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// The note as the giver holds it, before the new hop, and the lot
    /// the giver will use if he is not the issuer. `warned`: the giver's
    /// own phones already found this note on two of them (point 5).
    Offer {
        held: Box<HeldNote>,
        relay: Option<Box<ProvenLot>>,
        warned: bool,
    },
    Accept,
    Refuse,
    Deliver(Box<SignedHop>),
    /// Digest of the hop the receiver now holds.
    Receipt(Hash32),
    /// This phone's discovery token for UWB ranging, where the platform
    /// allows no key of our own. See [`crate::proximity`].
    RangingToken(Vec<u8>),
    /// Sent before the offer if the receiver may not know the validators
    /// who signed its certificates.
    Validators(Box<crate::ledger::Handover>),
}
impl Encode for Message {
    fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Offer {
                held,
                relay,
                warned,
            } => {
                o.push(0);
                held.encode(o);
                match relay {
                    None => o.push(0),
                    Some(r) => {
                        o.push(1);
                        r.encode(o);
                    }
                }
                o.push(u8::from(*warned));
            }
            Self::Accept => o.push(1),
            Self::Refuse => o.push(2),
            Self::Deliver(h) => {
                o.push(3);
                h.encode(o);
            }
            Self::Receipt(h) => {
                o.push(4);
                h.encode(o);
            }
            Self::RangingToken(t) => {
                o.push(6);
                put_bytes(o, t);
            }
            Self::Validators(v) => {
                o.push(5);
                v.encode(o);
            }
        }
    }
}
impl Decode for Message {
    const MAX_BYTES: usize = HeldNote::MAX_BYTES + ProvenLot::MAX_BYTES + 3;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(match r.u8()? {
            0 => Self::Offer {
                held: Box::new(Decode::decode(r)?),
                relay: r.option()?.map(Box::new),
                warned: r.bool()?,
            },
            1 => Self::Accept,
            2 => Self::Refuse,
            3 => Self::Deliver(Box::new(Decode::decode(r)?)),
            4 => Self::Receipt(Decode::decode(r)?),
            5 => Self::Validators(Box::new(Decode::decode(r)?)),
            6 => Self::RangingToken(r.bytes(1_024, "ranging token")?),
            _ => return Err(CoreError::Invalid("message")),
        })
    }
}

impl Encode for Invite {
    fn encode(&self, o: &mut Vec<u8>) {
        self.body(o);
        self.sig.encode(o);
    }
}
impl Decode for Invite {
    const MAX_BYTES: usize = PublicKeys::MAX_BYTES + 32 + 24 + 32 + EK + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            keys: Decode::decode(r)?,
            nonce: r.array()?,
            from_ms: r.u64()?,
            until_ms: r.u64()?,
            value: Decode::decode(r)?,
            x: r.array()?,
            ek: Box::new(r.array()?),
            sig: Decode::decode(r)?,
        })
    }
}
impl Encode for Hello {
    fn encode(&self, o: &mut Vec<u8>) {
        self.body(o);
        self.sig.encode(o);
    }
}
impl Decode for Hello {
    const MAX_BYTES: usize = PublicKeys::MAX_BYTES + 48 + CT + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            keys: Decode::decode(r)?,
            phone: r.array()?,
            x: r.array()?,
            ct: Box::new(r.array()?),
            sig: Decode::decode(r)?,
        })
    }
}
