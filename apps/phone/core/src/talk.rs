//! One offline payment between two phones, over every radio at once.
//!
//! The wallet decides what each message is and whether it counts. This file
//! brings the messages across: the two sides take turns, and every turn is
//! one bundle of `bhram_offline::frames`. A turn is repeated until the first
//! packet of the answer to it arrives, so nothing ever has to be confirmed
//! and no radio has to be reliable.
//!
//! | Turn | From | Contents | Frame key |
//! |---|---|---|---|
//! | random number | receiver | request | open |
//! | random number | giver | answer, note offered | made from the request |
//! | 2 | receiver | token for measuring the distance | session |
//! | 3 | giver | the same | session |
//! | 4 | receiver | yes or no, after the person decided | session |
//! | 5 | giver | the money, after the person decided | session |
//! | 6 | receiver | receipt | session |
use crate::codes::head;
use crate::types::PaymentState;
use crate::{broken, random, PhoneError, PhoneWallet, Result};
use bhram_core::hash::tagged_hash;
use bhram_offline::frames::{self, Receiver, Sender};
use bhram_offline::proximity::{Distance, Protection, Ranging};
use bhram_wallet::offline::Step;
use pollster::block_on;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// First messages of different people that are collected at once.
const MAX_ROOMS: usize = 6;
const MAX_FIRST: u32 = 512 * 1024;
/// A turn is sent this many times over at full speed, then slower: the other
/// person may take a minute to decide.
const EAGER: u32 = 3;
const SLOW: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RangingKey {
    /// Set by the app from `Measure::key`.
    Ours,
    /// Made by the phones themselves from the tokens in `Measure`.
    Tokens,
    Unknown,
}
/// Measured by this phone's own radio, all samples, none left out.
#[derive(Clone, Debug, uniffi::Record)]
pub struct RangingReport { pub key: RangingKey, pub double_sided: bool, pub started_ms: u64, pub ended_ms: u64, pub samples_cm: Vec<u32> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum HowFar { Near, Far, NotChecked }

/// Shown to both people before anything is given.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Meeting {
    /// Six digits. Both screens show them and both people compare.
    pub number: String,
    /// Receiver: the giver's wallet. Giver: the key of the other phone, which
    /// is not the address of its wallet.
    pub with: String,
    pub amount: u64,
    /// Receiver: be online before this, or the money is lost.
    pub claim_before_ms: Option<u64>,
    /// Receiver: this note was already found twice. Do not take it.
    pub warned: bool,
    /// Receiver: it comes from a phone with a checked security chip.
    pub chip: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum TalkEvent {
    Met { meeting: Meeting },
    /// Start measuring. `token` empty: the other phone cannot.
    Measure { key: Vec<u8>, token: Vec<u8>, i_start: bool },
    /// Giver: they want it. Call `give` once this person confirms.
    Agreed,
    /// Giver: they said no. The note is still ours.
    Refused,
    /// Receiver: the money is here.
    Received { amount: u64, claim_before_ms: u64, state: PaymentState },
    /// Giver: they have it.
    Delivered,
}

struct Out { sender: Sender, left: u32, last: Option<Instant> }
struct Inner {
    out: Option<Out>,
    /// The turn we wait for. None: nothing more comes.
    wait: Option<(u64, Receiver)>,
    /// The first message of someone we do not know yet: the frame key, and
    /// one collection per sender, because several may be near.
    looking: Option<[u8; 32]>,
    rooms: VecDeque<(u64, Receiver)>,
    token: Vec<u8>,
    meeting: Option<Meeting>,
    stopped: bool,
}

/// Made by one side with `ask`, by the other with `pay`. One at a time: a new
/// one ends the one before.
#[derive(uniffi::Object)]
pub struct Talk { wallet: Arc<PhoneWallet>, giver: bool, inner: Mutex<Inner> }

fn no(t: &str) -> PhoneError { PhoneError::Transfer { text: t.into() } }

fn pack(messages: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    for m in messages { b.extend_from_slice(&u32::try_from(m.len()).unwrap_or(u32::MAX).to_le_bytes()); b.extend_from_slice(m); }
    b
}
fn unpack(mut b: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let (n, rest) = b.split_at_checked(4)?;
        let (m, rest) = rest.split_at_checked(usize::try_from(u32::from_le_bytes(n.try_into().ok()?)).ok()?)?;
        if out.len() == 4 { return None; }
        out.push(m.to_vec());
        b = rest;
    }
    Some(out)
}
/// A number of its own, so that two shops side by side do not mix.
fn room() -> Result<u64> { Ok(u64::from_le_bytes(random::<8>()?) | 1 << 63) }
fn reply_key(request: &[u8]) -> [u8; 32] { tagged_hash("phone/reply-frames", &[request]) }

