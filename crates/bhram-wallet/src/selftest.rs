//! Known answers, run on the machine the wallet really runs on. A compiler
//! or browser that computes something wrong is noticed before it touches
//! money. Uses no stored data and no network.
use crate::bhram::{keys, Bhram};
use crate::error::{Result, WalletError};
use crate::model::{Action, Id, NoteFact, Plan, Protocol};
use crate::request::PaymentRequest;
use crate::vault::Vault;
use crate::words::{random, Secret};
use bhram_core::{Decode, GenesisHash, KeyRole, Tx};

const WORDS: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon \
    abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon art";
/// The same as keys/list[0] in crates/bhram-core/tests/vectors.json.
const ADDRESS: &str = "bhr1qrm64rm6kf20dq6hpdm9x29m5876xf0e2uv7k5tqjsjrqxe5r8jjgu27926";
const PASSWORD: &str = "correct horse battery staple";

fn need(ok: bool, what: &'static str) -> Result<()> { if ok { Ok(()) } else { Err(WalletError::Internal(what)) } }

/// Names of the checks that passed, or the first that failed.
pub fn run() -> Result<Vec<&'static str>> {
    let mut done = Vec::new();
    let s = Secret::from_words(WORDS)?;
    need(s.words()?.as_str() == WORDS, "words")?;
    done.push("words");

    let b = Bhram::new(GenesisHash([7; 32]));
    let me = b.address(&s)?;
    need(me == ADDRESS, "address")?;
    need(keys(&s, KeyRole::Validator)?.commit() != keys(&s, KeyRole::Wallet)?.commit(), "separate keys")?;
    done.push("address");

    let note = NoteFact { id: Id([1; 32]), value: 5_000_000, height: 1, lock: None, owner: None, proven: true };
    let action = Action::Send { to: me.clone(), amount: 1_000_000, note: None };
    let fee = b.fee(&action, 1, true)?;
    let change = note.value.checked_sub(fee).and_then(|v| v.checked_sub(1_000_000)).ok_or(WalletError::Internal("fee"))?;
    let notes = [note];
    let signed = b.sign(&b.unlock(&s)?, &Plan { action: &action, notes: &notes, extra: None, change, fee, income: 0, turn: 0, base_ms: 0, leads: None, duty: crate::model::Id::default(), order: None, heir_of: &[],
        valid_until_ms: 9, base: 1, call: None, device: None, now_ms: 1 })?;
    let mut tx = Tx::from_bytes(&signed.bytes).map_err(|_| WalletError::Internal("transaction"))?;
    need(tx.hash().0 == signed.id.0 && tx.check_signatures().is_ok(), "signatures")?;
    tx.valid_until_ms = 10;
    need(tx.check_signatures().is_err(), "a changed transaction is noticed")?;
    done.push("signatures");

    let v = Vault::create(PASSWORD, b.network(), &me, 1)?;
    let file = v.seal(&s, b"state")?;
    let o = Vault::open(&file, PASSWORD)?;
    need(o.secret.bytes() == s.bytes() && o.state.as_slice() == b"state", "wallet file")?;
    let mut broken = file;
    if let Some(x) = broken.last_mut() { *x ^= 1; }
    need(v.unseal(&broken).is_err(), "a changed file is noticed")?;
    done.push("wallet file");

    let r = PaymentRequest { address: me.clone(), network: b.network().into(), amount: Some(1), note: Some("tea".into()) };
    need(PaymentRequest::from_text(&r.to_text()?, b.network(), |a| b.valid_address(a))? == r, "payment request")?;
    done.push("payment request");

    let (x, y): ([u8; 32], [u8; 32]) = (random()?, random()?);
    need(x != y && x != [0; 32], "random numbers")?;
    done.push("random numbers");
    Ok(done)
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_here() { assert_eq!(super::run().unwrap().len(), 6); }
    #[test]
    fn address() {
        let s = super::Secret::from_words(super::WORDS).unwrap();
        let v: serde_json::Value = serde_json::from_str(include_str!("../../bhram-core/tests/vectors.json")).unwrap();
        assert_eq!((&v["keys"]["mnemonic"], &v["keys"]["list"][0]["address"]), (&super::WORDS.into(), &super::ADDRESS.into()));
        assert_eq!(super::Protocol::address(&super::Bhram::new(super::GenesisHash([7; 32])), &s).unwrap(), super::ADDRESS);
    }
}
