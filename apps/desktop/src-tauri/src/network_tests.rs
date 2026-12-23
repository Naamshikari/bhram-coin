//! What a person does on the first day, with the real node program and no
//! other help: two computers, two wallets, a new network, payments both
//! ways. Runs on every system.
//!   BHRAM_PROGRAM=<path of bhram> cargo test first_day -- --ignored
use super::*;
use crate::desk::{ProgramAct, SafeStep};
use crate::feed::{Beat, What};
use bhram_wallet::Secret;
use std::time::Instant;

const PW: &str = "tulip arcade 58 mill";

/// The node: BHRAM_PROGRAM, else the one built into the same target folder,
/// else into the workspace's.
pub fn program() -> PathBuf {
    if let Some(p) = std::env::var_os("BHRAM_PROGRAM") {
        return p.into();
    }
    let name = format!("bhram{}", std::env::consts::EXE_SUFFIX);
    let kind = if cfg!(debug_assertions) { "debug" } else { "release" };
    // Cargo versions put a test at different depths below that folder.
    let here = std::env::current_exe().unwrap();
    let there = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target").join(kind).join(&name);
    here.ancestors().map(|d| d.join(&name)).chain([there]).find(|p| p.is_file()).expect("build it first: cargo build -p bhram-node")
}
fn start(dir: &Path) -> Core {
    start_with(dir, program())
}
fn start_with(dir: &Path, program: PathBuf) -> Core {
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
    // Whoever is invited sees which network it is, before anything is kept.
    let look = link::look(text.as_bytes()).unwrap();
    assert_eq!((Some(look.number), look.official, look.founders), (a.view().network_number, a.view().official, 1));
    assert!(look.began_ms > 0 && link::look(b"bhram-join:x.y").is_err());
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

/// Private money, the vault, a contract and its asset, as the screens ask
/// for them.
#[test]
#[ignore = "needs BHRAM_PROGRAM; run by the desktop workflow"]
fn every_part_works() {
    let d = tempfile::tempdir().unwrap();
    let mut a = start(d.path());
    let me = wallet(&mut a);
    // Nobody touches this window for longer than the lock allows.
    a.settings.lock_after_minutes = 0;
    a.found(PW).unwrap();
    until(&mut [&mut a], "the first blocks", |v| v[0].node.height > 0 && has(&v[0]).is_some());
    a.desk.faucet(link::FAUCET).unwrap();
    until(&mut [&mut a], "first coins", |v| has(&v[0]).is_some_and(|n| n >= link::FAUCET));
    /// Prepare, confirm, wait until it is final.
    #[track_caller]
    fn act(a: &mut Core, what: &str, act: Act) -> (Payment, View) {
        let begun = Instant::now();
        let d = a.prepare(&act).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(!d.says.lines.is_empty(), "{what}");
        let p = a.confirm(&d.draft).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = until(&mut [a], what, |v| state(&v[0], &p.id) == Some(PaymentState::Final));
        let look = Instant::now();
        a.tick();
        eprintln!("{what}: {} s; one look at everything takes {} ms", begun.elapsed().as_secs(), look.elapsed().as_millis());
        (p, v.into_iter().next().unwrap())
    }
    let hidden = |v: &View| v.hidden.as_ref().map_or(0, |h| h.balance.0);

    // In, across to a private address, and out again.
    let (_, _) = act(&mut a, "making private", Act::Hide { amount: "20".into() });
    let v = until(&mut [&mut a], "private money", |v| hidden(&v[0]) == 20_000_000);
    let to = v[0].hidden.as_ref().unwrap().address.clone();
    assert!(a.prepare(&Act::SendHidden { to: me.clone(), amount: "1".into() }).is_err(), "a public address is refused");
    let (sent, _) = act(&mut a, "a private payment", Act::SendHidden { to, amount: "3".into() });
    until(&mut [&mut a], "the private payment to come back", |v| hidden(&v[0]) == 20_000_000 - sent.fee.0);
    let (out, _) = act(&mut a, "making public", Act::Reveal { amount: "5".into() });
    until(&mut [&mut a], "public money", |v| hidden(&v[0]) == 15_000_000 - sent.fee.0 - out.fee.0);

    // The vault, with its recovery key in another wallet: filled twice, a
    // request, a change of mind; a request the recovery key refuses; and
    // everything moved with both keys, signed on two devices.
    let mut other = Desk::new(&d.path().join("other"), HttpChain::new(a.http.clone(), a.genesis), Bhram::new(a.genesis));
    other.restore(PW, Secret::generate().unwrap()).unwrap();
    other.sync().unwrap();
    let look = |k: &mut Money| { let _ = k.sync(); let mut v = View::default(); k.show(&mut v); v };
    let cold = look(&mut other).wallet.address.unwrap();
    let there = |a: &mut Core, k: &mut Money, what: &str, ok: &dyn Fn(&View) -> bool| {
        let end = Instant::now() + Duration::from_secs(120);
        loop {
            a.tick();
            let v = look(k);
            if ok(&v) { return v; }
            assert!(Instant::now() < end, "{what} did not happen: {v:#?}");
            std::thread::sleep(Duration::from_millis(300));
        }
    };
    let step = |vault: &str, step: SafeStep| Act::SafeMove { vault: vault.into(), step, to: String::new() };
    let fill = |amount: &str, to: &str| Act::SafeIn { vault: String::new(), amount: amount.into(), recovery: to.into() };
    assert!(!a.view().safe_rules);
    act(&mut a, "the vault's rules", Act::SafeRules);
    until(&mut [&mut a], "the vault's rules on the network", |v| v[0].safe_rules);
    assert!(a.prepare(&fill("4", &me)).unwrap_err().contains("another wallet"));
    act(&mut a, "filling the vault", fill("4", &cold));
    let v = until(&mut [&mut a], "the vault", |v| !v[0].safes.is_empty());
    let s = v[0].safes[0].clone();
    assert_eq!((s.amount, s.recovery.as_str(), s.stage, s.is_owner, s.is_recovery), (Micro(4_000_000), cold.as_str(), SafeStage::Quiet, true, false));
    act(&mut a, "more into the vault", Act::SafeIn { vault: s.id.clone(), amount: "2,5".into(), recovery: String::new() });
    until(&mut [&mut a], "more in the vault", |v| v[0].safes.first().is_some_and(|s| s.amount.0 == 6_500_000));
    let out = |vault: &str, amount: &str| Act::SafeOut { vault: vault.into(), amount: amount.into(), to: String::new() };
    assert!(a.prepare(&out(&s.id, "7")).unwrap_err().contains("does not hold that much"));
    // A second one: both are watched, each by its own number.
    act(&mut a, "a second vault", fill("1", &cold));
    let v = until(&mut [&mut a], "two vaults", |v| v[0].safes.len() == 2);
    let two = v[0].safes.iter().find(|x| x.id != s.id).unwrap().id.clone();
    let books: bhram_rpc::Supply = a.http.read("/v1/supply").unwrap();
    assert!(books.balanced && books.in_programs.0 >= 7_500_000, "{books:?}");
    let stage = |v: &View, id: &str| v.safes.iter().find(|x| x.id == id).map(|x| (x.stage, x.alarm));
    act(&mut a, "a request in the second", out(&two, "1"));
    until(&mut [&mut a], "the second one's alarm", |v| stage(&v[0], &two) == Some((SafeStage::Owner, true)) && stage(&v[0], &s.id) == Some((SafeStage::Quiet, false)));
    act(&mut a, "everything to the recovery wallet", step(&two, SafeStep::Rescue));
    // What the vault held is the recovery wallet's first money.
    let v = there(&mut a, &mut other, "the rescued coins", &|v| has(v) == Some(1_000_000));
    assert_eq!(stage(&v, &s.id), Some((SafeStage::Quiet, false)), "the recovery wallet finds the vault by itself");
    assert_ne!(stage(&a.view(), &two), Some((SafeStage::Owner, true)));

    act(&mut a, "a request", out(&s.id, "1"));
    let v = until(&mut [&mut a], "coins on their way out", |v| stage(&v[0], &s.id) == Some((SafeStage::Owner, true)));
    let l = v[0].safes.iter().find(|x| x.id == s.id).unwrap().leaving.clone().unwrap();
    assert!(l.to == me && l.to_me && l.asked_here && !l.over);
    assert!(a.prepare(&step(&s.id, SafeStep::Finish)).is_err(), "not before the day is over");
    act(&mut a, "a change of mind", step(&s.id, SafeStep::TakeBack));
    until(&mut [&mut a], "nothing leaving", |v| stage(&v[0], &s.id) == Some((SafeStage::Quiet, false)));
    act(&mut a, "a request again", out(&s.id, "6.5"));
    let v = there(&mut a, &mut other, "the alarm at the recovery wallet", &|v| stage(v, &s.id) == Some((SafeStage::Owner, true)));
    assert!(!v.safes.iter().find(|x| x.id == s.id).unwrap().leaving.as_ref().unwrap().asked_here);
    let no = other.prepare(&step(&s.id, SafeStep::Refuse)).unwrap();
    other.confirm(&no.draft).unwrap();
    until(&mut [&mut a], "the dispute", |v| stage(&v[0], &s.id) == Some((SafeStage::Dispute, false)));
    assert!(a.prepare(&out(&s.id, "1")).is_err(), "one key alone moves nothing now");

    let both = a.prepare(&Act::SafeMove { vault: s.id.clone(), step: SafeStep::Agree, to: me.clone() }).unwrap();
    let paid = a.confirm(&both.draft).unwrap();
    assert!(paid.joint_until_ms.is_some() && paid.state == PaymentState::Pending);
    let given = a.desk.joint_text(&paid.id).unwrap();
    assert!(given.sent.is_none() && given.parts.len() > 1 && given.parts.iter().all(|p| p.size > 20));
    let j = other.joint_look(&given.text).unwrap();
    assert_eq!((j.wanted, j.complete, j.expired), (true, false, false), "{j:?}");
    // The second signer reads who gets the coins and how many.
    assert!(j.says.lines.iter().any(|l| l.value == me) && j.says.lines.iter().any(|l| l.value.contains("6.5")), "{j:?}");
    assert!(other.joint_look("BHRAM-JOINT:AAAA").is_err());
    let sent = other.joint_sign(&given.text).unwrap().sent.expect("both have signed");
    assert_eq!(sent.id, paid.id);
    until(&mut [&mut a], "both keys' transaction", |v| state(&v[0], &paid.id) == Some(PaymentState::Final) && stage(&v[0], &s.id) == Some((SafeStage::Both, true)));

    // A ready contract: published, started, used; its asset sent on.
    let code = a.desk.template("loyalty").unwrap();
    let run = |act: ProgramAct| Act::Program { act };
    assert!(a.desk.code(&code.id).is_err(), "not published yet");
    act(&mut a, "publishing", run(ProgramAct::Publish { code: code.id.clone() }));
    let v = until(&mut [&mut a], "published code", |v| v[0].codes.iter().any(|c| c.0 == code.id));
    assert!(v[0].programs.is_empty(), "the vault is not listed as a contract of its own");
    act(&mut a, "starting", run(ProgramAct::Start { code: code.id.clone(), assets: vec![], values: vec![me.clone()], budget: String::new() }));
    let v = until(&mut [&mut a], "a contract", |v| v[0].programs.len() == 1);
    let shop = v[0].programs[0].clone();
    assert_eq!((shop.code.as_str(), shop.can_change), (code.id.as_str(), false));
    assert_eq!(a.desk.program(&shop.id).unwrap(), shop);
    act(&mut a, "making points", run(ProgramAct::Call { program: shop.id.clone(), name: "issue".into(), values: vec!["12.5".into(), me.clone()], budget: String::new(), slip_bps: 0 }));
    let v = until(&mut [&mut a], "points", |v| v[0].assets.len() == 1);
    let points = v[0].assets[0].clone();
    assert_eq!((points.symbol.as_str(), points.amount.as_str()), ("Points", "12.50"));
    act(&mut a, "sending points", run(ProgramAct::SendAsset { asset: points.id.clone(), amount: "2.5".into(), to: cold }));
    until(&mut [&mut a], "fewer points", |v| v[0].assets.first().is_some_and(|x| x.amount == "10.00"));
    a.close();
}

/// Seven keepers on seven computers with a chip each, a payer and a till,
/// as the screens ask for it; then a vote for the emergency lock.
#[cfg(unix)]
#[test]
#[ignore = "needs BHRAM_PROGRAM and swtpm; run by the desktop workflow"]
fn an_island() {
    use crate::desk::IslandAct;
    use bhram_counter::simulator::Tpm;
    const ISLAND: fn(IslandAct) -> Act = |act| Act::Island { act };
    let d = tempfile::tempdir().unwrap();
    // A validator may vote for the lock from the second epoch on: here
    // after a minute, not after a day.
    let quick = d.path().join("bhram");
    {
        use std::os::unix::fs::PermissionsExt;
        let real = std::fs::canonicalize(program()).unwrap();
        std::fs::write(&quick, format!("#!/bin/sh\n[ \"$1\" = genesis ] && exec '{0}' \"$@\" --epoch-seconds 60\nexec '{0}' \"$@\"\n", real.display())).unwrap();
        std::fs::set_permissions(&quick, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut a = start_with(&d.path().join("a"), quick);
    let me = wallet(&mut a);
    a.found(PW).unwrap();
    until(&mut [&mut a], "the first blocks", |v| v[0].node.height > 0 && has(&v[0]).is_some());
    a.desk.faucet(link::FAUCET).unwrap();
    until(&mut [&mut a], "first coins", |v| has(&v[0]).is_some_and(|n| n >= link::FAUCET));
    if !Path::new("/dev/tpmrm0").exists() {
        let no = a.desk.island_key(false).unwrap_err();
        assert!(no.contains("no security chip") && no.contains("cannot be a keeper"), "{no}");
    }

    let tpm = Tpm::start(&d.path().join("chips"));
    let genesis = a.genesis;
    let person = |name: &str, http: &Http| {
        let dir = d.path().join(name);
        let mut k = Desk::counting(&dir, tpm.counter(dir.join("keeper-counter.json")), HttpChain::new(http.clone(), genesis), Bhram::new(genesis));
        k.restore(PW, Secret::generate().unwrap()).unwrap();
        k
    };
    let view = |k: &Money| { let mut v = View::default(); k.show(&mut v); v };
    /// Until every one of them is final; the app's own part goes on.
    #[track_caller]
    fn settle(a: &mut Core, all: &mut [Money], what: &str, ids: &[String]) {
        let end = Instant::now() + Duration::from_secs(300);
        loop {
            a.tick();
            let done = all.iter_mut().zip(ids).map(|(k, id)| {
                let _ = k.sync();
                usize::from(k.payments().unwrap().iter().any(|p| p.id == *id && p.state == PaymentState::Final))
            }).sum::<usize>();
            if done == ids.len() { return; }
            assert!(Instant::now() < end, "{what}: only {done}");
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    let act = |k: &mut Money, act: Act| { let p = k.prepare(&act).unwrap(); k.confirm(&p.draft).unwrap().id };
    let mut keepers: Vec<Money> = (0..7).map(|n| person(&format!("k{n}"), &a.http)).collect();
    keepers.iter_mut().for_each(|k| k.sync().unwrap());
    for _ in 0..2 {
        let ids: Vec<String> = keepers.iter_mut().map(|k| k.faucet(link::FAUCET).unwrap().id).collect();
        settle(&mut a, &mut keepers, "coins for the keepers", &ids);
    }
    let keys: Vec<String> = keepers.iter_mut().map(|k| k.island_key(false).unwrap()).collect();
    assert_eq!(keepers[3].island_key(false).unwrap(), keys[3], "the same one again");
    let id = act(&mut keepers[0], ISLAND(IslandAct::Open { keepers: keys.join("\n"), bond: "100".into(), cap: "200".into(), fee: "0.1".into() }));
    settle(&mut a, &mut keepers[..1], "the island", &[id]);
    let island = view(&keepers[0]).island.unwrap().islands[0].id.clone();
    let ids: Vec<String> = keepers.iter_mut().enumerate()
        .map(|(n, k)| act(k, ISLAND(IslandAct::Join { island: island.clone(), seat: n as u8, approvals: String::new() }))).collect();
    settle(&mut a, &mut keepers, "the bonds", &ids);

    // The payer looks at the seven, and locks a note.
    let seen = a.desk.island_look(&island).unwrap();
    assert!(seen.open && !seen.approved && seen.seats.iter().zip(&keys).all(|(s, k)| s.keeper == *k), "{seen:?}");
    a.desk.island_approve(&island, true).unwrap();
    let p = a.prepare(&ISLAND(IslandAct::Lock { island: island.clone(), amount: "10".into(), fallback: false, minutes: 600 })).unwrap();
    let p = a.confirm(&p.draft).unwrap();
    until(&mut [&mut a], "the note", |v| state(&v[0], &p.id) == Some(PaymentState::Final) && v[0].island.as_ref().is_some_and(|i| i.notes.iter().any(|n| n.state == IslandNoteState::Ready)));

    let books: bhram_rpc::Supply = a.http.read("/v1/supply").unwrap();
    assert!(books.balanced && books.in_islands.0 >= 710_000_000, "{books:?}");

    // The till. From here on nobody can reach a node.
    let line = Http::default();
    line.point_at_own(a.runner.as_ref().unwrap().door().unwrap(), false);
    let mut till = person("till", &line);
    till.sync().unwrap();
    till.island_approve(&island, true).unwrap();
    keepers.iter_mut().for_each(|k| k.sync().unwrap());
    till.sync().unwrap();
    line.disconnect();
    a.http.disconnect();
    let ask = till.island_sell("10").unwrap();
    assert_eq!(a.desk.island_message(&ask.1.text).unwrap().amount, Some(Micro(10_000_000)));
    let paid = a.desk.island_pay(&ask.1.text, None).unwrap();
    let mut step = till.island_message(&paid.text).unwrap();
    let sale = step.sale.clone().unwrap();
    assert_eq!(sale.state, IslandSaleState::Waiting);
    // Another computer with a copy of keeper 0's folder, taken before its
    // vote, must not vote again.
    let old = d.path().join("k0-backup");
    std::fs::create_dir(&old).unwrap();
    for f in std::fs::read_dir(d.path().join("k0")).unwrap().flatten() { std::fs::copy(f.path(), old.join(f.file_name())).unwrap(); }
    for k in &mut keepers[..5] {
        let round = till.island_round(&sale.id).unwrap();
        let needs = k.island_message(&round.message.text).unwrap().reply.unwrap();
        let full = till.island_message(&needs.text).unwrap().reply.unwrap();
        let vote = k.island_message(&full.text).unwrap();
        assert_eq!(vote.step, IslandStepKind::Voted);
        step = till.island_message(&vote.reply.unwrap().text).unwrap();
    }
    let sale = step.sale.unwrap();
    assert_eq!((sale.state, sale.votes), (IslandSaleState::Final, 5));
    assert_eq!(till.at_risk(), Some((1, 0)), "not claimed yet");
    drop(keepers.remove(0));
    let mut copy = Desk::counting(&old, tpm.counter(old.join("keeper-counter.json")), HttpChain::new(line.clone(), genesis), Bhram::new(genesis));
    copy.unlock(PW).unwrap();
    let round = till.island_round(&sale.id).unwrap();
    let needs = copy.island_message(&round.message.text).unwrap().reply.unwrap();
    let full = till.island_message(&needs.text).unwrap().reply.unwrap();
    let no = copy.island_message(&full.text).unwrap_err();
    assert!(no.contains("older copy"), "{no}");

    // The only validator votes for the emergency lock. The app says so on
    // the next look, and the till claims as soon as it is connected.
    a.http.point_at_own(a.runner.as_ref().unwrap().door().unwrap(), false);
    let v = until(&mut [&mut a], "the second epoch", |v| v[0].network.as_ref().is_some_and(|n| n.epoch > 0));
    assert!(v[0].lock_warning.is_none());
    let at = v[0].validator.as_ref().unwrap().lock_at_ms.unwrap();
    assert!((47 * 3_600_000..=50 * 3_600_000).contains(&(at - SystemClock.now_ms())));
    assert!(a.lock_vote(PW, "lock", at).unwrap_err().contains("Type LOCK"));
    assert!(a.lock_vote("wrong wrong", "LOCK", at).is_err());
    std::thread::sleep(Duration::from_millis(1100));
    a.lock_vote(PW, "LOCK", at).unwrap();
    let v = until(&mut [&mut a], "the warning", |v| v[0].lock_warning.is_some());
    let w = v[0].lock_warning.clone().unwrap();
    assert_eq!((w.locks_ms, w.connected, w.unclaimed), (Some(at), true, Some(0)), "{w:?}");
    line.point_at_own(a.runner.as_ref().unwrap().door().unwrap(), false);
    let end = Instant::now() + Duration::from_secs(120);
    while view(&till).island.unwrap().sales[0].state != IslandSaleState::Paid {
        a.tick();
        let _ = till.sync();
        assert!(Instant::now() < end, "{:?}", view(&till).island);
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(has(&view(&till)).is_some_and(|n| n > 9_900_000 && n < 10_000_000), "the note paid the fee");
    assert_eq!(till.at_risk(), Some((0, 0)));
    // Out of reach, the warning stays.
    a.http.disconnect();
    a.tick();
    assert!(a.view().lock_warning.is_some_and(|w| !w.connected));
    assert_eq!(a.view().wallet.address, Some(me));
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
