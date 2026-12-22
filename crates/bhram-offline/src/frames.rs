//! One bundle over every radio at once (owner's point 9).
//!
//! The bundle is turned into RaptorQ symbols (RFC 6330). Any set of
//! symbols a little larger than the bundle rebuilds it, no matter which
//! of NFC, Bluetooth, Wi-Fi, UWB or QR carried them or what was lost, so
//! no channel has to be reliable and none waits for another.
//!
//! The radios themselves are in the phone app, behind [`Channel`].

use crate::error::{Error, Result};
use bhram_core::hash::tagged_hash;
use bhram_core::Reader;
use hmac::{KeyInit, Mac};
use raptorq::{EncodingPacket, ObjectTransmissionInformation, PayloadId};
use raptorq::{SourceBlockDecoder, SourceBlockEncoder};
use std::collections::BTreeSet;

/// Bytes in one symbol, small enough for one NFC or Bluetooth packet.
pub const SYMBOL: usize = 208;
const HEAD: usize = 12;
const TAG: usize = 16;
/// Smallest packet a channel must carry.
pub const MIN_MTU: usize = HEAD + 4 + SYMBOL + TAG;
/// Largest bundle.
pub const MAX_BUNDLE: usize = 4 * 1024 * 1024;
/// Symbols past the needed number a receiver keeps before giving up.
const SPARE: usize = 64;

/// One radio, screen or cable.
pub trait Channel {
    /// Largest packet, at least [`MIN_MTU`].
    fn mtu(&self) -> usize;
    fn send(&mut self, packet: &[u8]);
    fn receive(&mut self) -> Option<Vec<u8>>;
}

/// Key for the first two messages, when there is no session yet. It
/// only catches damage; those messages carry their own signatures.
pub fn open_key(genesis: &bhram_core::GenesisHash) -> [u8; 32] {
    tagged_hash("offline/open-frames", &[&genesis.0])
}

fn config(len: usize) -> ObjectTransmissionInformation {
    ObjectTransmissionInformation::new(len as u64, SYMBOL as u16, 1, 1, 8)
}
fn tag(key: &[u8; 32], data: &[u8]) -> Result<hmac::Hmac<sha2::Sha256>> {
    let mut m = hmac::Hmac::<sha2::Sha256>::new_from_slice(key)
        .map_err(|_| Error::Session("bad frame key"))?;
    m.update(b"bhram-offline-frame");
    m.update(data);
    Ok(m)
}

/// Endless supply of packets for one bundle.
pub struct Sender {
    key: [u8; 32],
    stream: u64,
    len: u32,
    encoder: SourceBlockEncoder,
    data: Vec<u8>,
    source: u32,
    next: u32,
}
impl Sender {
    /// `stream` tells bundles of one session apart: count up.
    pub fn new(key: &[u8; 32], stream: u64, bundle: &[u8]) -> Result<Self> {
        let bad = Error::Session("bundle is empty or too large");
        if bundle.is_empty() || bundle.len() > MAX_BUNDLE {
            return Err(bad);
        }
        let mut data = bundle.to_vec();
        data.resize(bundle.len().div_ceil(SYMBOL) * SYMBOL, 0);
        Ok(Self {
            key: *key,
            stream,
            len: u32::try_from(bundle.len()).map_err(|_| bad.clone())?,
            encoder: SourceBlockEncoder::new(0, &config(data.len()), &data),
            source: u32::try_from(data.len() / SYMBOL).map_err(|_| bad)?,
            data,
            next: 0,
        })
    }
    /// The next packet for a channel. Never the same symbol twice, so
    /// every packet helps, whichever way it goes.
    pub fn packet(&mut self, mtu: usize) -> Result<Vec<u8>> {
        let n = mtu
            .checked_sub(HEAD + TAG)
            .map_or(0, |x| x / (4 + SYMBOL))
            .min(64);
        if n == 0 {
            return Err(Error::Session("this channel's packets are too small"));
        }
        let mut out = Vec::with_capacity(mtu);
        out.extend_from_slice(&self.stream.to_le_bytes());
        out.extend_from_slice(&self.len.to_le_bytes());
        for _ in 0..n {
            out.extend_from_slice(&self.next.to_le_bytes());
            if self.next < self.source {
                // The first symbols are the bundle itself.
                let from = self.next as usize * SYMBOL;
                let part = self.data.get(from..from + SYMBOL);
                out.extend_from_slice(part.ok_or(Error::Session("no more symbols"))?);
            } else {
                for p in self.encoder.repair_packets(self.next - self.source, 1) {
                    out.extend_from_slice(p.data());
                }
            }
            // 24-bit symbol numbers; start over long before the end.
            self.next = (self.next + 1) % (1 << 23);
        }
        let t = tag(&self.key, &out)?.finalize().into_bytes();
        out.extend(t.iter().take(TAG));
        Ok(out)
    }
}

