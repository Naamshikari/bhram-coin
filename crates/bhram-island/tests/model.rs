//! Exhaustive model check of docs/ISLAND.md with stateright.
//!
//! One note, seven seats, up to three signed spends: 0 and 1 go to
//! honest shops, 2 goes back to the payer or to a friend who claims he
//! was harmed. Bad keepers sign anything at any time, so they need no
//! state. The network is the adversary: a sent vote may arrive at once,
//! late or never, to anybody. Keepers never look at a clock here, which
//! is stronger than any clock error. Honest keepers with equal state are
//! interchangeable, so they are kept sorted.
//!
//! Each `Design` switch turns one rule off. The checker must then find a
//! failure; with every rule on it must find none in the whole space.
//!
//! What was folded together to keep the space small, without hiding a
//! behaviour: a keeper that is replaced, or lost its disk and key, or
//! broke, is one thing for an old note, namely a keeper that never signs
//! again (any number of them); a crash that finds memory and disk equal
//! changes nothing; accepting the bond changes nothing on the ledger and
//! is counted through the claims.
use stateright::{Checker, HasDiscoveries, Model, Property};

/// The note is worth 6 units, so that shares of 2 and 3 are whole.
const VALUE: u8 = 6;
const BOND: u8 = 5 * VALUE;
const PENALTY: u8 = 4 * VALUE;
const SPENDS: usize = 3;

#[derive(Clone, Debug)]
struct Design {
    quorum: u8,
    bad: u8,
    /// Keepers write to disk before they sign.
    journal_first: bool,
    /// A keeper that lost its disk never signs with that key again.
    lost_disk_retires: bool,
    /// Bonded claims wait for the claim deadline.
    claims_wait: bool,
    /// The refund waits for the claim deadline.
    refund_waits: bool,
    /// A certificate counts keys of the roster the note was locked to.
    roster_of_lock: bool,
    /// Locking happens on chain, so for one island only.
    lock_on_chain: bool,
    /// Every payment request has its own number, also within one shop.
    request_number: bool,
    /// The deadline clock stands still while the chain does.
    clock_stops: bool,
    honest_payer: bool,
    /// Leave the ledger out, for failures that happen before it.
    island_only: bool,
    crashes: u8,
    losses: u8,
    replacements: u8,
}
const GOOD: Design = Design {
    quorum: 5,
    bad: 2,
    journal_first: true,
    lost_disk_retires: true,
    claims_wait: true,
    refund_waits: true,
    roster_of_lock: true,
    lock_on_chain: true,
    request_number: true,
    clock_stops: true,
    honest_payer: false,
    island_only: false,
    crashes: 2,
    losses: 5,
    replacements: 0,
};

