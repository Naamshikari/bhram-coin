//! What a wallet needs: the unsigned transactions for moving in, paying
//! inside, moving out and across, and going past the witnesses.
use crate::*;
use bhram_core::params::MAX_TX_INPUTS;
use bhram_core::{
    Amount, Encode, GenesisHash, Hash32, Note, OwnerCommit, Payload, Tx, TxIn, TxOut, Unlock,
};
use bhram_ledger::{Error, Result};

/// What to do with coins inside a zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// Pay `amount` to `to`, who then has it in the same zone.
    Pay { to: OwnerCommit, amount: Amount },
    /// Out to the main network, or across to another zone.
    Leave(Exit),
}

/// Payload of a main network transaction that locks `amount` for `to` in
/// a zone. Its inputs must be worth the amount, the fee and the change.
pub fn move_in(zone: Hash32, to: OwnerCommit, amount: Amount) -> Payload {
    Payload::Module {
        kind: ENTER,
        body: Enter { zone, to, amount }.to_bytes(),
    }
}
/// Payload of a main network transaction that brings a signed payment to
/// the zone's door.
pub fn past_the_witnesses(zone: Hash32, tx: Tx) -> Payload {
    Payload::Module {
        kind: ASK,
        body: Ask { zone, tx }.to_bytes(),
    }
}

impl Book {
    /// What `who` can spend here without a script, in micro-BHRAM.
    pub fn balance(&self, who: &OwnerCommit) -> Result<Amount> {
        let mine = self.notes_of(who).into_iter().filter(|n| n.lock.is_none());
        Ok(Amount::sum(mine.map(|n| n.value))?)
    }
    /// See [`draft`]; from all of `from`'s notes. Try it with
    /// [`Book::check`], then send it to the witness who has the turn.
    pub fn draft(
        &self,
        main: &GenesisHash,
        from: OwnerCommit,
        go: &Go,
        fee: Amount,
        valid_until: u64,
    ) -> Result<Tx> {
        let notes = self.notes_of(&from);
        draft(&notes, main, &self.zone, from, go, fee, valid_until)
    }
}

/// An unsigned payment out of `from`'s plain notes, the largest first, the
/// rest back to `from`.
pub fn draft(
    notes: &[Note],
    main: &GenesisHash,
    zone: &Hash32,
    from: OwnerCommit,
    go: &Go,
    fee: Amount,
    valid_until: u64,
) -> Result<Tx> {
        let (payload, mut outputs, amount) = match go {
            Go::Pay { to, amount } => {
                let out = TxOut {
                    value: *amount,
                    owner: *to,
                    lock: None,
                };
                (Payload::Transfer, vec![out], *amount)
            }
            Go::Leave(e) => {
                let body = e.to_bytes();
                (Payload::Module { kind: LEAVE, body }, vec![], e.amount)
            }
        };
        let need = Amount::sum([amount, fee])?;
        let mut notes: Vec<&Note> = notes.iter().collect();
        notes.retain(|n| n.lock.is_none());
        notes.sort_by_key(|n| std::cmp::Reverse((n.value, n.id)));
        let mut inputs = Vec::new();
        let mut have = Amount::ZERO;
        for n in notes.iter().take(MAX_TX_INPUTS - outputs.len() - 1) {
            if have >= need {
                break;
            }
            have = Amount::sum([have, n.value])?;
            inputs.push(TxIn {
                note: n.id,
                unlock: Unlock::Key,
            });
        }
        let back = have.micro().checked_sub(need.micro()).ok_or_else(|| {
            Error::Module("not enough in this zone, or in too many pieces".into())
        })?;
        if back > 0 {
            outputs.push(TxOut {
                value: Amount::from_micro(back)?,
                owner: from,
                lock: None,
            });
        }
        inputs.sort_by_key(|i| i.note);
        let net = network_of(main, zone);
        Ok(Tx::new(net, payload, inputs, outputs, fee, valid_until))
    }
