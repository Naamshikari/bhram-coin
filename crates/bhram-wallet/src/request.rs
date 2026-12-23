//! Payment requests: the text behind a "pay me" link or QR code.
//!
//! `bhram:<address>?net=<network>&amount=12.5&note=for%20lunch&check=1a2b3c4d`
//!
//! `check` is the start of a SHA3-256 over everything before it. It catches a
//! damaged or edited request; it is not a signature, so the payer still
//! confirms the address on screen.
use crate::amount;
use crate::error::{Result, WalletError};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};

pub const MAX_NOTE_CHARS: usize = 140;
const MAX_TEXT: usize = 2048;
const SCHEME: &str = "bhram:";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentRequest {
    pub address: String,
    pub network: String,
    /// Micro units. None: the payer chooses.
    pub amount: Option<u64>,
    pub note: Option<String>,
}

fn check(body: &str) -> String {
    let d = Sha3_256::new().chain_update(b"bhram-request-v1\0").chain_update(body).finalize();
    hex::encode(d.get(..4).unwrap_or(&[]))
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(char::from(b)); }
        else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

fn unescape(s: &str) -> Result<String> {
    let bad = WalletError::BadRequest("the note is damaged");
    let mut out = Vec::new();
    let mut it = s.bytes();
    while let Some(b) = it.next() {
        if b != b'%' { out.push(b); continue; }
        let pair = [it.next().ok_or(bad.clone())?, it.next().ok_or(bad.clone())?];
        out.extend(hex::decode(pair).map_err(|_| bad.clone())?);
    }
    String::from_utf8(out).map_err(|_| bad)
}

