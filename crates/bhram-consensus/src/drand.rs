//! Checks a value of the drand beacon (network "quicknet") before a
//! leader states it. Fetching it is the node's job.
//!
//! drand is run by a group of independent organisations. Each value is
//! one threshold signature: more than half of the group together could
//! know values early, but nobody can choose them, and a false value fails
//! this check. The signature is BLS over BLS12-381. **It is not
//! quantum-safe and has nothing to do with quantum randomness.** The
//! internal beacon must be, and is, enough without it.

use bhram_core::hash::tagged_hash;
use bhram_core::Hash32;
use blst::min_sig::{PublicKey, Signature};
use blst::BLST_ERROR;
use sha2::{Digest, Sha256};

/// Names the network in every drand address.
pub const CHAIN: &str = "52db9ba70e0cc0f6eaf7803dd07447a1f5477735fd3f661792ba94600c84e971";
/// From docs.drand.love, "quicknet is live", 16 October 2023.
const KEY: &str = "83cf0f2896adee7eb8b5f01fcad3912212c437e0073e911fb90022d3e760183c\
                   8c4b450b6a0a6c3ac6a5776a2d1064510d1fec758c921cc22b0e17e63aaf4bcb\
                   5ed66304de9cf809bd274ca73bab4af5a6e9c76a4bc09e76eae8991ef5ece45a";
const DST: &[u8] = b"BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_NUL_";

/// The value of `round`, if `signature` (48 bytes) is drand's for it.
pub fn value(round: u64, signature: &[u8]) -> Option<Hash32> {
    let key = PublicKey::key_validate(&bhram_core::hash::from_hex(KEY, 96).ok()?).ok()?;
    let sig = Signature::sig_validate(signature, true).ok()?;
    let message = Sha256::digest(round.to_be_bytes());
    let ok = sig.verify(false, &message, DST, &[], &key, false) == BLST_ERROR::BLST_SUCCESS;
    // One signature has one compressed form, so the value is unique.
    ok.then(|| {
        Hash32(tagged_hash(
            "drand-quicknet",
            &[&round.to_be_bytes(), signature],
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real round, as published in the tests of the `drand-verify` crate.
    const ROUND: u64 = 123;
    const SIG: &str = "b75c69d0b72a5d906e854e808ba7e2accb1542ac355ae486d591aa9d43765482\
                       e26cd02df835d3546d23c4b13e0dfc92";

    #[test]
    fn a_real_round_passes_and_nothing_else_does() {
        let sig = bhram_core::hash::from_hex(SIG, 48).unwrap();
        assert!(value(ROUND, &sig).is_some());
        assert!(value(ROUND + 1, &sig).is_none());
        for i in 0..sig.len() * 8 {
            let mut bad = sig.clone();
            bad[i / 8] ^= 1 << (i % 8);
            assert!(value(ROUND, &bad).is_none(), "bit {i}");
        }
        assert!(value(ROUND, &[]).is_none());
        assert!(value(ROUND, &sig[..47]).is_none());
        let mut long = sig.clone();
        long.push(0);
        assert!(value(ROUND, &long).is_none());
        // The point at infinity.
        let mut zero = vec![0; 48];
        zero[0] = 0xc0;
        assert!(value(ROUND, &zero).is_none());
    }
}
