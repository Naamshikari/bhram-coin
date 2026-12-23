//! Attacks on the example contracts: people with wallets, random and
//! planned sequences, and what must stay true about their money.
mod gen;
use bhram_lang::{compile, Compiled};
use bhram_vm::*;
use gen::{Rng, Table};
use std::collections::BTreeMap;

const M: u64 = 1_000_000;
const HOUR: u64 = 3_600_000;

fn rounds(default: u64) -> u64 {
    std::env::var("ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(default)
}
fn who(n: u8) -> [u8; 32] {
    [n; 32]
}
fn key(n: u8) -> Value {
    Value::Key(who(n))
}
fn int(n: u64) -> Value {
    Value::Int(n)
}
fn amt(n: u64) -> Value {
    Value::Amount(n)
}

/// One contract, its world, and everybody's money by (person, asset).
struct World {
    c: Compiled,
    inst: Option<Instance>,
    table: Table,
    supply: Vec<u64>,
    now: u64,
    money: BTreeMap<(u8, u8), u64>,
    last: Vec<Payment>,
}
impl World {
    fn new(name: &str, money: &[(u8, u8, u64)]) -> Self {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples");
        let c = compile(&std::fs::read_to_string(format!("{dir}/{name}.bhs")).unwrap()).unwrap();
        Self {
            supply: vec![0; c.package.assets.len()],
            c,
            inst: None,
            table: Table::default(),
            now: 1_000_000_000,
            money: money.iter().map(|(p, a, n)| ((*p, *a), *n)).collect(),
            last: vec![],
        }
    }
    fn has(&self, p: u8, a: u8) -> u64 {
        self.money.get(&(p, a)).copied().unwrap_or(0)
    }
    /// `by` brings the coins and signs together with `also`. A coin is
    /// written as an amount.
    fn go(&mut self, action: &str, by: u8, also: &[u8], args: Vec<Value>) -> Result<(), Trap> {
        let p = &self.c.package;
        let (entry, f) = match &self.inst {
            None => (Entry::Create, &p.create),
            Some(i) => {
                let a = p.action(action).unwrap();
                (Entry::Action(a, i), &p.actions[usize::from(a)])
            }
        };
        assert_eq!(args.len(), f.params.len(), "{action}");
        let mut money = self.money.clone();
        let mut values = vec![];
        for (v, q) in args.into_iter().zip(&f.params) {
            values.push(match (v, &q.ty) {
                (Value::Amount(amount), Type::Coin(asset)) => {
                    let m = money.entry((by, *asset)).or_default();
                    *m = m.checked_sub(amount).ok_or(Trap::NotEnough)?;
                    Value::Coin {
                        asset: *asset,
                        amount,
                    }
                }
                (v, _) => v,
            });
        }
        let mut signers = vec![who(by)];
        signers.extend(also.iter().map(|n| who(*n)));
        let env = Env {
            now_ms: self.now,
            id: [9; 32],
            signers: &signers,
            supply: &self.supply,
            storage: &self.table,
        };
        let o = run(p, entry, values, &env)?;
        for x in &o.payments {
            *money.entry((x.to[0], x.asset)).or_default() += x.amount;
        }
        for ((s, m), b) in self.supply.iter_mut().zip(&o.minted).zip(&o.burned) {
            *s = *s + m - b;
        }
        for (k, v) in o.writes {
            match v {
                Some(v) => self.table.0.insert(k, v),
                None => self.table.0.remove(&k),
            };
        }
        self.money = money;
        self.last = o.payments;
        self.inst = o.instance;
        Ok(())
    }
    fn hold(&self, i: usize) -> u64 {
        self.inst.as_ref().unwrap().holds[i]
    }
    fn state(&self, i: usize) -> u64 {
        match &self.inst.as_ref().unwrap().state[i] {
            Value::Int(n) | Value::Amount(n) | Value::Time(n) => *n,
            v => panic!("{v:?}"),
        }
    }
}

// ---- swap pool: assets 0 A, 1 B, 2 Share ----

fn pool(a: u64, b: u64) -> World {
    let rich = 1 << 40;
    let mut w = World::new(
        "pool",
        &[(1, 0, rich), (1, 1, rich), (2, 0, rich), (2, 1, rich)],
    );
    w.go("create", 1, &[], vec![amt(a), amt(b), key(1)])
        .unwrap();
    w
}
fn wide(a: u64, b: u64) -> u128 {
    u128::from(a) * u128::from(b)
}

#[test]
fn a_pool_share_never_loses_worth_whatever_others_do() {
    let mut done = [0u32; 4];
    for seed in 0..rounds(60) {
        let mut r = Rng(seed ^ 0x9001);
        let size = |r: &mut Rng| 1 + r.next() % (1 << (4 + r.below(26)));
        let (a, b) = (1_001 + size(&mut r), 1_001 + size(&mut r));
        let mut w = pool(a, b);
        let start = (w.has(2, 0), w.has(2, 1));
        for _ in 0..60 {
            let (a0, b0, s0) = (w.hold(0), w.hold(1), w.supply[2]);
            let (x, y) = (size(&mut r), size(&mut r));
            let k = r.below(4) as usize;
            let ok = match k {
                0 => w.go("add", 2, &[], vec![amt(x), amt(y), amt(0), key(2)]),
                1 => {
                    let n = 1 + r.below(w.has(2, 2).max(1));
                    w.go("leave", 2, &[], vec![amt(n), amt(0), amt(0), key(2)])
                }
                2 => w.go("buy_b", 2, &[], vec![amt(x), amt(0), key(2)]),
                _ => w.go("buy_a", 2, &[], vec![amt(y), amt(0), key(2)]),
            };
            if ok.is_err() {
                continue;
            }
            done[k] += 1;
            let (a1, b1, s1) = (w.hold(0), w.hold(1), w.supply[2]);
            // a * b / s^2 did not fall: compare a1*b1*s0^2 with
            // a0*b0*s1^2, by parts that fit.
            let lhs = (wide(a1, b1) as f64) * (s0 as f64).powi(2);
            let rhs = (wide(a0, b0) as f64) * (s1 as f64).powi(2);
            assert!(
                lhs >= rhs * (1.0 - 1e-12),
                "seed {seed}: {k} {a0},{b0},{s0} -> {a1},{b1},{s1}"
            );
            // Exactly, for adding and leaving: each side alone.
            if k < 2 {
                assert!(wide(a1, s0) >= wide(a0, s1) && wide(b1, s0) >= wide(b0, s1));
            } else {
                assert!(wide(a1, b1) >= wide(a0, b0));
            }
        }
        // The visitor leaves with everything it has: it cannot have more
        // of one asset without having less of the other.
        let n = w.has(2, 2);
        if n > 0 {
            w.go("leave", 2, &[], vec![amt(n), amt(0), amt(0), key(2)])
                .unwrap();
        }
        let end = (w.has(2, 0), w.has(2, 1));
        assert!(
            !(end.0 > start.0 && end.1 >= start.1 || end.0 >= start.0 && end.1 > start.1),
            "seed {seed}: profit from nothing"
        );
    }
    assert!(done.iter().all(|n| *n > 100), "{done:?}");
}

/// The first depositor makes a share dear, so that the next deposit
/// rounds down to nothing. It fails twice: gifts are not possible, and a
/// deposit that gets no share is refused.
#[test]
fn the_first_depositor_cannot_rob_the_second() {
    // Eve is 1 and owns every share but the locked 1000.
    let mut w = pool(1_001, 1_001);
    assert_eq!(w.has(1, 2), 1);
    // The only way to raise the reserves without shares is to trade
    // back and forth, which costs her fees.
    let before = (w.has(1, 0), w.has(1, 1));
    for _ in 0..200 {
        let n = w.hold(0);
        w.go("buy_b", 1, &[], vec![amt(n), amt(0), key(1)]).unwrap();
        let n = w.hold(1);
        w.go("buy_a", 1, &[], vec![amt(n), amt(0), key(1)]).unwrap();
    }
    let burned = (before.0 + before.1) - (w.has(1, 0) + w.has(1, 1));
    let deposit = 50_000;
    let (a0, b0) = (w.has(2, 0), w.has(2, 1));
    w.go(
        "add",
        2,
        &[],
        vec![amt(deposit), amt(deposit), amt(0), key(2)],
    )
    .unwrap();
    let n = w.has(2, 2);
    w.go("leave", 2, &[], vec![amt(n), amt(0), amt(0), key(2)])
        .unwrap();
    let lost = (a0 + b0) - (w.has(2, 0) + w.has(2, 1));
    // What Ana can lose is rounding of one share, far less than Eve
    // threw away, and Eve owns 1 of 1001 shares of it.
    assert!(lost * 100 < 2 * deposit, "{lost}");
    assert!(burned > lost, "{burned} {lost}");
}

#[test]
fn a_limit_on_the_price_holds_when_somebody_is_faster() {
    let mut w = pool(100 * M, 100 * M);
    let quote = {
        let mut t = pool(100 * M, 100 * M);
        let had = t.has(2, 1);
        t.go("buy_b", 2, &[], vec![amt(M), amt(0), key(2)]).unwrap();
        t.has(2, 1) - had
    };
    // Somebody buys first and moves the price.
    w.go("buy_b", 1, &[], vec![amt(5 * M), amt(0), key(1)])
        .unwrap();
    let e = w
        .go("buy_b", 2, &[], vec![amt(M), amt(quote), key(2)])
        .unwrap_err();
    assert!(matches!(e, Trap::Failed(m) if m.contains("least")));
}

// ---- lending: assets 0 BHRAM, 1 C, 2 Share; holds cash, deposits ----

fn bank(rate: u64) -> World {
    let r = 1 << 40;
    let mut w = World::new(
        "lending",
        &[
            (1, 0, r),
            (2, 0, r),
            (2, 1, r),
            (3, 0, r),
            (3, 1, r),
            (9, 0, r),
        ],
    );
    let args = vec![
        key(9),
        key(8),
        int(rate),
        int(M),
        int(2 * M),
        Value::Time(w.now + 1_000 * 24 * HOUR),
        amt(1_000 * M),
        key(1),
    ];
    w.go("create", 9, &[], args).unwrap();
    w
}
/// Sum over all loans: deposits, parts.
fn loans(w: &World) -> (u64, u64) {
    let p = &w.c.package;
    w.table.0.values().fold((0, 0), |(d, n), raw| {
        let v = p
            .decode_value(&p.maps[0].value, &mut bhram_core::Reader::new(raw))
            .unwrap();
        match v {
            Value::Struct(f) => match f.as_slice() {
                [Value::Amount(x), Value::Int(y)] => (d + x, n + y),
                _ => unreachable!(),
            },
            _ => unreachable!(),
        }
    })
}

/// zkLend, February 2025, about 10 M$: tiny amounts were rounded in the
/// caller's favour, again and again, after the accumulator had been
/// blown up with donations. Here every sequence at a standing clock
/// leaves the attacker with no more than before.
#[test]
fn rounding_never_pays_in_the_lending_pool() {
    let mut done = [0u32; 7];
    for seed in 0..rounds(60) {
        let mut r = Rng(seed ^ 0xBA2);
        let mut w = bank(900);
        // Some history, so that shares and parts are no longer 1 : 1.
        w.go("deposit", 3, &[], vec![key(3), amt(400 * M)]).unwrap();
        w.go("borrow", 3, &[], vec![key(3), amt(1 + r.below(400 * M))])
            .unwrap();
        w.now += r.below(300 * 24 * HOUR);
        let day = w.now;
        w.now += 60_000;
        w.go("set_price", 9, &[], vec![int(2 * M + r.below(9))])
            .unwrap();
        w.go("lend", 1, &[], vec![amt(7), amt(0), key(1)]).unwrap();
        assert!(w.now > day);

        // Worth of a share, before and after: (cash + debt) / supply.
        let total = |w: &World| (w.hold(0) + w.state(0), w.supply[2]);
        let start = (w.has(2, 0), w.has(2, 1));
        for _ in 0..80 {
            let small = |r: &mut Rng| 1 + r.next() % (1 << (1 + r.below(30)));
            let n = small(&mut r);
            let k = r.below(7) as usize;
            let (t0, s0) = total(&w);
            let ok = match k {
                0 => w.go("lend", 2, &[], vec![amt(n), amt(0), key(2)]),
                1 => {
                    let n = n.min(w.has(2, 2));
                    w.go("withdraw", 2, &[], vec![amt(n), amt(0), key(2)])
                }
                2 => w.go("deposit", 2, &[], vec![key(2), amt(n)]),
                3 => w.go("borrow", 2, &[], vec![key(2), amt(n)]),
                4 => w.go("repay", 2, &[], vec![key(2), amt(n), key(2)]),
                5 => w.go("take_back", 2, &[], vec![key(2), amt(n)]),
                // Paying a part of somebody else's debt.
                _ => w.go("repay", 2, &[], vec![key(3), amt(n % 50 + 1), key(2)]),
            };
            if ok.is_err() {
                continue;
            }
            done[k] += 1;
            let (t1, s1) = total(&w);
            assert!(
                wide(t1, s0) >= wide(t0, s1),
                "seed {seed}: a share lost worth in {k}: {t0}/{s0} -> {t1}/{s1}"
            );
            let (d, n) = loans(&w);
            assert_eq!((d, n), (w.hold(1), w.state(1)), "loans and totals");
        }
        // Everything home again.
        let _ = w.go("repay", 2, &[], vec![key(2), amt(1 << 38), key(2)]);
        let shares = w.has(2, 2);
        if shares > 0 {
            w.go("withdraw", 2, &[], vec![amt(shares), amt(0), key(2)])
                .unwrap();
        }
        // Whatever C is still deposited is hers.
        let (d, _) = loans(&w);
        let mine = d - 400 * M;
        if mine > 0 {
            w.go("take_back", 2, &[], vec![key(2), amt(mine)]).unwrap();
        }
        assert!(
            w.has(2, 0) <= start.0,
            "seed {seed}: +{}",
            w.has(2, 0) - start.0
        );
        assert_eq!(w.has(2, 1), start.1);
    }
    assert!(done.iter().all(|n| *n > 50), "{done:?}");
}

#[test]
fn the_first_lender_cannot_inflate_a_share() {
    let r = 1 << 40;
    let mut w = World::new("lending", &[(9, 0, r), (2, 0, r)]);
    // Eve runs the oracle too, and starts with the least possible.
    let last = Value::Time(w.now + 1_000 * 24 * HOUR);
    w.go(
        "create",
        9,
        &[],
        vec![
            key(9),
            key(9),
            int(10_000),
            int(M),
            int(M),
            last,
            amt(1_001),
            key(9),
        ],
    )
    .unwrap();
    // `repay` for a debt that does not exist is refused, so no gift.
    assert!(w.go("repay", 9, &[], vec![key(9), amt(M), key(9)]).is_err());
    let had = w.has(2, 0);
    w.go("lend", 2, &[], vec![amt(M), amt(0), key(2)]).unwrap();
    let n = w.has(2, 2);
    w.go("withdraw", 2, &[], vec![amt(n), amt(0), key(2)])
        .unwrap();
    assert!(had - w.has(2, 0) <= 1);
}

#[test]
fn an_old_or_jumping_price_is_refused() {
    let mut w = bank(0);
    w.go("deposit", 2, &[], vec![key(2), amt(100 * M)]).unwrap();
    w.now += HOUR;
    let e = w.go("borrow", 2, &[], vec![key(2), amt(1)]).unwrap_err();
    assert!(matches!(e, Trap::Failed(m) if m.contains("before(priced")));
    let set = |w: &mut World, p: u64| w.go("set_price", 9, &[], vec![int(p)]);
    assert!(set(&mut w, 2_400_001).is_err());
    assert!(set(&mut w, 1_599_999).is_err());
    set(&mut w, 2_400_000).unwrap();
    assert!(set(&mut w, 2_500_000).is_err(), "twice within a minute");
}

// ---- dormant safe: holds money; state asked, sum, target, ready ----

/// Owner's key 1, guard's 2, recovery 3, thief's address 4. Anybody
/// presses any button, with any key, at any time.
#[test]
fn money_leaves_a_safe_only_after_a_day_or_to_recovery() {
    let (mut paid, mut rescued) = (0, 0);
    for seed in 0..rounds(300) {
        let mut r = Rng(seed ^ 0x5AFE);
        let mut w = World::new("safe", &[(1, 0, 1_000), (3, 0, 0), (4, 0, 1_000)]);
        w.go("create", 1, &[3], vec![key(1), key(2), key(3), amt(500)])
            .unwrap();
        // The open request, kept here and not read from the contract.
        let mut asked: Option<(u64, u8, u64)> = None;
        for _ in 0..40 {
            w.now += r.below(9 * HOUR);
            let by = 1 + r.below(4) as u8;
            let k = r.below(12);
            let (n, to) = (r.below(300), 1 + r.below(4) as u8);
            let before = w.hold(0);
            let ok = match k {
                0..=3 => w.go("ask", by, &[], vec![amt(n), key(to)]),
                4 => w.go("take_request_back", by, &[], vec![]),
                5..=9 => w.go("finish", by, &[], vec![]),
                10 => {
                    let n = n.min(w.has(by, 0));
                    w.go("deposit", by, &[], vec![amt(n)])
                }
                _ if r.chance(20) => w.go("rescue", by, &[], vec![]),
                _ => continue,
            };
            if ok.is_err() {
                continue;
            }
            match k {
                0..=3 => {
                    assert!(by == 1 && asked.is_none() && n <= before);
                    asked = Some((n, to, w.now));
                }
                4 => {
                    assert!(by == 1);
                    asked = None;
                }
                5..=9 => {
                    let (n, to, at) = asked.take().expect("a request");
                    assert!(w.now >= at + 24 * HOUR, "too early");
                    assert_eq!(w.last.len(), 1);
                    assert_eq!((w.last[0].to, w.last[0].amount), (who(to), n));
                    paid += 1;
                }
                10 => assert!(w.last.is_empty()),
                _ => {
                    assert!(by == 1 || by == 2);
                    assert_eq!((w.last[0].to, w.last[0].amount), (who(3), before));
                    rescued += 1;
                    break;
                }
            }
        }
    }
    assert!(paid > 100 && rescued > 20, "{paid} {rescued}");
}

/// A guard who presses again and again gets one press: the money is then
/// at the recovery address and the safe is gone.
#[test]
fn cancelling_cannot_be_repeated() {
    let mut w = World::new("safe", &[(1, 0, 1_000), (3, 0, 0)]);
    w.go("create", 1, &[3], vec![key(1), key(2), key(3), amt(500)])
        .unwrap();
    w.go("ask", 1, &[], vec![amt(10), key(1)]).unwrap();
    assert!(w.go("take_request_back", 2, &[], vec![]).is_err());
    w.go("rescue", 2, &[], vec![]).unwrap();
    assert!(w.inst.is_none());
    assert_eq!(w.has(3, 0), 500);
}

// ---- savings: every order of moves, in steps of half a day ----

/// Owner's key 1, recovery key 3, a thief's address 4, a new one 5.
const OWNER: u8 = 1;
const COLD: u8 = 3;
const THIEF: u8 = 4;
const NEW: u8 = 5;
const STEP: u64 = 12 * HOUR;
const QUIET: u8 = 0;
const ASKED: u8 = 1;
const FETCHED: u8 = 2;
const AGREED: u8 = 3;
const DISPUTE: u8 = 4;

type Move = (&'static str, Vec<u8>, Vec<Value>);
/// The contract as it is, without the clock's absolute time.
struct Vault(World);
type Place = Option<(Vec<Value>, u64)>;
impl Vault {
    fn new() -> Self {
        let mut w = World::new("savings", &[(OWNER, 0, 500)]);
        w.go("create", OWNER, &[], vec![key(OWNER), key(COLD), amt(500)])
            .unwrap();
        Self(w)
    }
    fn place(&self) -> Place {
        let i = self.0.inst.as_ref()?;
        let mut s = i.state.clone();
        let Value::Time(ready) = s[3] else { panic!() };
        s[3] = Value::Time(ready.saturating_sub(self.0.now));
        Some((s, i.holds[0]))
    }
    fn stage(&self) -> u8 {
        match self.0.inst.as_ref().unwrap().state[0] {
            Value::Enum(n) => n,
            _ => panic!(),
        }
    }
    fn set(&mut self, p: &(Vec<Value>, u64)) {
        let i = self.0.inst.get_or_insert_with(|| Instance {
            terms: vec![key(OWNER), key(COLD)],
            state: vec![],
            holds: vec![0],
        });
        i.state = p.0.clone();
        let Value::Time(left) = i.state[3] else {
            panic!()
        };
        i.state[3] = Value::Time(left + self.0.now);
        i.holds = vec![p.1];
    }
    /// Who was paid how much, or nothing if it is refused.
    fn play(&mut self, m: &Move) -> Option<Vec<(u8, u64)>> {
        self.0.money = BTreeMap::from([((m.1[0], 0), 100)]);
        self.0.go(m.0, m.1[0], &m.1[1..], m.2.clone()).ok()?;
        Some(self.0.last.iter().map(|p| (p.to[0], p.amount)).collect())
    }
}
/// Everything somebody with these keys can press.
fn moves(keys: &[u8], holds: u64) -> Vec<Move> {
    let mut all: Vec<Move> = vec![];
    let mut signers: Vec<Vec<u8>> = vec![vec![THIEF]];
    signers.extend(keys.iter().map(|k| vec![*k]));
    if keys.len() == 2 {
        signers.push(keys.to_vec());
    }
    for by in signers {
        for a in ["take_request_back", "refuse", "fetch", "refuse_fetch"] {
            all.push((a, by.clone(), vec![]));
        }
        for a in ["finish", "finish_all", "rescue"] {
            all.push((a, by.clone(), vec![]));
        }
        for to in [COLD, THIEF, NEW] {
            all.push(("agree", by.clone(), vec![key(to)]));
            for n in [200, holds] {
                all.push(("ask", by.clone(), vec![amt(n), key(to)]));
            }
        }
        if holds <= 500 {
            all.push(("deposit", by, vec![amt(100)]));
        }
    }
    all
}

/// Everybody presses everything in every order. What leaves is what was
/// asked for, by those who may, after their wait; written down here and
/// not read from the contract. And from every such place the recovery key
/// alone gets the money out in 31 days if nobody says no.
#[test]
fn savings_leave_only_as_promised_in_every_order_of_moves() {
    #[derive(Clone, PartialEq)]
    struct Asked {
        stage: u8,
        to: u8,
        n: u64,
        left: u64,
    }
    let mut v = Vault::new();
    let first = v.place().unwrap();
    let nothing = |stage| Asked {
        stage,
        to: 0,
        n: 0,
        left: 0,
    };
    let mut seen = vec![(first, nothing(QUIET))];
    let (mut at, mut paid) = (0, [0; 3]);
    while at < seen.len() {
        let (p, asked) = seen[at].clone();
        at += 1;
        let mut next = vec![];
        // Half a day passes.
        v.set(&p);
        v.0.now += STEP;
        let left = asked.left.saturating_sub(1);
        next.push((
            v.place().unwrap(),
            Asked {
                left,
                ..asked.clone()
            },
        ));
        for m in moves(&[OWNER, COLD], p.1) {
            v.set(&p);
            let Some(got) = v.play(&m) else { continue };
            let by = |k| m.1.contains(&k);
            let held = v.0.inst.as_ref().map_or(0, |i| i.holds[0]);
            // Nothing is paid out of an empty vault.
            let all = |to: u8| if p.1 > 0 { vec![(to, p.1)] } else { vec![] };
            let to = |i: usize| match &m.2[i] {
                Value::Key(k) => k[0],
                _ => panic!(),
            };
            let now = match m.0 {
                "deposit" => {
                    assert!(asked.stage <= ASKED && held == p.1 + 100);
                    asked.clone()
                }
                "ask" => {
                    assert!(by(OWNER) && asked.stage == QUIET);
                    let Value::Amount(n) = m.2[0] else { panic!() };
                    Asked {
                        stage: ASKED,
                        to: to(1),
                        n,
                        left: 2,
                    }
                }
                "take_request_back" => {
                    assert!(by(OWNER) && asked.stage == ASKED);
                    nothing(QUIET)
                }
                "refuse" => {
                    assert!(by(COLD) && asked.stage == ASKED);
                    nothing(DISPUTE)
                }
                "refuse_fetch" => {
                    assert!(by(OWNER) && asked.stage == FETCHED);
                    nothing(DISPUTE)
                }
                "fetch" => {
                    assert!(by(COLD) && [QUIET, DISPUTE].contains(&asked.stage));
                    let left = if asked.stage == QUIET { 14 } else { 60 };
                    Asked {
                        stage: FETCHED,
                        to: COLD,
                        n: 0,
                        left,
                    }
                }
                "agree" => {
                    assert!(by(COLD) && by(OWNER));
                    Asked {
                        stage: AGREED,
                        to: to(0),
                        n: 0,
                        left: 2,
                    }
                }
                "finish" => {
                    assert!(asked.stage == ASKED && asked.left == 0);
                    assert_eq!(got, [(asked.to, asked.n)]);
                    assert_eq!(held, p.1 - asked.n);
                    paid[0] += 1;
                    nothing(QUIET)
                }
                "finish_all" => {
                    assert!([FETCHED, AGREED].contains(&asked.stage) && asked.left == 0);
                    assert_eq!(got, all(asked.to));
                    paid[1] += 1;
                    nothing(QUIET)
                }
                _ => {
                    assert!(by(OWNER));
                    assert_eq!(got, all(COLD));
                    paid[2] += 1;
                    nothing(QUIET)
                }
            };
            assert!(m.0.starts_with("finish") || m.0 == "rescue" || got.is_empty());
            if let Some(p) = v.place() {
                assert_eq!(v.stage(), now.stage);
                next.push((p, now));
            }
        }
        for n in next {
            if !seen.contains(&n) {
                seen.push(n);
            }
        }
    }
    println!("{} places, {paid:?} payments", seen.len());
    assert!(seen.len() > 300 && paid.iter().all(|n| *n > 5));

    // The owner's key is lost, whatever happened before.
    for (p, asked) in &seen {
        v.set(p);
        let mut left = 62 + 2;
        while v.0.inst.is_some() {
            let press = match v.stage() {
                QUIET | DISPUTE => "fetch",
                ASKED => "refuse",
                _ => "finish_all",
            };
            if v.play(&(press, vec![COLD], vec![])).is_none() {
                left -= 1;
                v.0.now += STEP;
                assert!(left > 0, "stuck");
            }
        }
        let to = if asked.stage == AGREED {
            asked.to
        } else {
            COLD
        };
        let got: Vec<_> = v.0.last.iter().map(|x| (x.to[0], x.amount)).collect();
        assert!(got == [(to, p.1)] || p.1 == 0 && got.is_empty());
    }
}

/// One key is stolen. The thief does anything, in any order; the honest
/// one looks at least every `gap` steps and then does what the app says.
/// Every way it can go is walked. Returns who was paid.
fn one_key_stolen(stolen: u8, gap: u64, answer: impl Fn(u8) -> Option<Move>) -> Vec<(u8, u64)> {
    let mut v = Vault::new();
    let mut seen = vec![(v.place().unwrap(), 0)];
    let (mut at, mut paid) = (0, vec![]);
    while at < seen.len() {
        let (p, since) = seen[at].clone();
        at += 1;
        let mut tries: Vec<(Move, u64)> = moves(&[stolen], p.1)
            .into_iter()
            .map(|m| (m, since))
            .collect();
        let mut next = vec![];
        v.set(&p);
        match answer(v.stage()) {
            Some(m) => tries.push((m, 0)),
            None => next.push((p.clone(), 0)),
        }
        for (m, since) in tries {
            v.set(&p);
            let Some(got) = v.play(&m) else {
                assert!(m.1 == [stolen] || m.1 == [THIEF], "{m:?} was refused");
                continue;
            };
            paid.extend(got);
            next.extend(v.place().map(|p| (p, since)));
        }
        if since < gap {
            v.set(&p);
            v.0.now += STEP;
            next.push((v.place().unwrap(), since + 1));
        }
        for n in next {
            if !seen.contains(&n) {
                seen.push(n);
            }
        }
    }
    println!("{} places", seen.len());
    paid.sort_unstable();
    paid.dedup();
    paid
}
#[test]
fn one_stolen_key_never_gets_the_savings_if_someone_looks() {
    let to = |paid: &[(u8, u64)]| {
        let mut who: Vec<u8> = paid.iter().map(|p| p.0).collect();
        who.dedup();
        who
    };
    let press = |a: &'static str, by: u8| Some((a, vec![by], vec![]));
    // Owner key stolen, both keys at hand, a look every half day.
    let paid = one_key_stolen(OWNER, 1, |s| match s {
        ASKED => press("rescue", OWNER),
        _ => None,
    });
    assert_eq!(to(&paid), [COLD]);
    // The same with only the recovery key left. The thief can still press
    // `rescue`, which pays the right one.
    let no = |s| match s {
        ASKED => press("refuse", COLD),
        _ => None,
    };
    assert_eq!(to(&one_key_stolen(OWNER, 1, no)), [COLD]);
    // Whoever looks too late does lose: the test can see a theft.
    assert!(to(&one_key_stolen(OWNER, 2, no)).contains(&THIEF));
    // Recovery key stolen, both keys at hand, a look every six days.
    let paid = one_key_stolen(COLD, 12, |s| match s {
        FETCHED | DISPUTE => Some(("agree", vec![OWNER, COLD], vec![key(NEW)])),
        _ => None,
    });
    assert_eq!(to(&paid), [NEW]);
    // The same with only the owner's key left: nobody gets anything.
    let no = |s| match s {
        FETCHED => press("refuse_fetch", OWNER),
        _ => None,
    };
    assert_eq!(one_key_stolen(COLD, 12, no), []);
    assert!(to(&one_key_stolen(COLD, 14, no)).contains(&COLD));
}

// ---- cycle clearing ----

fn debts(w: &World) -> BTreeMap<u64, (u8, u8, u64)> {
    let p = &w.c.package;
    let mut out = BTreeMap::new();
    for ((_, k), raw) in &w.table.0 {
        let v = p
            .decode_value(&p.maps[0].value, &mut bhram_core::Reader::new(raw))
            .unwrap();
        let Value::Struct(f) = v else { unreachable!() };
        let [Value::Key(a), Value::Key(b), Value::Amount(n)] = f.as_slice() else {
            unreachable!()
        };
        out.insert(
            u64::from_le_bytes(k.as_slice().try_into().unwrap()),
            (a[0], b[0], *n),
        );
    }
    out
}
/// Owed to everyone minus owed by everyone.
fn nets(w: &World) -> BTreeMap<u8, i128> {
    let mut m = BTreeMap::new();
    for (a, b, n) in debts(w).values() {
        *m.entry(*a).or_insert(0) -= i128::from(*n);
        *m.entry(*b).or_insert(0) += i128::from(*n);
    }
    m.retain(|_, n| *n != 0);
    m
}

#[test]
fn clearing_changes_nobodys_position_in_any_order() {
    let (mut cleared, mut refused, mut longest) = (0, 0, 0);
    for seed in 0..rounds(150) {
        let mut r = Rng(seed ^ 0xC1C);
        let mut w = World::new("clearing", &[]);
        w.go("create", 1, &[], vec![]).unwrap();
        let people = 2 + r.below(5) as u8;
        for _ in 0..4 + r.below(14) {
            let (a, b) = (
                1 + r.below(u64::from(people)) as u8,
                1 + r.below(u64::from(people)) as u8,
            );
            let ok = w.go(
                "owe_to",
                a,
                &[b],
                vec![key(a), key(b), amt(1 + r.below(100))],
            );
            assert_eq!(ok.is_ok(), a != b);
        }
        let start = nets(&w);
        for _ in 0..40 {
            let all = debts(&w);
            if all.is_empty() {
                break;
            }
            // Walk along debts; sometimes the walk closes a circle.
            let ids: Vec<u64> = all.keys().copied().collect();
            let mut circle = vec![*r.pick(&ids)];
            while circle.len() < 8 {
                let end = all[circle.last().unwrap()].1;
                if end == all[&circle[0]].0 && r.chance(80) {
                    break;
                }
                let next: Vec<u64> = ids.iter().copied().filter(|i| all[i].0 == end).collect();
                if next.is_empty() {
                    break;
                }
                circle.push(*r.pick(&next));
            }
            let closes = all[circle.last().unwrap()].1 == all[&circle[0]].0;
            let distinct = circle
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == circle.len();
            let most = 1 + r.below(150);
            let list = Value::List(circle.iter().map(|i| int(*i)).collect());
            let mut signers: Vec<u8> = circle.iter().map(|i| all[i].0).collect();
            let missing = r.chance(20).then(|| signers.pop().unwrap());
            let complete = missing.is_none_or(|m| signers.contains(&m)) && !signers.is_empty();
            let by = signers.first().copied().unwrap_or(99);
            let had = w.money.clone();
            let ok = w.go("clear", by, &signers, vec![list, amt(most)]).is_ok();
            let should = closes && distinct && complete && circle.len() >= 2;
            assert_eq!(
                ok, should,
                "seed {seed}: {circle:?} of {all:?}, signed {signers:?}"
            );
            if !ok {
                refused += 1;
                continue;
            }
            cleared += 1;
            longest = longest.max(circle.len());
            assert_eq!(w.money, had, "no money moves");
            assert_eq!(
                nets(&w),
                start,
                "seed {seed}: somebody ended better or worse"
            );
            // Exactly the smallest debt, or `most`, from each; nothing
            // else changed, and no debt grew or appeared.
            let less = circle.iter().map(|i| all[i].2).min().unwrap().min(most);
            let now = debts(&w);
            for (i, (a, b, n)) in &all {
                let left = n - if circle.contains(i) { less } else { 0 };
                assert_eq!(now.get(i).copied(), (left > 0).then_some((*a, *b, left)));
            }
            assert!(now.keys().all(|i| all.contains_key(i)));
        }
    }
    println!("{cleared} cleared, {refused} refused, longest {longest}");
    assert!(cleared > 200 && refused > 200 && longest >= 5);
}

/// Mallory and her second wallet invent a debt of a million. It can only
/// disappear against debts of people who signed, or be paid by her.
#[test]
fn an_invented_debt_is_worth_nothing() {
    let mut w = World::new("clearing", &[(1, 0, 100), (4, 0, 10)]);
    w.go("create", 1, &[], vec![]).unwrap();
    // Honest: 1 owes 2. Invented: 4 and 5 are the same person.
    w.go("owe_to", 1, &[2], vec![key(1), key(2), amt(50)])
        .unwrap();
    w.go("owe_to", 4, &[5], vec![key(4), key(5), amt(M)])
        .unwrap();
    w.go("owe_to", 5, &[4], vec![key(5), key(4), amt(M)])
        .unwrap();
    // A debt of somebody else cannot be invented.
    assert!(w
        .go("owe_to", 4, &[5], vec![key(1), key(4), amt(M)])
        .is_err());
    let list = |v: &[u64]| Value::List(v.iter().map(|n| int(*n)).collect());
    // Nor does the invented one touch the honest one.
    assert!(w.go("clear", 4, &[5], vec![list(&[0, 1]), amt(M)]).is_err());
    assert!(w
        .go("clear", 4, &[5], vec![list(&[0, 1, 2]), amt(M)])
        .is_err());
    w.go("clear", 4, &[5], vec![list(&[1, 2]), amt(M)]).unwrap();
    assert_eq!(debts(&w), BTreeMap::from([(0, (1, 2, 50))]));
    assert_eq!((w.has(1, 0), w.has(4, 0)), (100, 10));
    // Paying is real money to the creditor, never more than is owed.
    assert!(w.go("settle_debt", 1, &[], vec![int(0), amt(51)]).is_err());
    w.go("settle_debt", 1, &[], vec![int(0), amt(50)]).unwrap();
    assert_eq!((w.has(1, 0), w.has(2, 0)), (50, 50));
    // The book never had money at any moment.
    assert_eq!(w.hold(0), 0);
}

// ---- pocket and vault: anybody presses anything at any time ----

/// Written down from the promises and not read from the contract: what was
/// asked, by whom, since when.
#[derive(Default)]
struct Told {
    limit: u64,
    higher: Option<(u64, u64)>,
    spent: Vec<(u64, u64)>,
    /// 0 quiet, 1 owner, 2 recovery, 3 both, 4 dispute.
    stage: u8,
    sum: u64,
    to: u8,
    ready: u64,
    heir: u8,
    seen: u64,
    heir_ready: Option<u64>,
}
impl Told {
    fn limit_at(&self, now: u64) -> u64 {
        self.higher
            .filter(|h| h.1 <= now)
            .map_or(self.limit, |h| h.0)
    }
}

/// Owner's key 1, recovery 3, thief 4, child 5. Every accepted and every
/// refused press is foretold from `Told`, so the limit, all waits and the
/// year of silence hold in every order that was drawn.
#[test]
fn pocket_and_vault_do_what_their_five_sentences_say() {
    const DAY: u64 = 24 * HOUR;
    const NAMES: [&str; 18] = [
        "spend",
        "spend",
        "spend",
        "set_limit",
        "ask",
        "take_request_back",
        "refuse",
        "fetch",
        "refuse_fetch",
        "agree",
        "finish",
        "finish_all",
        "inherit",
        "finish_inherit",
        "rescue",
        "set_heir",
        "alive",
        "deposit",
    ];
    let mut done = [0u32; NAMES.len()];
    for seed in 0..rounds(400) {
        let mut r = Rng(seed ^ 0x90C4);
        let mut w = World::new("pocket", &[(1, 0, 1_100), (3, 0, 100), (4, 0, 100)]);
        let args = vec![key(1), key(3), key(5), amt(50), amt(1_000)];
        w.go("create", 1, &[], args).unwrap();
        let mut t = Told {
            limit: 50,
            heir: 5,
            seen: w.now,
            ..Told::default()
        };
        // Some lives are busy, some are quiet for years.
        let pace = [2 * HOUR, 12 * HOUR, 200 * DAY][r.below(3) as usize];
        for _ in 0..60 {
            // Often to the very moment a wait ends, or just before it.
            let mut ends: Vec<u64> = t.spent.iter().map(|s| s.0 + DAY).collect();
            ends.extend([t.ready, t.seen + 365 * DAY]);
            ends.extend(t.higher.map(|h| h.1).into_iter().chain(t.heir_ready));
            ends.retain(|e| *e > w.now);
            let edge = ends.get(r.below(ends.len().max(1) as u64) as usize);
            w.now = match edge {
                Some(e) if r.below(3) == 0 => e - r.below(2),
                _ => w.now + r.below(pace),
            };
            let now = w.now;
            let by = [1, 1, 1, 3, 4, 5][r.below(6) as usize];
            let both = r.below(8) == 0;
            let also: &[u8] = if both { &[1, 3] } else { &[] };
            let signs = |k: u8| by == k || both && (k == 1 || k == 3);
            let (owner, cold) = (signs(1), signs(3));
            let to = [1, 3, 4, 5][r.below(4) as usize];
            let n = r.below(70);
            let k = match r.below(3) {
                // The heir needs luck to come at the right time.
                0 if pace > DAY => 12 + r.below(2) as usize,
                _ => r.below(NAMES.len() as u64) as usize,
            };
            let name = NAMES[k];
            // Closing presses are rare, or no life would be long.
            if ["rescue", "agree"].contains(&name) && r.below(6) > 0 {
                continue;
            }
            let held = w.hold(0);
            let open = t.stage <= 1;
            t.spent.retain(|s| now < s.0 + DAY);
            let used: u64 = t.spent.iter().map(|s| s.1).sum();
            let promised = if t.stage == 1 { t.sum } else { 0 };
            let (args, may): (Vec<Value>, bool) = match name {
                "spend" => (
                    vec![amt(n), key(to), Value::Hash([0; 32])],
                    owner
                        && open
                        && n > 0
                        && used + n <= t.limit_at(now)
                        && t.spent.len() < 16
                        && promised + n <= held,
                ),
                "set_limit" => (vec![amt(n)], owner && open),
                "ask" => (
                    vec![amt(n * 3), key(to), Value::Hash([0; 32])],
                    owner && t.stage == 0 && n > 0 && n * 3 <= held,
                ),
                "take_request_back" => (vec![], owner && t.stage == 1),
                "refuse" => (vec![], cold && open),
                "fetch" => (vec![], cold && [0, 4].contains(&t.stage)),
                "refuse_fetch" => (vec![], owner && t.stage == 2),
                "agree" => (vec![key(to)], owner && cold),
                "finish" => (vec![], t.stage == 1 && now >= t.ready),
                "finish_all" => (vec![], [2, 3].contains(&t.stage) && now >= t.ready),
                "rescue" => (vec![], owner),
                "set_heir" => (vec![key(to)], owner && open),
                "alive" => (vec![], owner || cold),
                "inherit" => (
                    vec![],
                    signs(t.heir)
                        && t.heir != 1
                        && t.heir_ready.is_none()
                        && now >= t.seen + 365 * DAY,
                ),
                "finish_inherit" => (vec![], t.heir_ready.is_some_and(|h| now >= h)),
                _ => (vec![amt(1)], open && w.has(by, 0) > 0),
            };
            let got = w.go(name, by, also, args);
            let who = if both { "both keys" } else { "one" };
            assert_eq!(got.is_ok(), may, "seed {seed}: {name} by {by}, {who}: {got:?}");
            if !may {
                continue;
            }
            done[k] += 1;
            let left = w.inst.as_ref().map_or(0, |i| i.holds[0]);
            let paid: Vec<(u8, u64)> = w.last.iter().map(|p| (p.to[0], p.amount)).collect();
            let all = |to: u8| if held > 0 { vec![(to, held)] } else { vec![] };
            match name {
                "spend" => {
                    assert_eq!((paid, left), (vec![(to, n)], held - n));
                    t.limit = t.limit_at(now);
                    t.higher = t.higher.filter(|h| h.1 > now);
                    t.spent.push((now, n));
                }
                "set_limit" => {
                    t.limit = t.limit_at(now);
                    t.higher = (n > t.limit).then_some((n, now + DAY));
                    t.limit = t.limit.min(n);
                }
                "ask" => (t.stage, t.sum, t.to, t.ready) = (1, n * 3, to, now + DAY),
                "take_request_back" => t.stage = 0,
                "refuse" => (t.stage, t.higher) = (4, None),
                "fetch" => {
                    let days = if t.stage == 4 { 30 } else { 7 };
                    (t.stage, t.to, t.ready) = (2, 3, now + days * DAY);
                }
                "refuse_fetch" => t.stage = 4,
                "agree" => (t.stage, t.to, t.ready) = (3, to, now + DAY),
                "finish" => {
                    assert_eq!((paid, left), (vec![(t.to, t.sum)], held - t.sum));
                    t.stage = 0;
                }
                "finish_all" => assert_eq!(paid, all(t.to)),
                "rescue" => assert_eq!(paid, all(3)),
                "set_heir" => t.heir = to,
                "inherit" => t.heir_ready = Some(now + 30 * DAY),
                "finish_inherit" => assert_eq!(paid, all(t.heir)),
                "deposit" => assert_eq!(left, held + 1),
                _ => {}
            }
            // Only the two keys count as a sign of life.
            if !["finish", "inherit", "deposit"].contains(&name) {
                (t.seen, t.heir_ready) = (now, None);
            }
            if w.inst.is_none() {
                break;
            }
        }
    }
    println!("{done:?}");
    assert!(done.iter().all(|n| *n > 3), "{done:?}");
}

/// At the highest rate, all lent, somebody calling every day: over ten
/// years the debt outgrew its number, and then nothing could run at all.
#[test]
fn no_debt_can_outgrow_its_number() {
    let r = 1 << 62;
    let all = bhram_core::params::SUPPLY_CAP_MICRO;
    let mut w = World::new("lending", &[(9, 0, r), (2, 0, r), (2, 1, r)]);
    let day = 24 * HOUR;
    let args = |w: &World, days: u64| {
        vec![
            key(9),
            key(9),
            int(10_000),
            int(M),
            int(M),
            Value::Time(w.now + days * day),
            amt(all),
            key(9),
        ]
    };
    let far = args(&w, 1_101);
    assert!(w.go("create", 9, &[], far).is_err());
    let near = args(&w, 1_100);
    w.go("create", 9, &[], near).unwrap();
    w.go("deposit", 2, &[], vec![key(2), amt(2 * all)]).unwrap();
    w.go("borrow", 2, &[], vec![key(2), amt(all)]).unwrap();
    for _ in 0..1_200 {
        w.now += day;
        // Little more than the smallest payment that changes anything.
        let least = 2 * (w.state(0) / w.state(1)) + 2;
        w.go("repay", 2, &[], vec![key(2), amt(least), key(2)])
            .unwrap();
    }
    assert!(w.state(0) > 100 * all, "{}", w.state(0) / all);
    w.go("liquidate", 2, &[], vec![key(2), amt(1 << 61), key(2)])
        .unwrap();
    assert_eq!(w.state(0), 0);
    w.go("withdraw", 9, &[], vec![amt(all / 2), amt(0), key(9)])
        .unwrap();
}
