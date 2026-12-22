//! The guard for tests with real network libraries. The test runs in a
//! network of its own whose only interface is loopback: nothing outside
//! can be reached. After [`no_udp`] the kernel ends the process if it
//! makes a UDP socket, which any name lookup or clock request would need.

use std::process::Command;

/// Runs the test again inside its own network and reports how it went.
pub fn outside() -> bool {
    if std::env::var_os("BHRAM_OWN_NETWORK").is_some() {
        guard();
        return false;
    }
    // Loopback comes up, with the extra addresses 10.10.0.1 to 10.29.0.1.
    let up = "import socket as s,fcntl,struct\n\
              k=s.socket(s.AF_INET,s.SOCK_DGRAM)\n\
              fcntl.ioctl(k,0x8914,struct.pack('16sh',b'lo',0x49))\n\
              for i in range(10,30):\n \
              fcntl.ioctl(k,0x8916,struct.pack('16sHH4s8x',b'lo:%d'%i,2,0,bytes([10,i,0,1])))";
    let ok = Command::new("unshare")
        .args(["--map-root-user", "--net", "sh", "-c", "python3 -c \"$UP\" && exec \"$0\" --nocapture"])
        .arg(std::env::current_exe().unwrap())
        .env("UP", up)
        .env("BHRAM_OWN_NETWORK", "1")
        .status()
        .unwrap();
    assert!(ok.success(), "the test failed in its own network; see above");
    true
}
fn guard() {
    let links = std::fs::read_to_string("/proc/net/dev").unwrap();
    let links: Vec<_> = links.lines().filter_map(|l| l.split_once(':')).map(|l| l.0.trim()).collect();
    assert_eq!(links, ["lo"]);
    let e = std::net::TcpStream::connect("1.1.1.1:443").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NetworkUnreachable);
}
/// From here on a UDP socket is the end of this process.
pub fn no_udp() {
    use seccompiler::{
        SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };
    let is = |n, op, v| SeccompCondition::new(n, SeccompCmpArgLen::Dword, op, v).unwrap();
    let udp = |family| {
        let kind = is(1, SeccompCmpOp::MaskedEq(0xf), 2);
        SeccompRule::new(vec![is(0, SeccompCmpOp::Eq, family), kind]).unwrap()
    };
    let socket = if cfg!(target_arch = "x86_64") { 41 } else { 198 };
    let filter = SeccompFilter::new(
        [(socket, vec![udp(2), udp(10)])].into_iter().collect(),
        SeccompAction::Allow,
        SeccompAction::KillProcess,
        std::env::consts::ARCH.try_into().unwrap(),
    );
    let program: seccompiler::BpfProgram = filter.unwrap().try_into().unwrap();
    seccompiler::apply_filter_all_threads(&program).unwrap();
}

