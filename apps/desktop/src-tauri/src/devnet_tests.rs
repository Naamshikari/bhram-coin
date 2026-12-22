//! The app's own worker against a real network of separate processes.
//!   BHRAM_PROGRAM=<path of bhram> cargo test real_network -- --ignored
use super::*;
use bhram_wallet::Secret;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

const PW: &str = "correct horse";
const OTHER: &str = "legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth title";
const NODES: usize = 4;
const API: u16 = 28_645;

struct Net(Child);
impl Drop for Net {
    fn drop(&mut self) {
        let pid = rustix::process::Pid::from_child(&self.0);
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        let _ = self.0.wait();
    }
}

fn start(dir: &Path, program: &Path, genesis: &Path) -> Core {
    Core::new(dir, Some(program.into()), Some(genesis.into()), UpdateView::default(), Box::new(|_| {}), crate::feed::Live::new(Box::new(|_| {}))).unwrap()
}
#[track_caller]
fn until(c: &mut Core, what: &str, ok: impl Fn(&View) -> bool) -> View {
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        c.tick();
        let v = c.view();
        if ok(&v) { return v; }
        assert!(Instant::now() < end, "{what} did not happen: {:#?}", v);
        std::thread::sleep(Duration::from_millis(300));
    }
}
fn spendable(v: &View) -> Option<u64> { v.balance.as_ref().map(|b| b.spendable.0) }
fn state_of(v: &View, id: &str) -> Option<PaymentState> { v.payments.iter().find(|p| p.id == id).map(|p| p.state) }
fn send(c: &mut Core, to: &str, amount: &str) -> Payment {
    let d = c.prepare(&Act::Send { to: to.into(), amount: amount.into() }).unwrap();
    c.desk.confirm(&d.draft).unwrap()
}

