//! Puts a plan together, runs it and reads the result.

use crate::chain::Chain;
use crate::gossip::{neighbours, Talk};
use crate::member::{Habit, Node as MemberNode};
use crate::net::{Line, Us, MS, SEC};
use crate::phone::{Bot, Order, Payee, Payer};
use crate::plan::{Plan, Whisper};
use crate::report::{memory, Outcome, Times};
use crate::rng::Rng;
use crate::sched::{Cx, Node, World};
use bhram_core::hash::tagged_hash;
use bhram_core::{GenesisHash, Hash32, KeyPair, KeyRole, OwnerCommit};
use bhram_vote::count::Count;
use bhram_vote::list::{Change, Member as Seat, MemberList};
use bhram_vote::records::Records;
use bhram_vote::types::Times as VoteTimes;
use bhram_vote::types::{NoteKey, Payment, PaymentId, Slip, Spend};
use bhram_vote::vote::{Opening, Packet, SignedVote, VoteMsg};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

/// Unix milliseconds at the start.
pub const T0: u64 = 1_800_000_000_000;
/// Everybody's bond.
pub const BOND: u64 = 1_000;
/// Two hybrid signatures and keys and a small body; and the two halves of
/// a private proof (docs/COMPARISON.md).
const PUBLIC_BYTES: usize = 7_600;
const PRIVATE_BYTES: usize = 293_000;
/// After the last payment the run goes on, so that it can finish.
const TAIL: Us = 20 * SEC;

/// Assumed computing times on a home computer.
pub const CHECK_VOTE: Us = 150;
pub const SIGN: Us = 500;

/// A payment on the wire: the slip and its real size.
#[derive(Debug)]
pub struct Paid {
    pub slip: Arc<Slip>,
    pub bytes: usize,
    /// Computing time to check it.
    pub check: Us,
    /// One of a pair that spends the same note: which one.
    pub side: Option<bool>,
}

/// What a packer hands out: his vote, the packets it proves, and the
/// slips nobody has yet.
pub struct Load {
    /// Whole, or as changes since the vote of the bundle before.
    /// `None`: what came cannot be read.
    pub vote: Option<VoteMsg>,
    pub packets: Vec<Arc<Packet>>,
    pub slips: Vec<Arc<Paid>>,
}

pub enum Msg {
    Slip(Arc<Paid>),
    /// Looks like a slip until it is checked.
    Junk,
    Gossip(Talk<Load>),
    /// Slips named in a packet that this member never got.
    Need(Vec<PaymentId>),
    Slips(Vec<Arc<Paid>>),
    /// To the counters of the group.
    Vote(VoteMsg),
    /// I do not have the vote yours counts from: send it whole.
    Whole,
    /// Send me your vote (a counter: what your group says) when it covers
    /// this payment.
    Ask(PaymentId),
    Cover(Box<(SignedVote, Opening)>),
    /// A counter fixes what it holds: weight in this epoch's list.
    Held {
        id: PaymentId,
        epoch: u64,
        weight: u128,
    },
    /// The dice: open the votes at these points, or all of them.
    Open {
        id: PaymentId,
        epoch: u64,
        points: Option<Vec<u64>>,
    },
    /// From the payer to the payee.
    Bill(Arc<Paid>),
    Thanks,
    Report(VoteMsg),
    Records(Arc<Records>),
    NewKey(u32, Box<Change>),
    /// Send me your copy of this packer's stream, from this packet on.
    Stream {
        epoch: u64,
        packer: OwnerCommit,
        from: u32,
    },
    /// The answer; `member` is the vote key of the sender.
    Packets {
        epoch: u64,
        member: OwnerCommit,
        packets: Vec<Arc<Packet>>,
    },
    /// P4: store this count for me. `name`: who says so.
    Keep {
        name: u64,
        slip: Arc<Slip>,
        count: Arc<Count>,
    },
    Kept(PaymentId),
    /// A count for the next block.
    Show(Vec<u8>),
}
impl From<Talk<Load>> for Msg {
    fn from(t: Talk<Load>) -> Self {
        Self::Gossip(t)
    }
}

