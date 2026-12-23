//! Simulated time on all cores, with the same result for any number of
//! cores.
//!
//! Machines are dealt into shards. Time runs in windows shorter than the
//! shortest delay, so nothing sent in a window can arrive in it, and the
//! shards of one window do not depend on each other. Inside a shard,
//! events run in the order (time, sender, sender's number), which no
//! thread can change.

use crate::net::{delay, Cut, Line, Us, LEAST_DELAY, SEC};
use crate::rng::Rng;
use std::cmp::Ordering as Order;
use std::collections::{BTreeMap, BinaryHeap};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Barrier, Mutex, PoisonError};

/// A message waits at most this long for a full line, then it is thrown
/// away, like in a router whose memory is full.
const LONGEST_QUEUE: Us = 5 * SEC;

/// A machine in the simulated world.
pub trait Node: Send {
    type Msg: Send;
    fn message(&mut self, cx: &mut Cx<'_, Self::Msg>, from: u32, msg: Self::Msg);
    fn timer(&mut self, cx: &mut Cx<'_, Self::Msg>, tag: u64);
}

/// What a machine can see and do while it handles one event.
pub struct Cx<'a, M> {
    pub me: u32,
    pub now: Us,
    pub rng: &'a mut Rng,
    machines: u32,
    work: Us,
    sends: Vec<(u32, usize, M)>,
    timers: Vec<(Us, u64)>,
}
impl<M> Cx<'_, M> {
    /// How many machines there are.
    pub fn machines(&self) -> u32 {
        self.machines
    }
    /// `bytes` is the size on the wire.
    pub fn send(&mut self, to: u32, bytes: usize, msg: M) {
        self.sends.push((to, bytes, msg));
    }
    pub fn after(&mut self, wait: Us, tag: u64) {
        self.timers.push((self.now + wait, tag));
    }
    /// The processor is busy this long; everything sent in this event
    /// leaves after it, and the next event waits.
    pub fn work(&mut self, us: Us) {
        self.work += us;
    }
}

enum What<M> {
    /// The last bit left the sender; the receiver's line comes next.
    Arrive {
        bytes: usize,
        msg: M,
    },
    Deliver {
        msg: M,
    },
    Timer(u64),
}
struct Event<M> {
    at: Us,
    from: u32,
    number: u64,
    to: u32,
    what: What<M>,
}
impl<M> Event<M> {
    fn key(&self) -> (Us, u32, u64) {
        (self.at, self.from, self.number)
    }
}
impl<M> PartialEq for Event<M> {
    fn eq(&self, o: &Self) -> bool {
        self.key() == o.key()
    }
}
impl<M> Eq for Event<M> {}
impl<M> PartialOrd for Event<M> {
    fn partial_cmp(&self, o: &Self) -> Option<Order> {
        Some(self.cmp(o))
    }
}
impl<M> Ord for Event<M> {
    /// The heap gives the largest first, so the earliest is the largest.
    fn cmp(&self, o: &Self) -> Order {
        o.key().cmp(&self.key())
    }
}

/// Bytes and time one machine used.
#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    pub up: u64,
    pub down: u64,
    pub messages: u64,
    pub cpu: Us,
    /// Thrown away because the line was full for too long.
    pub dropped: u64,
    /// Never arrived because the network was cut.
    pub cut: u64,
}

struct Machine<N> {
    node: N,
    line: Line,
    rng: Rng,
    number: u64,
    up_free: Us,
    down_free: Us,
    cpu_free: Us,
    /// When the last message to each other machine arrives: a line keeps
    /// the order, as TCP and QUIC do.
    last: BTreeMap<u32, Us>,
    usage: Usage,
}
struct Shard<N: Node> {
    first: u32,
    machines: Vec<Machine<N>>,
    events: BinaryHeap<Event<N::Msg>>,
}

pub struct World<N: Node> {
    shards: Vec<Mutex<Shard<N>>>,
    inbox: Vec<Mutex<Vec<Event<N::Msg>>>>,
    lines: Vec<Line>,
    size: usize,
    cut: Option<Cut>,
    /// Everything before this has happened.
    now: Us,
}

