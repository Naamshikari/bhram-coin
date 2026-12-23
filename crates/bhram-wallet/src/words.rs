//! The recovery secret: 32 bytes of entropy, shown as 24 BIP39 words or as
//! SLIP-39 shares of the same 32 bytes.
use crate::error::{Result, WalletError};
use bip39::{Language, Mnemonic};
use slip39_core::{EncryptedSecret, GroupSpec, RandomSource, Share};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// SLIP-39 work factor we write, and the most we accept from a share.
const SHARE_EXPONENT: u8 = 1;
const MAX_SHARE_EXPONENT: u8 = 5;
const MAX_WORDS_TEXT: usize = 1024;

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Secret([u8; 32]);

impl core::fmt::Debug for Secret {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Secret(..)")
    }
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    bhram_random::bytes().map_err(|_| WalletError::Internal("this device's random numbers do not work"))
}

struct SystemRandom;
impl RandomSource for SystemRandom {
    fn fill(&mut self, buf: &mut [u8]) -> core::result::Result<(), slip39_core::Error> {
        bhram_random::fill(buf).map_err(|_| slip39_core::Error::Random)
    }
}

impl Secret {
    pub fn generate() -> Result<Self> { Ok(Self(random()?)) }

    pub(crate) fn from_bytes(b: [u8; 32]) -> Self { Self(b) }
    pub(crate) fn bytes(&self) -> &[u8; 32] { &self.0 }

    /// 24 words, any case and spacing.
    pub fn from_words(text: &str) -> Result<Self> {
        if text.len() > MAX_WORDS_TEXT {
            return Err(WalletError::BadWords("too long".into()));
        }
        let clean = Zeroizing::new(
            text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase());
        let count = clean.split(' ').filter(|w| !w.is_empty()).count();
        if count != 24 {
            return Err(WalletError::BadWords(format!("{count} words given, 24 needed")));
        }
        for (i, w) in clean.split(' ').enumerate() {
            if Language::English.find_word(w).is_none() {
                // The word itself is not echoed: errors end up in logs.
                return Err(WalletError::BadWords(
                    format!("word {} is not in the word list", i.saturating_add(1))));
            }
        }
        let m = Mnemonic::parse_in(Language::English, clean.as_str())
            .map_err(|_| WalletError::BadWords(
                "the last word does not match the others; one word is wrong or out of order".into()))?;
        let mut entropy = m.to_entropy();
        let out = <[u8; 32]>::try_from(entropy.as_slice())
            .map_err(|_| WalletError::BadWords("24 words needed".into()));
        entropy.zeroize();
        out.map(Self)
    }

    pub fn words(&self) -> Result<Zeroizing<String>> {
        let m = Mnemonic::from_entropy_in(Language::English, &self.0)
            .map_err(|_| WalletError::Internal("word encoding"))?;
        Ok(Zeroizing::new(m.to_string()))
    }

    /// Whether these words, counted from 1, were written down right.
    pub fn check_answers(&self, answers: &[(usize, &str)]) -> Result<()> {
        let words = self.words()?;
        let list: Vec<&str> = words.split(' ').collect();
        let asked: std::collections::BTreeSet<usize> = answers.iter().map(|a| a.0).collect();
        if asked.len() < 3 { return Err(WalletError::BadWords("three words are needed".into())); }
        for (pos, word) in answers {
            let right = pos.checked_sub(1).and_then(|i| list.get(i));
            if right.copied() != Some(word.trim().to_lowercase().as_str()) {
                return Err(WalletError::BadWords(format!("word {pos} is not right")));
            }
        }
        Ok(())
    }

    /// Split into `total` shares, any `needed` of which restore the wallet.
    pub fn split(&self, needed: u8, total: u8) -> Result<Vec<Zeroizing<String>>> {
        if needed < 2 || total < needed || total > 16 {
            return Err(WalletError::BadShares(
                "choose 2 to 16 shares, with at least 2 needed".into()));
        }
        let groups = slip39_core::generate_mnemonics_with_rng(
            1, &[GroupSpec::new(needed, total)], &self.0, b"", true, SHARE_EXPONENT, &mut SystemRandom)
            .map_err(|e| WalletError::BadShares(e.to_string()))?;
        let shares: Vec<Zeroizing<String>> = groups.into_iter().flatten()
            .map(|s| Zeroizing::new(s.to_string())).collect();
        // Prove the split before anyone relies on it.
        let first: Vec<&str> = shares.iter().take(needed.into()).map(|s| s.as_str()).collect();
        let last: Vec<&str> = shares.iter().rev().take(needed.into()).map(|s| s.as_str()).collect();
        for set in [first, last] {
            if Self::from_shares(&set)?.0 != self.0 {
                return Err(WalletError::Internal("share check"));
            }
        }
        Ok(shares)
    }