/// What everybody knows about the network.
pub struct Setup {
    pub plan: Plan,
    /// Machines that make streams.
    pub packers: Vec<u32>,
    /// The members that answer; the last machine number plus one is the
    /// chain's.
    pub groups: Vec<Vec<u32>>,
    pub chain: u32,
    /// The owner whose wallet is being recovered, and his payment by the
    /// backup key.
    pub barred: Option<OwnerCommit>,
    pub backup: Option<Arc<Paid>>,
    /// The liar who whispers.
    pub whisperer: Option<u32>,
}
impl Setup {
    pub fn members(&self) -> u32 {
        self.plan.members as u32
    }
    /// Place of a packer; packers never change their keys here.
    pub fn slot(&self, packer: &OwnerCommit) -> Option<usize> {
        let mut all = self.packers.iter();
        all.position(|p| vote_key(*p, 0) == *packer)
    }
    /// Counters of the group of `member`.
    pub fn counters(&self, member: u32) -> &[u32] {
        let g = member as usize / self.plan.group.max(1);
        self.groups.get(g).map_or(&[], Vec::as_slice)
    }
}

pub fn vote_key(machine: u32, generation: u32) -> OwnerCommit {
    OwnerCommit(tagged_hash(
        "sim-vote-key",
        &[&machine.to_le_bytes(), &generation.to_le_bytes()],
    ))
}
/// Only a member that will change his key needs a real bond key.
pub fn bond_key(machine: u32) -> KeyPair {
    let seed = tagged_hash("sim-bond", &[&machine.to_le_bytes()]);
    KeyPair::device(&seed, KeyRole::Validator).expect("a key from a seed")
}
pub fn rules() -> Hash32 {
    Hash32([7; 32])
}

pub enum Machine {
    Member(Box<MemberNode>),
    Off,
    Payer(Payer),
    Payee(Box<Payee>),
    Bot(Bot),
    Chain(Box<Chain>),
}
impl Node for Machine {
    type Msg = Msg;
    fn message(&mut self, cx: &mut Cx<'_, Msg>, from: u32, msg: Msg) {
        match self {
            Self::Member(m) => m.message(cx, from, msg),
            Self::Payer(p) => p.message(cx, &msg),
            Self::Payee(p) => p.message(cx, from, msg),
            Self::Chain(c) => c.message(cx, from, msg),
            Self::Off | Self::Bot(_) => {}
        }
    }
    fn timer(&mut self, cx: &mut Cx<'_, Msg>, tag: u64) {
        match self {
            Self::Member(m) => m.timer(cx, tag),
            Self::Payer(p) => p.timer(cx),
            Self::Payee(p) => p.timer(cx),
            Self::Chain(c) => c.timer(cx, tag),
            Self::Bot(b) => b.timer(cx),
            Self::Off => {}
        }
    }
}

