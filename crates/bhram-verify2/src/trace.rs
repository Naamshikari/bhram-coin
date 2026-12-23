//! What the check computed, as one digest (PRIVATE-SPEC section 7.7).
//!
//! It pays for work: who did not run the check cannot know the digest.
//! Whether a proof is accepted is decided by both verifiers, not here.

use crate::field::E;
use crate::proof::Digest;
use crate::{check, Reason, Statement};
use sha3::{Digest as _, Sha3_256};

/// Where the check writes its values; off for a plain verification.
pub(crate) struct Log(Option<Sha3_256>);
impl Log {
    pub fn off() -> Self {
        Log(None)
    }
    pub fn e(&mut self, x: E) {
        if let Some(h) = &mut self.0 {
            h.update(x.to_bytes());
        }
    }
    pub fn digest(&mut self, d: &Digest) {
        if let Some(h) = &mut self.0 {
            h.update(d);
        }
    }
    pub fn index(&mut self, i: usize) {
        if let Some(h) = &mut self.0 {
            h.update(u32::try_from(i).unwrap_or(u32::MAX).to_le_bytes());
        }
    }
}

/// Check number of an accepted proof.
pub const ACCEPTED: u8 = 255;

/// The first check that failed. `formed`: section 7.1 was passed, so SHAPE
/// can only be a wrong number of hashes.
fn number(formed: bool, r: Reason) -> u8 {
    match r {
        _ if !formed => 0,
        Reason::Size | Reason::ValueRange | Reason::Encoding | Reason::Height => 0,
        Reason::BadChallenge => 1,
        Reason::Shape => 2,
        Reason::InputTree => 3,
        Reason::FinalPolynomial => 4,
        Reason::FoldTree => 5,
        Reason::Constraints => 6,
        Reason::Grinding => 7,
    }
}

/// Run the whole check on `statement` (212 bytes, section 1a) and `proof`:
/// was it accepted, and the digest of everything computed on the way.
pub fn trace(key: &[u8; 32], statement: &[u8], proof: &[u8]) -> (bool, [u8; 32]) {
    let (_, digest, n) = run(key, statement, proof);
    (n == ACCEPTED, digest)
}

/// The same with the reason and the check number, for vectors.
pub fn run(key: &[u8; 32], statement: &[u8], proof: &[u8]) -> (Result<(), Reason>, [u8; 32], u8) {
    let mut h = Sha3_256::new();
    h.update(b"BHRAM2 pool trace v1");
    h.update(key);
    h.update(u32::try_from(statement.len()).unwrap_or(u32::MAX).to_le_bytes());
    h.update(statement);
    let mut log = Log(Some(h));
    let mut formed = false;
    let result = match Statement::from_bytes(statement) {
        Some(st) => check(&st, proof, &mut formed, &mut log),
        None => Err(Reason::Encoding),
    };
    let n = result.map_or_else(|r| number(formed, r), |()| ACCEPTED);
    let mut h = log.0.take().unwrap_or_default();
    h.update([n]);
    (result, h.finalize().into(), n)
}
