use super::*;
use bhram_wallet::model::{Position, Submitted, TxFact};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A chain that holds notes for one wallet and remembers what was sent.
#[derive(Default)]
struct Toy {
    height: Cell<u64>,
    offline: Cell<bool>,
    notes: RefCell<Vec<NoteFact>>,
    history: RefCell<Vec<TxFact>>,
    sent: RefCell<Vec<Vec<u8>>>,
}
#[derive(Clone, Default)]
struct Toy2(Rc<Toy>);
impl Chain for Toy2 {
    async fn tip(&self, _: &mut String) -> bhram_wallet::Result<(u64, u64)> {
        if self.0.offline.get() { return Err(WalletError::Offline); }
        Ok((self.0.height.get(), 1))
    }
    async fn history(&self, _: &mut String, _: &str, after: u64) -> bhram_wallet::Result<Vec<TxFact>> {
        Ok(self.0.history.borrow().iter().filter(|t| t.height > after).cloned().collect())
    }
    async fn reported_notes(&self, _: &str) -> bhram_wallet::Result<Vec<NoteFact>> { Ok(self.0.notes.borrow().clone()) }
    async fn prove_notes(&self, _: &mut String, _: &str, ids: &[Id]) -> bhram_wallet::Result<Vec<NoteFact>> {
        Ok(self.0.notes.borrow().iter().filter(|n| ids.contains(&n.id)).cloned().collect())
    }
    async fn positions(&self, _: &str) -> bhram_wallet::Result<Vec<Position>> { Ok(vec![]) }
    async fn faucet_turn(&self, _: &str) -> bhram_wallet::Result<u64> { Ok(0) }
    async fn absent(&self, _: &mut String, _: Id, _: u64, _: u64) -> bhram_wallet::Result<bool> { Ok(false) }
    async fn submit(&self, bytes: &[u8]) -> Submitted {
        if self.0.offline.get() { return Submitted::NoAnswer; }
        self.0.sent.borrow_mut().push(bytes.to_vec());
        Submitted::Taken
    }
}

const PW: &str = "tulip arcade 58 mill";
const OTHER: &str = "legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth title";

fn rules() -> Bhram { Bhram::new(bhram_core::GenesisHash([7; 32])) }
fn desk(dir: &Path) -> (Desk<Toy2>, Toy2) {
    let t = Toy2::default();
    t.0.height.set(1);
    (Desk::new(dir, t.clone(), rules()), t)
}
fn make(d: &mut Desk<Toy2>) -> Vec<String> {
    let (words, ask) = d.words().unwrap();
    d.check_words(&ask.map(|i| words[i].to_uppercase() + " ")).unwrap();
    d.create(PW).unwrap();
    words
}
fn state(d: &Desk<Toy2>) -> View { let mut v = View::default(); d.show(&mut v); v }
fn fund(d: &mut Desk<Toy2>, t: &Toy2, micro: u64) {
    let h = t.0.height.get() + 1;
    t.0.height.set(h);
    let note = NoteFact { id: Id([h as u8; 32]), value: micro, height: h, lock: None, owner: None, proven: true };
    t.0.history.borrow_mut().push(TxFact { id: Id([h as u8 + 100; 32]), height: h, time_ms: h, kind: "transfer".into(),
        spent: vec![], contracts: vec![], created: vec![note.clone()], received: 0, sent: 0, private_received: 0, private_sent: 0, fee: 1000, with: vec!["bhr1sender".into()] });
    t.0.notes.borrow_mut().push(note);
    d.sync().unwrap();
}
fn someone() -> String {
    bhram_wallet::model::Protocol::address(&rules(), &Secret::from_words(OTHER).unwrap()).unwrap()
}

#[test]
fn nothing_is_saved_until_the_words_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, _) = desk(dir.path());
    let (words, ask) = d.words().unwrap();
    assert_eq!(words.len(), 24);
    assert!(ask[0] < ask[1] && ask[1] < ask[2] && ask[2] < 24);
    assert!(d.create(PW).unwrap_err().contains("Check the three words"));
    let wrong = [words[ask[0]].clone(), "zebra".into(), words[ask[2]].clone()];
    assert!(d.check_words(&wrong).unwrap_err().starts_with(&format!("Word {} ", ask[1] + 1)));
    assert!(d.create(PW).is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "closing now loses nothing");
    // A refused password keeps the same words.
    d.check_words(&ask.map(|i| words[i].clone())).unwrap();
    assert!(d.create("short").is_err());
    d.create(PW).unwrap();
    assert_eq!(d.reveal(PW).unwrap(), words);
    assert!(d.reveal("wrong wrong").is_err());
    let v = state(&d);
    assert_eq!(v.wallet.state, WalletState::Open);
    assert!(v.balance.is_none(), "unknown until checked, never a made-up zero");
}

