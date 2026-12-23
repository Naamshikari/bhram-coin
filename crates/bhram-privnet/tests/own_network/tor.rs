//! Real Tor, small and private: three directory authorities and five more
//! relays (the `tor` program) on this computer. Needs `tor`, `tor-gencert`
//! and the addresses 10.10.0.1 to 10.17.0.1 of `enter.sh`.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const RELAYS: usize = 8;
const AUTHORITIES: usize = 3;

pub struct Net {
    dir: PathBuf,
    pub relays: Vec<Child>,
}
/// Not 127.x: Tor ignores `OutboundBindAddress` there, so all relays would
/// seem to come from one address, and they close such connections.
fn at(i: usize) -> String {
    format!("10.{}.0.1", 10 + i)
}
fn word(file: PathBuf, n: usize) -> String {
    std::fs::read_to_string(file).unwrap().split_whitespace().nth(n).unwrap().into()
}
impl Net {
    pub fn start(dir: &Path) -> Self {
        use std::os::unix::fs::DirBuilderExt;
        let mut v3 = vec![];
        let mut known = vec![];
        for i in 0..RELAYS {
            let d = dir.join(i.to_string());
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d.join("keys")).unwrap();
            if i < AUTHORITIES {
                let mut c = Command::new("tor-gencert")
                    .args(["--create-identity-key", "-m", "12", "--passphrase-fd", "0"])
                    .args(["-a", &format!("{}:7000", at(i)), "-i", "authority_identity_key"])
                    .args(["-s", "authority_signing_key", "-c", "authority_certificate"])
                    .current_dir(d.join("keys"))
                    .stdin(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                c.stdin.take().unwrap().write_all(b"x\n").unwrap();
                assert!(c.wait().unwrap().success());
                let cert = std::fs::read_to_string(d.join("keys/authority_certificate")).unwrap();
                let id = cert.lines().find_map(|l| l.strip_prefix("fingerprint ")).unwrap();
                v3.push(id.to_string());
            }
            let ok = Command::new("tor")
                .args(["--list-fingerprint", "--ignore-missing-torrc", "-f", "/nonexistent"])
                .args(["--ORPort", "1", "--Nickname", &format!("n{i}"), "--DataDirectory"])
                .arg(&d)
                .args(["--DirAuthority", &format!("x {}:1 {}", at(i), "F".repeat(40))])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(ok.success());
            if i < AUTHORITIES {
                let id = word(d.join("fingerprint"), 1);
                let (a, v) = (at(i), &v3[i]);
                known.push(format!("DirAuthority n{i} orport=5000 no-v2 v3ident={v} {a}:7000 {id}\n"));
            }
        }
        let relays = (0..RELAYS).map(|i| {
            let (d, a) = (dir.join(i.to_string()), at(i));
            let dd = d.display();
            let level = if std::env::var_os("BHRAM_TEST_LOG").is_some() { "info" } else { "notice" };
            let mut c = format!(
                "TestingTorNetwork 1\nDataDirectory {dd}\nNickname n{i}\nAddress {a}\n\
                 ORPort {a}:5000\nOutboundBindAddress {a}\nSocksPort 0\nAssumeReachable 1\n\
                 ExitRelay 1\nExitPolicy accept *:*\nExitPolicyRejectPrivate 0\n\
                 ServerDNSResolvConfFile /dev/null\nServerDNSAllowBrokenConfig 1\n\
                 ServerDNSDetectHijacking 0\nServerDNSTestAddresses\nLog {level} file {dd}/log\n\
                 ContactInfo t@t.invalid\nShutdownWaitLength 0\nMaxMemInQueues 512 MB\nNumCPUs 1\n{}",
                known.concat()
            );
            if i < AUTHORITIES {
                c += &format!(
                    "AuthoritativeDirectory 1\nV3AuthoritativeDirectory 1\nDirPort {a}:7000\n\
                     V3AuthVotingInterval 20\nV3AuthVoteDelay 4\nV3AuthDistDelay 4\n\
                     TestingV3AuthInitialVotingInterval 20\nTestingV3AuthInitialVoteDelay 4\n\
                     TestingV3AuthInitialDistDelay 4\nTestingDirAuthVoteExit *\n\
                     TestingDirAuthVoteHSDir *\nTestingDirAuthVoteGuard *\n\
                     TestingMinExitFlagThreshold 0\nMinUptimeHidServDirectoryV2 0\n"
                );
            }
            std::fs::write(d.join("torrc"), c).unwrap();
            Command::new("tor").arg("-f").arg(d.join("torrc")).stdout(Stdio::null()).spawn().unwrap()
        });
        let net = Self { relays: relays.collect(), dir: dir.into() };
        let since = Instant::now();
        loop {
            let last = dir.join(format!("{}/cached-microdesc-consensus", RELAYS - 1));
            let c = std::fs::read_to_string(last).unwrap_or_default();
            if c.lines().filter(|l| l.starts_with("s ") && l.contains(" HSDir ")).count() == RELAYS {
                eprintln!("own Tor network ready after {} s", since.elapsed().as_secs());
                return net;
            }
            assert!(since.elapsed() < Duration::from_secs(150), "no consensus");
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    /// For Arti: this network and no other.
    pub fn known(&self) -> serde_json::Value {
        let id = |i: usize, f: &str| word(self.dir.join(format!("{i}/{f}")), 1);
        let relays: Vec<_> = (0..RELAYS)
            .map(|i| serde_json::json!({
                "rsa_identity": id(i, "fingerprint"), "ed_identity": id(i, "fingerprint-ed25519"),
                "orports": [format!("{}:5000", at(i))],
            }))
            .collect();
        let v3: Vec<_> = (0..AUTHORITIES)
            .map(|i| {
                let c = self.dir.join(format!("{i}/keys/authority_certificate"));
                let c = std::fs::read_to_string(c).unwrap();
                c.lines().find_map(|l| l.strip_prefix("fingerprint ")).unwrap().to_string()
            })
            .collect();
        serde_json::json!({ "fallback_caches": relays, "authorities": { "v3idents": v3 } })
    }
}
impl Drop for Net {
    fn drop(&mut self) {
        for r in &mut self.relays {
            let _ = r.kill();
            let _ = r.wait();
        }
    }
}
