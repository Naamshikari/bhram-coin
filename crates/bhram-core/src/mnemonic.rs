use crate::error::{CoreError, Result};
use alloc::string::String;
use core::fmt;
use zeroize::Zeroizing;

/// A checksum-verified 24-word English BIP39 phrase. Whoever reads it
/// owns the wallet; `Debug` never prints it and it is wiped on drop.
#[derive(Clone)]
pub struct Mnemonic(bip39::Mnemonic);

impl Mnemonic {
    pub const WORDS: usize = 24;

    /// From 32 bytes of operating-system randomness. This crate has no
    /// random source of its own; the caller must use the system's.
    pub fn from_entropy(entropy: &[u8; 32]) -> Result<Self> {
        bip39::Mnemonic::from_entropy_in(bip39::Language::English, entropy)
            .map(Self)
            .map_err(|_| CoreError::BadMnemonic)
    }
    /// Accepts any whitespace and letter case; checks the word count,
    /// every word and the checksum.
    pub fn parse(phrase: &str) -> Result<Self> {
        if phrase.len() > 1024 {
            return Err(CoreError::BadMnemonic);
        }
        let lower = Zeroizing::new(phrase.to_ascii_lowercase());
        let m = bip39::Mnemonic::parse_in(bip39::Language::English, lower.as_str())
            .map_err(|_| CoreError::BadMnemonic)?;
        if m.word_count() != Self::WORDS {
            return Err(CoreError::BadMnemonic);
        }
        Ok(Self(m))
    }
    /// The words, single-spaced. Secret.
    pub fn phrase(&self) -> Zeroizing<String> {
        // Longest English word is 8 letters, so this never reallocates
        // and leaves no unwiped copy behind.
        let mut s = Zeroizing::new(String::with_capacity(Self::WORDS * 9));
        for (i, w) in self.0.words().enumerate() {
            if i > 0 {
                s.push(' ');
            }
            s.push_str(w);
        }
        s
    }
    /// Standard BIP39 seed. `passphrase` is the optional extra word;
    /// pass `""` for none.
    pub fn seed(&self, passphrase: &str) -> Zeroizing<[u8; 64]> {
        Zeroizing::new(self.0.to_seed(passphrase))
    }
}

impl Drop for Mnemonic {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}
impl fmt::Debug for Mnemonic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mnemonic(hidden)")
    }
}
