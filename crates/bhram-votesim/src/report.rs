//! What a run found, as a table for people and JSON for the website.

use crate::net::{Us, SEC};
use crate::plan::{all, Plan};
use std::fmt::Write as _;
use std::io;
use std::path::Path;

/// Stands above every table and in every file this program writes.
pub const LABEL: &str = "SIMULATION. The real vote engine of BHRAM on a made-up network inside \
    one computer. No real network of this size exists yet.";

/// What is taken as given, for whoever shows the numbers.
pub const GIVEN: [&str; 13] = [
    "Distances: rounded one-way times between nine world regions, plus the last mile. An assumption, not a measurement of ours.",
    "The vote rules (echo, streams, votes, count, record) run in the real engine, bhram-vote. Every note is new; payments on payments are not in these runs.",
    "Signatures have their real size and cost simulated time, but are not computed: the engine takes them as checked.",
    "The agreement on blocks is not simulated: one machine on an unlimited line makes the record a fixed time after the reports of more than two thirds of the bonds have arrived, and sends it to everybody.",
    "Packets reach all members through about ten neighbours each. The real node may do it differently.",
    "Every payee asks every member for his vote. In the cases with counters he asks one for each group, throws dice and opens a sample. The engine has no sampling: the simulator throws the dice, the engine checks each opened vote and the record.",
    "Where a case shows the end of a week or of an era, both are shortened to seconds; the numbers say nothing about a real week.",
    "Proofs of old claims (rule E3) are not simulated: every claim in these runs is true.",
    "The second packer of a payment waits 0.4 s for the first one, so that it does not travel twice.",
    "After a restart a member has his log and the slips again from his disk, and nothing else.",
    "Private payments: only their size (293 KB) and checking time are simulated, no proofs are made. The time for making the proof on the payer's phone is not in the numbers.",
    "Computing times are assumptions for an ordinary home computer and a middle phone.",
    "All members have the same bond, except where the list changes. Silent members are known to be silent by their closed lines.",
];

