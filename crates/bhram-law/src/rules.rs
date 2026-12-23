//! New rules as data.
//!
//! A [`RuleChange`] is published in a transaction and named by its hash.
//! It says, module by module, which version and settings come next, and
//! whether money may still go in. It has no field for a note, an owner, the
//! supply, a threshold or an exit, so no vote can touch those.

use bhram_core::encoding::{put_bytes, put_list};
use bhram_core::hash::tagged_hash;
use bhram_core::params::MAX_RULES_BYTES;
use bhram_core::{CoreError, Decode, Encode, Hash32, Reader};

const DAY_MS: u64 = 24 * 3600 * 1000;
pub const MAX_CHANGES: usize = 8;
pub const MAX_SETTINGS_BYTES: usize = 4096;

/// How long more than two thirds of the bonded weight must want a change,
/// and how long everybody then has before it comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane {
    pub support_ms: u64,
    pub notice_ms: u64,
}
pub const NORMAL: Lane = Lane {
    support_ms: 14 * DAY_MS,
    notice_ms: 90 * DAY_MS,
};
/// For one module that is stopped, and nothing else.
pub const REPAIR: Lane = Lane {
    support_ms: 3 * DAY_MS,
    notice_ms: 14 * DAY_MS,
};
/// Too few ready on the day: asked again after this, and given up after
/// [`LAPSE_MS`].
pub const RETRY_MS: u64 = 7 * DAY_MS;
pub const LAPSE_MS: u64 = 90 * DAY_MS;
/// So long after a change, a network that stood still goes back.
pub const TRIAL_MS: u64 = 30 * DAY_MS;
/// After rules threw themselves out, support for the next normal change
/// counts only from this much later. A repair may come sooner.
pub const COOLING_MS: u64 = 30 * DAY_MS;
/// In that time, a block this long after its parent is a kernel block: no
/// transactions, no module at work, so no new rule can keep it from being
/// made. An idle network makes a block a minute.
pub const KERNEL_GAP_MS: u64 = 10 * 60 * 1000;
/// So many kernel blocks in a row, six hours at least, and the network goes
/// back. Blocks are counted, not clocks: everybody does it at the same height,
/// and with a third silent, which is no fault of the rules, nobody does.
pub const KERNEL_BLOCKS: u32 = 36;

/// More than two thirds, without rounding.
pub fn enough(weight: u128, all: u128) -> bool {
    all > 0 && weight.saturating_mul(3) > all.saturating_mul(2)
}

/// How one module runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleRule {
    pub id: u8,
    pub version: u16,
    /// May money still go in? Out always.
    pub open: bool,
    /// The module's settings, in its own encoding.
    pub settings: Vec<u8>,
}
impl ModuleRule {
    pub fn hash(&self) -> Hash32 {
        Hash32(tagged_hash("module-rule", &[&self.to_bytes()]))
    }
}
impl Encode for ModuleRule {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(self.id);
        self.version.encode(o);
        o.push(u8::from(self.open));
        put_bytes(o, &self.settings);
    }
}
impl Decode for ModuleRule {
    const MAX_BYTES: usize = 8 + MAX_SETTINGS_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            id: r.u8()?,
            version: r.u16()?,
            open: r.bool()?,
            settings: r.bytes(MAX_SETTINGS_BYTES, "module settings")?,
        })
    }
}

/// One module's present rule and the next. Naming the present one keeps a
/// change written before a repair from undoing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// [`ModuleRule::hash`]; `None` for a module the network does not have.
    pub over: Option<Hash32>,
    pub to: ModuleRule,
}
impl Encode for Step {
    fn encode(&self, o: &mut Vec<u8>) {
        bhram_core::encoding::put_option(o, &self.over);
        self.to.encode(o);
    }
}
impl Decode for Step {
    const MAX_BYTES: usize = 33 + ModuleRule::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            over: r.option()?,
            to: Decode::decode(r)?,
        })
    }
}

