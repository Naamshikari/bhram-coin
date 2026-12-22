//! The light-speed check: is the other phone really here?
//!
//! UWB ranging measures how long a radio pulse travels. Nothing is
//! faster than light, so an honest far away phone cannot look near. The
//! radio is in the phone app; here is what its report must show before
//! the app may write "near". Anything else is "distance not checked".
//!
//! Tied to the transfer: Android ranges with a key the app sets, which
//! is [`crate::session::Session::uwb_key`] (provisioned STS, Android 14
//! and later). iPhones let no app set the key; they range with whoever
//! gave the discovery token, so the token must come through the encrypted
//! session ([`crate::session::Message::RangingToken`]).
//!
//! What a pass does not prove, from the published work:
//! - "Ghost Peak" (Leu et al., USENIX Security 2022) shortened 12 m to
//!   0 m on Apple U1, NXP and Qorvo chips without any key, with a success
//!   rate of up to 4%. So one short reading counts for nothing: most of
//!   at least [`MIN_SAMPLES`] must be short. How far that helps against
//!   an attacker whose tries are not independent is not known.
//! - "Time for Change" (arXiv 2305.09433) shortened 10 m to about 0 m in
//!   single-sided ranging by shifting the reply's clock, and warns of
//!   stretched signals of over 90 m under the coming 802.15.4ab. So only
//!   double-sided ranging counts, and a new radio standard needs a new
//!   look at this file.
//! - Anybody can make a distance look longer or block it. That only
//!   leads to "not checked" or "far".
//! - The partner may hand his session key to a friend who stands here.
//!   The check finds a device with the key, not a person, and it says
//!   nothing about copies.

use crate::session::Session;
use bhram_core::Hash32;

/// How the ranging was protected, as the platform reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    /// Key of this session set by the app.
    SessionKey,
    /// Keyed by the platform between the two phones whose tokens were
    /// exchanged inside this session.
    TokenFromSession,
    /// Fixed sequence, or anything the app cannot tell. Open to replay.
    Weak,
}

/// Made by this phone's own radio. Never taken from the other phone and
/// never sent on: it convinces nobody but this phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranging {
    /// The transfer it was started for.
    pub session: Hash32,
    pub protection: Protection,
    /// Double-sided two-way ranging.
    pub double_sided: bool,
    pub started_ms: u64,
    pub ended_ms: u64,
    /// Every distance measured, in order, none left out.
    pub samples_cm: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distance {
    /// The only answer that may be shown as "near".
    Near,
    Far,
    NotChecked,
}

/// Closer than this is "near".
pub const NEAR_CM: u32 = 100;
pub const MIN_SAMPLES: usize = 16;
pub const MAX_SAMPLES: usize = 1_000;
/// Longest measurement, and longest time since it ended.
pub const MAX_AGE_MS: u64 = 15_000;

pub fn judge(session: &Session, report: Option<&Ranging>, now_ms: u64) -> Distance {
    let Some(r) = report else {
        return Distance::NotChecked;
    };
    let trusted = r.session == session.id()
        && r.protection != Protection::Weak
        && r.double_sided
        && r.started_ms <= r.ended_ms
        && r.ended_ms <= now_ms
        && now_ms - r.started_ms <= MAX_AGE_MS
        && (MIN_SAMPLES..=MAX_SAMPLES).contains(&r.samples_cm.len());
    if !trusted {
        return Distance::NotChecked;
    }
    let near = r.samples_cm.iter().filter(|d| **d <= NEAR_CM).count();
    let all = r.samples_cm.len();
    // Three quarters: far above a few lucky pulses, with room for a hand
    // in the way.
    if near * 4 >= all * 3 {
        Distance::Near
    } else if near * 4 <= all {
        Distance::Far
    } else {
        Distance::NotChecked
    }
}
