//! Runs the `test` blocks of a source file against the compiled code.
//!
//! A small stand-in for the ledger: one contract, its assets, its map
//! entries and a clock. The real ledger's rules around a call (fees,
//! storage, the user's own guarantees) are tested in `bhram-programs`.

use crate::check::{Test, TestStep};
use crate::error::Pos;
use crate::eval::Eval;
use crate::hir::Program;
use bhram_core::hash::tagged_hash;
use bhram_vm::{run, Entry, Env, Instance, Outcome, Package, Storage, Trap, Type, Value};
use std::collections::BTreeMap;

/// The clock of a test starts here (15 Jan 2027).
pub const START_MS: u64 = 1_800_000_000_000;

pub(crate) fn key(name: &str) -> [u8; 32] {
    tagged_hash("script-test-key", &[name.as_bytes()])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub name: String,
    /// Where and why it failed.
    pub failed: Option<(Pos, String)>,
    /// Action and cost of every call that was accepted.
    pub costs: Vec<(String, u64)>,
    /// What happened, for people.
    pub trace: Vec<String>,
}

struct Entries(BTreeMap<(u8, Vec<u8>), Vec<u8>>);
impl Storage for Entries {
    fn get(&self, map: u8, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get(&(map, key.to_vec())).cloned()
    }
}

pub(crate) fn run_test(p: &Program, pkg: &Package, t: &Test) -> Report {
    let mut r = Report {
        name: t.name.clone(),
        failed: None,
        costs: Vec::new(),
        trace: Vec::new(),
    };
    if let Err(e) = steps(p, pkg, t, &mut r.costs, &mut r.trace) {
        r.failed = Some(e);
    }
    r
}