/// New rules, as they are published, voted for and carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleChange {
    /// Takes the short lane.
    pub repair: bool,
    /// Ascending by module.
    pub steps: Vec<Step>,
    /// Hash of the description in plain words that people read first.
    pub text: Hash32,
    /// Hash of the source of a program that has these versions; zero if
    /// only settings change and every present program can follow.
    pub source: Hash32,
}
impl RuleChange {
    /// The name everybody votes for.
    pub fn hash(&self) -> Hash32 {
        Hash32(tagged_hash("rule-change", &[&self.to_bytes()]))
    }
    pub fn lane(&self) -> Lane {
        if self.repair {
            REPAIR
        } else {
            NORMAL
        }
    }
    /// Is it well-formed and does it fit the rules in force? `now` gives a
    /// module's present rule, `stopped` whether it stands still.
    pub fn check(
        &self,
        now: impl Fn(u8) -> Option<ModuleRule>,
        stopped: impl Fn(u8) -> bool,
    ) -> Result<(), &'static str> {
        if self.steps.is_empty() || self.steps.len() > MAX_CHANGES {
            return Err("one to eight modules");
        }
        let ids: Vec<u8> = self.steps.iter().map(|s| s.to.id).collect();
        if ids.iter().zip(ids.iter().skip(1)).any(|(a, b)| a >= b) {
            return Err("modules repeated or unordered");
        }
        if self.repair && (ids.len() != 1 || !ids.iter().all(|m| stopped(*m))) {
            return Err("the short way is for one module that is stopped");
        }
        for s in &self.steps {
            let old = now(s.to.id);
            if old.as_ref().map(ModuleRule::hash) != s.over {
                return Err("written for other rules than those in force");
            }
            if let Some(old) = old {
                if s.to.version < old.version {
                    return Err("a version never goes back");
                }
                if s.to == old && !self.repair {
                    return Err("it changes nothing");
                }
            }
        }
        Ok(())
    }
}
impl Encode for RuleChange {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(u8::from(self.repair));
        put_list(o, &self.steps);
        self.text.encode(o);
        self.source.encode(o);
    }
}
impl Decode for RuleChange {
    const MAX_BYTES: usize = MAX_RULES_BYTES;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            repair: r.bool()?,
            steps: r.list(MAX_CHANGES, "modules")?,
            text: Decode::decode(r)?,
            source: Decode::decode(r)?,
        })
    }
}
const _: () = assert!(1 + 4 + MAX_CHANGES * Step::MAX_BYTES + 64 <= MAX_RULES_BYTES);

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: u8, version: u16) -> ModuleRule {
        ModuleRule {
            id,
            version,
            open: true,
            settings: vec![],
        }
    }
    fn change(repair: bool, steps: Vec<Step>) -> RuleChange {
        RuleChange {
            repair,
            steps,
            text: Hash32([1; 32]),
            source: Hash32([2; 32]),
        }
    }
    fn step(old: Option<ModuleRule>, to: ModuleRule) -> Step {
        Step {
            over: old.map(|o| o.hash()),
            to,
        }
    }

    #[test]
    fn a_change_must_fit_what_is_in_force() {
        let now = |id| (id <= 2).then(|| rule(id, 3));
        let ok = |c: &RuleChange, stopped: bool| c.check(now, |_| stopped);
        let up = |id| step(Some(rule(id, 3)), rule(id, 4));
        assert_eq!(ok(&change(false, vec![up(1), up(2)]), false), Ok(()));
        assert_eq!(
            ok(&change(false, vec![step(None, rule(5, 1))]), false),
            Ok(())
        );
        assert_eq!(ok(&change(true, vec![up(1)]), true), Ok(()));
        for (c, stopped) in [
            (change(false, vec![]), false),
            (change(false, vec![up(2), up(1)]), false),
            (change(false, vec![up(1), up(1)]), false),
            // The short way for a module that runs, or for two.
            (change(true, vec![up(1)]), false),
            (change(true, vec![up(1), up(2)]), true),
            // Written over other rules; back to an older version; nothing.
            (
                change(false, vec![step(Some(rule(1, 2)), rule(1, 4))]),
                false,
            ),
            (change(false, vec![step(None, rule(1, 4))]), false),
            (
                change(false, vec![step(Some(rule(1, 3)), rule(1, 2))]),
                false,
            ),
            (
                change(false, vec![step(Some(rule(1, 3)), rule(1, 3))]),
                false,
            ),
        ] {
            assert!(ok(&c, stopped).is_err(), "{c:?}");
        }
    }

    #[test]
    fn the_name_covers_every_byte() {
        let c = change(false, vec![step(Some(rule(1, 3)), rule(1, 4))]);
        let bytes = c.to_bytes();
        assert_eq!(RuleChange::from_bytes(&bytes).unwrap(), c);
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 1;
            if let Ok(other) = RuleChange::from_bytes(&b) {
                assert_ne!(other.hash(), c.hash());
            }
        }
    }

    #[test]
    fn two_thirds_exactly_are_not_enough() {
        assert!(!enough(2, 3));
        assert!(enough(3, 4));
        assert!(!enough(0, 0));
        assert!(!enough(u128::from(u64::MAX) * 2, u128::from(u64::MAX) * 3));
    }
}
