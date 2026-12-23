//! What the check computed, as one digest (PRIVATE-SPEC section 7.7).
//!
//! It pays for work: who did not run the check cannot know the digest.
//! Whether a proof is accepted is decided by both verifiers, not here.

use crate::field::E;
use crate::proof::Digest;
use crate::halves::{spend_logged, tap_logged, HalvesStatement};
use crate::{verify_logged, Half, Reason, Statement};
use sha3::{Digest as _, Sha3_256};

/// Where the check writes its values; off for a plain verification.
pub(crate) struct Log {
    hash: Option<Sha3_256>,
    /// Section 7.1 was passed, so SHAPE can only be a wrong number of hashes.
    formed: bool,
}
impl Log {
    pub fn off() -> Self {
        Log { hash: None, formed: false }
    }
    /// The parts before the items: a start text, the key, the statement.
    fn on(start: &[u8; 20], key: &[u8; 32], statement: &[u8]) -> Self {
        let mut h = Sha3_256::new();
        h.update(start);
        h.update(key);
        h.update(u32::try_from(statement.len()).unwrap_or(u32::MAX).to_le_bytes());
        h.update(statement);
        Log { hash: Some(h), formed: false }
    }
    pub fn formed(&mut self) {
        self.formed = true;
    }
    /// Ends the items of one proof with its check number.
    fn close(&mut self, r: Result<(), Reason>) -> u8 {
        let n = r.map_or_else(|r| number(self.formed, r), |()| ACCEPTED);
        self.formed = false;
        if let Some(h) = &mut self.hash {
            h.update([n]);
        }
        n
    }
    fn end(self) -> [u8; 32] {
        self.hash.unwrap_or_default().finalize().into()
    }
    pub fn e(&mut self, x: E) {
        if let Some(h) = &mut self.hash {
            h.update(x.to_bytes());
        }
    }
    pub fn digest(&mut self, d: &Digest) {
        if let Some(h) = &mut self.hash {
            h.update(d);
        }
    }
    pub fn index(&mut self, i: usize) {
        if let Some(h) = &mut self.hash {
            h.update(u32::try_from(i).unwrap_or(u32::MAX).to_le_bytes());
        }
    }
}

/// Check number of an accepted proof.
pub const ACCEPTED: u8 = 255;

/// The first check that failed.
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
    let mut log = Log::on(b"BHRAM2 pool trace v1", key, statement);
    let result = match Statement::from_bytes(statement) {
        Some(st) => verify_logged(&st, proof, &mut log),
        None => Err(Reason::Encoding),
    };
    let n = log.close(result);
    (result, log.end(), n)
}

/// The two halves of one payment of kind 2 (section 12.5). `statement` is
/// the 276 bytes of [`HalvesStatement::to_bytes`].
pub fn trace_halves(key: &[u8; 32], statement: &[u8], spend: &[u8], tap: &[u8]) -> (bool, [u8; 32]) {
    let (result, digest, _) = run_halves(key, statement, spend, tap);
    (result.is_ok(), digest)
}

/// The same with the reason and the check numbers: of the spend half, and
/// of the tap half if it was reached.
#[allow(clippy::type_complexity)]
pub fn run_halves(
    key: &[u8; 32],
    statement: &[u8],
    spend: &[u8],
    tap: &[u8],
) -> (Result<(), (Half, Reason)>, [u8; 32], (u8, Option<u8>)) {
    let mut log = Log::on(b"BHRAM2 pool trace v2", key, statement);
    let Some(st) = HalvesStatement::from_bytes(statement) else {
        let a = log.close(Err(Reason::Encoding));
        return (Err((Half::Spend, Reason::Encoding)), log.end(), (a, None));
    };
    let first = spend_logged(&st.root, &st.numbers, &st.taps, spend, &mut log);
    let a = log.close(first);
    if let Err(r) = first {
        return (Err((Half::Spend, r)), log.end(), (a, None));
    }
    let second = tap_logged(&st, tap, &mut log);
    let b = log.close(second);
    (second.map_err(|r| (Half::Tap, r)), log.end(), (a, Some(b)))
}
