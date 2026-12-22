//! Against `swtpm`, a complete TPM 2.0 in software: the commands on the
//! wire are the real ones, only the chip is not.
#![cfg(unix)]
use bhram_counter::{Chip, Counter, Refused};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Tpm(Child, u16);
impl Drop for Tpm {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Wire(TcpStream);
impl Chip for Wire {
    fn ask(&mut self, command: &[u8]) -> Result<Vec<u8>, String> {
        let mut a = vec![0; 4096];
        self.0.write_all(command).map_err(|e| e.to_string())?;
        let n = self.0.read(&mut a).map_err(|e| e.to_string())?;
        a.truncate(n);
        Ok(a)
    }
}
fn connect(port: u16) -> Result<Box<dyn Chip>, Refused> {
    for _ in 0..100 {
        if let Ok(s) = TcpStream::connect(("127.0.0.1", port)) {
            return Ok(Box::new(Wire(s)));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(Refused::NoChip)
}
fn tpm(state: &Path) -> Tpm {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::create_dir_all(state).unwrap();
    let c = Command::new("swtpm")
        .args(["socket", "--tpm2", "--flags", "not-need-init,startup-clear", "--tpmstate"])
        .arg(format!("dir={}", state.display()))
        .args(["--server", &format!("type=tcp,port={port},bindaddr=127.0.0.1")])
        .stdout(Stdio::null())
        .spawn()
        .expect("install swtpm");
    Tpm(c, port)
}
fn counter(file: &Path, t: &Tpm) -> Counter {
    let port = t.1;
    Counter::over(file, move || connect(port)).simulated()
}

#[test]
#[ignore = "needs swtpm"]
fn a_restored_file_does_not_turn_the_number_back() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("keeper-counter.json");
    let t = tpm(&d.path().join("chip"));
    let port = t.1;
    assert_eq!(Counter::over(&file, move || connect(port)).get(), Err(Refused::Virtual));
    assert!(!file.exists());
    let c = counter(&file, &t);
    let first = c.get().unwrap();
    assert!(first >= 1 << 40, "never near a journal's own count");
    assert_eq!(c.get(), Ok(first));
    let backup = std::fs::read(&file).unwrap();
    for n in 1..=20 {
        c.set(first + n).unwrap();
    }
    std::fs::write(&file, backup).unwrap();
    assert_eq!(counter(&file, &t).get(), Ok(first + 20));

    // The computer was off; the chip remembers.
    drop(t);
    let t = tpm(&d.path().join("chip"));
    assert_eq!(counter(&file, &t).get(), Ok(first + 20));

    // The file is lost, or the chip was cleared: another number, never an
    // old one. The keeper ends and a new key begins.
    let other = d.path().join("other.json");
    let second = counter(&other, &t).get().unwrap();
    assert_ne!(second, first);
    drop(t);
    std::fs::remove_dir_all(d.path().join("chip")).unwrap();
    let t = tpm(&d.path().join("chip"));
    assert!(counter(&file, &t).set(5).is_err());
    let third = counter(&file, &t).get().unwrap();
    assert!(third != first + 20 && third != first);

    // Damaged is not missing, and somebody else's password is not ours.
    let good = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, "{}").unwrap();
    assert!(matches!(counter(&file, &t).get(), Err(Refused::File(_))));
    let at = good.find("password").unwrap() + 11;
    let mut wrong = good.into_bytes();
    wrong[at] = if wrong[at] == b'0' { b'1' } else { b'0' };
    std::fs::write(&file, wrong).unwrap();
    assert!(counter(&file, &t).get().is_err() && counter(&file, &t).set(1).is_err());
}

#[test]
#[ignore = "needs swtpm"]
fn an_owner_password_or_a_full_chip_is_said() {
    let d = tempfile::tempdir().unwrap();
    let t = tpm(&d.path().join("chip"));
    // Fill its memory; every counter still answers afterwards.
    let mut made = Vec::new();
    let full = loop {
        let c = counter(&d.path().join(format!("{}.json", made.len())), &t);
        match c.get() {
            Ok(n) => made.push((c, n)),
            Err(e) => break e,
        }
        assert!(made.len() < 5000);
    };
    assert!(matches!(full, Refused::Chip(_)), "{full:?}");
    assert!(!made.is_empty() && made.iter().all(|(c, n)| c.get() == Ok(*n)));

    let d = tempfile::tempdir().unwrap();
    let t = tpm(&d.path().join("chip"));
    // HierarchyChangeAuth(owner, "x")
    let mut c = connect(t.1).unwrap();
    let cmd = [0x80u8, 2, 0, 0, 0, 30, 0, 0, 1, 0x29, 0x40, 0, 0, 1, 0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 0, 0, 0, 0, 1, b'x'];
    assert_eq!(c.ask(&cmd).unwrap()[6..10], [0; 4]);
    drop(c);
    assert_eq!(counter(&d.path().join("c.json"), &t).get(), Err(Refused::Owned));
}

#[test]
fn a_simulator_is_refused_in_the_real_app() {
    // This computer has no chip, a virtual one, or a real one.
    let d = tempfile::tempdir().unwrap();
    let c = Counter::new(d.path().join("none").join("c.json"));
    if !Path::new("/dev/tpmrm0").exists() {
        assert_eq!(c.get(), Err(Refused::NoChip));
        assert_eq!(c.set(1), Err(Refused::NoChip));
        assert!(!d.path().join("none").exists());
    }
}