/// An honest keeper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Keeper {
    island: u8,
    memory: Option<u8>,
    disk: Option<u8>,
    /// Bit per spend: a vote that left the device.
    sent: u8,
    retired: bool,
    /// Its seat was given to somebody else.
    replaced: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    /// Before t1.
    Spend,
    /// Before t2.
    Claim,
    Over,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct State {
    keepers: Vec<Keeper>,
    phase: Phase,
    down: bool,
    /// Bit per payee.
    finals: u8,
    /// Certificates handed in while the chain stood still.
    waiting: u8,
    // --- ledger ---
    claims: u8,
    certified: Option<u8>,
    closed: bool,
    paid: [u8; SPENDS],
    back: u8,
    fines: u8,
    /// An honest shop came in time with a certificate and got nothing.
    robbed: bool,
    crashes: u8,
    losses: u8,
    replacements: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Action {
    /// Keeper group `k` gets spend `s`; it signs if it may.
    Ask(u8, u8),
    /// Keeper has the vote in memory and, by design, on disk; now it sends.
    Send(u8),
    WriteLate(u8),
    Crash(u8),
    LoseDisk(u8),
    Replace(u8),
    AcceptFinal(u8),
    Claim(u8),
    Certificate(u8),
    Halt,
    Resume,
    Tick,
    Refund,
    Close,
}

struct Island(Design);

impl Island {
    fn spend_of(&self, payee: u8) -> u8 {
        // Two tills of one shop: without request numbers they ask for
        // the same thing.
        if payee == 1 && !self.0.request_number {
            0
        } else {
            payee
        }
    }
    fn signed(&self, s: u8) -> bool {
        !self.0.honest_payer || s == 0
    }
    fn certifiable(&self, st: &State, s: u8) -> bool {
        let islands = if self.0.lock_on_chain { 1 } else { 2 };
        self.signed(s)
            && (0..islands).any(|i| {
                let mut n = self.0.bad;
                for k in &st.keepers {
                    let counts = if self.0.roster_of_lock {
                        true
                    } else {
                        !k.replaced
                    };
                    if k.island == i && counts && k.sent >> s & 1 == 1 {
                        n += 1;
                    }
                }
                n >= self.0.quorum
            })
    }
    /// What the payer's locked money still owes, all in one place.
    fn close(&self, st: &mut State) {
        let copied = (st.claims | st.certified.map_or(0, |c| 1 << c)).count_ones() > 1;
        let mut pot = BOND + if st.certified.is_some() { 0 } else { VALUE };
        let losers: Vec<usize> = (0..SPENDS)
            .filter(|s| st.claims >> s & 1 == 1 && st.certified != Some(*s as u8))
            .collect();
        if copied {
            st.fines += PENALTY;
            pot -= PENALTY;
        }
        if !losers.is_empty() {
            let share = (pot / losers.len() as u8).min(VALUE);
            for s in &losers {
                st.paid[*s] += share;
                pot -= share;
            }
        }
        if copied {
            st.fines += pot;
        } else {
            st.back += pot;
        }
        st.closed = true;
    }
    fn certificate(&self, st: &mut State, s: u8) {
        // Open and nothing certified means the value is still there.
        if !st.closed && st.certified.is_none() {
            st.paid[s as usize] += VALUE;
            st.certified = Some(s);
            st.claims &= !(1 << s);
        } else if st.certified != Some(s) {
            st.robbed |= st.finals >> s & 1 == 1;
        }
    }
}

impl Model for Island {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        let d = &self.0;
        let islands = if d.lock_on_chain { 1 } else { 2 };
        let mut keepers = Vec::new();
        for island in 0..islands {
            for _ in d.bad..7 {
                keepers.push(Keeper {
                    island,
                    memory: None,
                    disk: None,
                    sent: 0,
                    retired: false,
                    replaced: false,
                });
            }
        }
        vec![State {
            keepers,
            phase: Phase::Spend,
            down: false,
            finals: 0,
            waiting: 0,
            claims: 0,
            certified: None,
            closed: false,
            paid: [0; SPENDS],
            back: 0,
            fines: 0,
            robbed: false,
            crashes: 0,
            losses: 0,
            replacements: 0,
        }]
    }

    fn actions(&self, st: &State, out: &mut Vec<Action>) {
        let d = &self.0;
        if st.closed && (d.refund_waits || st.phase == Phase::Over) {
            return;
        }
        for (i, k) in st.keepers.iter().enumerate() {
            // Equal keepers: the first stands for all.
            if i > 0 && st.keepers[i - 1] == *k {
                continue;
            }
            let i = i as u8;
            if !k.retired {
                if k.memory.is_none() {
                    out.extend(
                        (0..SPENDS as u8)
                            .filter(|s| self.signed(*s))
                            .map(|s| Action::Ask(i, s)),
                    );
                }
                if let Some(s) = k.memory {
                    if k.sent >> s & 1 == 0 {
                        out.push(Action::Send(i));
                    }
                    if k.disk.is_none() {
                        out.push(Action::WriteLate(i));
                    }
                    if st.crashes < d.crashes && k.memory != k.disk {
                        out.push(Action::Crash(i));
                    }
                }
                if st.losses < d.losses && (k.disk.is_some() || d.lost_disk_retires) {
                    out.push(Action::LoseDisk(i));
                }
            }
            if st.replacements < d.replacements && !k.replaced {
                out.push(Action::Replace(i));
            }
        }
        for p in 0..2u8 {
            let s = self.spend_of(p);
            if !self.signed(s) {
                continue;
            }
            if st.phase == Phase::Spend && st.finals >> p & 1 == 0 && self.certifiable(st, s) {
                out.push(Action::AcceptFinal(p));
            }
        }
        if d.island_only {
            return;
        }
        if !st.closed && st.phase != Phase::Over && !st.down {
            for s in 0..SPENDS as u8 {
                if self.signed(s) && st.claims >> s & 1 == 0 && st.certified != Some(s) {
                    out.push(Action::Claim(s));
                }
            }
        }
        // A certificate in time. `robbed` must stay false.
        if st.phase != Phase::Over && !st.robbed {
            for s in 0..SPENDS as u8 {
                if self.certifiable(st, s) && st.certified != Some(s) && st.waiting >> s & 1 == 0 {
                    out.push(Action::Certificate(s));
                }
            }
        }
        if !st.closed {
            if st.down {
                out.push(Action::Resume);
            } else if st.phase == Phase::Claim {
                out.push(Action::Halt);
            }
        }
        if st.phase != Phase::Over && !(st.down && d.clock_stops) {
            out.push(Action::Tick);
        }
        if !d.refund_waits && !st.closed && !st.down && st.claims == 0 && st.certified.is_none() {
            out.push(Action::Refund);
        }
        if st.phase == Phase::Over && !st.closed && !st.down {
            out.push(Action::Close);
        }
    }

    fn next_state(&self, last: &State, a: Action) -> Option<State> {
        let d = &self.0;
        let mut st = last.clone();
        match a {
            Action::Ask(i, s) => {
                let k = &mut st.keepers[i as usize];
                k.memory = Some(s);
                if d.journal_first {
                    k.disk = Some(s);
                }
            }
            Action::Send(i) => {
                let k = &mut st.keepers[i as usize];
                k.sent |= 1 << k.memory?;
            }
            Action::WriteLate(i) => {
                let k = &mut st.keepers[i as usize];
                k.disk = k.memory;
            }
            Action::Crash(i) => {
                st.crashes += 1;
                let k = &mut st.keepers[i as usize];
                k.memory = k.disk;
            }
            Action::LoseDisk(i) => {
                // Without a limit there is nothing to count.
                st.losses += u8::from(d.losses < 5);
                let k = &mut st.keepers[i as usize];
                k.memory = None;
                k.disk = None;
                k.retired = d.lost_disk_retires;
            }
            Action::Replace(i) => {
                st.replacements += 1;
                let k = &mut st.keepers[i as usize];
                k.replaced = true;
                k.retired = true;
                if !d.roster_of_lock {
                    // The newcomer may vote on old notes.
                    let new = Keeper {
                        island: k.island,
                        memory: None,
                        disk: None,
                        sent: 0,
                        retired: false,
                        replaced: false,
                    };
                    st.keepers.push(new);
                }
            }
            Action::AcceptFinal(p) => st.finals |= 1 << p,
            Action::Claim(s) => {
                if d.claims_wait || st.certified.is_some() || st.paid.iter().any(|p| *p > 0) {
                    st.claims |= 1 << s;
                } else {
                    st.paid[s as usize] += VALUE;
                    st.certified = Some(s);
                }
            }
            Action::Certificate(s) => {
                if st.down {
                    st.waiting |= 1 << s;
                } else {
                    self.certificate(&mut st, s);
                }
            }
            Action::Halt => st.down = true,
            Action::Resume => {
                st.down = false;
                // First block after the halt: due notes close before the
                // transactions of the block.
                if st.phase == Phase::Over && !st.closed {
                    self.close(&mut st);
                }
                for s in 0..SPENDS as u8 {
                    if st.waiting >> s & 1 == 1 {
                        self.certificate(&mut st, s);
                    }
                }
                st.waiting = 0;
            }
            Action::Tick => {
                st.phase = if st.phase == Phase::Spend {
                    Phase::Claim
                } else {
                    Phase::Over
                }
            }
            Action::Refund => {
                st.back += VALUE + BOND;
                st.closed = true;
            }
            Action::Close => self.close(&mut st),
        }
        st.keepers.sort();
        (st != *last).then_some(st)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always("no double Island-final", |_: &Self, s: &State| {
                s.finals.count_ones() <= 1
            }),
            Property::always("a certificate in time is paid", |_: &Self, s: &State| {
                !s.robbed
            }),
            Property::always("money is conserved", |_: &Self, s: &State| {
                let out = s.paid.iter().sum::<u8>() + s.back + s.fines;
                if s.closed {
                    out == VALUE + BOND
                } else {
                    out == if s.certified.is_some() { VALUE } else { 0 }
                }
            }),
            Property::always("the honest payer is never fined", |m: &Self, s: &State| {
                !m.0.honest_payer || s.fines == 0
            }),
            Property::always("two payments: both payees whole", |_: &Self, s: &State| {
                let all = s.claims | s.certified.map_or(0, |c| 1 << c);
                !s.closed
                    || all.count_ones() != 2
                    || (0..SPENDS).all(|i| all >> i & 1 == 0 || s.paid[i] == VALUE)
            }),
            // Found by the checker: a cheat who fetches the note back with
            // a certificate leaves two shops to share one part of the bond.
            Property::always("three payments: at least half", |_: &Self, s: &State| {
                let all = s.claims | s.certified.map_or(0, |c| 1 << c);
                !s.closed || (0..SPENDS).all(|i| all >> i & 1 == 0 || 2 * s.paid[i] >= VALUE)
            }),
            Property::sometimes("three payments: somebody loses", |_: &Self, s: &State| {
                s.closed && s.claims == 3 && s.certified == Some(2) && s.paid[0] < VALUE
            }),
            Property::always(
                "a copy never pays with one's own friend",
                |m: &Self, s: &State| {
                    // Honest shops 0 and 1 gave at most two notes' worth of
                    // goods; the payer gets back `back` and what spend 2 got.
                    !s.closed
                        || m.0.honest_payer
                        || (s.claims & 3 | s.certified.map_or(0, |c| 1 << c & 3)).count_ones() < 2
                        || 2 * VALUE + s.back + s.paid[2] < VALUE + BOND
                },
            ),
            Property::always("no note stays stuck", |m: &Self, s: &State| {
                let mut a = Vec::new();
                m.actions(s, &mut a);
                s.closed || !a.is_empty()
            }),
            Property::sometimes("island payment settles", |_: &Self, s: &State| {
                s.closed && s.finals == 1 && s.certified == Some(0) && s.back == BOND
            }),
            Property::sometimes(
                "split vote ends in a refund or a claim",
                |_: &Self, s: &State| {
                    let votes = |c: u8| s.keepers.iter().filter(|k| k.sent >> c & 1 == 1).count();
                    s.closed && votes(0) == 2 && votes(1) == 2 && s.certified.is_none()
                },
            ),
        ]
    }
}

