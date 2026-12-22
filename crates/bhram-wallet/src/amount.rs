//! Amounts as people type them. Whole micro units only, never a float.
use crate::error::{Result, WalletError};

pub const DECIMALS: usize = 6;
pub const MICRO: u64 = 1_000_000;
pub const CAP_MICRO: u64 = 369_000_000 * MICRO;

/// "12", "12.5", "0.000001". No sign, exponent, spaces or separators: "1,500"
/// could mean two different amounts, so it is refused rather than guessed.
pub fn parse(text: &str) -> Result<u64> {
    let text = text.trim();
    let bad = WalletError::BadAmount;
    let (whole, frac) = match text.split_once('.') {
        Some((w, f)) => {
            if f.is_empty() { return Err(bad("digits are missing after the point")); }
            (w, f)
        }
        None => (text, ""),
    };
    if whole.is_empty() || whole.len() > 12 || !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad("use digits and one point, like 12.5"));
    }
    if frac.len() > DECIMALS { return Err(bad("at most 6 digits after the point")); }
    let whole: u64 = whole.parse().map_err(|_| bad("too large"))?;
    let frac: u64 = format!("{frac:0<6}").parse().map_err(|_| bad("digits only"))?;
    let v = whole.checked_mul(MICRO).and_then(|w| w.checked_add(frac)).ok_or(bad("too large"))?;
    if v > CAP_MICRO { return Err(bad("more than can ever exist")); }
    Ok(v)
}

/// Shortest exact form: 1500000 -> "1.5".
pub fn format(micro: u64) -> String {
    let whole = micro.checked_div(MICRO).unwrap_or(0);
    let frac = micro.checked_rem(MICRO).unwrap_or(0);
    if frac == 0 { return whole.to_string(); }
    let f = format!("{frac:06}");
    format!("{whole}.{}", f.trim_end_matches('0'))
}

/// Amounts in JSON are decimal strings of micro units, as in the node API:
/// a number may pass through a float on its way.
pub mod micro {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> { s.collect_str(v) }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let t = String::deserialize(d)?;
        let ok = !t.is_empty() && t.len() <= 20 && t.bytes().all(|b| b.is_ascii_digit());
        t.parse().ok().filter(|_| ok).ok_or_else(|| serde::de::Error::custom("an amount in micro units, as text"))
    }
}

/// The same for an amount that may be missing.
pub mod micro_option {
    use serde::{Deserialize, Deserializer, Serializer};
    #[derive(Deserialize)] struct Amount(#[serde(with = "super::micro")] u64);
    pub fn serialize<S: Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
        match v { Some(v) => s.collect_str(v), None => s.serialize_none() }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        Ok(Option::<Amount>::deserialize(d)?.map(|a| a.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn typed_amounts() {
        assert_eq!(parse("12.5"), Ok(12_500_000));
        assert_eq!(parse(" 0.000001 "), Ok(1));
        assert_eq!(parse("369000000"), Ok(CAP_MICRO));
        for bad in ["", ".", ".5", "1.", "1,5", "1.0000001", "-1", "+1", "1e3", "1 000", "0x1",
            "369000000.000001", "99999999999999999999", "\u{0661}"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    proptest! {
        #[test]
        fn exact_round_trip(v in 0..=CAP_MICRO) { prop_assert_eq!(parse(&format(v)), Ok(v)); }
        #[test]
        fn never_panics(s in ".{0,40}") { let _ = parse(&s); }
    }
}
