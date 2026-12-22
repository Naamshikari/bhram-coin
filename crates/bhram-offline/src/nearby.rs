//! Owner's point 4: a second phone close by that carries the same note.
//!
//! The receiver asks into the room: "who has the note I was just
//! offered?" The question is a hash with a fresh random number in it, so
//! a listener who does not know the note learns nothing and cannot link
//! two questions. A phone that has the note answers and signs with the
//! note's key, so a joker cannot raise a false alarm.
//!
//! This only ever warns. Silence proves nothing: the thief's second
//! phone can be off, or its app changed. An answer is not a proof
//! either; only two hops to two receivers are.

use crate::error::{Error, Result};
use bhram_core::encoding::{Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::keys::{HybridSig, KeyPair, PublicKeys, SigPurpose};
use bhram_core::{CoreError, Hash32};
use std::collections::BTreeSet;

/// Broadcast by the receiver, new for every transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    pub nonce: [u8; 32],
    tag: [u8; 16],
}
/// `phone` is a random name for this one question, not an identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub phone: [u8; 16],
    tag: [u8; 16],
    sig: HybridSig,
}

fn short(tag: &str, parts: &[&[u8]]) -> [u8; 16] {
    let mut out = [0; 16];
    for (o, h) in out.iter_mut().zip(tagged_hash(tag, parts)) {
        *o = h;
    }
    out
}
fn answer_digest(note: &Hash32, nonce: &[u8; 32], phone: &[u8; 16]) -> [u8; 32] {
    tagged_hash("offline/nearby-answer", &[&note.0, nonce, phone])
}

impl Ask {
    pub fn new(note: &Hash32, nonce: [u8; 32]) -> Self {
        Self {
            nonce,
            tag: short("offline/nearby-ask", &[&note.0, &nonce]),
        }
    }
    /// Is this about a note I have?
    pub fn is_about(&self, note: &Hash32) -> bool {
        self.tag == short("offline/nearby-ask", &[&note.0, &self.nonce])
    }
}

/// What a phone with the note says. `phone` is drawn at random once per
/// question; the giver's own phone uses the name it gave in the session.
pub fn answer(note: &Hash32, ask: &Ask, phone: [u8; 16], key: &KeyPair) -> Result<Answer> {
    if !ask.is_about(note) {
        return Err(Error::Rule("the question is about another note"));
    }
    Ok(Answer {
        phone,
        tag: short("offline/nearby-tag", &[&note.0, &ask.nonce, &phone]),
        sig: key.sign(
            SigPurpose::Offline,
            &answer_digest(note, &ask.nonce, &phone),
        )?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nearby {
    /// Nobody else answered. Not a sign that there is no copy.
    NothingSeen,
    /// Another phone holds the giver's key for this note.
    SecondPhone,
}

/// Most answers looked at per question.
pub const MAX_ANSWERS: usize = 16;

pub fn judge(
    note: &Hash32,
    ask: &Ask,
    giver: &PublicKeys,
    givers_phone: &[u8; 16],
    answers: &[Answer],
) -> Nearby {
    let mut seen = BTreeSet::new();
    for a in answers.iter().take(MAX_ANSWERS) {
        let real = a.phone != *givers_phone
            && seen.insert(a.phone)
            && a.tag == short("offline/nearby-tag", &[&note.0, &ask.nonce, &a.phone])
            && giver
                .verify(
                    SigPurpose::Offline,
                    &answer_digest(note, &ask.nonce, &a.phone),
                    &a.sig,
                )
                .is_ok();
        if real {
            return Nearby::SecondPhone;
        }
    }
    Nearby::NothingSeen
}

/// Lets two phones of one owner recognise each other without telling a
/// listener that they belong together. `secret` is shared by the owner's
/// phones when they are paired.
pub fn own_hello(secret: &[u8; 32], nonce: &[u8; 32]) -> [u8; 16] {
    short("offline/own-hello", &[secret, nonce])
}
/// Answer to a hello: proves the secret for the other side's fresh nonce
/// and fixes both nonces, so a recording is worthless.
pub fn own_reply(secret: &[u8; 32], theirs: &[u8; 32], mine: &[u8; 32]) -> [u8; 32] {
    tagged_hash("offline/own-reply", &[secret, theirs, mine])
}

impl Encode for Ask {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.nonce);
        o.extend_from_slice(&self.tag);
    }
}
impl Decode for Ask {
    const MAX_BYTES: usize = 48;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            nonce: r.array()?,
            tag: r.array()?,
        })
    }
}
impl Encode for Answer {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&self.phone);
        o.extend_from_slice(&self.tag);
        self.sig.encode(o);
    }
}
impl Decode for Answer {
    const MAX_BYTES: usize = 32 + HybridSig::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        Ok(Self {
            phone: r.array()?,
            tag: r.array()?,
            sig: Decode::decode(r)?,
        })
    }
}