/// Collects packets from all channels.
pub struct Receiver {
    key: [u8; 32],
    stream: u64,
    want: Option<(u32, usize)>,
    decoder: Option<SourceBlockDecoder>,
    seen: BTreeSet<u32>,
    waiting: Vec<EncodingPacket>,
}
impl Receiver {
    pub fn new(key: &[u8; 32], stream: u64) -> Self {
        Self {
            key: *key,
            stream,
            want: None,
            decoder: None,
            seen: BTreeSet::new(),
            waiting: Vec::new(),
        }
    }
    /// `Ok(Some(bundle))` when complete. Forged, damaged, foreign and
    /// repeated packets are errors or ignored, and change nothing.
    pub fn packet(&mut self, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
        let bad = Error::Session("packet refused");
        let body = bytes
            .len()
            .checked_sub(TAG)
            .and_then(|n| bytes.split_at_checked(n));
        let (body, t) = body.ok_or(bad.clone())?;
        tag(&self.key, body)?
            .verify_truncated_left(t)
            .map_err(|_| bad.clone())?;
        let mut r = Reader::new(body);
        let (stream, len) = (r.u64()?, r.u32()?);
        let size = usize::try_from(len).map_err(|_| bad.clone())?;
        if stream != self.stream || size == 0 || size > MAX_BUNDLE {
            return Err(bad);
        }
        let need = size.div_ceil(SYMBOL);
        match self.want {
            None => {
                self.want = Some((len, need));
                let padded = (need * SYMBOL) as u64;
                self.decoder = Some(SourceBlockDecoder::new(0, &config(need * SYMBOL), padded));
            }
            Some((l, _)) if l != len => return Err(bad),
            Some(_) => {}
        }
        while r.remaining() > 0 {
            let id = r.u32()?;
            let data = r.take(SYMBOL)?;
            if id >= 1 << 23 {
                return Err(bad);
            }
            if self.seen.len() < need + SPARE && self.seen.insert(id) {
                self.waiting
                    .push(EncodingPacket::new(PayloadId::new(0, id), data.to_vec()));
            }
        }
        if self.seen.len() < need || self.waiting.is_empty() {
            return Ok(None);
        }
        let decoder = self.decoder.as_mut().ok_or(bad)?;
        let got = decoder.decode(std::mem::take(&mut self.waiting));
        Ok(got.map(|mut v| {
            v.truncate(size);
            v
        }))
    }
    /// Share of the needed symbols that arrived, in percent.
    pub fn progress(&self) -> u8 {
        let need = self.want.map_or(1, |(_, n)| n);
        (self.seen.len() * 100 / need).min(100) as u8
    }
}

/// A pair of channels in memory that lose, repeat, reorder and damage
/// packets, for tests and the phone app's own tests.
pub mod memory {
    use super::Channel;
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};

    type Queue = Rc<RefCell<VecDeque<Vec<u8>>>>;
    pub struct Lossy {
        out: Queue,
        inn: Queue,
        mtu: usize,
        /// Of 256 packets, how many are lost, doubled, damaged, delayed.
        pub lose: u8,
        pub double: u8,
        pub damage: u8,
        pub delay: u8,
        held: Vec<Vec<u8>>,
        rng: u64,
    }
    pub fn pair(mtu: usize, seed: u64) -> (Lossy, Lossy) {
        let (a, b) = (Queue::default(), Queue::default());
        let end = |out: &Queue, inn: &Queue, rng| Lossy {
            out: out.clone(),
            inn: inn.clone(),
            mtu,
            lose: 0,
            double: 0,
            damage: 0,
            delay: 0,
            held: Vec::new(),
            rng,
        };
        (end(&a, &b, seed | 1), end(&b, &a, (seed ^ 0x9e37) | 1))
    }
    impl Lossy {
        fn roll(&mut self) -> u64 {
            // xorshift64*, enough for a test channel.
            self.rng ^= self.rng >> 12;
            self.rng ^= self.rng << 25;
            self.rng ^= self.rng >> 27;
            self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32
        }
        fn chance(&mut self, of_256: u8) -> bool {
            self.roll() % 256 < u64::from(of_256)
        }
    }
    impl Channel for Lossy {
        fn mtu(&self) -> usize {
            self.mtu
        }
        fn send(&mut self, packet: &[u8]) {
            if self.chance(self.lose) {
                return;
            }
            let mut p = packet.to_vec();
            if self.chance(self.damage) {
                let at = self.roll() as usize % p.len().max(1);
                if let Some(b) = p.get_mut(at) {
                    *b ^= 0x40;
                }
            }
            if self.chance(self.delay) {
                self.held.push(p);
                return;
            }
            if self.chance(self.double) {
                self.out.borrow_mut().push_back(p.clone());
            }
            self.out.borrow_mut().push_back(p);
            if let Some(late) = self.held.pop() {
                self.out.borrow_mut().push_back(late);
            }
        }
        fn receive(&mut self) -> Option<Vec<u8>> {
            self.inn.borrow_mut().pop_front()
        }
    }
}