/// What is particular about a payment.
#[derive(Debug, Clone, Default)]
pub struct Bill {
    pub notes: Vec<[u8; 32]>,
    /// Makes rivals different.
    pub salt: u32,
    pub side: Option<bool>,
    /// The claim of E3: the notes were made in this era.
    pub era: u64,
    /// Last epoch; `None`: a usual life.
    pub last: Option<u64>,
    pub backup: bool,
}
pub fn owner_of(note: &[u8; 32]) -> OwnerCommit {
    OwnerCommit(tagged_hash("sim-owner", &[note]))
}
pub fn payment(plan: &Plan, bill: &Bill) -> Arc<Paid> {
    let first = bill.notes.first().copied().unwrap_or_default();
    let mut notes = bill.notes.clone();
    notes.sort_unstable();
    let numbers = [bill.salt.to_le_bytes(), (bill.era as u32).to_le_bytes()].concat();
    let id = tagged_hash("sim-payment", &[&notes.concat(), &numbers]);
    let slip = Slip::checked(
        PaymentId(Hash32(id)),
        Payment {
            rules: rules(),
            last: bill.last.unwrap_or(VoteTimes::default().life_epochs),
            until: vec![bill.era; notes.len()],
            spends: (notes.into_iter())
                .map(|n| Spend {
                    note: NoteKey(Hash32(n)),
                    version: 0,
                })
                .collect(),
            proof_later: false,
            parents: vec![],
        },
        &[owner_of(&first)],
        bill.backup,
    )
    .expect("a payment of new notes");
    Arc::new(Paid {
        slip: Arc::new(slip),
        bytes: if plan.private {
            PRIVATE_BYTES
        } else {
            PUBLIC_BYTES
        },
        check: if plan.private { 5 * MS } else { 300 },
        side: bill.side,
    })
}

/// When the payments are made: evenly, with a random shift each.
fn moments(rate: f64, plan: &Plan, rng: &mut Rng) -> Vec<Us> {
    let from = 2 * SEC;
    let long = (plan.seconds * SEC).saturating_sub(from);
    let n = (rate * long as f64 / SEC as f64).round() as u64;
    (0..n)
        .map(|i| from + i * long / n.max(1) + rng.below(long / n.max(1) + 1))
        .collect()
}

/// So many of `n` members; 33 percent means all that are below a third.
pub fn part(n: usize, percent: usize) -> usize {
    if percent == 33 {
        (n - 1) / 3
    } else {
        n * percent / 100
    }
}

