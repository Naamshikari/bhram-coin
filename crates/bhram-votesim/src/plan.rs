//! What a run looks like, and the list of all runs.

use crate::net::{Cut, SEC};

/// What lying members do besides keeping two books.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trick {
    None,
    /// Votes sent as changes since a vote that never was.
    FalseBase,
    /// Bits that do not fit the signed root, and the two books in turn
    /// to the same counter, which takes back what was said.
    WrongBits,
    /// As packers: names of payments whose slips nobody ever gets.
    NoSlips,
}

/// Everything that decides a run. The same plan gives the same result,
/// on any computer and any number of cores.
#[derive(Debug, Clone)]
pub struct Plan {
    /// Short name for the command line and files.
    pub name: String,
    /// For people.
    pub title: String,
    pub seed: u64,
    pub members: usize,
    /// How long payments are made. The run goes on a little longer, so
    /// that the last ones can finish.
    pub seconds: u64,
    pub home_mbit: u64,
    /// Lost packets on a home line, per million.
    pub loss: u32,
    /// Members that collect payments into streams.
    pub streams: usize,
    /// Shortest time between two votes, and between two packets.
    pub vote_ms: u64,
    pub pack_ms: u64,
    /// The payee asks counters and opens a sample, instead of every vote.
    pub sampled: bool,
    /// So many members send their votes to the same counters.
    pub group: usize,
    /// Counters for each group; any of its members can be one.
    pub counters: usize,
    /// Payments a second, all together, each with its two phones.
    pub rate: f64,
    pub private: bool,
    pub epoch_ms: u64,
    /// From the reports of a quorum to the record.
    pub block_ms: u64,
    /// Percent of the members that are off, and that lie.
    pub silent: usize,
    pub lying: usize,
    /// Notes signed twice, a second.
    pub doubles: f64,
    /// Junk slips a second, all together, thrown at the packers.
    pub flood: f64,
    /// Percent of the phones on a very bad line.
    pub slow: usize,
    pub cut: Option<Cut>,
    /// Members whose disk is set back to an old copy, one after another.
    pub restores: usize,
    /// Members that stop for two seconds and go on with the same disk and
    /// an empty memory.
    pub restarts: usize,
    pub trick: Trick,
    /// Members that leave, join or change weight in every epoch.
    pub changes: usize,
}

impl Plan {
    /// Everybody honest, ordinary home lines.
    pub fn calm(name: &str, members: usize) -> Self {
        Self {
            name: name.into(),
            title: format!("All honest, {members} members"),
            seed: 1,
            members,
            seconds: 30,
            home_mbit: 20,
            loss: 1_000,
            streams: if members < 16 { members.max(1) } else { 16 },
            vote_ms: if members > 1_000 { 250 } else { 50 },
            pack_ms: 200,
            sampled: members > 1_000,
            group: 50,
            counters: 2,
            rate: 20.0,
            private: false,
            epoch_ms: 600_000,
            block_ms: match members {
                0..=100 => 3_000,
                101..=1_000 => 10_000,
                _ => 60_000,
            },
            silent: 0,
            lying: 0,
            doubles: 0.0,
            flood: 0.0,
            slow: 0,
            cut: None,
            restores: 0,
            restarts: 0,
            trick: Trick::None,
            changes: 0,
        }
    }
    fn titled(mut self, title: &str) -> Self {
        self.title = format!("{title}, {} members", self.members);
        self
    }
    /// Several epochs in one run: shorter ones, so that the change of
    /// epoch happens often.
    fn epochs(mut self, ms: u64, seconds: u64) -> Self {
        self.epoch_ms = ms;
        self.seconds = seconds;
        self
    }
}

