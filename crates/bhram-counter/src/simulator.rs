//! `swtpm`, a complete TPM 2.0 in software, for tests: the commands on
//! the wire are the real ones, only the chip is not.
use crate::{Chip, Counter, Refused, Result};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

pub struct Tpm(Child, u16);
impl Drop for Tpm {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Wire(TcpStream);
impl Chip for Wire {
    fn ask(&mut self, command: &[u8]) -> std::result::Result<Vec<u8>, String> {
        let mut a = vec![0; 4096];
        self.0.write_all(command).map_err(|e| e.to_string())?;
        let n = self.0.read(&mut a).map_err(|e| e.to_string())?;
        a.truncate(n);
        Ok(a)
    }
}
impl Tpm {
    /// `state`: a folder for the chip's memory.
    ///
    /// # Panics
    /// If `swtpm` is not installed.
    #[allow(clippy::expect_used)]
    pub fn start(state: &Path) -> Tpm {
        std::fs::create_dir_all(state).expect("a folder for the chip");
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).expect("a free port").port();
        let c = Command::new("swtpm")
            .args(["socket", "--tpm2", "--flags", "not-need-init,startup-clear", "--tpmstate"])
            .arg(format!("dir={}", state.display()))
            .args(["--server", &format!("type=tcp,port={port},bindaddr=127.0.0.1")])
            .stdout(Stdio::null())
            .spawn()
            .expect("swtpm has to be installed for this test");
        Tpm(c, port)
    }
    pub fn port(&self) -> u16 {
        self.1
    }
    pub fn connect(port: u16) -> Result<Box<dyn Chip>> {
        for _ in 0..100 {
            if let Ok(s) = TcpStream::connect(("127.0.0.1", port)) {
                return Ok(Box::new(Wire(s)));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(Refused::NoChip)
    }
    pub fn counter(&self, file: impl Into<PathBuf>) -> Counter {
        let port = self.1;
        Counter { may_be_virtual: true, ..Counter::over(file, move || Self::connect(port)) }
    }
}