fn open<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<N: Node> World<N> {
    /// Each machine gets timer 0 at its own random moment in the first
    /// `spread`.
    pub fn new(machines: Vec<(N, Line)>, cut: Option<Cut>, seed: u64, spread: Us) -> Self {
        // Many more shards than cores: one busy shard holds nobody up.
        let size = machines.len().div_ceil(256).max(1);
        let lines = machines.iter().map(|(_, l)| *l).collect();
        let mut shards = Vec::new();
        let mut machines = machines.into_iter();
        let mut first = 0u32;
        loop {
            let mut shard = Shard {
                first,
                machines: Vec::with_capacity(size),
                events: BinaryHeap::new(),
            };
            for (node, line) in machines.by_ref().take(size) {
                let id = first + shard.machines.len() as u32;
                let mut rng = Rng::fork(seed, u64::from(id));
                shard.events.push(Event {
                    at: rng.below(spread.max(1)),
                    from: id,
                    number: 0,
                    to: id,
                    what: What::Timer(0),
                });
                shard.machines.push(Machine {
                    node,
                    line,
                    rng,
                    number: 1,
                    up_free: 0,
                    down_free: 0,
                    cpu_free: 0,
                    last: BTreeMap::new(),
                    usage: Usage::default(),
                });
            }
            if shard.machines.is_empty() {
                break;
            }
            first += shard.machines.len() as u32;
            shards.push(Mutex::new(shard));
        }
        Self {
            inbox: shards.iter().map(|_| Mutex::new(Vec::new())).collect(),
            shards,
            lines,
            size,
            cut,
            now: 0,
        }
    }

    /// Run until `end`; may be called again with a later end.
    pub fn run(&mut self, end: Us, threads: usize) {
        let threads = threads.clamp(1, self.shards.len().max(1));
        let barrier = Barrier::new(threads);
        let turn = AtomicUsize::new(0);
        let earliest = AtomicU64::new(u64::MAX);
        let window = AtomicU64::new(self.now);
        let failed = AtomicBool::new(false);
        let trouble = Mutex::new(None);
        let world = &*self;
        // A panic must not leave the others waiting at the barrier.
        let guard = |work: &dyn Fn()| {
            if let Err(p) = catch_unwind(AssertUnwindSafe(work)) {
                failed.store(true, Ordering::SeqCst);
                *open(&trouble) = Some(p);
            }
        };
        let each = |f: &dyn Fn(usize)| {
            guard(&|| loop {
                let i = turn.fetch_add(1, Ordering::SeqCst);
                if i >= world.shards.len() {
                    break;
                }
                f(i);
            });
        };
        let worker = || loop {
            // What came in, and when the next thing happens.
            each(&|i| {
                let mut shard = open(&world.shards[i]);
                shard.events.extend(open(&world.inbox[i]).drain(..));
                if let Some(e) = shard.events.peek() {
                    earliest.fetch_min(e.at, Ordering::SeqCst);
                }
            });
            if barrier.wait().is_leader() {
                window.store(earliest.swap(u64::MAX, Ordering::SeqCst), Ordering::SeqCst);
                turn.store(0, Ordering::SeqCst);
            }
            barrier.wait();
            let from = window.load(Ordering::SeqCst);
            if from >= end || failed.load(Ordering::SeqCst) {
                break;
            }
            let to = (from + LEAST_DELAY).min(end);
            each(&|i| world.shard(i, to));
            if barrier.wait().is_leader() {
                turn.store(0, Ordering::SeqCst);
            }
            barrier.wait();
        };
        std::thread::scope(|s| {
            for _ in 1..threads {
                s.spawn(worker);
            }
            worker();
        });
        if let Some(p) = trouble.into_inner().unwrap_or_else(PoisonError::into_inner) {
            resume_unwind(p);
        }
        self.now = end;
    }

    fn shard(&self, i: usize, to: Us) {
        let mut shard = open(&self.shards[i]);
        let Shard {
            first,
            machines,
            events,
        } = &mut *shard;
        let mut out: Vec<Vec<Event<N::Msg>>> = Vec::new();
        while events.peek().is_some_and(|e| e.at < to) {
            let Some(e) = events.pop() else { break };
            let m = &mut machines[(e.to - *first) as usize];
            let own = |m: &mut Machine<N>, at, what| {
                m.number += 1;
                Event {
                    at,
                    from: e.to,
                    number: m.number,
                    to: e.to,
                    what,
                }
            };
            let msg = match e.what {
                What::Arrive { bytes, msg } => {
                    let begin = e.at.max(m.down_free);
                    if begin - e.at > LONGEST_QUEUE {
                        m.usage.dropped += 1;
                        continue;
                    }
                    m.down_free = begin + time_on(bytes, m.line.down_bps);
                    m.usage.down += bytes as u64;
                    m.usage.messages += 1;
                    // From here on the message has the place in the order
                    // of its arrival, so equal times stay fair.
                    events.push(Event {
                        at: m.down_free,
                        what: What::Deliver { msg },
                        ..e
                    });
                    continue;
                }
                What::Deliver { msg } => Ok(msg),
                What::Timer(tag) => Err(tag),
            };
            // A busy processor takes its events in turn, later.
            let begin = e.at.max(m.cpu_free);
            let mut cx = Cx {
                me: e.to,
                now: begin,
                rng: &mut m.rng,
                machines: self.lines.len() as u32,
                work: 0,
                sends: Vec::new(),
                timers: Vec::new(),
            };
            match msg {
                Ok(msg) => m.node.message(&mut cx, e.from, msg),
                Err(tag) => m.node.timer(&mut cx, tag),
            }
            let Cx {
                work,
                sends,
                timers,
                ..
            } = cx;
            m.usage.cpu += work;
            m.cpu_free = begin + work;
            for (at, tag) in timers {
                let t = own(m, at, What::Timer(tag));
                events.push(t);
            }
            for (to, bytes, msg) in sends {
                let begin = m.cpu_free.max(m.up_free);
                if begin - m.cpu_free > LONGEST_QUEUE {
                    m.usage.dropped += 1;
                    continue;
                }
                m.up_free = begin + time_on(bytes, m.line.up_bps);
                m.usage.up += bytes as u64;
                let other = &self.lines[to as usize];
                if self
                    .cut
                    .is_some_and(|c| c.stops(m.up_free, m.line.place, other.place))
                {
                    m.usage.cut += 1;
                    continue;
                }
                let at = m.up_free + delay(&m.line, other, bytes, &mut m.rng);
                let last = m.last.entry(to).or_default();
                let at = at.max(*last + 1);
                *last = at;
                if m.last.len() > 4_096 {
                    m.last.retain(|_, t| *t > e.at);
                }
                m.number += 1;
                let shard = to as usize / self.size;
                if out.len() <= shard {
                    out.resize_with(shard + 1, Vec::new);
                }
                out[shard].push(Event {
                    at,
                    from: e.to,
                    number: m.number,
                    to,
                    what: What::Arrive { bytes, msg },
                });
            }
        }
        for (i, events) in out.into_iter().enumerate() {
            if !events.is_empty() {
                open(&self.inbox[i]).extend(events);
            }
        }
    }

    /// Look at every machine, in order.
    pub fn each(&mut self, mut f: impl FnMut(u32, &mut N, &Line, &Usage)) {
        for shard in &mut self.shards {
            let shard = shard.get_mut().unwrap_or_else(PoisonError::into_inner);
            for (i, m) in shard.machines.iter_mut().enumerate() {
                f(shard.first + i as u32, &mut m.node, &m.line, &m.usage);
            }
        }
    }
}

fn time_on(bytes: usize, bps: u64) -> Us {
    // Every message carries about 60 bytes of envelope.
    (bytes as u64 + 60) * 8 * SEC / bps.max(1)
}
