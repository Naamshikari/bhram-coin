//! Which network this is, for people. Every network grows from its own first
//! block and anybody can start one, so a name says nothing: the number made
//! from that block does.
use bhram_core::GenesisHash;

/// Hash of the official network's first block, built into a release once there
/// is one (`BHRAM_OFFICIAL_NETWORK` when it is compiled).
const OFFICIAL: Option<&str> = option_env!("BHRAM_OFFICIAL_NETWORK");

/// Eight groups of four: 128 bits of the hash, so nobody can make a second
/// network with the same number. Read all of it.
pub fn number(g: &GenesisHash) -> String {
    let h: Vec<char> = hex::encode_upper(g.0).chars().take(32).collect();
    h.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}
/// None: this release knows of no official network.
pub fn official(g: &GenesisHash) -> Option<bool> { is(OFFICIAL, g) }
fn is(known: Option<&str>, g: &GenesisHash) -> Option<bool> {
    known.map(|k| k.trim().eq_ignore_ascii_case(&hex::encode(g.0)))
}
/// One line for a terminal.
pub fn line(g: &GenesisHash) -> String {
    let what = match official(g) { Some(true) => "the official BHRAM network", Some(false) => "NOT the official BHRAM network", None => "there is no official network yet; compare this number" };
    format!("{} ({what})", number(g))
}
/// As payment links name it, so that a link for one network is not taken on
/// another.
pub fn link_name(g: &GenesisHash) -> String {
    format!("{}-{}", bhram_core::NETWORK_ID, hex::encode(g.0.get(..8).unwrap_or(&[])))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_networks_never_look_alike() {
        let (a, mut b) = (GenesisHash([0xab; 32]), GenesisHash([0xab; 32]));
        b.0[15] = 0xac;
        assert_eq!(number(&a), ["ABAB"; 8].join(" "));
        assert_ne!(number(&a), number(&b));
        b.0[7] = 0;
        assert_ne!(link_name(&a), link_name(&b));
        assert!(link_name(&a).starts_with(bhram_core::NETWORK_ID));
        let own = hex::encode(a.0);
        assert_eq!((is(None, &a), is(Some(&own), &a), is(Some(&own), &b)), (None, Some(true), Some(false)));
    }
}