/// Every case. A third means the largest whole number below a third.
pub fn all() -> Vec<Plan> {
    let mut out = Vec::new();
    for n in [7, 100, 1_000, 10_000] {
        let short = if n == 10_000 { 15 } else { 30 };
        out.push(Plan {
            seconds: short,
            ..Plan::calm(&format!("calm-{n}"), n)
        });
        out.push(
            Plan {
                seconds: short,
                silent: 33,
                ..Plan::calm(&format!("silent-{n}"), n)
            }
            .titled("A third silent"),
        );
        out.push(
            Plan {
                seconds: short,
                lying: 33,
                doubles: 2.0,
                ..Plan::calm(&format!("lying-{n}"), n)
            }
            .titled("A third lying, with double payers"),
        );
    }
    out.push(
        Plan {
            sampled: true,
            vote_ms: 200,
            ..Plan::calm("sampled-1000", 1_000)
        }
        .titled("All honest, payee opens a sample"),
    );
    out.push(
        Plan {
            silent: 25,
            seconds: 15,
            ..Plan::calm("quarter-10000", 10_000)
        }
        .titled("A quarter silent"),
    );
    for n in [100, 1_000] {
        for rate in [50, 100, 150, 200, 250, 300] {
            out.push(
                Plan {
                    rate: f64::from(rate),
                    ..Plan::calm(&format!("rate-{n}-{rate}"), n)
                }
                .titled(&format!("{rate} public payments a second")),
            );
        }
        for rate in [1, 2, 4, 6, 8] {
            out.push(
                Plan {
                    rate: f64::from(rate),
                    private: true,
                    ..Plan::calm(&format!("private-{n}-{rate}"), n)
                }
                .titled(&format!("{rate} private payments a second")),
            );
        }
        out.push(
            Plan {
                doubles: 50.0,
                ..Plan::calm(&format!("doubles-{n}"), n)
            }
            .epochs(20_000, 90)
            .titled("Swarm of double payers, 50 notes a second"),
        );
        out.push(
            Plan {
                flood: 2_000.0,
                ..Plan::calm(&format!("flood-{n}"), n)
            }
            .titled("Flood of 2,000 false slips a second"),
        );
        out.push(
            Plan {
                slow: 50,
                ..Plan::calm(&format!("slow-{n}"), n)
            }
            .titled("Half of the phones on very bad lines"),
        );
        out.push(
            Plan {
                changes: (n / 20).max(1),
                doubles: 5.0,
                ..Plan::calm(&format!("changes-{n}"), n)
            }
            .epochs(20_000, 150)
            .titled("A twentieth of the list changes in every epoch"),
        );
        out.push(
            Plan {
                restores: (n / 10).max(1),
                doubles: 5.0,
                ..Plan::calm(&format!("restores-{n}"), n)
            }
            .epochs(20_000, 150)
            .titled("A tenth of the members put back an old disk"),
        );
    }
    for n in [100, 1_000] {
        for (trick, name, title) in [
            (
                Trick::FalseBase,
                "falsebase",
                "A third sends changes of votes that never were",
            ),
            (
                Trick::WrongBits,
                "wrongbits",
                "A third sends wrong bits and takes votes back",
            ),
            (
                Trick::NoSlips,
                "noslips",
                "A third packs payments that nobody can get",
            ),
        ] {
            out.push(
                Plan {
                    lying: 33,
                    trick,
                    doubles: 2.0,
                    sampled: true,
                    vote_ms: 200,
                    ..Plan::calm(&format!("{name}-{n}"), n)
                }
                .titled(title),
            );
        }
        out.push(
            Plan {
                restarts: n / 5,
                sampled: true,
                vote_ms: 200,
                ..Plan::calm(&format!("restarts-{n}"), n)
            }
            .epochs(20_000, 60)
            .titled("A fifth of the members restarts"),
        );
    }
    out.push(
        Plan {
            cut: Some(Cut {
                from: 600 * SEC,
                to: 4_200 * SEC,
            }),
            rate: 0.2,
            doubles: 0.05,
            vote_ms: 1_000,
            seconds: 5_400,
            ..Plan::calm("cut-100", 100)
        }
        .titled("Network cut in two for an hour"),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn names_are_unique_and_attackers_below_a_third() {
        let all = all();
        let names: BTreeSet<_> = all.iter().map(|p| &p.name).collect();
        assert_eq!(names.len(), all.len());
        for p in &all {
            assert!(p.silent + p.lying < 34, "{}", p.name);
            assert!(p.streams <= crate::gossip::MAX_STREAMS);
        }
    }
}
