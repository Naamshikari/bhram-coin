//! A transaction on its way between two devices, as text or as QR codes.
//!
//! The text is the transaction with the signatures it has so far. Nobody
//! has to trust it or keep it secret: every signature covers all of it,
//! the network and the time it ends included.
use crate::error::{Result, WalletError};
use bhram_core::{params, Decode, Encode, Tx};
use sha3::{Digest, Sha3_256};

const TEXT: &str = "BHRAM-JOINT:";
const PART: &str = "BHRAM-PART:";
/// Letters QR codes store most tightly, A to Z and 2 to 7.
const LETTERS: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
/// About what a phone still reads well from another screen.
const PART_LETTERS: usize = 900;
const MAX_PARTS: usize = 999;

fn base32(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().saturating_mul(2));
    let (mut hold, mut bits) = (0u32, 0u32);
    let mut put = |v: u32| if let Some(c) = LETTERS.get((v & 31) as usize) { out.push(char::from(*c)); };
    for x in b {
        hold = (hold << 8 | u32::from(*x)) & 0xffff;
        bits = bits.saturating_add(8);
        while bits >= 5 {
            bits = bits.saturating_sub(5);
            put(hold >> bits);
        }
    }
    if bits > 0 { put(hold << 5u32.saturating_sub(bits)); }
    out
}
fn unbase32(t: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(t.len());
    let (mut hold, mut bits) = (0u32, 0u32);
    for c in t.bytes() {
        let v = LETTERS.iter().position(|l| *l == c)?;
        hold = (hold << 5 | u32::try_from(v).ok()?) & 0xffff;
        bits = bits.saturating_add(5);
        if bits >= 8 {
            bits = bits.saturating_sub(8);
            out.push(u8::try_from(hold >> bits & 0xff).ok()?);
        }
    }
    // One text for one transaction.
    (base32(&out) == t).then_some(out)
}
/// Mail programs break lines, and people type small letters.
fn tidy(t: &str) -> String { t.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_uppercase()).collect() }

pub fn to_text(tx: &Tx) -> String { format!("{TEXT}{}", base32(&tx.to_bytes())) }
pub fn from_text(t: &str) -> Result<Tx> {
    let bad = WalletError::BadRequest;
    if t.len() > params::MAX_TX_BYTES.saturating_mul(2) { return Err(bad("too long")); }
    let t = tidy(t);
    let b = t.strip_prefix(TEXT).ok_or(bad("it is not a transaction to sign together"))?;
    unbase32(b).and_then(|b| Tx::from_bytes(&b).ok()).ok_or(bad("the transaction is damaged; copy all of it again"))
}

/// A payment out of locked money, for the shop at the till.
pub(crate) const ARMED: &str = "BHRAM-ARMED:";
pub(crate) fn pack(name: &str, b: &[u8]) -> String { format!("{name}{}", base32(b)) }
pub(crate) fn unpack(name: &str, t: &str) -> Option<Vec<u8>> {
    if t.len() > 4_096 { return None; }
    unbase32(tidy(t).strip_prefix(name)?)
}

fn mark(t: &str) -> String {
    let d = Sha3_256::new().chain_update(b"bhram-parts-v1\0").chain_update(t).finalize();
    hex::encode_upper(d.get(..8).unwrap_or(&[]))
}
/// Pieces small enough for one QR code each. They can be shown one after
/// the other, over and over, and read in any order.
pub fn to_parts(text: &str) -> Result<Vec<String>> {
    let bad = WalletError::BadRequest("too long for QR codes");
    let t = tidy(text);
    if !t.is_ascii() { return Err(bad); }
    let all: Vec<&[u8]> = t.as_bytes().chunks(PART_LETTERS).collect();
    if all.len() > MAX_PARTS { return Err(bad); }
    let (n, m) = (all.len(), mark(&t));
    all.iter().enumerate().map(|(i, p)| Ok(format!("{PART}{}/{n}:{m}:{}", i.saturating_add(1),
        core::str::from_utf8(p).map_err(|_| bad.clone())?))).collect()
}