fn whole_space(d: Design) -> usize {
    let c = Island(d.clone()).checker().spawn_bfs().join();
    // Errors for a broken `always` and, for a payer who may cheat, for a
    // `sometimes` that never happened.
    let mut seen = 0;
    for (name, path) in c.discoveries() {
        let good = Island(d.clone())
            .properties()
            .iter()
            .any(|p| p.name == name && matches!(p.expectation, stateright::Expectation::Sometimes));
        seen += usize::from(good);
        assert!(good, "{name} broken with {d:?}:\n{:?}", path.into_actions());
    }
    if !d.honest_payer {
        assert_eq!(seen, 3, "the model never got to something it should");
    }
    println!("{d:?}\n  whole space, {} states", c.unique_state_count());
    c.unique_state_count()
}
/// The checker must break `property`; returns the shortest way there.
fn broken(d: Design, property: &'static str) -> Vec<Action> {
    let c = Island(d)
        .checker()
        .finish_when(HasDiscoveries::AnyOf([property].into()))
        .spawn_bfs()
        .join();
    let path = c
        .discovery(property)
        .unwrap_or_else(|| panic!("expected a counterexample to {property}"))
        .into_actions();
    println!("{property}: {path:?}");
    path
}

#[test]
fn the_design_holds_with_two_bad_keepers() {
    whole_space(GOOD);
}
#[test]
fn the_design_holds_for_an_honest_payer() {
    whole_space(Design {
        honest_payer: true,
        ..GOOD
    });
}

