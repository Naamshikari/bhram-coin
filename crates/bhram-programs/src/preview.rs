//! What a run would do, before anybody signs it.
//!
//! A wallet builds the run with the guarantees left out, asks for a
//! preview, shows the person what leaves and what comes, and puts
//! exactly that into the guarantees: [`Preview::guarantees`]. If the
//! contract has changed by the time the run is in a block, the network
//! refuses it instead of doing something else than was shown.

use crate::*;
use bhram_core::Note;
use bhram_ledger::Ledger;

/// What an account ends with, compared to before. Fee and storage
/// deposits are in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetChange {
    pub account: OwnerCommit,
    pub asset: Hash32,
    /// Below zero: the account gives.
    pub units: i128,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub price: Price,
    /// By account, then asset; nothing that stays the same.
    pub changes: Vec<NetChange>,
}
impl Preview {
    /// The strictest limits this run can pass with, for these signers:
    /// give no more than shown, receive no less. A wallet may widen
    /// them if the person says so, for a price that can move.
    pub fn guarantees(&self, signers: &[OwnerCommit]) -> Vec<Guarantee> {
        signers
            .iter()
            .map(|who| {
                let of = |give: bool| {
                    self.changes
                        .iter()
                        .filter(|c| c.account == *who && (c.units < 0) == give)
                        .filter_map(|c| {
                            Some(Limit {
                                asset: c.asset,
                                units: u64::try_from(c.units.unsigned_abs()).ok()?,
                            })
                        })
                        .collect()
                };
                Guarantee {
                    account: *who,
                    gives: of(true),
                    gets: of(false),
                }
            })
            .collect()
    }
}

/// Try a run on a copy of the ledger. `tx` is the transaction that will
/// carry it, signed or not; `signers` are those who will sign. `now_ms`
/// is the time to assume, never earlier than the last block. The
/// guarantees in it are not looked at. Nothing is kept.
///
/// It says what would happen now. Another call that comes first can
/// change that; the guarantees are what holds.
pub fn preview(ledger: &Ledger, tx: &Tx, signers: &[OwnerCommit], now_ms: u64) -> Result<Preview> {
    let Payload::Module { kind: RUN, body } = &tx.payload else {
        return no("not a run");
    };
    let run = Run::from_bytes(body)?;
    let spent: Vec<Note> = tx
        .inputs
        .iter()
        .map(|i| ledger.note(&i.note).ok_or(Error::UnknownNote(i.note)))
        .collect::<Result<_>>()?;
    let store = ledger
        .module_store(ModuleId::Programs)
        .ok_or(Error::UnknownRecord)?;
    let mut price = price(store, &run)?;
    if price.units > MAX_UNITS_PER_TX {
        return no("this needs more work than one transaction may ask for");
    }
    let (all, made) = ledger.try_module(
        ModuleId::Programs,
        signers.to_vec(),
        &spent,
        run.deposit,
        now_ms,
        |cx| {
            let mut r = Runner::new(cx, tx, &run)?;
            r.steps(&run)?;
            r.count()?;
            Ok((r.net, r.made))
        },
    )?;
    price.fee = price.fee.saturating_add(notes_fee(made, run.notes.len()));
    let changes = all
        .into_iter()
        .filter(|(_, n)| *n != 0)
        .map(|((account, asset), units)| NetChange {
            account,
            asset,
            units,
        })
        .collect();
    Ok(Preview { price, changes })
}