#[test]
fn lock_open_restart_and_wrong_password() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, _) = desk(dir.path());
    assert_eq!(state(&d).wallet.state, WalletState::None);
    make(&mut d);
    let me = state(&d).wallet.address;
    d.lock();
    assert_eq!(state(&d).wallet.state, WalletState::Locked);
    assert!(d.words().is_err(), "a new wallet never replaces one that is here");
    let (mut again, _) = desk(dir.path());
    assert_eq!(again.unlock("wrong wrong").unwrap_err(), "Wrong password.");
    assert_eq!(state(&again).wallet.state, WalletState::Locked);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    again.unlock(PW).unwrap();
    assert_eq!(state(&again).wallet.address, me);
}

#[test]
fn a_damaged_wallet_file_is_never_shown_as_no_wallet() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(Files::new(dir.path()).wallet_path(), b"half").unwrap();
    let (d, _) = desk(dir.path());
    assert_eq!(state(&d).wallet.state, WalletState::Locked);
}

#[test]
fn restoring_sets_the_old_wallet_aside_and_a_failure_puts_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, _) = desk(dir.path());
    make(&mut d);
    let first = state(&d).wallet.address;
    d.lock();
    assert!(d.restore_words("one two three", PW).is_err());
    assert!(d.restore_words(OTHER, "short").is_err());
    assert_eq!(state(&d).wallet.state, WalletState::Locked, "still here");
    d.restore_words(OTHER, PW).unwrap();
    assert_eq!(state(&d).wallet.address.as_deref(), Some(someone().as_str()));
    let aside = std::fs::read_dir(dir.path()).unwrap().flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("wallet-set-aside-")).unwrap();
    let old = tempfile::tempdir().unwrap();
    std::fs::copy(aside.path().join("wallet.bhram"), Files::new(old.path()).wallet_path()).unwrap();
    let (mut o, _) = desk(old.path());
    o.unlock(PW).unwrap();
    assert_eq!(state(&o).wallet.address, first);
    // And back again, with all that belongs to it.
    std::fs::write(aside.path().join("phone.bhram"), b"cash of the first").unwrap();
    d.lock();
    let others = state(&d).wallet.others;
    assert_eq!((others.len(), Some(others[0].address.clone())), (1, first.clone()));
    assert!(d.switch("../elsewhere").is_err());
    d.switch(&others[0].name).unwrap();
    assert!(dir.path().join("phone.bhram").exists());
    d.unlock(PW).unwrap();
    assert_eq!(state(&d).wallet.address, first);
    d.lock();
    assert_eq!(state(&d).wallet.others[0].address, someone(), "the other one waits now");
}

#[test]
fn split_backup_and_file_backup_bring_the_same_wallet_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, _) = desk(dir.path());
    make(&mut d);
    let me = state(&d).wallet.address;
    let parts = d.split(PW, 2, 3).unwrap();
    assert_eq!(parts.len(), 3);
    let file = d.backup(PW).unwrap();
    let a = tempfile::tempdir().unwrap();
    let (mut x, _) = desk(a.path());
    assert!(x.restore_parts(&parts[..1], PW).is_err());
    x.restore_parts(&[parts[2].clone(), parts[0].clone()], PW).unwrap();
    assert_eq!(state(&x).wallet.address, me);
    let b = tempfile::tempdir().unwrap();
    let (mut y, _) = desk(b.path());
    assert!(y.import(&file, "wrong wrong", "nine lamps 41 river").is_err());
    assert_eq!(state(&y).wallet.state, WalletState::None);
    assert!(y.import(&file, PW, "password12").is_err(), "a common password for this computer");
    y.import(&file, PW, "nine lamps 41 river").unwrap();
    y.lock();
    assert!(y.unlock(PW).is_err());
    y.unlock("nine lamps 41 river").unwrap();
    assert_eq!(state(&y).wallet.address, me);
}

#[test]
fn a_payment_with_a_lost_answer_is_pending_and_only_sent_again_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, t) = desk(dir.path());
    make(&mut d);
    fund(&mut d, &t, 100_000_000);
    assert_eq!(state(&d).balance.unwrap().spendable, Micro(100_000_000));
    let act = Act::Send { to: someone(), amount: "12,5".into() };
    let p = d.prepare(&act).unwrap();
    assert_eq!((p.amount, p.left.0), (Micro(12_500_000), 100_000_000 - p.total.0));
    assert!(p.says.lines.iter().any(|l| l.value.replace(' ', "").contains(&someone())), "{:?}", p.says);
    t.0.offline.set(true);
    let sent = d.confirm(&p.draft).unwrap();
    assert_eq!((sent.state, p.total.0), (PaymentState::Pending, 12_500_000 + sent.fee.0));
    // The same button again gives the same payment.
    assert_eq!(d.confirm(&p.draft).unwrap().id, sent.id);
    drop(d);
    // Restart, connection back: the identical bytes go out, nothing else.
    t.0.offline.set(false);
    let mut d = Desk::new(dir.path(), t.clone(), rules());
    d.unlock(PW).unwrap();
    assert_eq!(d.payments().unwrap()[0].id, sent.id);
    std::thread::sleep(std::time::Duration::from_millis(4100));
    d.sync().unwrap();
    let raws = t.0.sent.borrow().clone();
    assert!(!raws.is_empty() && raws.iter().all(|r| *r == raws[0]), "{}", raws.len());
}