    pub fn from_shares<S: AsRef<str>>(shares: &[S]) -> Result<Self> {
        let bad = |e: slip39_core::Error| WalletError::BadShares(e.to_string());
        if shares.is_empty() || shares.len() > 16
            || shares.iter().any(|s| s.as_ref().len() > MAX_WORDS_TEXT) {
            return Err(WalletError::BadShares("give 2 to 16 shares".into()));
        }
        let mut parsed = shares.iter().map(|s| Share::from_mnemonic(s.as_ref()))
            .collect::<core::result::Result<Vec<_>, _>>().map_err(bad)?;
        // Extra shares are welcome from a person; the standard wants exactly
        // the threshold.
        let needed = parsed.first().map(|s| usize::from(s.header().member_threshold)).unwrap_or(0);
        let mut seen = std::collections::BTreeSet::new();
        parsed.retain(|s| { let h = s.header(); seen.insert((h.identifier, h.group_index, h.member_index)) });
        if parsed.len() > needed { parsed.truncate(needed); }
        let enc = EncryptedSecret::recover(&parsed).map_err(bad)?;
        if enc.iteration_exponent() > MAX_SHARE_EXPONENT {
            return Err(WalletError::BadShares("these shares ask for too much work".into()));
        }
        let s = enc.decrypt(b"");
        <[u8; 32]>::try_from(s.as_slice()).map(Self).map_err(|_|
            WalletError::BadShares("these shares do not belong to a BHRAM wallet".into()))
    }
}

/// Words for autocomplete on restore screens.
pub fn word_list() -> &'static [&'static str; 2048] { Language::English.word_list() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip_and_bip39_vector() {
        let v = "legal winner thank year wave sausage worth useful legal winner thank year \
                 wave sausage worth useful legal winner thank year wave sausage worth title";
        let s = Secret::from_words(v).unwrap();
        assert_eq!(s.0, [0x7f; 32]);
        assert_eq!(s.words().unwrap().as_str(), v.split_whitespace().collect::<Vec<_>>().join(" "));
        assert_eq!(Secret::from_words(&format!("  {}\n", v.to_uppercase())).unwrap().0, s.0);
    }

    #[test]
    fn bad_words_say_which_without_echoing() {
        let g = Secret::generate().unwrap();
        let w = g.words().unwrap();
        let mut parts: Vec<&str> = w.split(' ').collect();
        parts[4] = "zzzsecretzzz";
        let e = Secret::from_words(&parts.join(" ")).unwrap_err().to_string();
        assert!(e.contains("word 5") && !e.contains("zzz"));
        assert!(matches!(Secret::from_words("abandon"), Err(WalletError::BadWords(_))));
        assert!(Secret::from_words(&["abandon"; 24].join(" ")).is_err());
    }

    #[test]
    fn any_two_of_three_shares_restore() {
        let s = Secret::generate().unwrap();
        let sh = s.split(2, 3).unwrap();
        assert_eq!(sh.len(), 3);
        for (a, b) in [(0, 1), (0, 2), (1, 2), (2, 0)] {
            assert_eq!(Secret::from_shares(&[sh[a].as_str(), sh[b].as_str()]).unwrap().0, s.0);
        }
        assert_eq!(Secret::from_shares(&[sh[0].as_str(), sh[1].as_str(), sh[2].as_str()]).unwrap().0, s.0);
        assert!(Secret::from_shares(&[sh[0].as_str()]).is_err());
        assert!(Secret::from_shares(&[sh[0].as_str(), sh[0].as_str()]).is_err());
        let other = Secret::generate().unwrap().split(2, 3).unwrap();
        assert!(Secret::from_shares(&[sh[0].as_str(), other[1].as_str()]).is_err());
        assert!(s.split(1, 3).is_err() && s.split(3, 2).is_err() && s.split(2, 17).is_err());
    }

    /// The SLIP-39 vectors published by SatoshiLabs.
    #[test]
    fn official_slip39_vectors() {
        let raw = include_str!("../tests/data/slip39-vectors.json");
        let all: Vec<serde_json::Value> = serde_json::from_str(raw).unwrap();
        assert!(all.len() >= 40);
        for v in &all {
            let shares: Vec<&str> = v[1].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
            let want = v[2].as_str().unwrap();
            let got = slip39_core::combine_mnemonics(&shares, b"TREZOR");
            if want.is_empty() { assert!(got.is_err(), "{}", v[0]); }
            else { assert_eq!(hex::encode(got.unwrap().as_slice()), want, "{}", v[0]); }
        }
    }
}
