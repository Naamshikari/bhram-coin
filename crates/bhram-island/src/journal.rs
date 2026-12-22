//! An append-only log that is written before anything is signed.
//!
//! The first record names who may use the log; for a keeper it holds the
//! secret of its signing key, so whoever lost the log lost the key too
//! and cannot sign a second time. That secret must never be backed up:
//! an old copy of the disk is the one way an honest keeper can be made
//! to contradict himself.

use crate::error::{ensure, Error, Result};
use bhram_core::hash::tagged_hash;
use bhram_core::Reader;

/// Durable storage. `append` may only return `Ok` once the bytes would
/// survive a power cut (on a phone or PC: write, then `fsync`). After an
/// error nobody knows what is on the disk; the caller stops signing for
/// the note concerned.
pub trait Persist {
    fn append(&mut self, bytes: &[u8]) -> Result<()>;
}

const MAX_RECORD: usize = 16 * 1024;
const SUM: usize = 32;

fn sum(at: u64, body: &[u8]) -> [u8; 32] {
    tagged_hash("island/journal", &[&at.to_le_bytes(), body])
}

/// Bytes of one record, the `at`-th of its log.
pub(crate) fn frame(at: u64, body: &[u8]) -> Result<Vec<u8>> {
    let n = u32::try_from(body.len()).map_err(|_| Error::Journal("record too large"))?;
    ensure(body.len() <= MAX_RECORD, "record too large")?;
    let mut o = Vec::with_capacity(body.len() + 4 + SUM);
    o.extend_from_slice(&n.to_le_bytes());
    o.extend_from_slice(body);
    o.extend_from_slice(&sum(at, body));
    Ok(o)
}

/// All records of a log, and how many bytes of it are good.
///
/// A record cut short at the very end is a write the power cut
/// interrupted: nothing was signed for it, because signing waits for
/// `append`. The caller truncates the file to the good length. Anything
/// else that does not check out means the disk forgets, and then the log
/// is refused as a whole.
pub(crate) fn records(log: &[u8]) -> Result<(Vec<&[u8]>, usize)> {
    let mut r = Reader::new(log);
    let mut out = Vec::new();
    let mut good = 0usize;
    while r.remaining() > 0 {
        let Ok(n) = r.u32() else { break };
        let n = usize::try_from(n).unwrap_or(usize::MAX);
        if n > MAX_RECORD {
            return Err(Error::Journal("damaged; this key must not sign again"));
        }
        let (Ok(body), Ok(check)) = (r.take(n), r.array::<SUM>()) else {
            break;
        };
        if check != sum(out.len() as u64, body) {
            return Err(Error::Journal("damaged; this key must not sign again"));
        }
        out.push(body);
        good = good.saturating_add(4 + n + SUM);
    }
    Ok((out, good))
}