#[test]
#[ignore = "needs BHRAM_PROGRAM; run by the desktop workflow"]
fn real_network() {
    let program = PathBuf::from(std::env::var_os("BHRAM_PROGRAM").expect("BHRAM_PROGRAM"));
    let d = tempfile::tempdir().unwrap();
    let net = |first: bool| {
        let mut c = Command::new(&program);
        c.args(["devnet", "--nodes", &NODES.to_string(), "--epoch", "60", "--port", &API.to_string(), "--dir"]).arg(d.path());
        if first { c.arg("--prepare"); }
        c.stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap()
    };
    assert!(net(true).wait().unwrap().success());
    let one = d.path().join("devnet/node-1");
    let config = std::fs::read_to_string(one.join("config.toml")).unwrap();
    let peers: Vec<String> = config.split('"').filter(|t| t.contains("@127.0.0.1:")).map(String::from).collect();
    assert_eq!(peers.len(), NODES);
    let genesis = one.join("genesis.bhram");
    let running = Net(net(false));

    // First start: join, make a wallet, get test coins.
    let home = d.path().join("app");
    let mut c = start(&home, &program, &genesis);
    c.save(Settings { peers, ..c.settings.clone() }).unwrap();
    let (words, ask) = c.desk.words().unwrap();
    c.desk.check_words(&ask.map(|i| words[i].clone())).unwrap();
    c.desk.create(PW).unwrap();
    let v = until(&mut c, "joining", |v| v.node.phase == Phase::Synced && v.node.height > 0 && v.balance.is_some());
    assert_eq!(spendable(&v), Some(0));
    assert!(v.node.peers > 0, "{:?}", v.node);
    c.desk.faucet(link::FAUCET).unwrap();
    until(&mut c, "test coins", |v| spendable(v) == Some(link::FAUCET));

    // A payment becomes final and costs exactly amount and fee.
    let to = bhram_wallet::model::Protocol::address(&Bhram::new(Default::default()), &Secret::from_words(OTHER).unwrap()).unwrap();
    let p = send(&mut c, &to, "12.5");
    let v = until(&mut c, "a final payment", |v| state_of(v, &p.id) == Some(PaymentState::Final));
    let left = link::FAUCET - 12_500_000 - p.fee.0;
    assert_eq!(spendable(&v), Some(left));

    // The node is gone at the worst moment: pending, never lost, never
    // paid twice, also after the whole app starts again.
    let draft = c.prepare(&Act::Send { to: to.clone(), amount: "1".into() }).unwrap();
    c.runner.as_mut().unwrap().stop();
    let q = c.desk.confirm(&draft.draft).unwrap();
    assert_eq!(q.state, PaymentState::Pending);
    c.close();
    drop(c);
    let mut c = start(&home, &program, &genesis);
    c.desk.unlock(PW).unwrap();
    assert_eq!(state_of(&c.view(), &q.id), Some(PaymentState::Pending));
    let v = until(&mut c, "the pending payment", |v| state_of(v, &q.id) == Some(PaymentState::Final));
    let left = left - 1_000_000 - q.fee.0;
    assert_eq!(spendable(&v), Some(left));

    // The receiver sees the same money.
    let mut other = Desk::new(&d.path().join("other"), HttpChain::new(c.http.clone(), c.genesis_for_tests()), Bhram::new(c.genesis_for_tests()));
    other.restore_words(OTHER, PW).unwrap();
    other.sync().unwrap();
    let mut o = View::default();
    other.show(&mut o);
    assert_eq!(spendable(&o), Some(13_500_000));

    // A budget: the other wallet takes at most its limit, and stopping
    // brings the rest back.
    let act = Act::Budget { name: "Assistant".into(), to: to.clone(), limit: "2".into(), total: "6".into(),
        period_ms: 86_400_000, ends_ms: None, only: String::new() };
    let made = c.prepare(&act).unwrap();
    c.desk.confirm(&made.draft).unwrap();
    let v = until(&mut c, "the budget", |v| v.budgets.len() == 1);
    let left = left - 6_000_000 - made.fee.0;
    assert_eq!((v.budgets[0].name.as_str(), v.budgets[0].left, v.budgets[0].total), ("Assistant", Micro(2_000_000), Micro(6_000_000)));
    assert!(v.locks.is_empty());
    let me = v.wallet.address.clone().unwrap();
    other.watch(&me).unwrap();
    let mut o = View::default();
    other.show(&mut o);
    assert_eq!((o.locks.len(), o.locks[0].now), (1, Micro(2_000_000)));
    let draw = other.prepare(&Act::Claim { id: o.locks[0].id.clone() }).unwrap();
    other.confirm(&draw.draft).unwrap();
    let v = until(&mut c, "the program's payment", |v| v.budgets.first().is_some_and(|b| b.total.0 == 4_000_000));
    assert_eq!(v.budgets[0].left, Micro(0), "nothing more in this period");
    let stop = c.prepare(&Act::StopBudget { id: v.budgets[0].id.clone() }).unwrap();
    c.desk.confirm(&stop.draft).unwrap();
    let v = until(&mut c, "the budget's end", |v| v.budgets.is_empty());
    let left = left + 4_000_000 - stop.fee.0;
    assert_eq!(spendable(&v), Some(left));

    // Voting: no bond before the key is here; the node comes back with it.
    let bond = Act::Bond { amount: "50".into() };
    assert!(c.prepare(&bond).unwrap_err().contains("voting key"));
    assert!(c.vote_here("wrong wrong").is_err());
    std::thread::sleep(Duration::from_millis(1100));
    c.vote_here(PW).unwrap();
    let v = until(&mut c, "the node with its voting key", |v| v.node.phase == Phase::Synced && v.validator.as_ref().is_some_and(|x| x.here));
    assert_eq!(spendable(&v), Some(left));
    match c.prepare(&bond) {
        Ok(_) => {}
        Err(e) => assert!(e.contains("at least") || e.contains("You have"), "{e}"),
    }

    // Clean end: nothing of ours keeps running.
    let id = c.runner.as_ref().and_then(Runner::id).unwrap();
    c.close();
    assert!(rustix::process::test_kill_process(rustix::process::Pid::from_raw(id as i32).unwrap()).is_err());
    drop(running);
}