/// Sorted waiting times.
#[derive(Debug, Clone, Default)]
pub struct Times(Vec<Us>);
impl Times {
    pub fn new(mut t: Vec<Us>) -> Self {
        t.sort_unstable();
        Self(t)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The value that `percent` of all do not exceed.
    pub fn at(&self, percent: usize) -> Option<Us> {
        let i = (self.0.len() * percent).div_ceil(100).max(1) - 1;
        self.0.get(i).copied()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    /// From the payer's tap until the payee's phone accepts.
    pub to_final: Times,
    /// Payments made by honest payers, and those never accepted.
    pub honest: u64,
    pub honest_open: u64,
    /// Notes signed twice; of these nobody, one or two payees were paid.
    pub doubles: u64,
    pub doubles_none: u64,
    pub doubles_one: u64,
    /// Both payees were shown votes: the attack was a real one.
    pub doubles_shown: u64,
    /// The fault that must never happen.
    pub doubles_both: u64,
    /// Votes of honest members that no program could read.
    pub unreadable: u64,
    /// Payees whose money was taken back after they had accepted it.
    pub robbed: u64,
    /// The longest time a payment was held in the records, in seconds.
    pub held_longest: u64,
    /// Most payments a crooked packer had in one stream at an honest
    /// member, and most that a member read in from second streams.
    pub stream_most: u64,
    pub second_most: u64,
    /// Most bytes one honest keeper stored, and what is left at the end.
    pub kept_most: u64,
    pub kept_left: u64,
    /// An honest keeper had no room for a valid count.
    pub kept_full: u64,
    /// Honest payments that became final.
    pub finals: u64,
    /// The waiting times of the second half alone: if these are longer,
    /// the load is too much.
    pub late: Times,
    /// Average for one honest member, bytes a second.
    pub up: u64,
    pub down: u64,
    /// The busiest honest member.
    pub up_most: u64,
    pub down_most: u64,
    /// What one member writes to disk, bytes a second.
    pub disk: u64,
    /// What one payee's phone receives for one payment.
    pub phone_bytes: u64,
    /// Share of one core that an average member needs, per thousand.
    pub cpu: u64,
    pub dropped: u64,
    pub records: u64,
    /// Rivals that the chain saw with a quorum each.
    pub broken: u64,
    /// Votes that came as changes of a vote the counter did not have, so
    /// that it asked for the whole one.
    pub wholes: u64,
    /// Votes that members and counters refused.
    pub bad_votes: u64,
    /// Reports that no block could take.
    pub left_out: u64,
    /// Peak memory of the simulator, all members together.
    pub memory: u64,
    pub wall_ms: u64,
}

fn seconds(t: Option<Us>) -> String {
    t.map_or("-".into(), |t| format!("{:.2}", t as f64 / SEC as f64))
}
fn mbit(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 * 8.0 / 1e6)
}

const COLUMNS: usize = 12;
pub type Row = [String; COLUMNS];

/// One line of the table.
pub fn row(p: &Plan, o: &Outcome) -> Row {
    [
        p.title.clone(),
        p.members.to_string(),
        format!("{:.1}", o.finals as f64 / p.seconds.max(1) as f64),
        seconds(o.to_final.at(50)),
        seconds(o.to_final.at(95)),
        seconds(o.to_final.at(99)),
        format!("{} of {}", o.honest_open, o.honest),
        format!("{} of {}", o.doubles_both, o.doubles),
        mbit(o.up),
        mbit(o.down),
        (o.phone_bytes / 1_000).to_string(),
        format!("{:.1}", o.memory as f64 / 1e6 / p.members.max(1) as f64),
    ]
}

pub fn table(runs: &[Row]) -> String {
    let head: [&str; COLUMNS] = [
        "Case",
        "Members",
        "Payments/s",
        "Final typical s",
        "95 of 100",
        "99 of 100",
        "Not final",
        "Paid twice",
        "Member up Mbit/s",
        "Member down Mbit/s",
        "Phone KB per payment",
        "MB per member",
    ];
    let mut rows = vec![head.map(String::from)];
    rows.extend(runs.iter().cloned());
    let width: Vec<usize> = (0..head.len())
        .map(|i| rows.iter().map(|r| r[i].len()).max().unwrap_or(0))
        .collect();
    let mut out = format!("{LABEL}\n\n");
    for (n, r) in rows.iter().enumerate() {
        for (i, c) in r.iter().enumerate() {
            let w = width[i];
            let _ = if i == 0 {
                write!(out, "| {c:<w$} ")
            } else {
                write!(out, "| {c:>w$} ")
            };
        }
        out.push_str("|\n");
        if n == 0 {
            for (i, w) in width.iter().enumerate() {
                let end = if i == 0 { "-" } else { ":" };
                let _ = write!(out, "|{}{end}", "-".repeat(w + 1));
            }
            out.push_str("|\n");
        }
    }
    out
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn object(fields: &[(&str, String)]) -> String {
    let inner: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{}:{v}", quote(k)))
        .collect();
    format!("{{{}}}", inner.join(","))
}
fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}
fn millis(t: Option<Us>) -> String {
    t.map_or("null".into(), |t| (t / 1_000).to_string())
}

/// One run for the website.
pub fn json(p: &Plan, o: &Outcome) -> String {
    object(&[
        ("name", quote(&p.name)),
        ("title", quote(&p.title)),
        ("seed", p.seed.to_string()),
        ("members", p.members.to_string()),
        ("seconds", p.seconds.to_string()),
        ("home_line_mbit", p.home_mbit.to_string()),
        ("vote_every_ms", p.vote_ms.to_string()),
        ("streams", p.streams.to_string()),
        ("sampled", p.sampled.to_string()),
        ("counter_group", p.group.to_string()),
        ("private_payments", p.private.to_string()),
        ("offered_per_second", p.rate.to_string()),
        ("final_total", o.finals.to_string()),
        ("final_ms_50", millis(o.to_final.at(50))),
        ("final_ms_95", millis(o.to_final.at(95))),
        ("final_ms_99", millis(o.to_final.at(99))),
        ("final_ms_50_second_half", millis(o.late.at(50))),
        ("final_ms_most", millis(o.to_final.at(100))),
        ("payments_timed", o.to_final.len().to_string()),
        ("honest_payments", o.honest.to_string()),
        ("honest_not_final", o.honest_open.to_string()),
        ("signed_twice", o.doubles.to_string()),
        ("signed_twice_both_shown_votes", o.doubles_shown.to_string()),
        ("honest_votes_too_long_to_read", o.unreadable.to_string()),
        ("paid_and_lost_later", o.robbed.to_string()),
        ("longest_held_seconds", o.held_longest.to_string()),
        ("largest_crooked_stream", o.stream_most.to_string()),
        ("most_from_second_streams", o.second_most.to_string()),
        ("keeper_bytes_most", o.kept_most.to_string()),
        ("keeper_bytes_left", o.kept_left.to_string()),
        ("keeper_full", o.kept_full.to_string()),
        ("signed_twice_nobody_paid", o.doubles_none.to_string()),
        ("signed_twice_one_paid", o.doubles_one.to_string()),
        ("signed_twice_both_paid", o.doubles_both.to_string()),
        ("member_up_bytes_per_second", o.up.to_string()),
        ("member_down_bytes_per_second", o.down.to_string()),
        ("busiest_up_bytes_per_second", o.up_most.to_string()),
        ("busiest_down_bytes_per_second", o.down_most.to_string()),
        ("member_disk_bytes_per_second", o.disk.to_string()),
        ("phone_bytes_per_payment", o.phone_bytes.to_string()),
        ("member_core_per_thousand", o.cpu.to_string()),
        ("messages_dropped", o.dropped.to_string()),
        ("records", o.records.to_string()),
        ("rivals_both_with_quorum", o.broken.to_string()),
        ("votes_asked_whole", o.wholes.to_string()),
        ("votes_refused", o.bad_votes.to_string()),
        ("reports_left_out", o.left_out.to_string()),
        ("simulator_memory_bytes", o.memory.to_string()),
        ("simulator_wall_ms", o.wall_ms.to_string()),
    ])
}

/// All runs for the website. `simulation` is always true there.
pub fn page(runs: &[String]) -> String {
    object(&[
        ("simulation", "true".into()),
        ("label", quote(LABEL)),
        ("assumptions", list(GIVEN.iter().map(|g| quote(g)))),
        ("runs", list(runs.iter().cloned())),
    ])
}

/// Writes `<name>.run`: the table row in the first lines, the JSON last.
pub fn save(dir: &Path, p: &Plan, o: &Outcome) -> io::Result<()> {
    let text = format!("{}\n{}\n", row(p, o).join("\n"), json(p, o));
    std::fs::write(dir.join(format!("{}.run", p.name)), text)
}

/// Reads every saved run in the folder, in the order of [`all`], and
/// writes `votesim.json` and `votesim.md`. Returns the table.
pub fn join(dir: &Path) -> io::Result<String> {
    let (mut rows, mut runs) = (Vec::new(), Vec::new());
    for p in all() {
        let Ok(text) = std::fs::read_to_string(dir.join(format!("{}.run", p.name))) else {
            continue;
        };
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        let run = lines.pop();
        if let (Some(run), Ok(row)) = (run, Row::try_from(lines)) {
            runs.push(run);
            rows.push(row);
        }
    }
    let table = table(&rows);
    let given: String = GIVEN.iter().map(|g| format!("- {g}\n")).collect();
    std::fs::write(dir.join("votesim.json"), page(&runs))?;
    std::fs::write(
        dir.join("votesim.md"),
        format!("{table}\nTaken as given:\n{given}"),
    )?;
    Ok(table)
}

/// Peak memory of this process, or 0 where it cannot be read.
pub fn memory() -> u64 {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        let kb = status
            .lines()
            .find_map(|l| l.strip_prefix("VmHWM:"))
            .and_then(|l| l.trim().trim_end_matches("kB").trim().parse::<u64>().ok());
        return kb.unwrap_or(0) * 1_024;
    }
    if cfg!(windows) {
        let command = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
        return std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &command])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok()?.trim().parse().ok())
            .unwrap_or(0);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_quotes() {
        let t = Times::new((1..=200).rev().collect());
        assert_eq!(
            (t.at(50), t.at(99), t.at(100)),
            (Some(100), Some(198), Some(200))
        );
        assert_eq!(Times::default().at(50), None);
        assert_eq!(quote("a\"b\\\n"), "\"a\\\"b\\\\\\u000a\"");
    }

    /// Whatever is shown says that it is a simulation.
    #[test]
    fn always_labelled() {
        let (p, o) = (Plan::calm("x", 4), Outcome::default());
        assert!(table(&[row(&p, &o)]).starts_with("SIMULATION"));
        assert!(page(&[json(&p, &o)]).starts_with("{\"simulation\":true,\"label\":\"SIMULATION"));
    }
}
