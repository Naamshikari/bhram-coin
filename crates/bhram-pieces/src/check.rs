//! Paid checking of old proofs, with planted faults.
//!
//! A drawn member takes one old proof, plants the fault its own draw names
//! (or none), runs the whole check on it without any cache and claims a
//! hash over everything the check computed until it accepted or refused.
//!
//! Why a hash and not a yes or no: the draw is public, so anybody can work
//! out whether a fault is planted, and a lazy member would know the right
//! verdict without checking. The values behind the verdict it can know
//! only by computing them, and they differ for every member and epoch.
//!
//! A later draw picks one claim in sixteen. Its maker must then show the
//! proof, every node repeats the check, and a false claim costs
//! [`PENALTY_EPOCHS`] of pay.

use bhram_core::hash::tagged_hash;
use bhram_core::Hash32;

/// One claim in this many is repeated by everybody.
pub const REPEAT_ONE_IN: u64 = 16;
/// Pay lost for a claim that was false or, once picked, not shown. A lie
/// costs 48/16 = 3 epochs of pay on average and saves less than one.
pub const PENALTY_EPOCHS: u64 = 48;

/// One byte of a proof, changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    at: u64,
    flip: u8,
}
/// What one member checks in one epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Task {
    /// Which of the proofs still kept, counted in the order of the chain.
    pub proof: u64,
    pub fault: Option<Fault>,
}
impl Task {
    /// `None` while no proof is kept.
    pub fn draw(seed: &Hash32, member: &Hash32, proofs: u64) -> Option<Self> {
        let h = tagged_hash("check-draw", &[&seed.0, &member.0]);
        let ([a, b, [plant, flip, ..], _], _) = h.as_chunks::<8>() else {
            return None;
        };
        Some(Self {
            proof: u64::from_le_bytes(*a).checked_rem(proofs)?,
            // Half of all, so both answers of a checker are exercised.
            fault: (plant & 1 == 1).then_some(Fault {
                at: u64::from_le_bytes(*b),
                flip: *flip.max(&1),
            }),
        })
    }
    /// The proof as this member must check it.
    pub fn plant(&self, proof: &[u8]) -> Vec<u8> {
        let mut out = proof.to_vec();
        if let Some(f) = self.fault {
            let at = f.at.checked_rem(out.len() as u64).unwrap_or(0);
            if let Some(b) = out.get_mut(at as usize) {
                *b ^= f.flip;
            }
        }
        out
    }
}

/// What a check computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trace {
    pub accepted: bool,
    /// A hash, begun with the member's [`key`], over every value from the
    /// first to the deciding one, in the order the specification names, so
    /// that two independent verifiers agree. Without the key, everybody
    /// who drew the same undamaged proof would have the same hash, and one
    /// could hand it to all others or keep it from the day of the payment.
    pub values: Hash32,
}
/// A proof verifier that says what it computed. It must not use a cache.
pub trait Examiner {
    fn examine(&self, key: &Hash32, statement: &[u8], proof: &[u8]) -> Trace;
}
/// What this member's trace begins with.
pub fn key(seed: &Hash32, member: &Hash32) -> Hash32 {
    Hash32(tagged_hash("check-key", &[&seed.0, &member.0]))
}

