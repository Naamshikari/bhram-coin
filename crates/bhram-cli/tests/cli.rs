//! The program as people run it, without a node.
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const G: &str = "0707070707070707070707070707070707070707070707070707070707070707";

fn run(dir: &Path, passwords: &str, args: &[&str], stdin: &str) -> Output {
    let pw = dir.join("pw");
    std::fs::write(&pw, passwords).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&pw, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    start(dir, &pw, args, stdin)
}
fn start(dir: &Path, pw: &Path, args: &[&str], stdin: &str) -> Output {
    // Nothing listens on port 9.
    let mut c = Command::new(env!("CARGO_BIN_EXE_bhram-wallet"))
        .args(["--dir", dir.join("w").to_str().unwrap(), "--node", "http://127.0.0.1:9", "--genesis", G, "--json",
            "--password-file", pw.to_str().unwrap()]).args(args)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    c.wait_with_output().unwrap()
}
fn json(o: &Output) -> serde_json::Value {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}
fn code(o: &Output) -> String {
    assert!(!o.status.success());
    serde_json::from_slice::<serde_json::Value>(&o.stderr).unwrap()["error"]["code"].as_str().unwrap().to_string()
}

#[test]
fn a_life_without_a_node() {
    let (d, e) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let pw = "tulip arcade 58 mill\n";
    let made = json(&run(d.path(), pw, &["create"], ""));
    let (address, words) = (made["address"].as_str().unwrap(), made["words"].as_str().unwrap());
    assert_eq!(code(&run(d.path(), pw, &["create"], "")), "WALLET_EXISTS");
    assert_eq!(code(&run(d.path(), "wrong password\n", &["balance"], "")), "WRONG_PASSWORD");
    assert_eq!(json(&run(d.path(), pw, &["info"], ""))["backed_up"], false);
    let w: Vec<&str> = words.split(' ').collect();
    json(&run(d.path(), pw, &["confirm-words", &format!("2={}", w[1]), &format!("11={}", w[10]), &format!("24={}", w[23])], ""));
    assert_eq!(json(&run(d.path(), pw, &["info"], ""))["backed_up"], true);
    assert_eq!(json(&run(d.path(), pw, &["balance"], ""))["available"], "0");
    assert_eq!(code(&run(d.path(), pw, &["sync"], "")), "OFFLINE");
    // No money, no node: refused, and nothing is left behind.
    assert!(!run(d.path(), pw, &["send", address, "1", "--yes"], "").status.success());
    assert_eq!(json(&run(d.path(), pw, &["payments"], "")).as_array().unwrap().len(), 0);

    let r = json(&run(d.path(), pw, &["request", "2.5", "--note", "tea"], ""));
    assert!(r.as_str().unwrap().contains("amount=2.5"));
    // The voting key is not the words and comes out as 64 hex characters.
    let o = run(d.path(), pw, &["validator-seed"], "");
    let seed = String::from_utf8(o.stdout).unwrap();
    assert!(seed.trim().len() == 64 && seed.trim().bytes().all(|b| b.is_ascii_hexdigit()));

    assert_eq!(json(&run(e.path(), pw, &["restore"], words))["address"], address);
    let f = tempfile::tempdir().unwrap();
    let file = d.path().join("backup");
    json(&run(d.path(), "tulip arcade 58 mill\nnine lamps 41 river\n", &["export", file.to_str().unwrap()], ""));
    let r = json(&run(f.path(), "nine lamps 41 river\ngreen anchor 7 boat\n", &["import", file.to_str().unwrap()], ""));
    assert_eq!((r["address"].as_str(), r["new_on_this_device"].as_bool()), (Some(address), Some(true)));

    let s = json(&run(d.path(), pw, &["words", "--needed", "2", "--total", "3"], ""));
    let two = format!("{}\n{}\n", s[2].as_str().unwrap(), s[0].as_str().unwrap());
    let g = tempfile::tempdir().unwrap();
    assert_eq!(json(&run(g.path(), pw, &["restore", "--shares"], &two))["address"], address);
}

#[test]
fn another_network_and_the_self_test() {
    let d = tempfile::tempdir().unwrap();
    json(&run(d.path(), "tulip arcade 58 mill\n", &["create"], ""));
    let o = Command::new(env!("CARGO_BIN_EXE_bhram-wallet"))
        .args(["--dir", d.path().join("w").to_str().unwrap(), "--genesis", &"01".repeat(32), "info"]).output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("another network"));
    assert_eq!(json(&run(d.path(), "", &["self-test"], "")).as_array().unwrap().len(), 6);
}

#[cfg(unix)]
#[test]
fn a_password_file_that_others_can_read_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let pw = d.path().join("open");
    std::fs::write(&pw, "tulip arcade 58 mill\n").unwrap();
    std::fs::set_permissions(&pw, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let o = start(d.path(), &pw, &["create"], "");
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("chmod 600"));
    assert!(!d.path().join("w").join("wallet.bhram").exists());
}

/// A crash must not write the words to the disk.
#[cfg(target_os = "linux")]
#[test]
fn the_memory_is_kept_off_the_disk() {
    let mut c = Command::new(env!("CARGO_BIN_EXE_bhram-wallet")).arg("secret-hash").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let all = std::fs::read_to_string(format!("/proc/{}/limits", c.id())).unwrap();
        let core: Vec<&str> = all.lines().find(|l| l.starts_with("Max core file size")).unwrap().split_whitespace().skip(4).take(2).collect();
        if core == ["0", "0"] { break; }
        assert!(std::time::Instant::now() < end, "{core:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(c.stdin.take());
    let _ = c.wait();
}
