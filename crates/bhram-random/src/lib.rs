//! The only door to random bytes for keys, words, nonces and secrets.
//!
//! The bytes come from the operating system's generator and from nothing
//! else. If it does not answer, or answers with something that cannot be
//! random, the caller gets an error and no bytes: there is no second,
//! weaker source to fall back to. `tests/only_door.rs` keeps other crates
//! from having one.
//!
//! The checks find a dead, stuck or repeating generator. They cannot find
//! one that computes good-looking bytes from a small seed, as the
//! Coldcard wallets of 2021 did; against that helps only not having
//! another generator in the program at all.
// The flags below belong to getrandom, so Cargo does not know them here.
#![allow(unexpected_cfgs)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::{Mutex, PoisonError};

// Build flags can swap the system generator for another one, in every
// crate at once and without a trace in the source.
#[cfg(any(
    getrandom_backend = "custom",
    getrandom_backend = "extern_impl",
    getrandom_backend = "unsupported",
    getrandom_backend = "rdrand",
    getrandom_backend = "rndr"
))]
compile_error!("BHRAM takes random bytes from the operating system only");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The operating system gave no random bytes.
    NoAnswer,
    /// It gave bytes that are not random.
    Broken,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoAnswer => "this device gives no random numbers; nothing was made",
            Self::Broken => "this device's random numbers are broken; nothing was made",
        })
    }
}
impl std::error::Error for Error {}

/// Drawn beside every answer. Never given out, so it may be kept.
const PROBE: usize = 32;
/// Drawn once, before the first answer.
const START: usize = 1024;

/// Health of one source since the program started.
struct Watch {
    last: Option<[u8; PROBE]>,
    /// Once broken, broken until the program is started again.
    broken: bool,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch::new());

/// Fresh random bytes, or an error and no bytes.
pub fn bytes<const N: usize>() -> Result<[u8; N], Error> {
    let mut b = [0; N];
    fill(&mut b)?;
    Ok(b)
}

/// The same into a buffer of the caller, which is all zeros after an error.
pub fn fill(out: &mut [u8]) -> Result<(), Error> {
    WATCH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fill(out, |b| getrandom::fill(b).map_err(|_| Error::NoAnswer))
}

impl Watch {
    const fn new() -> Self {
        Self { last: None, broken: false }
    }

    fn fill(
        &mut self,
        out: &mut [u8],
        mut source: impl FnMut(&mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let r = self.draw(out, &mut source);
        if let Err(e) = r {
            out.fill(0);
            self.broken |= e == Error::Broken;
        }
        r
    }

    fn draw(
        &mut self,
        out: &mut [u8],
        source: &mut impl FnMut(&mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if self.broken {
            return Err(Error::Broken);
        }
        let sound = |ok: bool| if ok { Ok(()) } else { Err(Error::Broken) };
        if self.last.is_none() {
            let mut first = [0; START];
            source(&mut first)?;
            sound(plausible(&first))?;
        }
        // Before and after, so that a source that repeats itself from one
        // call to the next is seen, and one that writes nothing too.
        let (mut before, mut after) = ([0; PROBE], [0; PROBE]);
        source(&mut before)?;
        source(out)?;
        source(&mut after)?;
        sound(plausible(&before) && plausible(&after) && plausible(out))?;
        sound(before != after && self.last != Some(before) && self.last != Some(after))?;
        // The answer itself is not kept, only compared.
        let same = |p: &[u8; PROBE]| out.len() >= 16 && out.iter().zip(p).all(|(a, b)| a == b);
        sound(!same(&before) && !same(&after))?;
        self.last = Some(after);
        Ok(())
    }
}

/// Could these bytes be random? A true generator fails this less than once
/// in 2^55 calls; shorter inputs than 16 bytes always pass.
fn plausible(b: &[u8]) -> bool {
    if b.len() < 16 {
        return true;
    }
    // One value too often. At n bytes the limit is 9 + n/16: for 16, 32
    // and 1024 bytes 10, 11 and 73 of the same.
    let mut count = [0usize; 256];
    for x in b {
        if let Some(c) = count.get_mut(usize::from(*x)) {
            *c = c.saturating_add(1);
        }
    }
    let most = b.len().div_euclid(16).saturating_add(9);
    // The same 16 bytes twice.
    let mut blocks: Vec<&[u8]> = b.chunks_exact(16).collect();
    blocks.sort_unstable();
    count.iter().all(|c| *c <= most) && !blocks.windows(2).any(|w| matches!(w, [a, b] if a == b))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// Good enough to pass as random here; nothing more.
    fn mixer(seed: u64) -> impl FnMut(&mut [u8]) -> Result<(), Error> {
        let mut s = seed;
        move |b| {
            for x in b.iter_mut() {
                s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let z = (s ^ s >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                *x = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb).to_be_bytes()[0];
            }
            Ok(())
        }
    }

    fn refused(name: &str, mut source: impl FnMut(&mut [u8]) -> Result<(), Error>, why: Error) {
        let mut out = [7; 32];
        assert_eq!(Watch::new().fill(&mut out, &mut source), Err(why), "{name}");
        assert_eq!(out, [0; 32], "{name}: nothing of it may be used");
    }

    #[test]
    fn a_broken_source_gives_an_error_and_no_bytes() {
        refused("no answer", |_| Err(Error::NoAnswer), Error::NoAnswer);
        refused("writes nothing", |_| Ok(()), Error::Broken);
        refused("zeros", |b| { b.fill(0); Ok(()) }, Error::Broken);
        refused("one value", |b| { b.fill(0xa5); Ok(()) }, Error::Broken);
        let count = |b: &mut [u8]| {
            b.iter_mut().zip(0u8..=255).for_each(|(x, i)| *x = i);
            Ok(())
        };
        refused("the same every time", count, Error::Broken);
        refused("a short circle", |b| {
            b.iter_mut().enumerate().for_each(|(i, x)| *x = (i % 48) as u8 * 5);
            Ok(())
        }, Error::Broken);
        // Restarted from its seed at every call.
        refused("same seed again", |b| mixer(5)(b), Error::Broken);
    }

    #[test]
    fn it_may_break_later_and_stays_broken() {
        let mut w = Watch::new();
        let mut good = mixer(1);
        let mut out = [0; 32];
        w.fill(&mut out, &mut good).unwrap();
        assert_ne!(out, [0; 32]);
        assert_eq!(w.fill(&mut out, |_| Err(Error::NoAnswer)), Err(Error::NoAnswer));
        // The system may only have been starting up.
        w.fill(&mut out, &mut good).unwrap();
        let mut calls = 0;
        let half = |b: &mut [u8]| {
            calls += 1;
            if calls == 2 { b.fill(0) } else { good(b)? }
            Ok(())
        };
        assert_eq!(w.fill(&mut out, half), Err(Error::Broken));
        assert_eq!(out, [0; 32]);
        assert_eq!(w.fill(&mut out, mixer(9)), Err(Error::Broken));
    }

    #[test]
    fn the_real_one_passes() {
        let mut last = [0; 32];
        for _ in 0..20_000 {
            let b = bytes::<32>().unwrap();
            assert_ne!(b, last);
            last = b;
        }
        for n in [0, 1, 8, 16, 24, 128, 5_000] {
            fill(&mut vec![0; n]).unwrap();
        }
    }
}
