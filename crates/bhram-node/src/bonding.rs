//! `bhram validator …`: transactions that need the owner's wallet key.
//! The 24 words are read from the keyboard or a file, used once in
//! memory, and never stored by the node.
use crate::client::{Client, Fail};
use bhram_core::params::{MAX_TX_INPUTS, MIN_FEE_MICRO};
use bhram_core::*;
use bhram_rpc::{Notes, Positions, Submitted, TxState};
use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

type Res<T> = std::result::Result<T, String>;
/// Blocks a transaction stays valid. After that it is certainly refused,
/// so "pending" always ends.
const VALID_BLOCKS: u64 = 200;
/// A payment runs out after a day of vote epochs.
const LIFE_EPOCHS: u64 = 144;

pub fn owner_key(words_file: Option<&Path>) -> Res<KeyPair> {
    let words = Zeroizing::new(match words_file {
        Some(p) => std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?,
        None => rpassword::prompt_password("The owner's 24 words (not shown): ")
            .map_err(|e| e.to_string())?,
    });
    let m = Mnemonic::parse(words.trim()).map_err(|e| e.to_string())?;
    KeyPair::from_mnemonic(&m, "", KeyRole::Wallet, 0).map_err(|e| e.to_string())
}

/// "12.5" BHRAM to micro. No floats near money.
pub fn parse_amount(s: &str) -> Res<Amount> {
    let bad = || format!("{s:?} is not an amount; write for example 1000 or 12.5");
    let (whole, part) = s.split_once('.').unwrap_or((s, "0"));
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || !digits(part) || part.len() > 6 {
        return Err(bad());
    }
    let whole: u64 = whole.parse().map_err(|_| bad())?;
    let part: u64 = format!("{part:0<6}").parse().map_err(|_| bad())?;
    let micro = whole
        .checked_mul(1_000_000)
        .and_then(|w| w.checked_add(part))
        .ok_or_else(bad)?;
    Amount::from_micro(micro).map_err(|e| e.to_string())
}

pub struct Wallet<'a> {
    pub client: &'a Client,
    pub owner: &'a KeyPair,
}
impl Wallet<'_> {
    pub fn positions(&self) -> Res<Positions> {
        self.client
            .get(&format!("/v1/address/{}/positions", self.owner.address()))
            .map_err(|e| e.to_string())
    }

    /// Unlocked coins worth at least `need`, largest first.
    pub fn coins(&self, need: u64) -> Res<(Vec<TxIn>, Vec<u32>, u64)> {
        let mut all = Vec::new();
        let mut after = String::new();
        loop {
            let n: Notes = self
                .client
                .get(&format!(
                    "/v1/address/{}/notes?limit=200{after}",
                    self.owner.address()
                ))
                .map_err(|e| e.to_string())?;
            let me = self.owner.address().to_string();
            all.extend(n.notes.into_iter().filter(|x| x.lock.is_none() && x.owner == me));
            match n.next {
                Some(next) if all.len() < 5_000 => after = format!("&after={next}"),
                _ => break,
            }
        }
        all.sort_by_key(|n| std::cmp::Reverse(n.value));
        let (mut picked, mut total) = (Vec::new(), 0u64);
        let mut versions = Vec::new();
        for n in all.into_iter().take(MAX_TX_INPUTS) {
            if total >= need {
                break;
            }
            total = total.saturating_add(n.value.0);
            versions.push(n.version);
            picked.push(TxIn {
                note: NoteId::from_str(&n.id).map_err(|e| e.to_string())?,
                unlock: Unlock::Key,
            });
        }
        if total < need {
            return Err(format!(
                "not enough coins: {total} of {need} micro-BHRAM available in one payment"
            ));
        }
        Ok((picked, versions, total))
    }

    /// Build, sign, send, and wait until the chain has decided.
    pub fn send(&self, payload: Payload, freed: u64, also: Option<&KeyPair>) -> Res<Submitted> {
        let tx = self.build(payload, freed, also, None)?;
        submit_and_wait(self.client, &tx.to_bytes(), Duration::from_secs(120))
    }
    /// A signed ordinary payment, not sent yet.
    pub fn payment(&self, to: OwnerCommit, amount: Amount) -> Res<Tx> {
        self.build(Payload::Transfer, 0, None, Some((to, amount)))
    }
    fn build(
        &self,
        payload: Payload,
        freed: u64,
        also: Option<&KeyPair>,
        pay: Option<(OwnerCommit, Amount)>,
    ) -> Res<Tx> {
        let status: bhram_rpc::Status =
            self.client.get("/v1/status").map_err(|e| e.to_string())?;
        let genesis = GenesisHash::from_str(&status.genesis).map_err(|e| e.to_string())?;
        let need = payload
            .absorbs()
            .micro()
            .checked_add(MIN_FEE_MICRO)
            .and_then(|n| n.checked_add(pay.map_or(0, |(_, a)| a.micro())))
            .ok_or("amount too large")?;
        let (inputs, versions, total) = if freed >= need {
            (vec![], vec![], 0)
        } else {
            self.coins(need.saturating_sub(freed))?
        };
        let change = total.saturating_add(freed).saturating_sub(need);
        let amount = |m| Amount::from_micro(m).map_err(|e| e.to_string());
        let mut outputs: Vec<TxOut> = pay
            .map(|(owner, value)| TxOut {
                value,
                owner,
                lock: None,
            })
            .into_iter()
            .collect();
        if change > 0 {
            outputs.push(TxOut {
                value: amount(change)?,
                owner: self.owner.commit(),
                lock: None,
            });
        }
        let mut tx = Tx::new(
            genesis,
            payload,
            inputs,
            outputs,
            amount(MIN_FEE_MICRO)?,
            0,
        );
        if tx.inputs.is_empty() {
            tx.valid_until = status.height.saturating_add(VALID_BLOCKS);
        } else {
            tx.last_epoch = status.vote_epoch.saturating_add(LIFE_EPOCHS);
            tx.set_versions(versions);
        }
        for k in [Some(self.owner), also].into_iter().flatten() {
            tx.sign(k).map_err(|e| e.to_string())?;
        }
        Ok(tx)
    }
}

