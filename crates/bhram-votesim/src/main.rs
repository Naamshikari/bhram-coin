//! `bhram-votesim list`: the names of all cases.
//! `bhram-votesim run <name>... [--out folder] [--threads n]`: run these,
//! or every case whose name begins with one of them; `all` for all.
//! Each case runs in a process of its own, so its memory is its own.

use bhram_votesim::plan::{all, Plan};
use bhram_votesim::{report, world};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let word = args.next().unwrap_or_default();
    let mut names = Vec::new();
    let mut out = PathBuf::from("votesim-out");
    let mut threads = std::thread::available_parallelism().map_or(1, usize::from);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => out = args.next().unwrap_or_default().into(),
            "--threads" => threads = args.next().and_then(|n| n.parse().ok()).unwrap_or(threads),
            _ => names.push(a),
        }
    }
    let wanted = |p: &Plan| {
        names
            .iter()
            .any(|n| n == "all" || p.name.starts_with(n.as_str()))
    };
    match word.as_str() {
        "list" => {
            for p in all() {
                println!("{:<18} {}", p.name, p.title);
            }
            ExitCode::SUCCESS
        }
        "run" => {
            let plans: Vec<Plan> = all().into_iter().filter(wanted).collect();
            if plans.is_empty() {
                eprintln!("no such case; see `bhram-votesim list`");
                return ExitCode::FAILURE;
            }
            if let Err(e) = std::fs::create_dir_all(&out) {
                eprintln!("{}: {e}", out.display());
                return ExitCode::FAILURE;
            }
            let mut good = true;
            for p in &plans {
                let done = std::env::current_exe().and_then(|me| {
                    Command::new(me)
                        .args(["one", &p.name, "--threads", &threads.to_string(), "--out"])
                        .arg(&out)
                        .status()
                });
                if !done.is_ok_and(|s| s.success()) {
                    eprintln!("FAILED: {}", p.name);
                    good = false;
                }
            }
            match report::join(&out) {
                Ok(table) => println!("{table}"),
                Err(e) => {
                    eprintln!("{}: {e}", out.display());
                    good = false;
                }
            }
            if good {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "one" => {
            let Some(p) = all().into_iter().find(|p| names.contains(&p.name)) else {
                return ExitCode::FAILURE;
            };
            println!("{} ...", p.title);
            let o = world::run(&p, threads);
            if let Err(e) = report::save(&out, &p, &o) {
                eprintln!("{}: {e}", out.display());
                return ExitCode::FAILURE;
            }
            println!("{}", report::table(&[report::row(&p, &o)]));
            // The one thing that must never happen.
            if o.doubles_both > 0 {
                eprintln!("TWO PAYEES PAID WITH ONE NOTE, seed {}", p.seed);
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("bhram-votesim list | run <name>... [--out folder] [--threads n]");
            ExitCode::FAILURE
        }
    }
}
