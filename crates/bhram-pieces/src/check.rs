//! Paid checking of old proofs, with planted faults.
//!
//! Every epoch draws some old proofs, the papers. Each member gets one of
//! them, plants the fault its own draw names (or none), runs the whole
//! check on it without any cache and claims a hash over everything the
//! check computed until it accepted or refused.
//!
//! Why a hash and not a yes or no: the draw is public, so anybody can work
//! out whether a fault is planted, and a lazy member would know the right
//! verdict without checking. The values behind the verdict it can know
//! only by computing them, and they differ for every member and epoch.
//!
//! The next epoch picks one paper in 32. It is shown once, every node
//! repeats the check of each member that had it, and a false claim costs
//! [`PENALTY_EPOCHS`] of pay. Members share papers so that showing them
//! stays small however many members there are.

use bhram_core::hash::tagged_hash;
use bhram_core::Hash32;

/// Members for each paper, while there are few enough papers.
pub const MEMBERS_PER_PAPER: u64 = 64;
/// At most this many papers an epoch, so at most 8 are shown.
pub const MAX_PAPERS: u64 = 256;
/// One paper in this many is picked.
pub const PICK_ONE_IN: u64 = 32;
/// Pay lost for a false claim: three epochs for each on average, and a lie
/// saves less than one. Leaving and coming back takes longer than this
/// with epochs of an hour.
pub const PENALTY_EPOCHS: u64 = 3 * PICK_ONE_IN;

/// How many papers an epoch with this many members has.
pub fn papers(members: u64) -> u16 {
    let n = members.div_ceil(MEMBERS_PER_PAPER);
    n.clamp(1, MAX_PAPERS) as u16
}
fn number(tag: &str, parts: &[&[u8]]) -> u64 {
    let h = tagged_hash(tag, parts);
    h.first_chunk::<8>().map_or(0, |b| u64::from_le_bytes(*b))
}
/// Which of `count` old proofs paper number `paper` is.
pub fn proof_of(seed: &Hash32, paper: u16, count: u64) -> Option<u64> {
    number("check-paper", &[&seed.0, &paper.to_le_bytes()]).checked_rem(count)
}
/// The papers that `next_seed` picks: different ones, at least one.
pub fn picked(next_seed: &Hash32, papers: u16) -> Vec<u16> {
    let mut all: Vec<(u64, u16)> = (0..papers)
        .map(|p| (number("check-pick", &[&next_seed.0, &p.to_le_bytes()]), p))
        .collect();
    all.sort_unstable();
    all.truncate(u64::from(papers).div_ceil(PICK_ONE_IN) as usize);
    all.into_iter().map(|(_, p)| p).collect()
}

/// One byte of a proof, changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    at: u64,
    flip: u8,
}
/// What one member checks in one epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Task {
    pub paper: u16,
    pub fault: Option<Fault>,
}
impl Task {
    pub fn draw(seed: &Hash32, member: &Hash32, papers: u16) -> Option<Self> {
        let h = tagged_hash("check-draw", &[&seed.0, &member.0]);
        let ([a, b, [plant, flip, ..], _], _) = h.as_chunks::<8>() else {
            return None;
        };
        Some(Self {
            paper: u64::from_le_bytes(*a).checked_rem(u64::from(papers))? as u16,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judged {
    pub honest: bool,
    /// A sound proof was refused or a faulty one accepted: not the
    /// member's doing but a fault in the verifier or the proof system.
    pub alarm: bool,
}
/// Repeat a check with `trace`, which must not use a cache. The caller has
/// shown that `proof` is the paper the task names.
pub fn judge(
    trace: impl FnOnce(&Hash32, &[u8]) -> Trace,
    seed: &Hash32,
    member: &Hash32,
    task: &Task,
    proof: &[u8],
    claimed: &Hash32,
) -> Judged {
    let t = trace(&key(seed, member), &task.plant(proof));
    Judged {
        honest: claim(seed, member, &t) == *claimed,
        alarm: t.accepted == task.fault.is_some(),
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
    impl Toy {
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
            let again = |t: &Task, m: &Hash32, c: &Hash32| {
                judge(|k, p| toy.examine(k, &statement, p), &seed, m, t, &proof, c)
            };
            let j = again(&t, &m, &c);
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
            assert!(!again(&t, &m, &claim(&seed, &m, &lazy)).honest);
            // Nor does somebody else's claim help.
            assert!(!again(&t, &id(n + 1_000), &c).honest);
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
            let j = judge(|k, p| blind.examine(k, &statement, p), &seed, &m, &t, &proof, &c);
            assert_eq!((j.honest, j.alarm), (true, t.fault.is_some()));
            alarms += u32::from(j.alarm);
        }
        assert!(alarms > 30);
    }

    #[test]
    fn papers_are_shared_and_one_in_32_is_picked() {
        assert_eq!([0, 1, 64, 65].map(papers), [1, 1, 1, 2]);
        assert_eq!(papers(10_000), 157);
        assert_eq!(papers(u64::MAX), 256);
        for (n, picks) in [(1, 1), (32, 1), (33, 2), (157, 5), (256, 8)] {
            let mut p = picked(&id(n), n as u16);
            assert_eq!(p.len(), picks);
            p.sort_unstable();
            p.dedup();
            assert!(p.len() == picks && p.iter().all(|x| u64::from(*x) < n));
        }
        let mut had = [0u32; 10];
        for m in 0..10_000 {
            had[usize::from(Task::draw(&id(1 << 44), &id(m), 10).unwrap().paper)] += 1;
        }
        assert!(had.iter().all(|n| (850..1150).contains(n)), "{had:?}");
        assert!(proof_of(&id(1), 0, 0).is_none());
        assert!(proof_of(&id(1), 3, 7).unwrap() < 7);
        const { assert!(PENALTY_EPOCHS >= 2 * PICK_ONE_IN) };
    }
}