impl Talk {
    fn new(wallet: Arc<PhoneWallet>, giver: bool, token: Vec<u8>, key: [u8; 32]) -> Self {
        Self { wallet, giver, inner: Mutex::new(Inner { out: None, wait: None, looking: Some(key), rooms: VecDeque::new(), token, meeting: None, stopped: false }) }
    }
    fn lock(&self) -> Result<MutexGuard<'_, Inner>> { self.inner.lock().map_err(broken) }
    fn frame_key(&self) -> Result<[u8; 32]> { self.wallet.w()?.offline_frame_key().ok_or_else(|| no("The payment was interrupted. Start again.")) }
}
impl Inner {
    fn send(&mut self, key: &[u8; 32], turn: u64, messages: &[Vec<u8>]) -> Result<()> {
        let b = pack(messages);
        let symbols = u32::try_from(b.len().div_ceil(frames::SYMBOL)).map_err(broken)?;
        self.out = Some(Out { sender: Sender::new(key, turn, &b)?, left: symbols.saturating_mul(EAGER).max(24), last: None });
        Ok(())
    }
    /// Collects first messages of anyone near; the first complete one wins.
    fn first_bundle(&mut self, key: &[u8; 32], bytes: &[u8]) -> Option<Vec<u8>> {
        let (room, _) = head(bytes).filter(|(n, len)| n >> 63 == 1 && *len <= MAX_FIRST)?;
        let at = self.rooms.iter().position(|(n, _)| *n == room);
        let mut r = at.and_then(|k| self.rooms.remove(k)).map_or_else(|| Receiver::new(key, room), |(_, r)| r);
        let got = r.packet(bytes);
        if let Ok(Some(b)) = got { self.looking = None; self.rooms.clear(); return Some(b); }
        // A damaged packet of a new room does not push out a good one.
        if got.is_ok() || at.is_some() {
            if self.rooms.len() >= MAX_ROOMS { self.rooms.pop_front(); }
            self.rooms.push_back((room, r));
        }
        None
    }
    fn expect(&mut self, key: &[u8; 32], turn: u64) { self.wait = Some((turn, Receiver::new(key, turn))); }
}

#[uniffi::export]
impl Talk {
    /// This phone asks for exactly `micro`. `ranging_token`: what the other
    /// phone needs to find ours by UWB; empty if this phone has none.
    #[uniffi::constructor]
    pub fn ask(wallet: Arc<PhoneWallet>, micro: u64, ranging_token: Vec<u8>) -> Result<Self> {
        let request = block_on(wallet.w()?.offline_invite(micro))?;
        let t = Self::new(wallet, false, ranging_token, reply_key(&request));
        t.lock()?.send(&frames::open_key(&t.wallet.genesis), room()?, &[request])?;
        Ok(t)
    }
    /// This phone gives a note to whoever asks for one.
    #[uniffi::constructor]
    pub fn pay(wallet: Arc<PhoneWallet>, ranging_token: Vec<u8>) -> Self {
        let key = frames::open_key(&wallet.genesis);
        Self::new(wallet, true, ranging_token, key)
    }

    pub fn is_giver(&self) -> bool { self.giver }
    pub fn meeting(&self) -> Result<Option<Meeting>> { Ok(self.lock()?.meeting.clone()) }
    /// How much of the message we wait for has arrived, 0 to 100.
    pub fn progress(&self) -> Result<u8> {
        let i = self.lock()?;
        Ok(i.wait.as_ref().map(|(_, r)| r.progress()).into_iter().chain(i.rooms.iter().map(|(_, r)| r.progress())).max().unwrap_or(0))
    }

