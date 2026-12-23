//! A look at the chain while the wallet is locked.
//!
//! An open wallet writes down what somebody without its keys needs to
//! notice trouble or a payment: addresses, proofs of the chain so far, what
//! was already told. It holds no key and no words. Whoever reads it learns
//! the address and which vaults are this wallet's, nothing more.
//!
//! Everything reported is proven against certified blocks, like in the
//! wallet itself. Private payments cannot be noticed: only the key sees them.
use super::*;
use crate::{programs, savings};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Watch {
    address: String,
    /// Addresses this wallet signs for, its own first.
    held: Vec<String>,
    trust: String,
    height: u64,
    /// Own notes, to tell a payment from change.
    notes: BTreeSet<Id>,
    taken: bool,
    /// Vaults, and the end of the last wait the person was told about.
    vaults: BTreeMap<Id, u64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Paid { micro: u64 },
    TakenOver { new_owner: String, at_ms: u64 },
    /// Coins are leaving a vault and this wallet can say no.
    VaultLeaving { vault: Id, micro: u64, to: String, ready_ms: u64, by_recovery: bool },
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// As of the last refresh; what the wallet shows now counts as told.
    pub fn watch_list(&self) -> Result<Watch> {
        let s = self.open_session()?;
        let st = &s.state;
        let address = s.vault.address().to_string();
        Ok(Watch { held: st.signs_for(&address), trust: st.trust.clone(), height: st.synced_height, notes: st.notes.keys().copied().collect(), taken: st.taken.is_some(),
            vaults: st.vaults.iter().filter(|(_, v)| v.stage != savings::Stage::Closed).map(|(i, v)| (*i, v.ready_ms)).collect(), address })
    }
}
impl Watch {
    /// What is new since the last look. On an error nothing was forgotten:
    /// the next look tells it.
    pub async fn look<C: Chain>(&mut self, chain: &C) -> Result<Vec<News>> {
        let mut w = self.clone();
        let mut out = Vec::new();
        let (height, now) = chain.tip(&mut w.trust).await?;
        if height < w.height { return Err(WalletError::BadNode("it is behind what this wallet has already seen".into())); }
        for t in chain.history(&mut w.trust, &w.address, w.height).await? {
            // Taken in once, also if one block brings several.
            let own = t.spent.iter().fold(false, |own, i| w.notes.remove(i) || own);
            let came = t.created.iter().filter(|n| n.owner.is_none() && n.lock.is_none()).fold(0u64, |a, n| a.saturating_add(n.value));
            w.notes.extend(t.created.iter().map(|n| n.id));
            if !own && came > 0 { out.push(News::Paid { micro: came }); }
        }
        w.height = height;
        match chain.recovery(&mut w.trust, &w.address).await? {
            Some(t) if !w.taken => { w.taken = true; out.push(News::TakenOver { new_owner: t.new_owner, at_ms: t.at_ms }); }
            None => w.taken = false,
            Some(_) => {}
        }
        for (i, told) in &mut w.vaults {
            // Gone: it has paid everything out, and that was announced.
            let Some(r) = chain.program_record(&mut w.trust, *i).await? else { continue };
            let Some(v) = savings::read(&programs::contract(&r)?)?.view(*i, &w.held, now, false, false) else { continue };
            let Some(l) = v.leaving.as_ref().filter(|l| v.alarm && l.ready_ms != *told) else { continue };
            *told = l.ready_ms;
            out.push(News::VaultLeaving { vault: *i, micro: l.amount, to: l.to.clone(), ready_ms: l.ready_ms, by_recovery: v.stage == savings::Stage::Recovery });
        }
        *self = w;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Told { height: u64, history: Vec<TxFact>, taken: Option<Takeover>, down: bool }
    struct Fake(RefCell<Told>);
    impl Chain for Fake {
        async fn tip(&self, _: &mut String) -> Result<(u64, u64)> { let t = self.0.borrow(); if t.down { Err(WalletError::Offline) } else { Ok((t.height, 1_000)) } }
        async fn history(&self, _: &mut String, _: &str, after: u64) -> Result<Vec<TxFact>> { Ok(self.0.borrow().history.iter().filter(|t| t.height > after).cloned().collect()) }
        async fn recovery(&self, _: &mut String, _: &str) -> Result<Option<Takeover>> { Ok(self.0.borrow().taken.clone()) }
        async fn reported_notes(&self, _: &str) -> Result<Vec<NoteFact>> { Ok(vec![]) }
        async fn prove_notes(&self, _: &mut String, _: &str, _: &[Id]) -> Result<Vec<NoteFact>> { Ok(vec![]) }
        async fn positions(&self, _: &str) -> Result<Vec<Position>> { Ok(vec![]) }
        async fn faucet_turn(&self, _: &str) -> Result<u64> { Ok(0) }
        async fn absent(&self, _: &mut String, _: Id, _: u64, _: u64) -> Result<bool> { Ok(false) }
        async fn submit(&self, _: &[u8]) -> Submitted { Submitted::NoAnswer }
    }
    fn id(n: u8) -> Id { Id([n; 32]) }
    fn tx(n: u8, height: u64, spent: &[u8], made: &[(u8, u64)]) -> TxFact {
        TxFact { id: id(n), height, time_ms: 0, kind: "transfer".into(), spent: spent.iter().map(|i| id(*i)).collect(),
            created: made.iter().map(|(i, v)| NoteFact { id: id(*i), value: *v, height, lock: None, owner: None, proven: true }).collect(),
            received: 0, sent: 0, fee: 0, private_received: 0, private_sent: 0, contracts: vec![], with: vec![] }
    }

    #[test]
    fn a_payment_is_told_once_and_change_never() {
        let c = Fake(RefCell::new(Told { height: 9, history: vec![tx(1, 4, &[], &[(10, 7)]), tx(2, 8, &[10], &[(11, 6)]), tx(3, 9, &[77], &[(12, 5)])], ..Told::default() }));
        let mut w = Watch { address: "me".into(), held: vec!["me".into()], trust: String::new(), height: 3, notes: BTreeSet::new(), taken: false, vaults: BTreeMap::new() };
        assert_eq!(pollster::block_on(w.look(&c)).unwrap(), [News::Paid { micro: 7 }, News::Paid { micro: 5 }]);
        assert_eq!(pollster::block_on(w.look(&c)).unwrap(), []);
        // It survives being written down.
        let mut w: Watch = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        c.0.borrow_mut().taken = Some(Takeover { new_owner: "thief".into(), at_ms: 5 });
        c.0.borrow_mut().down = true;
        let before = w.clone();
        assert!(pollster::block_on(w.look(&c)).is_err() && w == before);
        c.0.borrow_mut().down = false;
        assert_eq!(pollster::block_on(w.look(&c)).unwrap(), [News::TakenOver { new_owner: "thief".into(), at_ms: 5 }]);
        assert_eq!(pollster::block_on(w.look(&c)).unwrap(), []);
        c.0.borrow_mut().height = 1;
        assert!(pollster::block_on(w.look(&c)).is_err(), "an older node says nothing");
    }
}
