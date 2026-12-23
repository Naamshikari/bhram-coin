//! Runs of the model that is proved in Lean (branch lean,
//! proofs/lean/vectors), played on this code: every echo, every record
//! and every count has to come out the same.

use super::*;
use crate::member::Member;
use crate::records::{Refusal, Rule};

fn numbers(word: &str) -> Vec<usize> {
    word.split(',')
        .filter(|w| *w != "-")
        .map(|w| w.parse().unwrap())
        .collect()
}
fn number(word: &str) -> usize {
    word.parse().unwrap()
}

#[derive(Default)]
struct Play {
    times: Option<Times>,
    seats: Vec<(usize, u64)>,
    slips: BTreeMap<PaymentId, Arc<Slip>>,
    records: Option<Records>,
    /// The vote key of member M is key(M).
    honest: BTreeMap<usize, Member>,
    votes: BTreeMap<(Epoch, usize), BTreeSet<OwnerCommit>>,
    reports: BTreeMap<(Epoch, usize), Report>,
    last: Option<Record>,
    now: u64,
}
impl Play {
    /// Everything before the first event is the setting. Then all stand
    /// in epoch 1.
    fn begin(&mut self) -> &Records {
        let (times, seats) = (self.times.unwrap(), &self.seats);
        let honest = &mut self.honest;
        self.records.get_or_insert_with(|| {
            let r = Records::genesis(GenesisHash([9; 32]), times, list(seats), RULES, 0);
            for (m, _) in seats {
                let mut new = Member::new(key(*m));
                new.turn(&r, 0, 0);
                honest.insert(*m, new);
            }
            r
        })
    }
    fn vote(&mut self, m: usize, e: Epoch, ids: &[usize]) {
        for p in ids {
            self.votes.entry((e, *p)).or_default().insert(key(m));
        }
    }
    fn member(&mut self, m: usize) -> &mut Member {
        self.honest.get_mut(&m).unwrap()
    }
    fn count(&self, p: usize, e: Epoch) -> Opened {
        let votes = self.votes.get(&(e, p)).into_iter().flatten();
        Opened {
            slip: self.slips[&pid(p)].clone(),
            epoch: e,
            votes: votes.map(|m| (*m, 0)).collect(),
        }
    }
    /// One line; false if the code says something else than the model.
    fn line(&mut self, w: &[&str]) -> bool {
        match w {
            ["times", day, week, records] => {
                self.times = Some(Times {
                    epoch_ms: 0,
                    day_ms: number(day) as u64,
                    week_ms: number(week) as u64,
                    week_records: number(records) as u64,
                    life_epochs: 1,
                    max_life_epochs: 1 << 40,
                    era_records: 1 << 40,
                    ..Times::default()
                });
            }
            ["member", m, bond] => self.seats.push((number(m), number(bond) as u64)),
            ["pay", p, last, spends] => {
                let mut spends: Vec<Spend> = spends
                    .split(',')
                    .map(|s| {
                        let (n, v) = s.split_once(':').unwrap();
                        Spend {
                            note: note(number(n)),
                            version: number(v) as u32,
                        }
                    })
                    .collect();
                spends.sort();
                let owners: Vec<OwnerCommit> = spends.iter().map(|_| key(0)).collect();
                let last = number(last) as u64;
                let payment = Payment {
                    until: vec![0; spends.len()],
                    proof_later: false,
                    rules: RULES,
                    last,
                    spends,
                    parents: Vec::new(),
                };
                let s = Slip::checked(pid(number(p)), payment, &owners, false).unwrap();
                self.slips.insert(s.id(), Arc::new(s));
            }
            ["echo", m, p, answer] => {
                let (m, p) = (number(m), number(p));
                let slip = self.slips[&pid(p)].clone();
                let records = self.begin().clone();
                let member = self.member(m);
                let yes = member.slip(&records, slip, true, true).is_ok();
                // The model echoes only when it is asked: nothing is tried
                // again, and nothing goes on into the next epoch.
                member.forget_waiting();
                member.finished(&pid(p));
                let e = member.epoch().unwrap();
                if yes {
                    self.vote(m, e, &[p]);
                }
                return yes == (*answer == "yes");
            }
            ["forge", m, e, p] => {
                self.begin();
                self.vote(number(m), number(e) as u64, &[number(p)]);
            }
            ["report", m, t, ids] => {
                let (m, t) = (number(m), number(t) as u64);
                let records = self.begin().clone();
                let member = self.member(m);
                member.vote(&records, t);
                let e = member.epoch().unwrap();
                let _ = member.take();
                if !member.turn(&records, t, e + 1) {
                    return false;
                }
                let ballot = member.take().written().pop().unwrap();
                let streams = member.streams(e).unwrap();
                let vote = Arc::new(sim::unsigned(&ballot).unwrap());
                let mut own = streams.resolve(vote, &|_, _| Vec::new()).unwrap();
                let want: BTreeSet<PaymentId> = numbers(ids).into_iter().map(pid).collect();
                let same = own.echoed().eq(want.iter());
                own.echoed = want.into_iter().map(|id| (id, (0, key(m)))).collect();
                self.reports.insert((e, m), own);
                return same;
            }
            // The record of his epoch was made without him.
            ["miss", m, e] => {
                let records = self.begin().clone();
                let member = self.member(number(m));
                let _ = member.take();
                member.turn(&records, 0, 0);
                let silent = member.take().written().is_empty();
                return silent && member.epoch() == Some(number(e) as u64);
            }
            ["lie", m, e, t, ids] => {
                self.begin();
                let (m, e, ids) = (number(m), number(e) as u64, numbers(ids));
                self.vote(m, e, &ids);
                self.reports
                    .insert((e, m), report(m, e, number(t) as u64, &ids));
            }
            ["close", from, shown, rest @ ..] => {
                let e = self.begin().newest() + 1;
                let reports: Vec<Report> = numbers(from)
                    .iter()
                    .map(|m| self.reports[&(e, *m)].clone())
                    .collect();
                let counts: Vec<Opened> = shown
                    .split(',')
                    .filter(|s| *s != "-")
                    .map(|s| {
                        let (p, e) = s.split_once('@').unwrap();
                        self.count(number(p), number(e) as u64)
                    })
                    .collect();
                let slips = self.slips.clone();
                let judged = |id: &PaymentId| Some(Judged::Good(slips[id].clone()));
                let r = self.records.as_mut().unwrap();
                match r.plan(&reports, &counts, judged, &Orders::default()) {
                    Ok(c) => {
                        self.last = Some(r.apply(c).unwrap());
                        return rest.is_empty();
                    }
                    Err(_) => return *rest == ["refused"],
                }
            }
            ["record", n, t] => {
                let r = self.last.as_ref().unwrap();
                self.now = r.time;
                return (r.number, r.time) == (number(n) as u64, number(t) as u64);
            }
            ["mark", n, version, state] => {
                let state = match state.split_once(':') {
                    None => State::Nothing,
                    Some(("spent", p)) => State::Spent(pid(number(p))),
                    Some((_, ids)) => held(&numbers(ids)),
                };
                let mark = Mark {
                    version: number(version) as u32,
                    state,
                };
                let r = self.records.as_ref().unwrap();
                return r.mark(r.newest(), &note(number(n))).unwrap_or(NEW) == mark;
            }
            ["final", p, e, answer] => {
                let c = self.count(number(p), number(e) as u64);
                let r = self.begin();
                let got = r.judge(&c.slip, c.epoch, &c.voters());
                return match *answer {
                    "c1" => got == Ok(Rule::C1),
                    "c3" => got == Ok(Rule::C3),
                    _ => got.is_err() && got != Err(Refusal::NoEpoch),
                };
            }
            other => panic!("unknown line {other:?}"),
        }
        true
    }
}

