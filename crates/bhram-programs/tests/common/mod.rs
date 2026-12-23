//! A chain with the programs module, driven with real transactions.
#![allow(dead_code)]
#[path = "../../../bhram-ledger/tests/common/mod.rs"]
pub mod chain;

use bhram_core::params::{HEARTBEAT_MS, MIN_FEE_MICRO};
use bhram_core::*;
pub use bhram_lang::{compile, Compiled};
use bhram_ledger::module::{Module, ModuleId, ModuleVersion, Store};
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_ledger::{Error, Ledger};
use bhram_programs::*;
use bhram_vm::{fees, Value};
pub use chain::*;
use std::sync::Arc;

pub const M: u64 = 1_000_000;

pub fn example(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../bhram-lang/examples");
    std::fs::read_to_string(format!("{dir}/{name}.bhs")).unwrap()
}

pub struct World {
    pub c: Chain,
}
/// What a test wants to do; everything has a sensible default.
#[derive(Clone)]
pub struct Plan {
    pub deposit: u64,
    pub notes: Vec<Hash32>,
    pub steps: Vec<Step>,
    /// `None`: whatever the owner's BHRAM costs, and nothing else.
    pub guarantees: Option<Vec<Guarantee>>,
    pub fee: Option<u64>,
    pub ahead: u64,
}
pub fn plan(deposit: u64, steps: Vec<Step>) -> Plan {
    Plan {
        deposit,
        notes: vec![],
        steps,
        guarantees: None,
        fee: None,
        ahead: 60_000,
    }
}
pub fn limit(asset: Hash32, units: u64) -> Limit {
    Limit { asset, units }
}
pub fn guarantee(k: &KeyPair, gives: Vec<Limit>, gets: Vec<Limit>) -> Guarantee {
    Guarantee {
        account: k.commit(),
        gives,
        gets,
    }
}
pub fn k(p: &KeyPair) -> Value {
    Value::Key(p.commit().0)
}
/// A coin argument; the asset index does not matter for the encoding.
pub fn coin(n: u64) -> Value {
    Value::Coin {
        asset: 0,
        amount: n,
    }
}
pub fn create(p: &Compiled, assets: Vec<Hash32>, lend: &[&KeyPair], args: Vec<Value>) -> Step {
    Step::Create {
        package: Hash32(p.hash),
        assets,
        lend: lend.iter().map(|k| k.commit()).collect(),
        args: encode_args(&args),
    }
}
pub fn call(p: &Compiled, at: Hash32, action: &str, lend: &[&KeyPair], args: Vec<Value>) -> Step {
    Step::Call {
        instance: at,
        package: Hash32(p.hash),
        action: p.package.action(action).unwrap(),
        seq: None,
        lend: lend.iter().map(|k| k.commit()).collect(),
        args: encode_args(&args),
    }
}

