//! The balance swap of docs/SWAP.md. It is tested here and is not among
//! the examples or templates: the decision not to ship it stands there.
mod gen;
use bhram_lang::prove::{judge, Verdict};
use bhram_lang::{compile, Compiled};
use bhram_vm::{run, Entry, Env, Instance, NoStorage, Payment, Trap, Value};
use gen::Rng;
use std::io::Write;
use std::process::{Command, Stdio};

const SOURCE: &str = include_str!("apart/swap.bhs");
const HOUR: u64 = 3_600_000;
const UNIT: u128 = 1_000_000;

fn swap() -> Compiled {
    compile(SOURCE).unwrap_or_else(|e| panic!("{}", e.show(SOURCE)))
}

#[test]
fn it_compiles_and_passes_its_own_tests() {
    assert_eq!(bhram_lang::format(SOURCE).unwrap(), SOURCE, "not formatted");
    let bad: Vec<String> = swap()
        .test()
        .into_iter()
        .filter_map(|r| {
            r.failed
                .map(|(pos, why)| format!("{}: {}: {why}", pos.line, r.name))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn its_promises_are_proven() {
    if Command::new("z3").arg("--version").output().is_err() {
        println!("z3 is not installed: nothing was checked");
        return;
    }
    let ask = |q: &str| -> std::io::Result<String> {
        let mut c = Command::new("z3")
            .args(["-in", "-T:60"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        c.stdin.take().unwrap().write_all(q.as_bytes())?;
        let out = c.wait_with_output()?;
        let s = String::from_utf8_lossy(&out.stdout).into_owned();
        Ok(s.lines().next().unwrap_or("nothing").to_string())
    };
    let mut open = Vec::new();
    for (action, promise, v) in judge(&swap().questions(5), ask).unwrap() {
        println!("{action}: {promise}: {v:?}");
        match v {
            Verdict::Proven { .. } => {}
            // A limit the caller sets can be missed; then nothing happens.
            Verdict::Broken if promise.contains("least") => {}
            // The median has too many ways through it for the solver. The
            // random lives below compare it with a sorted list instead.
            _ if action == "fix" => {}
            v => open.push(format!("{action}: {promise}: {v:?}")),
        }
    }
    assert!(open.is_empty(), "{open:#?}");
}

fn who(n: u8) -> [u8; 32] {
    [n; 32]
}
fn coin(amount: u64) -> Value {
    Value::Coin { asset: 0, amount }
}

struct Life {
    c: Compiled,
    inst: Option<Instance>,
    now: u64,
}
impl Life {
    fn go(&mut self, name: &str, by: &[u8], args: Vec<Value>) -> Result<Vec<Payment>, Trap> {
        let p = &self.c.package;
        let entry = match &self.inst {
            None => Entry::Create,
            Some(i) => Entry::Action(p.action(name).unwrap(), i),
        };
        let signers: Vec<[u8; 32]> = by.iter().map(|n| who(*n)).collect();
        let env = Env {
            now_ms: self.now,
            id: [9; 32],
            signers: &signers,
            supply: &[0],
            storage: &NoStorage,
        };
        let o = run(p, entry, args, &env)?;
        self.inst = o.instance;
        Ok(o.payments)
    }
}
fn got(v: &[Payment], n: u8) -> u64 {
    v.iter().filter(|p| p.to == who(n)).map(|p| p.amount).sum()
}

/// Whole lives with random money, prices up and down by any factor, and
/// fewer than half of the speaking sources lying. The end is computed
/// here a second time, with a sorted list and 128-bit numbers.
#[test]
fn random_lives_end_as_computed_apart() {
    let (steady, other) = (1u8, 2u8);
    let (mut whole, mut short, mut silent) = (0, 0, 0);
    for seed in 0..400u64 {
        let mut r = Rng(seed ^ 0x57AB);
        let mut size = |bits: u64| 1 + r.next() % (1 << (4 + r.below(bits)));
        let (mine, margin, fee) = (size(36) + 1_000, size(36), size(20));
        let (price, end_price) = (size(30) + 1_000, size(34));
        let (worth_part, bid) = (size(16), size(30) + 1_000);
        let n = if r.chance(50) { 3u8 } else { 5 };
        let tip = r.below(1_000);
        let hours = 2 + r.below(24 * 89);
        let mut life = Life {
            c: swap(),
            inst: None,
            now: 1_000_000_000,
        };
        let begin = life.now;
        let fee_to = if r.chance(50) { steady } else { other };
        let sources = (0..n).map(|i| Value::Key(who(10 + i))).collect();
        let args = vec![
            Value::Key(who(steady)),
            Value::Key(who(other)),
            Value::Key(who(fee_to)),
            Value::List(sources),
            Value::Int(price),
            Value::Time(begin + hours * HOUR),
            Value::Amount(tip),
            coin(mine),
            coin(margin),
            coin(fee),
            coin(tip * u64::from(n)),
        ];
        let mut owed = u128::from(mine) * u128::from(price) / UNIT;
        life.go("create", &[steady, other], args).unwrap();
        let mut pot = u128::from(mine) + u128::from(margin);

        // Perhaps a payment on the way.
        let worth = u128::from(worth_part).min(owed);
        let out = worth * UNIT / u128::from(bid);
        let until = Value::Time(begin + HOUR);
        life.go("offer", &[other], vec![Value::Int(bid), until])
            .unwrap();
        let args = vec![
            Value::Int(worth as u64),
            Value::Amount(0),
            Value::Key(who(7)),
        ];
        let paid = life.go("spend", &[steady], args);
        assert_eq!(paid.is_ok(), out > 0 && out <= pot, "seed {seed}");
        if let Ok(v) = paid {
            assert_eq!(u128::from(got(&v, 7)), out);
            owed -= worth;
            pot -= out;
        }

        // The end: some sources lie, some are silent.
        let mut end = begin + hours * HOUR;
        if hours > 2 && r.chance(30) {
            life.now += HOUR / 2;
            life.go("leave_early", &[steady], vec![]).unwrap();
            end = life.now + HOUR;
        }
        life.now = end;
        let speaking = r.below(u64::from(n) + 1) as u8;
        let liars = speaking.saturating_sub(1) / 2;
        let mut said = vec![];
        for i in 0..speaking {
            let word = if i < liars {
                1 + r.next() % (1 << 40)
            } else {
                end_price
            };
            let args = vec![Value::Int(i.into()), Value::Int(word)];
            let v = life.go("say", &[10 + i], args.clone()).unwrap();
            assert_eq!(got(&v, 10 + i), tip);
            assert!(life.go("say", &[10 + i], args).is_err());
            said.push(word);
        }
        said.sort_unstable();
        let final_price = if speaking * 2 > n {
            assert_eq!(life.go("fix", &[], vec![]).is_ok(), speaking == n);
            if speaking < n {
                life.now += 24 * HOUR;
                life.go("fix", &[], vec![]).unwrap();
            }
            let k = said.len();
            let (low, high) = (said[(k - 1) / 2], said[k / 2]);
            // With an even number one liar can pull the middle; not
            // further than halfway to the liar's word. See SWAP.md.
            if k % 2 == 1 {
                assert_eq!(low, end_price, "seed {seed}");
            }
            low + (high - low) / 2
        } else {
            silent += 1;
            life.now += 14 * 24 * HOUR;
            assert!(life.go("fix", &[], vec![]).is_err());
            life.go("no_price", &[], vec![]).unwrap();
            price
        };
        let v = life.go("finish", &[], vec![]).unwrap();
        assert!(life.inst.is_none());
        let share = (owed * UNIT / u128::from(final_price)).min(pot);
        if share < pot {
            whole += 1;
        } else {
            short += 1;
        }
        let earned = u128::from(fee) * u128::from(end - begin) / u128::from(hours * HOUR);
        let of_fee = if fee_to == steady {
            earned
        } else {
            u128::from(fee) - earned
        };
        assert_eq!(
            u128::from(got(&v, steady)),
            share + of_fee,
            "seed {seed}"
        );
        let tips = u128::from(tip) * u128::from(n - speaking);
        assert_eq!(
            u128::from(got(&v, other)),
            pot - share + u128::from(fee) - of_fee + tips,
            "seed {seed}"
        );
    }
    println!("{whole} whole, {short} not whole, {silent} without a price");
    assert!(whole > 50 && short > 50 && silent > 50);
}