/// Pieces of one text as far as they are here.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Parts {
    pub have: usize,
    pub of: usize,
    /// Set as soon as nothing is missing.
    pub text: Option<String>,
}
/// Put pieces together. Pieces of another text are refused.
pub fn from_parts(parts: &[String]) -> Result<Parts> {
    let bad = WalletError::BadRequest;
    let mut found = std::collections::BTreeMap::new();
    let mut whole: Option<(usize, String)> = None;
    for p in parts {
        let t = tidy(p);
        let read = || {
            let (place, rest) = t.strip_prefix(PART)?.split_once(':')?;
            let (mark, data) = rest.split_once(':')?;
            let (i, n) = place.split_once('/')?;
            Some((i.parse::<usize>().ok()?, n.parse::<usize>().ok()?, mark.to_string(), data.to_string()))
        };
        let (i, n, mark, data) = read().ok_or(bad("this code is not part of a BHRAM transaction"))?;
        if i == 0 || i > n || n > MAX_PARTS || data.len() > PART_LETTERS { return Err(bad("this code is damaged")); }
        let same = whole.get_or_insert((n, mark.clone()));
        if *same != (n, mark) { return Err(bad("these codes belong to two different transactions")); }
        found.insert(i, data);
    }
    let Some((of, m)) = whole else { return Ok(Parts { have: 0, of: 0, text: None }) };
    let text = (found.len() == of).then(|| found.values().map(String::as_str).collect::<String>());
    if text.as_ref().is_some_and(|t| mark(t) != m) { return Err(bad("the codes do not fit together; read them again")); }
    Ok(Parts { have: found.len(), of, text })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn known_answers() {
        // RFC 4648 without the padding.
        for (a, b) in [("", ""), ("f", "MY"), ("fo", "MZXQ"), ("foo", "MZXW6"), ("foob", "MZXW6YQ"), ("fooba", "MZXW6YTB"), ("foobar", "MZXW6YTBOI")] {
            assert_eq!(base32(a.as_bytes()), b);
            assert_eq!(unbase32(b).unwrap(), a.as_bytes());
        }
        assert_eq!(unbase32("MZ1"), None);
        assert_eq!(unbase32("MZ"), None, "bits that belong to nothing");
    }

    proptest! {
        #[test]
        fn bytes_survive(b in proptest::collection::vec(any::<u8>(), 0..300)) { prop_assert_eq!(unbase32(&base32(&b)), Some(b)); }

        #[test]
        fn parts_in_any_order(t in "[A-Z2-7]{1,4000}", turn in 0usize..9, twice in 0usize..9) {
            let mut p = to_parts(&t).unwrap();
            let n = p.len();
            prop_assert!(p.iter().all(|p| crate::request::qr(p).is_ok()));
            p.rotate_left(turn % n);
            p.push(p[twice % n].to_lowercase());
            prop_assert_eq!(from_parts(&p).unwrap(), Parts { have: n, of: n, text: Some(t.clone()) });
            p.pop();
            if n > 1 {
                let gone = p.pop().unwrap();
                prop_assert_eq!(from_parts(&p).unwrap(), Parts { have: n - 1, of: n, text: None });
                let last = gone.chars().last().unwrap();
                p.push(format!("{}{}", &gone[..gone.len() - 1], if last == 'A' { 'B' } else { 'A' }));
                prop_assert!(from_parts(&p).is_err());
                p.pop();
                p.push(to_parts(&format!("{t}A")).unwrap()[0].clone());
                prop_assert!(from_parts(&p).is_err());
            }
        }
        #[test]
        fn hostile_text_never_panics(s in ".{0,200}") {
            let _ = from_text(&s);
            let _ = from_text(&format!("{TEXT}{s}"));
            let _ = from_parts(&[s.clone(), format!("{PART}{s}"), format!("{PART}1/2:{s}")]);
        }
    }
}
