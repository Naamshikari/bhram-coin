use super::*;
use std::time::{Duration, Instant};

const PW: &str = "tulip arcade 58 mill";

fn core(dir: &Path) -> Core {
    Core::new(dir, None, None, UpdateView::default(), Box::new(|_| ()), Live::new(Box::new(|_| ()))).unwrap()
}

#[test]
fn a_node_that_never_answers_does_not_keep_the_wallet_open() {
    let d = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    let (ready, is_ready) = std::sync::mpsc::channel();
    let dir = d.path().to_path_buf();
    // The core never leaves its thread, as in the app.
    let worker = std::thread::spawn(move || {
        let mut c = core(&dir);
        let (words, ask_for) = c.desk.words().unwrap();
        c.desk.check_words(&ask_for.map(|i| words[i].clone())).unwrap();
        c.desk.create(PW).unwrap();
        c.http.point_at(&crate::node::tests::silent(), None);
        ready.send(c.signals()).unwrap();
        work(c, rx);
    });
    let signals = is_ready.recv().unwrap();
    // The worker waits for the node; whoever presses Lock does not.
    tx.send(Box::new(|c| assert!(c.http.read::<bhram_rpc::Status>("/v1/status").is_none()))).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let began = Instant::now();
    lock_now(&tx, &signals).unwrap();
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    assert!(ask(&tx, |c| c.view().wallet.address.is_none() && c.desk.unlock(PW).is_ok()).unwrap(), "locked, and it opens again");
    drop(tx);
    worker.join().unwrap();
}

#[test]
fn nothing_goes_around_the_chosen_connection() {
    let d = tempfile::tempdir().unwrap();
    let mut c = core(d.path());
    assert!(c.may_go_direct());
    for route in [Route::Tor, Route::Nym, Route::Proxy] {
        c.settings.route = route;
        assert!(!c.may_go_direct(), "{route:?}");
    }
    drop(c);
    // A choice that cannot be read may have been Tor.
    let file = Store::new(d.path());
    file.save(&Settings::default()).unwrap();
    let path = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.path())
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("settings"))).unwrap();
    std::fs::write(path, b"{ torn").unwrap();
    assert!(!core(d.path()).may_go_direct());
}
