//! What a person does on the first day, with the real node program and no
//! other help: two computers, two wallets, a new network, payments both
//! ways. Runs on every system.
//!   BHRAM_PROGRAM=<path of bhram> cargo test first_day -- --ignored
use super::*;
use crate::feed::{Beat, What};
use std::time::Instant;

const PW: &str = "correct horse";

fn start(dir: &Path) -> Core {
    let program = PathBuf::from(std::env::var_os("BHRAM_PROGRAM").expect("BHRAM_PROGRAM"));
    Core::new(dir, Some(program), None, UpdateView::default(), Box::new(|_| {}), Live::new(Box::new(|_| {}))).unwrap()
}
fn wallet(c: &mut Core) -> String {
    let (words, ask) = c.desk.words().unwrap();
    c.desk.check_words(&ask.map(|i| words[i].clone())).unwrap();
    c.desk.create(PW).unwrap();
    c.view().wallet.address.unwrap()
}
#[track_caller]
fn until(all: &mut [&mut Core], what: &str, ok: impl Fn(&[View]) -> bool) -> Vec<View> {
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        all.iter_mut().for_each(|c| c.tick());
        let v: Vec<View> = all.iter().map(|c| c.view()).collect();
        if ok(&v) { return v; }
        assert!(Instant::now() < end, "{what} did not happen: {v:#?}");
        std::thread::sleep(Duration::from_millis(250));
    }
}
fn has(v: &View) -> Option<u64> { v.balance.as_ref().map(|b| b.spendable.0) }
fn state(v: &View, id: &str) -> Option<PaymentState> { v.payments.iter().find(|p| p.id == id).map(|p| p.state) }
fn pay(c: &mut Core, to: &str, amount: &str) -> Payment {
    let d = c.prepare(&Act::Send { to: to.into(), amount: amount.into() }).unwrap();
    c.confirm(&d.draft).unwrap()
}

#[test]
#[ignore = "needs BHRAM_PROGRAM; run by the desktop workflow"]
fn first_day() {
    let d = tempfile::tempdir().unwrap();
    let (home_a, home_b) = (d.path().join("Ä computer"), d.path().join("b"));
    let (mut a, mut b) = (start(&home_a), start(&home_b));
    assert_eq!(a.view().node.phase, Phase::Nonet);
    let (addr_a, addr_b) = (wallet(&mut a), wallet(&mut b));
    assert!(a.invite().is_err());

    // A wrong password changes nothing.
    assert!(a.found("wrong wrong").is_err());
    assert_eq!(a.view().node.phase, Phase::Nonet);
    a.found(PW).unwrap();
    assert!(a.found(PW).is_err(), "only once");
    let v = until(&mut [&mut a], "the first blocks", |v| v[0].node.phase == Phase::Synced && v[0].node.height > 0 && v[0].node.address.is_some() && has(&v[0]).is_some());
    assert!(v[0].node.helping && v[0].validator.as_ref().is_some_and(|x| x.here), "{:?}", v[0].validator);

    // The invitation survives a mail program's line breaks.
    let text = a.invite().unwrap();
    let broken: String = text.chars().enumerate().flat_map(|(i, c)| if i % 70 == 69 { vec!['\r', '\n', c] } else { vec![c] }).collect();
    assert!(b.join(&broken.as_bytes()[..900], PW).is_err());
    assert!(b.join(broken.as_bytes(), "wrong wrong").is_err());
    assert!(b.settings.peers.is_empty());
    b.join(broken.as_bytes(), PW).unwrap();
    assert_eq!(b.view().wallet.state, WalletState::Open);
    until(&mut [&mut a, &mut b], "joining", |v| v[1].node.phase == Phase::Synced && v[1].node.peers > 0 && v[1].node.height > 0 && has(&v[1]).is_some());

    // First coins, a payment there and one back.
    a.desk.faucet(link::FAUCET).unwrap();
    until(&mut [&mut a, &mut b], "first coins", |v| has(&v[0]).is_some_and(|n| n >= link::FAUCET));
    let p = pay(&mut a, &addr_b, "12.5");
    until(&mut [&mut a, &mut b], "the payment", |v| state(&v[0], &p.id) == Some(PaymentState::Final) && has(&v[1]) == Some(12_500_000));
    // The window can draw what really happened to it, in order.
    let end = Instant::now() + Duration::from_secs(20);
    let way = loop {
        let w = a.live.steps(&p.id);
        if w.last().is_some_and(|s| matches!(s.what, What::Final { .. })) { break w; }
        assert!(Instant::now() < end, "{w:?}");
        std::thread::sleep(Duration::from_millis(200));
    };
    let at = |f: fn(&What) -> bool| way.iter().position(|s| f(&s.what)).unwrap_or_else(|| panic!("a step is missing: {way:?}"));
    let order = [at(|w| *w == What::Signed), at(|w| matches!(w, What::Handed { .. })), at(|w| matches!(w, What::Included { .. })),
        at(|w| matches!(w, What::Vote { stage: 2, mine: true, .. })), at(|w| matches!(w, What::Passed { .. })), at(|w| matches!(w, What::Final { .. }))];
    assert!(order.is_sorted() && way[0].what == What::Signed, "{way:?}");
    assert!(a.live.pulses().iter().any(|p| matches!(p.what, Beat::Joined { .. })) && a.live.pulses().iter().any(|p| matches!(p.what, Beat::Block { .. })));
    let q = pay(&mut b, &addr_a, "2");
    until(&mut [&mut a, &mut b], "the payment back", |v| {
        state(&v[1], &q.id) == Some(PaymentState::Final) && has(&v[1]) == Some(10_500_000 - q.fee.0) && state(&v[0], &q.id) == Some(PaymentState::Final)
    });

    // The first computer is off: nothing is approved, nothing is lost.
    a.close();
    drop(a);
    let r = pay(&mut b, &addr_a, "1");
    let v = until(&mut [&mut b], "noticing", |v| v[0].node.phase != Phase::Synced);
    assert_eq!(state(&v[0], &r.id), Some(PaymentState::Pending));
    let mut a = start(&home_a);
    a.desk.unlock(PW).unwrap();
    until(&mut [&mut a, &mut b], "the waiting payment", |v| state(&v[1], &r.id) == Some(PaymentState::Final));

    // Removed with everything but the wallet, then used on a network of
    // its own: the same address, and nothing left of the old one.
    b.close();
    drop(b);
    std::fs::remove_dir_all(home_b.join("node")).unwrap();
    std::fs::remove_file(home_b.join("settings.json")).unwrap();
    let mut b = start(&home_b);
    b.desk.unlock(PW).unwrap();
    b.found(PW).unwrap();
    let v = until(&mut [&mut b], "a second network", |v| v[0].node.height > 0 && has(&v[0]).is_some());
    assert_eq!((has(&v[0]), v[0].wallet.address.as_deref()), (Some(0), Some(addr_b.as_str())));
    b.close();
    a.close();
}

/// The node program that ships must carry every part the window offers.
/// Run before a release: a screen is not enough.
#[test]
#[ignore = "needs BHRAM_PROGRAM; run by the desktop workflow for a release"]
fn every_part_is_in_a_new_network() {
    let d = tempfile::tempdir().unwrap();
    let mut c = start(d.path());
    wallet(&mut c);
    c.found(PW).unwrap();
    assert_eq!(c.view().ready, READY);
    c.close();
}
