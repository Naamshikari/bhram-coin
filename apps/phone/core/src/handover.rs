//! Two phones, no network: the encrypted session and its bundles.
//!
//! The app moves packets over whatever radios it has. Everything that
//! decides whether a packet, a message or a distance counts is in
//! `bhram-offline`.
use crate::device::DeviceKey;
use crate::{broken, genesis_of, random, PhoneError, Result};
use bhram_core::{Amount, Decode, Encode, GenesisHash};
use bhram_offline::frames::{self, Receiver, Sender};
use bhram_offline::proximity::{self, Distance, Protection, Ranging};
use bhram_offline::session::{self, Hello, Invite, Message, Session, Waiting};
use std::sync::{Arc, Mutex, MutexGuard};

/// How long an invitation is shown before a new one is made.
const WINDOW_MS: u64 = 60_000;
/// The first two bundles, before there is a session.
pub const STREAM_INVITE: u64 = 0;
pub const STREAM_HELLO: u64 = 1;

fn session_error(t: &'static str) -> PhoneError { bhram_offline::Error::Session(t).into() }

enum State { Waiting(Box<Waiting>), Open(Box<Session>), Broken }

#[derive(uniffi::Object)]
pub struct Handover {
    genesis: GenesisHash,
    giver: bool,
    /// The invitation or the hello: what the other phone needs first.
    first: Vec<u8>,
    state: Mutex<State>,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum HandoverMessage {
    Accept, Refuse,
    /// The other phone's discovery token for ranging.
    RangingToken { token: Vec<u8> },
    /// A note, its delivery or a receipt. Handled by the wallet, not by the app.
    Money,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RangingKey {
    /// Set by the app from `ranging_key`.
    Ours,
    /// Made by the phones themselves from tokens sent inside the session.
    Tokens,
    Unknown,
}
/// Measured by this phone's own radio, all samples, none left out.
#[derive(Clone, Debug, uniffi::Record)]
pub struct RangingReport { pub key: RangingKey, pub double_sided: bool, pub started_ms: u64, pub ended_ms: u64, pub samples_cm: Vec<u32> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum HowFar { Near, Far, NotChecked }

impl Handover {
    fn lock(&self) -> Result<MutexGuard<'_, State>> { self.state.lock().map_err(broken) }
    fn with<T>(&self, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        match &mut *self.lock()? { State::Open(s) => f(s), _ => Err(session_error("the other phone has not answered yet")) }
    }
}

#[uniffi::export]
impl Handover {
    /// This phone asks for exactly `micro`.
    #[uniffi::constructor]
    pub fn receive(device: Arc<DeviceKey>, genesis: &str, micro: u64, now_ms: u64) -> Result<Self> {
        let genesis = genesis_of(genesis)?;
        let value = Amount::from_micro(micro).map_err(bhram_offline::Error::from)?;
        let w = session::invite(&genesis, &device.key, value, now_ms, now_ms.saturating_add(WINDOW_MS), &random::<128>()?)?;
        Ok(Self { genesis, giver: false, first: w.invite().to_bytes(), state: Mutex::new(State::Waiting(Box::new(w))) })
    }
    /// This phone answers an invitation it received.
    #[uniffi::constructor]
    pub fn give(device: Arc<DeviceKey>, genesis: &str, invitation: Vec<u8>, now_ms: u64) -> Result<Self> {
        let genesis = genesis_of(genesis)?;
        let i = Invite::from_bytes(&invitation).map_err(bhram_offline::Error::from)?;
        let slack = bhram_offline::params::CLOCK_TOLERANCE_MS;
        if now_ms.saturating_add(slack) < i.from_ms || now_ms > i.until_ms.saturating_add(slack) {
            return Err(session_error("this request is too old, or one of the two clocks is wrong"));
        }
        let (h, s) = session::hello(&genesis, &device.key, &i, &random::<80>()?)?;
        Ok(Self { genesis, giver: true, first: h.to_bytes(), state: Mutex::new(State::Open(Box::new(s))) })
    }
    pub fn is_giver(&self) -> bool { self.giver }
    /// What to send first: the invitation or the answer to it.
    pub fn opening(&self) -> Vec<u8> { self.first.clone() }
    /// The receiver takes the giver's answer. After a wrong one the
    /// invitation is used up: make a new one.
    pub fn answered(&self, hello: Vec<u8>) -> Result<()> {
        let h = Hello::from_bytes(&hello).map_err(bhram_offline::Error::from)?;
        let mut s = self.lock()?;
        match std::mem::replace(&mut *s, State::Broken) {
            State::Waiting(w) => { *s = State::Open(Box::new(w.finish(&self.genesis, &h)?)); Ok(()) }
            State::Open(o) => { *s = State::Open(o); Err(session_error("already connected")) }
            State::Broken => Err(session_error("make a new request")),
        }
    }
    pub fn is_open(&self) -> Result<bool> { Ok(matches!(&*self.lock()?, State::Open(_))) }
    pub fn value(&self) -> Result<u64> { self.with(|s| Ok(s.value().micro())) }
    /// Six digits. Both screens show them and both people compare.
    pub fn number(&self) -> Result<String> { self.with(|s| Ok(format!("{:06}", s.words()))) }
    /// Key for ranging on phones where the app may set one.
    pub fn ranging_key(&self) -> Result<Vec<u8>> { self.with(|s| Ok(s.uwb_key().to_vec())) }

    /// Seals one of the small messages. Send the result as one bundle.
    pub fn seal(&self, message: HandoverMessage) -> Result<Vec<u8>> {
        let m = match message {
            HandoverMessage::Accept => Message::Accept,
            HandoverMessage::Refuse => Message::Refuse,
            HandoverMessage::RangingToken { token } => Message::RangingToken(token),
            HandoverMessage::Money => return Err(session_error("the wallet makes this message")),
        };
        self.with(|s| Ok(s.seal(&m)?))
    }
    pub fn open(&self, sealed: Vec<u8>) -> Result<HandoverMessage> {
        self.with(|s| Ok(match s.open(&sealed)? {
            Message::Accept => HandoverMessage::Accept,
            Message::Refuse => HandoverMessage::Refuse,
            Message::RangingToken(token) => HandoverMessage::RangingToken { token },
            _ => HandoverMessage::Money,
        }))
    }
    /// The only source of the word "near".
    pub fn how_far(&self, report: Option<RangingReport>, now_ms: u64) -> Result<HowFar> {
        self.with(|s| {
            let r = report.map(|r| Ranging {
                session: s.id(),
                protection: match r.key { RangingKey::Ours => Protection::SessionKey, RangingKey::Tokens => Protection::SessionTokens, RangingKey::Unknown => Protection::Weak },
                double_sided: r.double_sided, started_ms: r.started_ms, ended_ms: r.ended_ms, samples_cm: r.samples_cm,
            });
            Ok(match proximity::judge(s, r.as_ref(), now_ms) { Distance::Near => HowFar::Near, Distance::Far => HowFar::Far, Distance::NotChecked => HowFar::NotChecked })
        })
    }
    /// Splits one bundle for all radios. `stream`: counts up, one per bundle.
    pub fn sender(&self, stream: u64, bundle: Vec<u8>) -> Result<BundleSender> {
        self.with(|s| BundleSender::new(s.frame_key(), stream, &bundle))
    }
    pub fn receiver(&self, stream: u64) -> Result<BundleReceiver> {
        self.with(|s| Ok(BundleReceiver(Mutex::new(Receiver::new(s.frame_key(), stream)))))
    }
}

#[derive(uniffi::Object)]
pub struct BundleSender(Mutex<Sender>);
impl BundleSender {
    fn new(key: &[u8; 32], stream: u64, bundle: &[u8]) -> Result<Self> { Ok(Self(Mutex::new(Sender::new(key, stream, bundle)?))) }
}
#[uniffi::export]
impl BundleSender {
    /// The opening message, before there is a session.
    #[uniffi::constructor]
    pub fn opening(genesis: &str, stream: u64, bundle: Vec<u8>) -> Result<Self> { Self::new(&frames::open_key(&genesis_of(genesis)?), stream, &bundle) }
    /// The next packet for a radio that takes `mtu` bytes. Every call gives a
    /// new one, for as long as it is needed; any large enough mix rebuilds
    /// the bundle.
    pub fn packet(&self, mtu: u32) -> Result<Vec<u8>> { Ok(self.0.lock().map_err(broken)?.packet(mtu as usize)?) }
}

#[derive(uniffi::Object)]
pub struct BundleReceiver(Mutex<Receiver>);
#[uniffi::export]
impl BundleReceiver {
    #[uniffi::constructor]
    pub fn opening(genesis: &str, stream: u64) -> Result<Self> { Ok(Self(Mutex::new(Receiver::new(&frames::open_key(&genesis_of(genesis)?), stream)))) }
    /// The whole bundle once enough packets are there. A packet that does
    /// not belong here is an error and changes nothing.
    pub fn packet(&self, bytes: Vec<u8>) -> Result<Option<Vec<u8>>> { Ok(self.0.lock().map_err(broken)?.packet(&bytes)?) }
    /// 0 to 100.
    pub fn progress(&self) -> Result<u8> { Ok(self.0.lock().map_err(broken)?.progress()) }
}

/// Smallest packet a radio must take.
#[uniffi::export]
pub fn smallest_packet() -> u32 { u32::try_from(frames::MIN_MTU).unwrap_or(u32::MAX) }

/// What an iPhone passes to App Attest as `clientDataHash`. `chip_key`: 65
/// bytes for P-256, 1952 for ML-DSA-65.
#[uniffi::export]
pub fn attest_client_data(challenge: Vec<u8>, chip_key: Vec<u8>) -> Result<Vec<u8>> {
    let bad = |t| PhoneError::from(bhram_offline::Error::Attest(t));
    let challenge: [u8; 32] = challenge.try_into().map_err(|_| bad("wrong challenge"))?;
    let key = if chip_key.len() == 1952 {
        bhram_offline::ChipKey::MlDsa65(Box::new(chip_key.try_into().map_err(|_| bad("wrong key"))?))
    } else { bhram_offline::ChipKey::from_sec1(&chip_key).ok_or_else(|| bad("wrong key"))? };
    Ok(bhram_offline::attest::apple::client_data(&challenge, &key).to_vec())
}
/// The challenge for this phone's chip evidence.
#[uniffi::export]
pub fn attest_challenge(genesis: &str, owner_address: &str, device: Arc<DeviceKey>, epoch: u64, now_ms: u64) -> Result<Vec<u8>> {
    let owner = owner_address.parse::<bhram_core::Address>().map_err(|_| bhram_offline::Error::Attest("wrong address"))?.commit();
    let s = bhram_offline::attest::Subject { genesis: genesis_of(genesis)?, owner, device: device.key.commit(), epoch, now_ms };
    Ok(s.challenge(epoch).to_vec())
}
