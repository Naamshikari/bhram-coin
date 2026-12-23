//! QR codes. Short things fit in one picture. A private address and the
//! messages of an offline payment do not: they are shown as moving pictures,
//! each a packet of `bhram_offline::frames`, and any large enough mix of
//! them is enough.
use crate::types::{MoneyRequest, QrCode};
use crate::{broken, PhoneWallet, Result};
use bhram_core::hash::tagged_hash;
use bhram_offline::frames::{Receiver, Sender};
use bhram_wallet::joint;
use std::sync::{Arc, Mutex};

/// Packets of an offline payment, and of a long text.
const TALK: &str = "BHRAM1:";
const TEXT: &str = "BHRAM2:";
const ALPHABET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
/// Bytes per moving picture: two symbols, readable from a phone screen.
const PICTURE: u32 = 452;
/// An island's messages carry several signatures of about 5,000 bytes.
const MAX_LONG_TEXT: u32 = 128 * 1024;

/// RFC 9285, the alphabet QR codes store most densely.
fn base45(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3 / 2 + 2);
    for two in bytes.chunks(2) {
        let mut v = two.iter().fold(0usize, |v, b| v * 256 + usize::from(*b));
        for _ in 0..=two.len() {
            if let Some(c) = ALPHABET.get(v % 45) { out.push(char::from(*c)); }
            v /= 45;
        }
    }
    out
}
fn from_base45(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 2 / 3);
    for part in text.as_bytes().chunks(3) {
        let mut v = 0usize;
        for c in part.iter().rev() { v = v * 45 + ALPHABET.iter().position(|a| a == c)?; }
        match part.len() {
            3 => out.extend_from_slice(&u16::try_from(v).ok()?.to_be_bytes()),
            2 => out.push(u8::try_from(v).ok()?),
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

#[uniffi::export]
pub fn make_qr(text: &str) -> Result<QrCode> {
    let q = bhram_wallet::request::qr(text)?;
    Ok(QrCode { size: u32::try_from(q.len()).map_err(broken)?, dark: q.into_iter().flatten().collect() })
}
/// One packet of an offline payment as a picture.
#[uniffi::export]
pub fn packet_qr(packet: Vec<u8>) -> Result<QrCode> { make_qr(&format!("{TALK}{}", base45(&packet))) }
/// Bytes to ask of `Talk::next_packet` for a picture.
#[uniffi::export]
pub fn picture_bytes() -> u32 { PICTURE }

fn text_key() -> [u8; 32] { tagged_hash("phone/long-text", &[]) }

/// A long text as endless moving pictures. Show about eight a second.
#[derive(uniffi::Object)]
pub struct MovingCode(Mutex<Sender>);
#[uniffi::export]
impl MovingCode {
    #[uniffi::constructor]
    pub fn new(text: &str) -> Result<Self> {
        let [a, b, c, d, e, f, g, h, ..] = tagged_hash("phone/long-text-name", &[text.as_bytes()]);
        Ok(Self(Mutex::new(Sender::new(&text_key(), u64::from_le_bytes([a, b, c, d, e, f, g, h]), text.as_bytes())?)))
    }
    pub fn next(&self) -> Result<QrCode> {
        let p = self.0.lock().map_err(broken)?.packet(PICTURE as usize)?;
        make_qr(&format!("{TEXT}{}", base45(&p)))
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Scan {
    /// Part of a moving code; 0 to 99.
    Part { percent: u8 },
    /// Someone to pay.
    Pay { request: MoneyRequest },
    /// Give to `Talk::packet`: the other phone is paying offline.
    Offline { packet: Vec<u8> },
    /// Something the other key of a vault has to sign: for `joint_look`.
    Joint { text: String },
    /// A message of an island payment: for `island_message`.
    Island { text: String },
    /// A code that has nothing to do with BHRAM, or a damaged one.
    Other { why: String },
}

/// Reads whatever the camera sees, one text after another.
#[derive(uniffi::Object)]
pub struct CodeScanner { wallet: Arc<PhoneWallet>, long: Mutex<Option<(u64, Receiver)>>, joint: Mutex<Vec<String>> }
#[uniffi::export]
impl CodeScanner {
    #[uniffi::constructor]
    pub fn new(wallet: Arc<PhoneWallet>) -> Self { Self { wallet, long: Mutex::new(None), joint: Mutex::new(Vec::new()) } }

    pub fn read(&self, text: &str) -> Result<Scan> {
        if let Some(p) = text.strip_prefix(TALK) {
            return Ok(from_base45(p).map_or_else(damaged, |packet| Scan::Offline { packet }));
        }
        if let Some(p) = text.strip_prefix(TEXT) {
            let Some(p) = from_base45(p) else { return Ok(damaged()) };
            return Ok(match self.part(&p)? {
                None => damaged(),
                Some(Err(percent)) => Scan::Part { percent },
                Some(Ok(t)) => self.whole(&t),
            });
        }
        if let Some(s) = self.joint_part(text)? { return Ok(s); }
        Ok(self.whole(text))
    }
}
fn damaged() -> Scan { Scan::Other { why: "This code could not be read. Hold still.".into() } }
impl CodeScanner {
    /// The desktop shows a joint transaction as pictures in turn. None: this
    /// is not one of them.
    fn joint_part(&self, text: &str) -> Result<Option<Scan>> {
        if joint::from_parts(&[text.into()]).is_err() { return Ok(None); }
        let mut have = self.joint.lock().map_err(broken)?;
        if !have.iter().any(|p| p == text) { have.push(text.into()); }
        // Parts of another transaction: begin again with this one.
        let now = joint::from_parts(&have).or_else(|_| { *have = vec![text.into()]; joint::from_parts(&have) })?;
        if let Some(text) = now.text { have.clear(); return Ok(Some(Scan::Joint { text })); }
        Ok(Some(Scan::Part { percent: u8::try_from(now.have.saturating_mul(100).checked_div(now.of).unwrap_or(0)).unwrap_or(99).min(99) }))
    }
    fn whole(&self, text: &str) -> Scan {
        if crate::island::is_message(text) { Scan::Island { text: text.into() } }
        else if joint::from_text(text).is_ok() { Scan::Joint { text: text.into() } }
        else { self.pay(text) }
    }
    fn pay(&self, text: &str) -> Scan {
        match self.wallet.read_request(text) { Ok(request) => Scan::Pay { request }, Err(e) => Scan::Other { why: e.to_string() } }
    }
    fn part(&self, p: &[u8]) -> Result<Option<core::result::Result<String, u8>>> {
        let Some((name, _)) = head(p).filter(|(_, len)| *len <= MAX_LONG_TEXT) else { return Ok(None) };
        let mut l = self.long.lock().map_err(broken)?;
        if l.as_ref().is_none_or(|(n, _)| *n != name) { *l = Some((name, Receiver::new(&text_key(), name))); }
        let Some((_, r)) = l.as_mut() else { return Ok(None) };
        match r.packet(p) {
            Err(_) => Ok(None),
            Ok(None) => Ok(Some(Err(r.progress().min(99)))),
            Ok(Some(b)) => { *l = None; Ok(String::from_utf8(b).ok().map(Ok)) }
        }
    }
}
/// Name and length of the bundle a packet belongs to.
pub(crate) fn head(packet: &[u8]) -> Option<(u64, u32)> {
    let name = packet.get(..8)?.try_into().ok()?;
    let len = packet.get(8..12)?.try_into().ok()?;
    Some((u64::from_le_bytes(name), u32::from_le_bytes(len)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base45_is_the_standard_one_and_reads_back() {
        // Examples of RFC 9285.
        for (plain, coded) in [("AB", "BB8"), ("Hello!!", "%69 VD92EX0"), ("base-45", "UJCLQE7W581"), ("ietf!", "QED8WEX0")] {
            assert_eq!(base45(plain.as_bytes()), coded);
            assert_eq!(from_base45(coded).as_deref(), Some(plain.as_bytes()));
        }
        for n in 1..300usize { let b: Vec<u8> = (0..n).map(|i| (i * 7 + n) as u8).collect(); assert_eq!(from_base45(&base45(&b)), Some(b)); }
        for bad in ["", "A", ":::", "abc", "GGW", "::"] { assert_eq!(from_base45(bad), None, "{bad}"); }
    }
    #[test]
    fn a_picture_stays_small_enough_to_read() {
        assert!(packet_qr(vec![0xA7; PICTURE as usize]).unwrap().size <= 97);
    }
}