#[test]
fn refusals_say_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, t) = desk(dir.path());
    make(&mut d);
    fund(&mut d, &t, 5_000_000);
    let mut why = |to: &str, amount: &str| d.prepare(&Act::Send { to: to.into(), amount: amount.into() }).unwrap_err();
    assert!(why("bhr1nonsense", "1").contains("not a BHRAM address"));
    assert!(why("bhram:x", "1").contains("payment request"));
    for bad in ["", "0", "-1", "1e3", "1.0000001", "one", "é"] {
        assert!(why(&someone(), bad).contains("above zero"), "{bad}");
    }
    for unclear in ["1,250", "1,250,000"] {
        assert!(why(&someone(), unclear).contains("above zero") || why(&someone(), unclear).contains("without commas"));
    }
    assert!(why(&someone(), "5").contains("including the fee"));
    let all = d.prepare(&Act::Send { to: someone(), amount: "max".into() }).unwrap();
    assert_eq!((all.left, all.total), (Micro(0), Micro(5_000_000)));
}

#[test]
fn a_payment_link_fills_in_the_amount() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, t) = desk(dir.path());
    make(&mut d);
    fund(&mut d, &t, 5_000_000);
    let link = PaymentRequest { address: someone(), network: bhram_wallet::network::link_name(rules().genesis()), amount: Some(2_000_000), note: None }
        .to_text().unwrap();
    assert_eq!(d.prepare(&Act::Send { to: link.clone(), amount: String::new() }).unwrap().amount, Micro(2_000_000));
    assert_eq!(d.prepare(&Act::Send { to: link.clone(), amount: "2".into() }).unwrap().amount, Micro(2_000_000));
    for other in ["3", "max"] {
        assert!(d.prepare(&Act::Send { to: link.clone(), amount: other.into() }).unwrap_err().contains("The link asks for 2 BHRAM"));
    }
    // Another network with the same name is still another network.
    let twin = PaymentRequest { address: someone(), network: bhram_wallet::network::link_name(&bhram_core::GenesisHash([8; 32])), amount: None, note: None };
    assert!(d.prepare(&Act::Send { to: twin.to_text().unwrap(), amount: "1".into() }).is_err());
    let (uri, side, dark) = d.receive_code("2").unwrap();
    assert!(uri.starts_with("bhram:bhr1") && side >= 21 && dark.starts_with("M0 0h1v1h-1z"));
    assert!(d.receive_code("abc").is_err());
}

#[test]
fn the_window_sends_actions_in_this_shape() {
    for j in [
        r#"{"do":"send","to":"a","amount":"1"}"#, r#"{"do":"unbond"}"#, r#"{"do":"lock","to":"","amount":"1","untilMs":5}"#,
        r#"{"do":"claim","id":"x"}"#, r#"{"do":"cancel","payment":"x"}"#, r#"{"do":"unstake","position":"x"}"#,
        r#"{"do":"budget","name":"n","to":"a","limit":"1","total":"2","periodMs":60000,"endsMs":null,"only":""}"#, r#"{"do":"stopbudget","id":"x"}"#,
    ] {
        serde_json::from_str::<Act>(j).unwrap();
    }
}

#[test]
fn a_budget_is_checked_before_it_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let (mut d, t) = desk(dir.path());
    make(&mut d);
    fund(&mut d, &t, 100_000_000);
    let me = state(&d).wallet.address.unwrap();
    let b = |to: &str, limit: &str, total: &str, ends_ms, only: &str| Act::Budget {
        name: "Assistant".into(), to: to.into(), limit: limit.into(), total: total.into(), period_ms: 86_400_000, ends_ms, only: only.into() };
    assert!(d.prepare(&b(&me, "1", "5", None, "")).unwrap_err().contains("your own address"));
    assert!(d.prepare(&b(&someone(), "6", "5", None, "")).unwrap_err().contains("at least as much"));
    assert!(d.prepare(&b(&someone(), "1", "5", Some(1), "")).unwrap_err().contains("future"));
    assert!(d.prepare(&b(&someone(), "1", "5", None, "bhr1x")).unwrap_err().contains("not a BHRAM address"));
    assert!(d.prepare(&b(&someone(), "1", "500", None, "")).is_err());
    let p = d.prepare(&b(&someone(), "1", "5", None, &me)).unwrap();
    assert_eq!(p.amount, Micro(5_000_000));
    assert_eq!(d.confirm(&p.draft).unwrap().fee.0, p.total.0 - 5_000_000);
    assert!(d.prepare(&Act::StopBudget { id: "00".repeat(32) }).is_err());
}