    /// What to send now on a radio that takes `mtu` bytes. Every call gives
    /// another packet. None: nothing to send at the moment, ask again soon.
    pub fn next_packet(&self, mtu: u32) -> Result<Option<Vec<u8>>> {
        let mut i = self.lock()?;
        let Some(o) = i.out.as_mut() else { return Ok(None) };
        if o.left == 0 && o.last.is_some_and(|t| t.elapsed() < SLOW) { return Ok(None); }
        let p = o.sender.packet(mtu as usize)?;
        o.left = o.left.saturating_sub(1);
        o.last = Some(Instant::now());
        Ok(Some(p))
    }

    /// A packet arrived, on any radio. Noise is ignored. An error means the
    /// payment cannot go on.
    pub fn packet(&self, bytes: Vec<u8>) -> Result<Vec<TalkEvent>> {
        let mut i = self.lock()?;
        if i.stopped { return Ok(vec![]); }
        if let Some(key) = i.looking {
            let Some(b) = i.first_bundle(&key, &bytes) else { return Ok(vec![]) };
            let r = if self.giver { self.request(&mut i, &b) } else { self.turn(&mut i, 1, &b) };
            if r.is_err() { (i.stopped, i.out) = (true, None); }
            return r;
        }
        let Some((turn, r)) = i.wait.as_mut() else { return Ok(vec![]) };
        let turn = *turn;
        let Ok(done) = r.packet(&bytes) else { return Ok(vec![]) };
        // They answer, so they have all of ours.
        i.out = None;
        let Some(bundle) = done else { return Ok(vec![]) };
        i.wait = None;
        let r = self.turn(&mut i, turn, &bundle);
        if r.is_err() { i.stopped = true; i.out = None; }
        r
    }

    /// Receiver: the person compared the number and decided.
    pub fn decide(&self, yes: bool) -> Result<()> {
        let mut i = self.lock()?;
        if self.giver || i.meeting.is_none() { return Err(no("There is nothing to answer yet.")); }
        let m = block_on(self.wallet.w()?.offline_answer(yes))?;
        let key = self.frame_key()?;
        i.send(&key, 4, &[m])?;
        if yes { i.expect(&key, 5); } else { i.wait = None; }
        Ok(())
    }
    /// Giver: hand it over. Cannot be undone. The money is signed and marked
    /// as given on this phone before the first packet leaves.
    pub fn give(&self) -> Result<()> {
        let mut i = self.lock()?;
        let m = block_on(self.wallet.w()?.offline_give())?;
        let key = self.frame_key()?;
        i.send(&key, 5, &[m])?;
        i.expect(&key, 6);
        Ok(())
    }
    /// The only source of the word "near". None: this phone cannot measure.
    pub fn how_far(&self, report: Option<RangingReport>) -> Result<HowFar> {
        let r = report.map(|r| Ranging {
            session: bhram_core::Hash32([0; 32]), // filled in by the wallet
            protection: match r.key { RangingKey::Ours => Protection::SessionKey, RangingKey::Tokens => Protection::TokenFromSession, RangingKey::Unknown => Protection::Weak },
            double_sided: r.double_sided, started_ms: r.started_ms, ended_ms: r.ended_ms, samples_cm: r.samples_cm,
        });
        Ok(match self.wallet.w()?.offline_how_far(r) { Distance::Near => HowFar::Near, Distance::Far => HowFar::Far, Distance::NotChecked => HowFar::NotChecked })
    }
    /// Receiver, after `Met`: 48 bytes to ask into the room, whether another
    /// phone holds the same note. For a radio that reaches every phone near.
    pub fn nearby_question(&self) -> Result<Option<Vec<u8>>> { Ok(self.wallet.w()?.offline_nearby_question()) }
    /// Receiver: what a phone near here said to it. True: there is a second
    /// phone with this note, do not take it. False proves nothing.
    pub fn nearby_is_copy(&self, answer: Vec<u8>) -> Result<bool> {
        let copy = self.wallet.w()?.offline_nearby_is_copy(&answer);
        if copy { if let Some(m) = self.lock()?.meeting.as_mut() { m.warned = true; } }
        Ok(copy)
    }
    /// Ends it. What was given stays given.
    pub fn stop(&self) -> Result<()> {
        let mut i = self.lock()?;
        if !i.stopped { self.wallet.w()?.offline_stop(); }
        (i.stopped, i.out, i.wait) = (true, None, None);
        i.rooms.clear();
        Ok(())
    }
}

