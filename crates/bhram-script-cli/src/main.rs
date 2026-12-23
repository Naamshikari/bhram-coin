//! The command line tool. It never touches keys or the network.
#![forbid(unsafe_code)]

use bhram_core::hash::to_hex;
use bhram_lang::prove::{judge, Verdict};
use bhram_lang::{compile, format, read_arguments, show_type, Compiled, TEMPLATES};
use bhram_vm::{effect, fees, Func};
use std::io::{Read, Write};
use std::process::{Command, ExitCode, Stdio};

const HELP: &str = "\
bhram-script: contracts for BHRAM 2 (a test network, its coins have no value)

  new [<template> [<file>]]   start from a template; without one, list them
  check <file>                compile; show the promises and the code's hash
  test <file>                 run the `test` blocks
  run <file> <test name>      run one test and show every step
  cost <file>                 what publishing and each action costs
  format <file> [--check]     lay the file out in the one style
  build <file> [<output>]     write the package that is published
  args <file> <action> <values>...
                              encode the values of a call, as the network reads them
  prove <file> [--rounds n]   ask the solver z3 whether a promise can break
";

type Res = Result<bool, String>;

fn read(path: &str) -> Result<String, String> {
    let mut s = String::new();
    let limit = bhram_lang::MAX_SOURCE_BYTES as u64 + 1;
    std::fs::File::open(path)
        .and_then(|f| f.take(limit).read_to_string(&mut s))
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(s)
}
fn load(path: &str) -> Result<Compiled, String> {
    let s = read(path)?;
    compile(&s).map_err(|e| format!("{path}\n{}", e.show(&s)))
}
fn bhram(micro: u64) -> String {
    format!("{}.{:06} BHRAM", micro / 1_000_000, micro % 1_000_000)
}

fn signature(c: &Compiled, f: &Func) -> String {
    let p: Vec<String> = f
        .params
        .iter()
        .map(|q| format!("{}: {}", q.name, show_type(&c.package, &q.ty)))
        .collect();
    format!("{}({})", f.name, p.join(", "))
}

fn new(args: &[String]) -> Res {
    let Some(name) = args.first() else {
        for (n, text) in TEMPLATES {
            let about = text
                .lines()
                .find_map(|l| l.strip_prefix("// "))
                .unwrap_or("");
            println!("{n:<14}{about}");
        }
        return Ok(true);
    };
    let Some((_, text)) = TEMPLATES.iter().find(|t| t.0 == name) else {
        return Err(format!(
            "no template `{name}`; `bhram-script new` lists them"
        ));
    };
    let path = args.get(1).cloned().unwrap_or(format!("{name}.bhs"));
    // Never over an existing file.
    std::fs::File::create_new(&path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("{path}: {e}"))?;
    println!("wrote {path}; next: bhram-script test {path}");
    Ok(true)
}

fn check(path: &str) -> Res {
    let c = load(path)?;
    let p = &c.package;
    println!("{}: fine, {} bytes", p.name, c.bytes.len());
    println!("package {}", to_hex(&c.hash));
    println!("\nstarts with {}", signature(&c, &p.create));
    for a in &p.actions {
        let uses: Vec<&str> = effect::ALL
            .iter()
            .filter(|e| a.effects & e.0 != 0)
            .map(|e| e.1)
            .collect();
        println!("  {}  uses {}", signature(&c, a), uses.join(", "));
    }
    println!("\nThe network refuses any call that breaks one of these:");
    for s in &p.claims {
        println!("  {s}");
    }
    match &p.upgrade {
        None => println!("\nThe code can never change."),
        Some(u) => {
            let who = p.terms.get(usize::from(u.by)).map_or("?", |f| &f.name);
            println!(
                "\nThe code can be changed by `{who}`, {} days after announcing it.",
                u.delay_ms / bhram_vm::DAY_MS
            );
        }
    }
    Ok(true)
}

fn test(path: &str) -> Res {
    let c = load(path)?;
    let reports = c.test();
    let mut good = true;
    for r in &reports {
        match &r.failed {
            None => println!("ok      {}", r.name),
            Some((pos, why)) => {
                good = false;
                println!("FAILED  {}\n        line {}: {why}", r.name, pos.line);
            }
        }
    }
    if reports.is_empty() {
        return Err("the file has no `test` blocks".into());
    }
    let failed = reports.iter().filter(|r| r.failed.is_some()).count();
    println!("{} tests, {failed} failed", reports.len());
    Ok(good)
}

fn run(path: &str, name: &str) -> Res {
    let c = load(path)?;
    let reports = c.test();
    let Some(r) = reports.iter().find(|r| r.name == name) else {
        let all: Vec<&str> = reports.iter().map(|r| r.name.as_str()).collect();
        return Err(format!("no test `{name}`; there are: {}", all.join("; ")));
    };
    for l in &r.trace {
        println!("{l}");
    }
    match &r.failed {
        None => println!("ok"),
        Some((pos, why)) => println!("FAILED at line {}: {why}", pos.line),
    }
    Ok(r.failed.is_none())
}