/// Text shown to a person must not hide or reorder itself.
pub fn clean_note(note: &str) -> Result<String> {
    let note = note.trim();
    if note.chars().count() > MAX_NOTE_CHARS {
        return Err(WalletError::BadRequest("the note is longer than 140 characters"));
    }
    let hidden = |c: char| c.is_control() || matches!(c,
        '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    // Zero-width joiners are part of ordinary Indic and emoji text.
    if note.chars().any(|c| hidden(c) && !matches!(c, '\u{200c}' | '\u{200d}')) {
        return Err(WalletError::BadRequest("the note contains hidden characters"));
    }
    Ok(note.to_string())
}

/// Somebody else's text for a screen of ours: one line, no tricks.
pub fn clean_line(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')).take(most).collect()
}

impl PaymentRequest {
    pub fn to_text(&self) -> Result<String> {
        let mut body = format!("{SCHEME}{}?net={}", self.address, escape(&self.network));
        if let Some(a) = self.amount {
            if a == 0 || a > amount::CAP_MICRO { return Err(WalletError::BadAmount("must be more than zero")); }
            body.push_str(&format!("&amount={}", amount::format(a)));
        }
        if let Some(n) = &self.note {
            let n = clean_note(n)?;
            if !n.is_empty() { body.push_str(&format!("&note={}", escape(&n))); }
        }
        let c = check(&body);
        Ok(format!("{body}&check={c}"))
    }

    /// `address_ok` is the address check from bhram-core.
    pub fn from_text(text: &str, network: &str,
        address_ok: impl Fn(&str) -> bool) -> Result<Self> {
        let bad = WalletError::BadRequest;
        let text = text.trim();
        if text.len() > MAX_TEXT { return Err(bad("too long")); }
        let rest = text.strip_prefix(SCHEME).ok_or(bad("it does not start with bhram:"))?;
        let (body, given) = text.rsplit_once("&check=").ok_or(bad("the checksum is missing"))?;
        if check(body) != given { return Err(bad("the checksum does not match; ask for it again")); }
        let (address, _) = rest.split_once('?').ok_or(bad("incomplete"))?;
        let query = body.get(SCHEME.len()..).and_then(|b| b.split_once('?'))
            .ok_or(bad("incomplete"))?.1;
        let mut out = Self { address: address.to_string(), network: String::new(), amount: None, note: None };
        let mut seen = Vec::new();
        for part in query.split('&') {
            let (k, v) = part.split_once('=').ok_or(bad("incomplete"))?;
            if seen.contains(&k) { return Err(bad("a field appears twice")); }
            seen.push(k);
            match k {
                "net" => out.network = unescape(v)?,
                "amount" => out.amount = Some(match amount::parse(v)? {
                    0 => return Err(bad("the amount is zero")), a => a }),
                "note" => out.note = Some(clean_note(&unescape(v)?)?),
                // Paying while ignoring a field we do not understand could
                // mean ignoring a condition.
                _ => return Err(bad("it uses a field this app does not know; update the app")),
            }
        }
        if out.network != network { return Err(WalletError::WrongNetwork(out.network)); }
        if !address_ok(&out.address) { return Err(bad("the address is not valid")); }
        Ok(out)
    }

    /// Rows of dark/light squares, without the quiet border.
    pub fn qr(&self) -> Result<Vec<Vec<bool>>> { qr(&self.to_text()?) }
}

pub fn qr(text: &str) -> Result<Vec<Vec<bool>>> {
    let c = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M)
        .map_err(|_| WalletError::BadRequest("too long for a QR code"))?;
    Ok(c.to_colors().chunks(c.width().max(1))
        .map(|row| row.iter().map(|m| *m == qrcode::Color::Dark).collect()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    const NET: &str = "bhram-testnet-4";
    fn req() -> PaymentRequest {
        PaymentRequest { address: "bhr1xyz".into(), network: NET.into(), amount: Some(12_500_000),
            note: Some("चाय & 100% <b>".into()) }
    }

    #[test]
    fn round_trip_and_minimal() {
        let t = req().to_text().unwrap();
        assert!(t.starts_with("bhram:bhr1xyz?net=bhram-testnet-4&amount=12.5&note="));
        assert_eq!(PaymentRequest::from_text(&format!(" {t}\n"), NET, |_| true).unwrap(), req());
        let m = PaymentRequest { amount: None, note: None, ..req() };
        assert_eq!(PaymentRequest::from_text(&m.to_text().unwrap(), NET, |_| true).unwrap(), m);
        let q = req().qr().unwrap();
        assert!(q.len() >= 21 && q.iter().all(|r| r.len() == q.len()));
    }

    #[test]
    fn edits_and_other_networks_are_refused() {
        let t = req().to_text().unwrap();
        assert!(PaymentRequest::from_text(&t.replace("12.5", "92.5"), NET, |_| true).is_err());
        assert!(PaymentRequest::from_text(&t.replace("xyz", "xyy"), NET, |_| true).is_err());
        assert!(PaymentRequest::from_text(&t[..t.len() - 1], NET, |_| true).is_err());
        assert_eq!(PaymentRequest::from_text(&t, "bhram-testnet-3", |_| true).err(),
            Some(WalletError::WrongNetwork(NET.into())));
        assert!(PaymentRequest::from_text(&t, NET, |_| false).is_err());
        for extra in ["&amount=1", "&lock=9"] {
            let body = format!("{}{extra}", t.rsplit_once("&check=").unwrap().0);
            assert!(PaymentRequest::from_text(&format!("{body}&check={}", check(&body)), NET, |_| true).is_err());
        }
        assert!(clean_note("pay \u{202e}evil").is_err());
        assert!(clean_note(&"x".repeat(141)).is_err());
    }

    proptest! {
        #[test]
        fn any_damage_is_caught(i in 0usize..60, b in 0x21u8..0x7f) {
            let t = req().to_text().unwrap();
            let mut v = t.clone().into_bytes();
            let i = i % v.len();
            if v[i] != b {
                v[i] = b;
                let s = String::from_utf8(v).unwrap();
                prop_assert!(PaymentRequest::from_text(&s, NET, |_| true).is_err());
            }
        }
        #[test]
        fn hostile_text_never_panics(s in ".{0,200}") {
            let _ = PaymentRequest::from_text(&s, NET, |_| true);
            let _ = PaymentRequest::from_text(&format!("bhram:{s}&check={}", check(&format!("bhram:{s}"))), NET, |_| true);
        }
    }
}
