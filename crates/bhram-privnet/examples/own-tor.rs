//! For the tests of other parts: a Tor network of our own that runs until
//! standard input closes. Start it through `tests/own_network/enter.sh`.
//! Prints one line, to be saved in the file that BHRAM_TEST_TOR_NETWORK
//! names for `bhram-route`.
#![allow(clippy::unwrap_used)]
#[path = "../tests/own_network/tor.rs"]
mod tor_network;

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let net = tor_network::Net::start(dir.path());
    println!("{}", net.known());
    std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink()).unwrap();
    drop(net);
}