fn cost(path: &str) -> Res {
    let c = load(path)?;
    let p = &c.package;
    println!(
        "publish once: {} bytes, fee {}",
        c.bytes.len(),
        bhram(fees::publish(c.bytes.len()))
    );
    let sizes = p.sizes();
    let bytes = |f: &[bhram_vm::Field]| {
        f.iter()
            .map(|f| sizes.measure(&f.ty).bytes)
            .fold(0u64, u64::saturating_add)
    };
    let len = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    let (state, load) = (fees::state_bytes(p), fees::load_cost(p));
    println!(
        "deposit while a contract is open: at most {}",
        bhram(fees::contract_deposit(
            len(bytes(&p.terms)),
            state,
            p.holds.len(),
            p.assets.len()
        ))
    );
    for m in &p.maps {
        let d = fees::entry_deposit(
            len(sizes.measure(&m.key).bytes),
            sizes.measure(&m.value).bytes,
        );
        println!("deposit per entry of `{}`: at most {}", m.name, bhram(d));
    }
    println!("\n{:<20}{:>10}  fee, at most", "", "cost");
    for (f, assets) in
        std::iter::once((&p.create, fees::own_assets(p))).chain(p.actions.iter().map(|a| (a, 0)))
    {
        let around = fees::step_cost(c.bytes.len() as u64, load, len(bytes(&f.params)));
        let all = fees::run_cost(fees::notes_needed(p, f))
            .saturating_add(around)
            .saturating_add(fees::call_cost(p, f));
        println!(
            "{:<20}{:>10}  {}",
            f.name,
            f.cost,
            bhram(fees::run(all, assets))
        );
    }
    println!(
        "\nThe fee is for one note of each other asset paid in; more notes, and paying more\nthan four people, cost a little extra. The cost is the worst case, {} is the most an action may have.",
        bhram_vm::MAX_ACTION_COST
    );
    Ok(true)
}

fn tidy(path: &str, only_check: bool) -> Res {
    let s = read(path)?;
    let new = format(&s).map_err(|e| format!("{path}\n{}", e.show(&s)))?;
    if new == s {
        return Ok(true);
    }
    if only_check {
        println!("{path} is not formatted");
        return Ok(false);
    }
    std::fs::write(path, new).map_err(|e| format!("{path}: {e}"))?;
    println!("formatted {path}");
    Ok(true)
}

fn build(path: &str, out: Option<&String>) -> Res {
    let c = load(path)?;
    let out = out
        .cloned()
        .unwrap_or_else(|| format!("{}.pkg", path.trim_end_matches(".bhs")));
    if out == path {
        return Err("the output would overwrite the source".into());
    }
    std::fs::write(&out, &c.bytes).map_err(|e| format!("{out}: {e}"))?;
    println!("{out}: package {}", to_hex(&c.hash));
    Ok(true)
}

/// `create` or an action, and one value for each parameter.
fn encode_args(path: &str, action: &str, values: &[String]) -> Res {
    let c = load(path)?;
    let p = &c.package;
    let f = match action {
        "create" => &p.create,
        name => match p.actions.iter().find(|a| a.name == name) {
            Some(f) => f,
            None => {
                let all: Vec<&str> = p.actions.iter().map(|a| a.name.as_str()).collect();
                return Err(format!(
                    "no action `{name}`; there are: create, {}",
                    all.join(", ")
                ));
            }
        },
    };
    let v = read_arguments(p, &f.params, values).map_err(|e| {
        format!(
            "{}\n{}{}",
            signature(&c, f),
            e.message,
            match &e.help {
                Some(h) => format!(" ({h})"),
                None => String::new(),
            }
        )
    })?;
    println!(
        "{}",
        to_hex(
            &v.iter()
                .flat_map(bhram_vm::Value::to_bytes)
                .collect::<Vec<u8>>()
        )
    );
    Ok(true)
}

/// One question to z3, at most ten seconds.
fn z3(question: &str) -> std::io::Result<String> {
    let mut child = Command::new("z3")
        .args(["-in", "-T:10"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut i) = child.stdin.take() {
        i.write_all(question.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("nothing")
        .into())
}
fn prove(path: &str, rest: &[String]) -> Res {
    let rounds = match rest {
        [] => 3,
        [flag, n] if flag == "--rounds" => n
            .parse()
            .ok()
            .filter(|n| (1..=16).contains(n))
            .ok_or("--rounds takes a number from 1 to 16")?,
        _ => return Err("prove <file> [--rounds n]".into()),
    };
    let c = load(path)?;
    let all = judge(&c.questions(rounds), z3)
        .map_err(|e| format!("the solver z3 could not be run: {e}"))?;
    let mut broken = false;
    for (action, promise, v) in &all {
        let word = match v {
            Verdict::Proven { bounded: false } => "proven".into(),
            Verdict::Proven { bounded: true } => format!("proven up to {rounds} rounds"),
            Verdict::Broken => {
                broken = true;
                "CAN BREAK".into()
            }
            Verdict::Unknown(why) => format!("not decided ({why})"),
        };
        println!("{action}: {promise}\n    {word}");
    }
    println!(
        "\n\"Proven\": no state that keeps the invariants, and no call, was found for which \
         the code\nends and the promise is false, as far as this translation and z3 are right. \
         It does not say\nthat a call succeeds or that the promise is the right one. \"Can \
         break\" means such calls\nare refused by the network."
    );
    Ok(!broken)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.as_slice() {
        [c, rest @ ..] if c == "new" => new(rest),
        [c, f] if c == "check" => check(f),
        [c, f] if c == "test" => test(f),
        [c, f, name] if c == "run" => run(f, name),
        [c, f] if c == "cost" => cost(f),
        [c, f] if c == "format" => tidy(f, false),
        [c, f, flag] if c == "format" && flag == "--check" => tidy(f, true),
        [c, f] if c == "build" => build(f, None),
        [c, f, out] if c == "build" => build(f, Some(out)),
        [c, f, action, rest @ ..] if c == "args" => encode_args(f, action, rest),
        [c, f, rest @ ..] if c == "prove" => prove(f, rest),
        [] => {
            print!("{HELP}");
            Ok(true)
        }
        [c] if matches!(c.as_str(), "help" | "--help" | "-h") => {
            print!("{HELP}");
            Ok(true)
        }
        _ => Err(HELP.into()),
    };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