/// A vote for the emergency lock, or taking it back. It moves no coins
/// and costs nothing.
pub fn lock_vote(client: &Client, key: &KeyPair, at_ms: u64) -> Res<Submitted> {
    let status: bhram_rpc::Status = client.get("/v1/status").map_err(|e| e.to_string())?;
    let genesis = GenesisHash::from_str(&status.genesis).map_err(|e| e.to_string())?;
    let vote = Payload::EmergencyVote { validator: key.commit(), at_ms };
    // Longer than the epoch it counts in helps nobody.
    let until = status.height.saturating_add(VALID_BLOCKS);
    let mut tx = Tx::new(genesis, vote, vec![], vec![], Amount::ZERO, until);
    tx.sign(key).map_err(|e| e.to_string())?;
    submit_and_wait(client, &tx.to_bytes(), Duration::from_secs(60))
}

pub fn submit_and_wait(client: &Client, raw: &[u8], max: Duration) -> Res<Submitted> {
    let body = format!("{{\"raw\":\"{}\"}}", hex::encode(raw));
    let end = Instant::now().checked_add(max);
    loop {
        // The same bytes every time: sending again is safe.
        match client.post::<Submitted>("/v1/tx", &body) {
            Ok(s) if s.state != TxState::Pending => return Ok(s),
            Ok(s) if end.is_none_or(|e| Instant::now() > e) => return Ok(s),
            Ok(_) => {}
            Err(Fail::Said { code, message }) if code != "UNAVAILABLE" && code != "BUSY" => {
                return Err(message)
            }
            Err(e) if end.is_none_or(|t| Instant::now() > t) => return Err(e.to_string()),
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amounts_are_exact() {
        let m = |s| parse_amount(s).map(|a| a.micro());
        assert_eq!(m("1"), Ok(1_000_000));
        assert_eq!(m("0.000001"), Ok(1));
        assert_eq!(m("12.5"), Ok(12_500_000));
        assert_eq!(m("369000000"), Ok(369_000_000_000_000));
        for bad in ["", ".", "1.", ".5", "-1", "1e3", "1,5", "0.0000001", "369000001", "1 ", "99999999999999999999"] {
            assert!(m(bad).is_err(), "{bad}");
        }
    }
}
