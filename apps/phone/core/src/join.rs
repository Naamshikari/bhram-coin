//! Which network this phone belongs to. A person joins one with the same
//! invitation as on the desktop: the network's first block, and where the
//! computer of the one who invites is found.
use crate::{PhoneError, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use bhram_core::{hash::to_hex, Decode};
use bhram_ledger::Genesis;
use std::collections::BTreeSet;

const JOIN: &str = "bhram-join:";
const LARGEST: usize = 4 * 1024 * 1024;

/// What an invitation leads to. Anybody can start a network and hand out its
/// first coins to himself, so a person sees this before the yes.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NetworkLook {
    /// Eight groups of four, to compare with the one who invites.
    pub number: String,
    /// None: this release knows of no official network yet.
    pub official: Option<bool>,
    pub began_ms: u64,
    /// Different people among its first validators.
    pub founders: u32,
    /// Keep this: `PhoneWallet` is made with it.
    pub genesis: String,
    /// To hand on. Nothing in it is secret.
    pub invitation: String,
}

/// `given`: the text of an invitation, or a file with it or with the
/// network's first block.
#[uniffi::export]
pub fn look_at_invitation(given: Vec<u8>) -> Result<NetworkLook> {
    let bad = || PhoneError::Transfer { text: "This is not an invitation for this version of BHRAM. Copy all of it and try again.".into() };
    if given.len() > LARGEST { return Err(bad()); }
    let text: String = String::from_utf8_lossy(&given).chars().filter(|c| !c.is_whitespace()).collect();
    let (block, from) = match text.strip_prefix(JOIN) {
        None => (given, String::new()),
        Some(body) => {
            let (block, from) = body.split_once('.').ok_or_else(bad)?;
            let from = String::from_utf8(B64.decode(from).map_err(|_| bad())?).map_err(|_| bad())?;
            if from.len() > 300 || !from.bytes().all(|b| b.is_ascii_graphic()) { return Err(bad()); }
            (B64.decode(block).map_err(|_| bad())?, from)
        }
    };
    let g = Genesis::from_bytes(&block).map_err(|_| bad())?;
    g.validate().map_err(|_| bad())?;
    let hash = g.hash();
    Ok(NetworkLook {
        number: bhram_wallet::network::number(&hash),
        official: bhram_wallet::network::official(&hash),
        began_ms: g.time_ms,
        founders: u32::try_from(g.validators.iter().map(|v| v.owner).collect::<BTreeSet<_>>().len()).unwrap_or(u32::MAX),
        genesis: to_hex(&hash.0),
        invitation: format!("{JOIN}{}.{}", B64.encode(&block), B64.encode(from)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhram_core::{Encode, KeyPair, KeyRole};
    use bhram_ledger::GenesisValidator;

    fn block() -> Vec<u8> {
        let validators = [1u8, 2].map(|i| {
            let k = KeyPair::from_seed(&[i; 32], KeyRole::Validator).unwrap();
            // Both seats belong to one person.
            GenesisValidator { keys: k.public().clone(), chain: *k.leader_chain(1, 1).public(), owner: bhram_core::OwnerCommit([7; 32]) }
        });
        Genesis { time_ms: 1_800_000_000_000, epoch_ms: 600_000, validators: validators.into(), modules: vec![], zone: None, outside: 0 }.to_bytes()
    }

    #[test]
    fn an_invitation_names_its_network() {
        let b = block();
        let plain = look_at_invitation(b.clone()).unwrap();
        assert_eq!((plain.founders, plain.began_ms, plain.genesis.len()), (1, 1_800_000_000_000, 64));
        assert!(crate::genesis_of(&plain.genesis).is_ok());
        assert_eq!(plain.number.replace(' ', "").to_lowercase(), plain.genesis[..32]);
        let text = format!("{JOIN}{}.{}", B64.encode(&b), B64.encode("ab@h.example:1"));
        // As a mail program breaks it.
        let broken = format!(" {}\n {}\r\n", &text[..90], &text[90..]);
        let seen = look_at_invitation(broken.into_bytes()).unwrap();
        assert_eq!(seen.invitation, text);
        assert_eq!(NetworkLook { invitation: plain.invitation.clone(), ..seen }, plain);
        assert_eq!(look_at_invitation(plain.invitation.clone().into_bytes()).unwrap(), plain);
    }
    #[test]
    fn rubbish_is_not_an_invitation() {
        let mut cut = B64.encode(block()); cut.truncate(200);
        for t in ["", "hello", "bhram-join:", "bhram-join:.", "bhram-join:AAAA", "bhram-join:AAAA.AAAA", "bhram-join:é.é", &format!("{JOIN}{cut}."), &format!("{JOIN}{}.{}", B64.encode(block()), B64.encode("a b"))] {
            assert!(look_at_invitation(t.as_bytes().to_vec()).is_err(), "{t}");
        }
    }
}