fn play(text: &str) -> usize {
    let mut runs = 0;
    let mut name = "";
    let mut p = Play::default();
    for (n, line) in text.lines().enumerate() {
        let words: Vec<&str> = line.split('#').next().unwrap().split_whitespace().collect();
        match words.as_slice() {
            [] => {}
            ["run", ..] => {
                name = line;
                p = Play::default();
            }
            ["end"] => runs += 1,
            w => assert!(p.line(w), "line {}: {line} ({name})", n + 1),
        }
    }
    runs
}

/// A run by hand, so that the reader itself is tested.
#[test]
fn the_reader_reads() {
    let good = "run a\ntimes 10 70 1\nmember 0 1\nmember 1 1\nmember 2 1\nmember 3 1\n\
        pay 10 99 1:0\npay 11 99 1:0\necho 0 10 yes\necho 0 11 no\necho 1 11 yes\n\
        forge 3 1 10\nreport 0 5 10\nreport 1 5 11\nlie 3 1 9 -\nclose 0,1,3 -\nrecord 1 5\n\
        mark 1 0 held:10,11\nfinal 10 2 none\nend # done";
    assert_eq!(play(good), 1);
    let bad = good.replace("held:10,11", "held:10");
    assert!(std::panic::catch_unwind(|| play(&bad)).is_err());
}

#[test]
fn the_runs_proved_in_lean() {
    let text = include_str!("../../vectors/lean.txt");
    assert_eq!(
        play(text),
        text.lines().filter(|l| l.starts_with("run ")).count()
    );
}