impl Talk {
    /// Giver: somebody's request is complete.
    fn request(&self, i: &mut Inner, bundle: &[u8]) -> Result<Vec<TalkEvent>> {
        let request = unpack(bundle).and_then(|m| m.into_iter().next()).ok_or_else(|| no("The other phone does not follow the rules."))?;
        let (v, answer) = block_on(self.wallet.w()?.offline_join(&request))?;
        i.send(&reply_key(&request), room()?, &answer)?;
        let key = self.frame_key()?;
        i.expect(&key, 2);
        let meeting = Meeting { number: format!("{:06}", v.words), with: v.to, amount: v.amount, claim_before_ms: None, warned: false, chip: false };
        i.meeting = Some(meeting.clone());
        Ok(vec![TalkEvent::Met { meeting }])
    }

    fn turn(&self, i: &mut Inner, turn: u64, bundle: &[u8]) -> Result<Vec<TalkEvent>> {
        let rude = || no("The other phone does not follow the rules.");
        let mut events = Vec::new();
        for m in unpack(bundle).ok_or_else(rude)? {
            let (step, reply) = block_on(self.wallet.w()?.offline_receive(&m))?;
            match (turn, step) {
                (1, Step::Connected { .. }) => {}
                (1, Step::Offered(o)) => {
                    let meeting = Meeting { number: format!("{:06}", o.words), with: o.from, amount: o.amount,
                        claim_before_ms: Some(o.claim_before_ms), warned: o.warned, chip: o.chip };
                    i.meeting = Some(meeting.clone());
                    let key = self.frame_key()?;
                    let token = self.wallet.w()?.offline_token(i.token.clone())?;
                    i.send(&key, 2, &[token])?;
                    i.expect(&key, 3);
                    events.push(TalkEvent::Met { meeting });
                }
                (2 | 3, Step::Token { token }) => {
                    let key = self.frame_key()?;
                    if turn == 2 {
                        let mine = self.wallet.w()?.offline_token(i.token.clone())?;
                        i.send(&key, 3, &[mine])?;
                        i.expect(&key, 4);
                    }
                    let range = self.wallet.w()?.offline_ranging_key().ok_or_else(rude)?;
                    let token = if i.token.is_empty() { vec![] } else { token };
                    events.push(TalkEvent::Measure { key: range.to_vec(), token, i_start: self.giver });
                }
                (4, Step::Accepted) => events.push(TalkEvent::Agreed),
                (4, Step::Refused) => events.push(TalkEvent::Refused),
                (5, Step::Received(n)) => {
                    let key = self.frame_key()?;
                    i.send(&key, 6, &reply.into_iter().collect::<Vec<_>>())?;
                    events.push(TalkEvent::Received { amount: n.value, claim_before_ms: n.claim_before_ms, state: PaymentState::from(&n.status) });
                }
                (6, Step::Delivered) => events.push(TalkEvent::Delivered),
                _ => return Err(rude()),
            }
        }
        if events.is_empty() { return Err(rude()); }
        Ok(events)
    }
}

/// Smallest packet a radio must take.
#[uniffi::export]
pub fn smallest_packet() -> u32 { u32::try_from(frames::MIN_MTU).unwrap_or(u32::MAX) }

/// Cuts packets out of a byte stream (Wi-Fi, Bluetooth channels, NFC): two
/// bytes of length, then the packet.
#[derive(uniffi::Object, Default)]
pub struct PacketStream(Mutex<Vec<u8>>);
const MAX_PACKET: usize = 16 * 1024;
#[uniffi::export]
impl PacketStream {
    #[uniffi::constructor]
    pub fn new() -> Self { Self::default() }
    pub fn wrap(&self, packet: Vec<u8>) -> Result<Vec<u8>> {
        let n = u16::try_from(packet.len()).ok().filter(|n| *n > 0 && usize::from(*n) <= MAX_PACKET).ok_or_else(|| no("wrong packet size"))?;
        Ok([n.to_be_bytes().as_slice(), &packet].concat())
    }
    /// An error: the other side speaks something else. Close the link.
    pub fn take(&self, bytes: Vec<u8>) -> Result<Vec<Vec<u8>>> {
        let mut kept = self.0.lock().map_err(broken)?;
        kept.extend_from_slice(&bytes);
        let mut out = Vec::new();
        let mut rest = kept.as_slice();
        while let Some((n, after)) = rest.split_first_chunk::<2>() {
            let n = usize::from(u16::from_be_bytes(*n));
            if n == 0 || n > MAX_PACKET { return Err(no("not our stream")); }
            let Some((p, after)) = after.split_at_checked(n) else { break };
            out.push(p.to_vec());
            rest = after;
        }
        *kept = rest.to_vec();
        Ok(out)
    }
}