fn steps(
    p: &Program,
    pkg: &Package,
    t: &Test,
    costs: &mut Vec<(String, u64)>,
    trace: &mut Vec<String>,
) -> Result<(), (Pos, String)> {
    let mut now = START_MS;
    let mut entries = Entries(BTreeMap::new());
    let mut supply = vec![0u64; pkg.assets.len()];
    let mut inst: Option<Instance> = None;
    let mut started = false;
    let mut last: Option<Outcome> = None;
    let mut vars: Vec<Option<Value>> = vec![None; t.vars.len()];
    let fixed = p.terms.len() + p.state.len() + p.holds.len();
    for (pos, step) in &t.steps {
        let open = inst.is_some();
        let at = |e: Trap| match e {
            // The names of the contract stand for nothing now.
            Trap::Internal("empty variable" | "coin") if !open => {
                (*pos, "the contract is not open, it has no values".into())
            }
            e => (*pos, e.to_string()),
        };
        // What the contract looks like now, for names in the test.
        if let Some(i) = &inst {
            let held = p.holds.iter().zip(&i.holds).map(|(f, n)| match f.ty {
                Type::Coin(asset) => Value::Coin { asset, amount: *n },
                Type::Right(a) => Value::Right(a),
                _ => Value::Bool(false),
            });
            let all = i.terms.iter().chain(&i.state).cloned().chain(held);
            for (slot, v) in vars.iter_mut().zip(all) {
                *slot = Some(v);
            }
        } else {
            vars.iter_mut().take(fixed).for_each(|v| *v = None);
        }
        let env = Env {
            now_ms: now,
            id: [7; 32],
            signers: &[],
            supply: &supply,
            storage: &entries,
        };
        let mut e = Eval::new(p, pkg, &env);
        if let Some(o) = &last {
            e.out.payments = o.payments.clone();
        }
        match step {
            TestStep::Let(v, x) => {
                let x = e.expr(x, &mut vars).map_err(at)?;
                if let Some(slot) = vars.get_mut(*v) {
                    *slot = Some(x);
                }
            }
            TestStep::Wait(x) => {
                if let Value::Int(n) = e.expr(x, &mut vars).map_err(at)? {
                    now = now.saturating_add(n);
                }
            }
            TestStep::Expect(x, text) => {
                if e.expr(x, &mut vars).map_err(at)? != Value::Bool(true) {
                    return Err((*pos, format!("not true: {text}")));
                }
            }
            TestStep::ExpectClosed => {
                if !started || inst.is_some() {
                    return Err((*pos, "the contract is still open".into()));
                }
            }
            TestStep::Run {
                fails,
                action,
                args,
                by,
            } => {
                let f = match action {
                    None => &pkg.create,
                    Some(i) => pkg
                        .actions
                        .get(usize::from(*i))
                        .ok_or((*pos, "no action".into()))?,
                };
                let mut values = Vec::new();
                for (a, q) in args.iter().zip(&f.params) {
                    let v = e.expr(a, &mut vars).map_err(at)?;
                    values.push(match (v, &q.ty) {
                        (Value::Amount(amount), Type::Coin(asset)) => Value::Coin {
                            asset: *asset,
                            amount,
                        },
                        (v, _) => v,
                    });
                }
                let mut signers = Vec::new();
                for k in by {
                    if let Value::Key(k) = e.expr(k, &mut vars).map_err(at)? {
                        signers.push(k);
                    }
                }
                let entry = match (action, &inst) {
                    (None, None) if !started => Entry::Create,
                    (None, _) => return Err((*pos, "a test creates one contract".into())),
                    (Some(i), Some(x)) => Entry::Action(*i, x),
                    (Some(_), None) => return Err((*pos, "the contract is not open".into())),
                };
                let env = Env {
                    signers: &signers,
                    ..env
                };
                let got = run(pkg, entry, values.clone(), &env);
                // The source evaluator must agree, every time.
                let source = crate::eval::run(p, pkg, entry, values, &env);
                if !agree(&got, &source) {
                    return Err((*pos, "internal: compiled code and source disagree".into()));
                }
                match &got {
                    Err(e) => trace.push(format!("{}: {e}", f.name)),
                    Ok(o) => {
                        trace.push(format!("{}: accepted, cost {}", f.name, o.cost));
                        for x in &o.payments {
                            trace.push(format!(
                                "  pays {} to {}{}",
                                crate::show_amount(pkg, x.asset, x.amount),
                                bhram_core::Address(bhram_core::OwnerCommit(x.to)),
                                x.into.map_or(String::new(), |h| format!(
                                    ", into the contract {} if it takes them",
                                    bhram_core::Hash32(h)
                                )),
                            ));
                        }
                        match &o.instance {
                            None => trace.push("  closed".into()),
                            Some(i) => {
                                for (n, v) in crate::eval::named(pkg, &pkg.state, &i.state) {
                                    trace.push(format!("  {n} = {v}"));
                                }
                                for (h, n) in pkg.holds.iter().zip(&i.holds) {
                                    if let Type::Coin(a) = h.ty {
                                        let v = crate::show_amount(pkg, a, *n);
                                        trace.push(format!("  {} holds {v}", h.name));
                                    }
                                }
                            }
                        }
                    }
                }
                match (got, fails) {
                    (Err(e), Some(words)) => {
                        let text = e.to_string();
                        if words.as_ref().is_some_and(|w| !text.contains(w.as_str())) {
                            return Err((*pos, format!("failed for another reason: {text}")));
                        }
                    }
                    (Ok(_), Some(_)) => {
                        return Err((*pos, format!("`{}` should have been refused", f.name)))
                    }
                    (Err(e), None) => return Err((*pos, format!("`{}` {e}", f.name))),
                    (Ok(o), None) => {
                        costs.push((f.name.clone(), o.cost));
                        started = true;
                        for ((s, m), b) in supply.iter_mut().zip(&o.minted).zip(&o.burned) {
                            *s = s.saturating_add(*m).saturating_sub(*b);
                        }
                        for (k, v) in &o.writes {
                            match v {
                                Some(v) => entries.0.insert(k.clone(), v.clone()),
                                None => entries.0.remove(k),
                            };
                        }
                        inst = o.instance.clone();
                        last = Some(o);
                    }
                }
            }
        }
    }
    Ok(())
}

/// Same result, or refused for the same reason. Only the compiled code
/// counts cost and memory.
pub fn agree(core: &Result<Outcome, Trap>, source: &Result<Outcome, Trap>) -> bool {
    match (core, source) {
        (Ok(a), Ok(b)) => {
            a.instance == b.instance
                && a.payments == b.payments
                && a.minted == b.minted
                && a.burned == b.burned
                && a.writes == b.writes
        }
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}