/// What the member puts on the chain.
pub fn claim(seed: &Hash32, member: &Hash32, trace: &Trace) -> Hash32 {
    Hash32(tagged_hash(
        "check-claim",
        &[
            &seed.0,
            &member.0,
            &[u8::from(trace.accepted)],
            &trace.values.0,
        ],
    ))
}
/// Is this member's last claim repeated? `next_seed` is the seed of the
/// epoch after the one it was made in.
pub fn repeated(next_seed: &Hash32, member: &Hash32) -> bool {
    let h = tagged_hash("check-repeat", &[&next_seed.0, &member.0]);
    h.first_chunk::<8>()
        .is_some_and(|n| u64::from_le_bytes(*n) % REPEAT_ONE_IN == 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judged {
    pub honest: bool,
    /// A sound proof was refused or a faulty one accepted: not the
    /// member's doing but a fault in the verifier or the proof system.
    pub alarm: bool,
}
/// Repeat a check. The caller has shown that `statement` and `proof` are
/// those the task names.
pub fn judge(
    by: &dyn Examiner,
    seed: &Hash32,
    member: &Hash32,
    task: &Task,
    (statement, proof): (&[u8], &[u8]),
    claimed: &Hash32,
) -> Judged {
    let trace = by.examine(&key(seed, member), statement, &task.plant(proof));
    Judged {
        honest: claim(seed, member, &trace) == *claimed,
        alarm: trace.accepted == task.fault.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for a proof system: a proof is the statement's hash chain.
    /// `blind` makes it miss a changed byte, as a real soundness bug would.
    struct Toy {
        blind: bool,
    }
    const LINKS: usize = 20;
    fn prove(statement: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut h = tagged_hash("toy", &[statement]);
        for _ in 0..LINKS {
            out.extend_from_slice(&h);
            h = tagged_hash("toy", &[&h]);
        }
        out
    }
    impl Examiner for Toy {
        fn examine(&self, key: &Hash32, statement: &[u8], proof: &[u8]) -> Trace {
            let mut want = tagged_hash("toy", &[statement]);
            let mut values = tagged_hash("toy-trace", &[&key.0, &want]);
            let mut accepted = proof.len() == 32 * LINKS;
            for link in proof.chunks(32) {
                values = tagged_hash("toy-trace", &[&values, link]);
                if link != want && !self.blind {
                    accepted = false;
                    break;
                }
                want = tagged_hash("toy", &[link]);
            }
            Trace {
                accepted,
                values: Hash32(values),
            }
        }
    }
    fn id(n: u64) -> Hash32 {
        Hash32(tagged_hash("test", &[&n.to_le_bytes()]))
    }

    #[test]
    fn honest_members_pass_and_guesses_do_not() {
        let toy = Toy { blind: false };
        let seed = id(1 << 40);
        let mut planted = 0;
        for n in 0..500 {
            let (m, statement) = (id(n), n.to_le_bytes());
            let proof = prove(&statement);
            let t = Task::draw(&seed, &m, 1).unwrap();
            planted += u32::from(t.fault.is_some());
            assert_eq!(t.fault.is_some(), t.plant(&proof) != proof);
            let c = claim(&seed, &m, &toy.examine(&key(&seed, &m), &statement, &t.plant(&proof)));
            let work = (&statement[..], &proof[..]);
            let j = judge(&toy, &seed, &m, &t, work, &c);
            assert_eq!(
                j,
                Judged {
                    honest: true,
                    alarm: false
                }
            );
            // It knows the verdict from the public draw, but not the values.
            let lazy = Trace {
                accepted: t.fault.is_none(),
                values: Hash32::ZERO,
            };
            assert!(!judge(&toy, &seed, &m, &t, work, &claim(&seed, &m, &lazy)).honest);
            // Nor does somebody else's claim help.
            assert!(!judge(&toy, &seed, &id(n + 1_000), &t, work, &c).honest);
        }
        assert!((200..300).contains(&planted), "{planted}");
        assert!(Task::draw(&seed, &id(1), 0).is_none());
    }

    /// The same undamaged proof gives each member another trace.
    #[test]
    fn a_trace_is_no_use_to_another_member() {
        let toy = Toy { blind: false };
        let seed = id(1 << 43);
        let trace = |m| toy.examine(&key(&seed, &id(m)), b"x", &prove(b"x"));
        assert!(trace(1).accepted && trace(2).accepted);
        assert_ne!(trace(1).values, trace(2).values);
        assert_ne!(key(&seed, &id(1)), key(&id(1), &id(1)));
    }

    #[test]
    fn a_verifier_that_misses_faults_raises_the_alarm() {
        let blind = Toy { blind: true };
        let seed = id(1 << 41);
        let mut alarms = 0;
        for n in 0..100 {
            let (m, statement) = (id(n), n.to_le_bytes());
            let proof = prove(&statement);
            let t = Task::draw(&seed, &m, 1).unwrap();
            let c = claim(&seed, &m, &blind.examine(&key(&seed, &m), &statement, &t.plant(&proof)));
            let j = judge(&blind, &seed, &m, &t, (&statement[..], &proof[..]), &c);
            assert_eq!((j.honest, j.alarm), (true, t.fault.is_some()));
            alarms += u32::from(j.alarm);
        }
        assert!(alarms > 30);
    }

    #[test]
    fn about_one_claim_in_sixteen_is_repeated_and_lying_does_not_pay() {
        let hits = (0..16_000).filter(|n| repeated(&id(1 << 42), &id(*n))).count();
        assert!((850..1150).contains(&hits), "{hits}");
        const { assert!(PENALTY_EPOCHS >= 2 * REPEAT_ONE_IN) };
    }
}