/// The answer to a question into the room, cut for a radio that takes `size`
/// bytes at once: place, number of pieces, contents.
#[uniffi::export]
pub fn nearby_pieces(answer: Vec<u8>, size: u32) -> Result<Vec<Vec<u8>>> {
    let part = usize::try_from(size).map_err(broken)?.saturating_sub(2).max(1);
    let n = u8::try_from(answer.len().div_ceil(part)).ok().filter(|n| *n > 0).ok_or_else(|| no("the answer does not fit this radio"))?;
    Ok((0..n).zip(answer.chunks(part)).map(|(k, c)| [&[k, n], c].concat()).collect())
}
/// Puts one phone's pieces together again, in any order.
#[derive(uniffi::Object, Default)]
pub struct NearbyPieces(Mutex<BTreeMap<u8, Vec<u8>>>);
#[uniffi::export]
impl NearbyPieces {
    #[uniffi::constructor]
    pub fn new() -> Self { Self::default() }
    /// The whole answer once the last piece is there. Junk is ignored.
    pub fn take(&self, piece: Vec<u8>) -> Result<Option<Vec<u8>>> {
        let mut have = self.0.lock().map_err(broken)?;
        let Some((&[k, n], part)) = piece.split_first_chunk::<2>() else { return Ok(None) };
        if k >= n || part.is_empty() || part.len() > MAX_PIECE { return Ok(None); }
        have.insert(k, part.to_vec());
        if !(0..n).all(|k| have.contains_key(&k)) { return Ok(None); }
        let all = (0..n).filter_map(|k| have.get(&k)).flatten().copied().collect();
        have.clear();
        Ok(Some(all))
    }
}
const MAX_PIECE: usize = 1024;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_answer_survives_being_cut() {
        let a: Vec<u8> = (0..3_500u32).map(|n| n as u8).collect();
        for size in [20, 185, 514] {
            let mut p = nearby_pieces(a.clone(), size).unwrap();
            assert!(p.iter().all(|p| p.len() <= size as usize));
            p.reverse();
            let box_ = NearbyPieces::new();
            assert_eq!(box_.take(vec![]).unwrap(), None);
            assert_eq!(box_.take(vec![3, 3, 1]).unwrap(), None);
            let got: Vec<_> = p.iter().map(|p| box_.take(p.clone()).unwrap()).collect();
            assert_eq!(got.iter().flatten().collect::<Vec<_>>(), [&a]);
            assert_eq!(got.last().unwrap().as_ref(), Some(&a));
        }
        assert!(nearby_pieces(a, 5).is_err() && nearby_pieces(vec![], 100).is_err());
    }
    #[test]
    fn a_stream_is_cut_at_the_right_places() {
        let s = PacketStream::new();
        let packets: Vec<Vec<u8>> = (1..60usize).map(|n| vec![n as u8; n * 37 % 900 + 1]).collect();
        let all: Vec<u8> = packets.iter().flat_map(|p| s.wrap(p.clone()).unwrap()).collect();
        let mut got = Vec::new();
        for c in all.chunks(113) { got.extend(s.take(c.to_vec()).unwrap()); }
        assert_eq!(got, packets);
        assert!(PacketStream::new().take(vec![255, 255, 0]).is_err() && s.wrap(vec![]).is_err());
    }
    #[test]
    fn bundles_of_messages_read_back_and_junk_does_not() {
        let m = vec![vec![1, 2, 3], vec![], vec![9; 70_000]];
        assert_eq!(unpack(&pack(&m)), Some(m));
        assert_eq!(unpack(&[1, 0, 0]), None);
        assert_eq!(unpack(&[9, 0, 0, 0, 1]), None);
        assert_eq!(unpack(&pack(&vec![vec![0]; 5])), None);
    }
}