impl World {
    pub fn new(epoch_ms: u64) -> Self {
        Self::with(epoch_ms, Arc::new(Programs))
    }
    pub fn with(epoch_ms: u64, m: Arc<dyn Module>) -> Self {
        let mut c = Chain::new(1, epoch_ms);
        c.genesis.modules = vec![ModuleVersion::of(m.as_ref())];
        c.ledger = Ledger::genesis_with(&c.genesis, vec![m]).unwrap();
        Self { c }
    }
    pub fn store(&self) -> &Store {
        self.c.ledger.module(ModuleId::Programs).unwrap().1
    }
    pub fn bucket(&self) -> u64 {
        self.c.ledger.module(ModuleId::Programs).unwrap().0
    }
    /// One transaction of a kind, paid by `by[0]` out of its notes.
    pub fn tx(&self, kind: u8, body: Vec<u8>, absorb: u64, fee: u64, by: &[&KeyPair]) -> Tx {
        let need = absorb + fee;
        let mut sum = 0;
        let mut inputs = vec![];
        for n in self.c.ledger.notes_of(&by[0].commit()) {
            if sum < need && n.lock.is_none() {
                sum += n.value.micro();
                inputs.push(n.id);
            }
        }
        assert!(sum >= need, "not funded: {sum} < {need}");
        let mut out = vec![];
        if sum > need {
            out.push((by[0].commit(), sum - need));
        }
        let mut by = by.to_vec();
        by.dedup_by_key(|k| k.commit());
        self.c
            .signed(Payload::Module { kind, body }, inputs, out, fee, &by)
    }
    pub fn publish_tx(&self, by: &KeyPair, bytes: &[u8]) -> Tx {
        self.tx(
            PUBLISH,
            bytes.to_vec(),
            0,
            fees::publish(bytes.len()),
            &[by],
        )
    }
    /// Built-in contracts are there already.
    pub fn publish(&mut self, by: &KeyPair, source: &str) -> Compiled {
        let c = compile(source).unwrap_or_else(|e| panic!("{}", e.show(source)));
        if !BUILT_IN.contains(&c.bytes.as_slice()) {
            let tx = self.publish_tx(by, &c.bytes);
            self.go(tx);
        }
        c
    }
    pub fn run_tx(&self, by: &[&KeyPair], mut p: Plan) -> Tx {
        if p.fee.is_none() {
            // As a wallet does: what a preview says it needs, notes too.
            let run = self.run_of(by, &p, MIN_FEE_MICRO);
            let least = price(self.store(), &run).map_or(MIN_FEE_MICRO, |x| x.fee);
            p.fee = Some(least);
            let who: Vec<OwnerCommit> = by.iter().map(|k| k.commit()).collect();
            let tx = self.run_tx(by, p.clone());
            let seen = preview(&self.c.ledger, &tx, &who, self.c.ledger.time_ms());
            p.fee = Some(seen.map_or(least, |s| s.price.fee));
        }
        let fee = p.fee.unwrap();
        let run = self.run_of(by, &p, fee);
        self.tx(RUN, run.to_bytes(), p.deposit, fee, by)
    }
    fn run_of(&self, by: &[&KeyPair], p: &Plan, fee: u64) -> Run {
        let p = p.clone();
        Run {
            version: RUN_VERSION,
            owner: by[0].commit(),
            deposit: amt(p.deposit),
            notes: p.notes,
            steps: p.steps,
            guarantees: p.guarantees.unwrap_or_else(|| {
                let gives = vec![limit(NATIVE, p.deposit + fee)];
                vec![guarantee(by[0], gives, vec![])]
            }),
            before_ms: self.c.ledger.time_ms() + p.ahead,
        }
    }
    /// Run and expect it to be accepted. Returns the transaction's hash.
    pub fn run(&mut self, by: &[&KeyPair], p: Plan) -> [u8; 32] {
        let tx = self.run_tx(by, p);
        self.go(tx)
    }
    pub fn go(&mut self, tx: Tx) -> [u8; 32] {
        let h = tx.hash().0;
        // `block` audits the whole ledger afterwards.
        self.c.block(MIN_BLOCK_MS, &[tx]);
        h
    }
    /// Run and expect a refusal that contains these words.
    pub fn refused(&self, by: &[&KeyPair], p: Plan, words: &str) {
        self.refused_tx(&self.run_tx(by, p), words);
    }
    pub fn refused_tx(&self, tx: &Tx, words: &str) {
        let e = self.c.why(tx);
        assert!(
            format!("{e:?} {e}").contains(words),
            "refused for `{e:?}`, not `{words}`"
        );
    }
    pub fn start(&mut self, by: &[&KeyPair], deposit: u64, step: Step) -> Hash32 {
        let h = self.run(by, plan(deposit, vec![step]));
        instance_id(&h, 0)
    }
    pub fn units(&self, who: &KeyPair, a: Hash32) -> u64 {
        notes_of(self.store(), &who.commit())
            .iter()
            .filter(|n| n.1.asset == a)
            .map(|n| n.1.units)
            .sum()
    }
    pub fn note(&self, who: &KeyPair, a: Hash32) -> Hash32 {
        notes_of(self.store(), &who.commit())
            .into_iter()
            .find(|n| n.1.asset == a)
            .expect("an asset note")
            .0
    }
    pub fn wait(&mut self, ms: u64) {
        // One block may come long after the last.
        self.c.block(ms.max(HEARTBEAT_MS), &[]);
    }
}
pub fn why(e: &Error) -> String {
    format!("{e:?}")
}