const DOUBLE: &str = "no double Island-final";
const ROBBED: &str = "a certificate in time is paid";

#[test]
fn every_rule_is_needed() {
    let few = Design {
        crashes: 1,
        losses: 1,
        replacements: 0,
        ..GOOD
    };
    println!("-- quorum 4");
    broken(
        Design {
            quorum: 4,
            ..few.clone()
        },
        DOUBLE,
    );
    println!("-- sign before writing");
    broken(
        Design {
            journal_first: false,
            ..few.clone()
        },
        DOUBLE,
    );
    println!("-- lost disk or older copy of it, same key");
    broken(
        Design {
            lost_disk_retires: false,
            ..few.clone()
        },
        DOUBLE,
    );
    println!("-- bonded claim paid at once");
    broken(
        Design {
            claims_wait: false,
            ..few.clone()
        },
        ROBBED,
    );
    println!("-- early refund");
    broken(
        Design {
            refund_waits: false,
            ..few.clone()
        },
        ROBBED,
    );
    println!("-- armed for two islands");
    let short = Design {
        crashes: 0,
        losses: 0,
        island_only: true,
        ..few.clone()
    };
    broken(
        Design {
            lock_on_chain: false,
            ..short.clone()
        },
        DOUBLE,
    );
    println!("-- two tills, one request");
    broken(
        Design {
            request_number: false,
            ..few.clone()
        },
        DOUBLE,
    );
    println!("-- chain halt over t2");
    broken(
        Design {
            clock_stops: false,
            ..few.clone()
        },
        ROBBED,
    );
    println!("-- certificate against today's roster");
    broken(
        Design {
            roster_of_lock: false,
            replacements: 3,
            ..short
        },
        DOUBLE,
    );
}

/// Three bad keepers: a note can be sold twice, but the ledger still
/// pays out exactly what was locked.
#[test]
fn three_bad_keepers() {
    let d = Design {
        bad: 3,
        crashes: 1,
        losses: 0,
        replacements: 0,
        ..GOOD
    };
    broken(d.clone(), DOUBLE);
    let c = Island(d)
        .checker()
        .finish_when(HasDiscoveries::AnyOf(["money is conserved"].into()))
        .spawn_bfs()
        .join();
    assert!(c.discovery("money is conserved").is_none());
    assert!(c.discovery("no note stays stuck").is_none());
    println!("three bad: {} states", c.unique_state_count());
}