pub fn run(plan: &Plan, threads: usize) -> Outcome {
    let began = Instant::now();
    let mut rng = Rng::new(plan.seed);
    let n = plan.members;
    // Who is what. The numbers of machines say nothing about it.
    let mut order: Vec<u32> = (0..n as u32).collect();
    rng.shuffle(&mut order);
    let (silent, rest) = order.split_at(part(n, plan.silent));
    let (lying, honest) = rest.split_at(part(n, plan.lying));
    let mut habits = vec![Habit::Honest; n];
    for i in silent {
        habits[*i as usize] = Habit::Silent;
    }
    for i in lying {
        habits[*i as usize] = Habit::Lying;
    }
    let mut packers: Vec<u32> = (0..n as u32).collect();
    rng.shuffle(&mut packers);
    packers.truncate(plan.streams);
    packers.sort_unstable();

    // Everybody else may lose his disk or leave the list.
    let mut free: Vec<u32> = honest
        .iter()
        .copied()
        .filter(|i| !packers.contains(i))
        .collect();
    let restored: Vec<u32> = free.split_off(free.len().saturating_sub(plan.restores));
    // A restart hits anybody, also packers and counters.
    let restarted: Vec<u32> = (honest.iter().copied())
        .filter(|i| !restored.contains(i))
        .take(plan.restarts)
        .collect();
    let late: Vec<u32> = (honest.iter().copied())
        .filter(|i| !restored.contains(i) && !restarted.contains(i))
        .take(plan.late)
        .collect();
    let bond = |i: u32| {
        if restored.contains(&i) {
            bond_key(i).commit()
        } else {
            OwnerCommit(tagged_hash("sim-bond-id", &[&i.to_le_bytes()]))
        }
    };
    let seats: Vec<Seat> = (0..n as u32)
        .map(|i| Seat {
            bond: bond(i),
            vote_key: vote_key(i, 0),
            weight: if habits[i as usize] == Habit::Lying {
                plan.crook_bond
            } else {
                BOND
            },
        })
        .collect();
    let bonds: Vec<OwnerCommit> = seats.iter().map(|s| s.bond).collect();
    let mut times = VoteTimes {
        epoch_ms: plan.epoch_ms,
        ..VoteTimes::default()
    };
    if let Some((seconds, records)) = plan.week {
        times.week_ms = seconds * 1_000;
        times.week_records = records;
        times.day_ms = times.week_ms / 7;
    }
    times.era_records = plan.era.unwrap_or(times.era_records);
    let records = Arc::new(Records::genesis(
        GenesisHash([1; 32]),
        times,
        MemberList::new(seats).expect("a member list"),
        rules(),
        T0,
    ));

    // A counter that does not answer is noticed: its line is closed. The
    // members of the group use the next one.
    let groups = if plan.sampled {
        (0..n as u32)
            .collect::<Vec<_>>()
            .chunks(plan.group)
            .map(|g| {
                g.iter()
                    .copied()
                    .filter(|i| habits[*i as usize] != Habit::Silent)
                    .take(plan.counters)
                    .collect()
            })
            .collect()
    } else {
        Vec::new()
    };
    let setup = Arc::new(Setup {
        plan: plan.clone(),
        packers,
        groups,
        chain: n as u32,
        barred: (plan.whisper == Whisper::Backup).then(|| owner_of(&[9; 32])),
        backup: (plan.whisper == Whisper::Backup).then(|| {
            let notes = vec![[9; 32]];
            payment(
                plan,
                &Bill {
                    notes,
                    backup: true,
                    ..Bill::default()
                },
            )
        }),
        whisperer: (lying.first().copied()).filter(|_| plan.whisper != Whisper::Nothing),
    });

    let mut lines: Vec<Line> = (0..n)
        .map(|_| Line::home(&mut rng, plan.home_mbit, plan.loss))
        .collect();
    // The makers of blocks are not simulated one by one: one machine on
    // a line without limits stands for them.
    lines.push(Line {
        up_bps: 1_000_000_000_000,
        down_bps: 1_000_000_000_000,
        loss: 0,
        ..Line::home(&mut rng, 1, 0)
    });
    let live: Vec<u32> = (0..=n as u32)
        .filter(|i| habits.get(*i as usize) != Some(&Habit::Silent))
        .collect();
    let live_lines: Vec<Line> = live.iter().map(|i| lines[*i as usize]).collect();
    let mut links = vec![Vec::new(); n + 1];
    for (at, l) in neighbours(&live_lines, 3, 2, &mut rng)
        .into_iter()
        .enumerate()
    {
        links[live[at] as usize] = l.into_iter().map(|j| live[j as usize]).collect();
    }

    let mut machines: Vec<(Machine, Line)> = Vec::new();
    for i in 0..n as u32 {
        let habit = habits[i as usize];
        let machine = if habit == Habit::Silent {
            Machine::Off
        } else {
            // One after another over the middle of the run.
            let when = |all: &[u32]| {
                let at = all.iter().position(|r| *r == i)? as u64;
                let long = plan.seconds * SEC;
                Some((long / 5 + long * 3 / 5 * at / all.len() as u64).max(2 * SEC))
            };
            Machine::Member(Box::new(MemberNode::new(
                i,
                habit,
                Arc::clone(&setup),
                Arc::clone(&records),
                std::mem::take(&mut links[i as usize]),
                when(&restored),
                when(&restarted),
                late.contains(&i).then_some(plan.late_by * SEC),
                &mut rng,
            )))
        };
        machines.push((machine, lines[i as usize]));
    }
    free.truncate(plan.changes * 3);
    machines.push((
        Machine::Chain(Box::new(Chain::new(
            Arc::clone(&setup),
            Arc::clone(&records),
            std::mem::take(&mut links[n]),
            bonds,
            free,
        ))),
        lines[n],
    ));

    // The phones: a payer and a payee for each payment.
    let mut pay = |machines: &mut Vec<(Machine, Line)>, order: Order, at: Us| {
        let payee = machines.len() as u32 + 1;
        let packers: Vec<u32> = match order.bill.side {
            None => {
                // One of each half in turn: the halves decide who packs
                // first.
                let (mut a, mut b): (Vec<_>, Vec<_>) =
                    (0..setup.packers.len()).partition(|i| i % 2 == 0);
                rng.shuffle(&mut a);
                rng.shuffle(&mut b);
                (0..a.len())
                    .flat_map(|i| [a.get(i), b.get(i)])
                    .flatten()
                    .map(|i| setup.packers[*i])
                    .collect()
            }
            // Each of the two goes to its own half of the packers.
            Some(side) => {
                let mut half: Vec<u32> = (setup.packers.iter().enumerate())
                    .filter(|(i, _)| (i % 2 == 0) == side || setup.packers.len() == 1)
                    .map(|(_, p)| *p)
                    .collect();
                rng.shuffle(&mut half);
                half
            }
        };
        for payer in [true, false] {
            let slow = rng.below(100) < plan.slow as u64;
            let line = if slow {
                Line::bad_phone(&mut rng)
            } else {
                Line::phone(&mut rng, plan.loss * 5)
            };
            let machine = if payer {
                Machine::Payer(Payer::new(
                    Arc::clone(&setup),
                    order.clone(),
                    packers.clone(),
                    payee,
                    at,
                ))
            } else {
                let (setup, records) = (Arc::clone(&setup), Arc::clone(&records));
                Machine::Payee(Box::new(Payee::new(setup, records, at)))
            };
            machines.push((machine, line));
        }
    };
    let mut notes = Rng::fork(plan.seed, 1 << 40);
    let mut when = Rng::fork(plan.seed, 1 << 41);
    let first_phone = machines.len();
    for at in moments(plan.rate, plan, &mut when) {
        let bill = Bill {
            notes: vec![notes.bytes()],
            ..Bill::default()
        };
        pay(&mut machines, Order::new(bill), at);
    }
    if let (Some(paid), Some((week, _))) = (&setup.backup, plan.week) {
        // One epoch and a half before his week is over.
        let at = 2 * (plan.epoch_ms + plan.block_ms) * MS + week * SEC;
        let mut order = Order::new(Bill::default());
        order.paid = Some(Arc::clone(paid));
        pay(&mut machines, order, at);
    }
    let first_double = machines.len();
    for at in moments(plan.doubles, plan, &mut when) {
        let note = notes.bytes();
        for side in [false, true] {
            let bill = Bill {
                notes: vec![note],
                salt: u32::from(side),
                side: Some(side),
                ..Bill::default()
            };
            pay(&mut machines, Order::new(bill), at + when.below(20 * MS));
        }
    }
    // The first is paid as usual; the second has the claim that was true
    // then, and comes one to three eras later.
    let era = plan.era.unwrap_or(1) * (plan.epoch_ms + plan.block_ms) * MS;
    for (i, at) in moments(plan.replays, plan, &mut when)
        .into_iter()
        .enumerate()
    {
        let later = at + era * (1 + i as u64 % 3);
        if later > plan.seconds * SEC {
            continue;
        }
        let note = notes.bytes();
        for (side, start) in [(false, at), (true, later)] {
            let bill = Bill {
                notes: vec![note],
                salt: u32::from(side),
                side: Some(side),
                ..Bill::default()
            };
            let mut order = Order::new(bill);
            order.claims_at = Some(at);
            pay(&mut machines, order, start);
        }
    }
    let last_double = machines.len();
    if plan.flood > 0.0 {
        const BOTS: u64 = 40;
        let every = (BOTS as f64 * SEC as f64 / plan.flood) as Us;
        for _ in 0..BOTS {
            let line = Line {
                up_bps: 100_000_000,
                ..Line::home(&mut when, 100, 0)
            };
            let bot = Bot {
                packers: setup.packers.clone(),
                every,
                until: plan.seconds * SEC,
            };
            machines.push((Machine::Bot(bot), line));
        }
    }

    let mut world = World::new(machines, plan.cut, plan.seed, SEC);
    world.run(plan.seconds * SEC, threads);
    let mut o = Outcome::default();
    let mut working = 0u64;
    world.each(|i, _, _, usage| {
        if (i as usize) < n && habits[i as usize] == Habit::Honest {
            working += 1;
            o.up += usage.up;
            o.down += usage.down;
            o.cpu += usage.cpu;
            o.up_most = o.up_most.max(usage.up);
            o.down_most = o.down_most.max(usage.down);
        }
    });
    world.run(plan.seconds * SEC + TAIL, threads);

    let (mut early, mut late) = (Vec::new(), Vec::new());
    let mut answers: Vec<Vec<(bool, bool)>> = Vec::new();
    let mut phone_bytes = 0;
    let (mut spent, mut freed) = (BTreeSet::new(), BTreeSet::new());
    world.each(|i, machine, _, usage| {
        let i = i as usize;
        o.dropped += usage.dropped;
        if let Machine::Payee(p) = &machine {
            // The records are looked at before the phones.
            let lost = p.accepted().is_some_and(|slip| {
                let mut notes = slip.payment().spends.iter();
                !spent.contains(&slip.id()) && notes.any(|s| freed.contains(&s.note))
            });
            o.robbed += u64::from(lost);
        }
        match machine {
            Machine::Payee(p) if i < first_double => {
                debug_assert!(i > first_phone);
                o.honest += 1;
                let Some(at) = p.paid_at else {
                    o.honest_open += 1;
                    return;
                };
                phone_bytes += usage.down;
                if p.start < plan.seconds * SEC / 2 {
                    early.push(at - p.start);
                } else {
                    late.push(at - p.start);
                }
            }
            Machine::Payee(p) if i < last_double => {
                let pair = (i - first_double) / 4;
                answers.resize(pair + 1, Vec::new());
                answers[pair].push((p.paid_at.is_some(), p.saw_votes));
            }
            Machine::Member(m) => {
                if habits[i] == Habit::Honest {
                    o.disk += m.written;
                }
                o.wholes += m.wholes;
                o.bad_votes += m.bad_votes;
                if habits[i] == Habit::Honest {
                    o.unreadable += m.unreadable;
                    o.stream_most = o.stream_most.max(m.stream_most);
                    o.second_most = o.second_most.max(m.second_most());
                    o.kept_most = o.kept_most.max(m.kept_most);
                    o.kept_left = o.kept_left.max(m.kept());
                    o.kept_full += m.kept_full;
                }
            }
            Machine::Chain(c) => {
                o.records = c.made;
                o.broken = c.broken;
                o.left_out = c.left_out;
                o.held_longest = c.held_longest / SEC;
                spent = std::mem::take(&mut c.spent);
                freed = std::mem::take(&mut c.freed);
            }
            _ => {}
        }
    });
    let seconds = plan.seconds.max(1);
    let share = |v: u64| v / working.max(1) / seconds;
    (o.up, o.down) = (share(o.up), share(o.down));
    o.disk = o.disk / working.max(1) / (seconds + TAIL / SEC);
    o.up_most /= seconds;
    o.down_most /= seconds;
    // Microseconds a second to thousandths of a core.
    o.cpu = share(o.cpu) / 1_000;
    o.finals = (early.len() + late.len()) as u64;
    o.phone_bytes = phone_bytes / o.finals.max(1);
    o.late = Times::new(late.clone());
    early.extend(late);
    o.to_final = Times::new(early);
    o.doubles = answers.len() as u64;
    for pair in &answers {
        o.doubles_shown += u64::from(pair.iter().all(|(_, saw)| *saw));
        match pair.iter().filter(|(paid, _)| *paid).count() {
            0 => o.doubles_none += 1,
            1 => o.doubles_one += 1,
            _ => o.doubles_both += 1,
        }
    }
    o.memory = memory();
    o.wall_ms = began.elapsed().as_millis() as u64;
    o
}
