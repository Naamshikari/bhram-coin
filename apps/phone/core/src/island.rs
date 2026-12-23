//! Payments at a place without internet where seven known keepers confirm
//! them on the spot. The wallet keeps and checks everything; messages go
//! from device to device as text or as pictures, the same as on the desktop.
//!
//! A phone pays and is paid. It cannot be a keeper: a keeper counts its
//! signatures in a place that no restore turns back, and neither system
//! gives apps one.
use crate::types::{id, WalletAction};
use crate::wallet::all;
use crate::{PhoneError, PhoneWallet, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use bhram_wallet::island::{self, NoteState, SaleState, Step};
use bhram_wallet::{Action, Status};
use pollster::block_on;

/// A request to be paid, and all other messages.
const ASK: &str = "bhram-island-ask:";
const SAY: &str = "bhram-island:";
const MAX_TEXT: usize = 256 * 1024;
const MAX_PARTS: usize = 4;

pub(crate) fn is_message(t: &str) -> bool { t.starts_with(ASK) || t.starts_with(SAY) }
fn pack(name: &str, parts: &[Vec<u8>]) -> String { format!("{name}{}", parts.iter().map(|p| B64.encode(p)).collect::<Vec<_>>().join(".")) }
/// (a request, its parts)
fn unpack(text: &str) -> Result<(bool, Vec<Vec<u8>>)> {
    let wrong = || PhoneError::Transfer { text: "This is not a message of an island payment. Copy all of it and try again.".into() };
    // Line breaks come from mail and chat programs.
    let t: String = text.chars().filter(|c| !c.is_whitespace()).take(MAX_TEXT + 1).collect();
    let (first, body) = match (t.strip_prefix(ASK), t.strip_prefix(SAY)) { (Some(b), _) => (true, b), (_, Some(b)) => (false, b), _ => return Err(wrong()) };
    if t.len() > MAX_TEXT || body.split('.').count() > MAX_PARTS { return Err(wrong()); }
    let parts = body.split('.').map(|p| B64.decode(p).ok().filter(|b| !b.is_empty()).ok_or_else(wrong)).collect::<Result<_>>()?;
    Ok((first, parts))
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeeperSeat { pub seat: u8, pub keeper: String, pub taken: bool }
impl From<island::SeatView> for KeeperSeat { fn from(s: island::SeatView) -> Self { Self { seat: s.seat, keeper: s.keeper, taken: s.taken } } }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IslandItem {
    pub id: String, pub bond: u64, pub cap: u64, pub locked: u64, pub fee_ppm: u32, pub seats: Vec<KeeperSeat>,
    /// All seven are there.
    pub open: bool,
    /// This person knows them. Without it five signatures prove nothing.
    pub approved: bool,
}
impl From<island::IslandView> for IslandItem {
    fn from(i: island::IslandView) -> Self { Self { id: i.id.to_string(), bond: i.bond, cap: i.cap, locked: i.locked, fee_ppm: i.fee_ppm, seats: all(i.seats), open: i.open, approved: i.approved } }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum IslandNoteState { Ready, Given, Closed }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IslandNoteItem { pub id: String, pub island: String, pub value: u64, pub state: IslandNoteState, pub usable_until_ms: u64, pub back_ms: u64 }
impl From<island::IslandNote> for IslandNoteItem {
    fn from(n: island::IslandNote) -> Self {
        let state = match n.state { NoteState::Ready => IslandNoteState::Ready, NoteState::Given => IslandNoteState::Given, NoteState::Closed => IslandNoteState::Closed };
        Self { id: n.id.to_string(), island: n.island.to_string(), value: n.value, state, usable_until_ms: n.usable_until_ms, back_ms: n.back_ms }
    }
}
/// Only `Confirmed`, `Bonded` (if the person took the risk) and `Paid` mean
/// "hand it over". `Unknown`: five signed, but nobody here approved them.
/// `Copied`: a cheat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum IslandSaleState { Open, Waiting, Confirmed, Bonded, Unknown, Copied, Settling, Paid, Closed }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IslandSaleItem {
    pub id: String, pub amount: u64, pub state: IslandSaleState, pub votes: u32,
    /// The payer's screen shows the same six digits.
    pub digits: String,
    /// Be online before then, or the money goes back.
    pub claim_before_ms: Option<u64>,
    /// The payer's bond can be taken instead of five keepers until then.
    pub bond_until_ms: Option<u64>,
    pub settles_ms: Option<u64>,
    pub copy_proof: bool,
}
impl From<island::Sale> for IslandSaleItem {
    fn from(s: island::Sale) -> Self {
        let (state, settles_ms) = match s.state {
            SaleState::Open => (IslandSaleState::Open, None), SaleState::Waiting => (IslandSaleState::Waiting, None), SaleState::IslandFinal => (IslandSaleState::Confirmed, None),
            SaleState::Bonded => (IslandSaleState::Bonded, None), SaleState::UnknownIsland => (IslandSaleState::Unknown, None), SaleState::Copied => (IslandSaleState::Copied, None),
            SaleState::Settling { until_ms } => (IslandSaleState::Settling, Some(until_ms)), SaleState::Paid => (IslandSaleState::Paid, None), SaleState::Closed => (IslandSaleState::Closed, None),
        };
        Self { id: s.id.to_string(), amount: s.amount, state, votes: u32::try_from(s.votes).unwrap_or(u32::MAX), digits: s.digits, claim_before_ms: s.claim_before_ms, bond_until_ms: s.bond_until_ms, settles_ms, copy_proof: s.copy_proof }
    }
}
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IslandSide { pub notes: Vec<IslandNoteItem>, pub sales: Vec<IslandSaleItem> }
/// What a message from another device was. `answer`: show it to them.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum IslandHeard {
    /// They want to be paid. Show all of it; signing is paying.
    Asked { amount: u64, to: String, digits: String },
    Sale { sale: IslandSaleItem, answer: Option<String> },
    Noted { answer: Option<String> },
}
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IslandAsking { pub missing: Vec<KeeperSeat>, pub message: String }

#[uniffi::export]
impl PhoneWallet {
    /// What this phone holds. Works without the network.
    pub fn island_side(&self) -> Result<IslandSide> { let mut w = self.w()?; Ok(IslandSide { notes: all(block_on(w.island_notes())?), sales: all(block_on(w.island_sales())?) }) }
    /// The approved ones, as the chain has them.
    pub fn island_list(&self) -> Result<Vec<IslandItem>> {
        let mut w = self.w()?;
        block_on(w.islands())?.into_iter().map(|i| Ok(block_on(w.island(i))?.into())).collect()
    }
    pub fn island_look(&self, number: &str) -> Result<IslandItem> { Ok(block_on(self.w()?.island(id(number.trim())?))?.into()) }
    /// Only the person can say whether these seven are who they should be.
    pub fn island_approve(&self, number: &str, yes: bool) -> Result<()> { Ok(block_on(self.w()?.island_approve(id(number)?, yes))?) }

    /// Ask for exactly this amount. The text goes to the payer.
    pub fn island_sell(&self, amount: u64) -> Result<String> { Ok(pack(ASK, &[block_on(self.w()?.island_sell(amount))?.1])) }
    /// Pay a request that was looked at before. This cannot be undone.
    pub fn island_pay(&self, request: &str) -> Result<String> {
        let (first, parts) = unpack(request)?;
        let m = parts.first().filter(|_| first).ok_or_else(|| PhoneError::Transfer { text: "This is not a request to be paid.".into() })?;
        Ok(pack(SAY, &[block_on(self.w()?.island_pay(m, None))?.1]))
    }
    /// Show a note to the keepers beforehand: the payment itself is short then.
    pub fn island_meet(&self, note: &str) -> Result<String> { Ok(pack(SAY, &[block_on(self.w()?.island_meet(id(note)?))?])) }
    /// Which keepers have not answered yet, and what to show them.
    pub fn island_round(&self, sale: &str) -> Result<IslandAsking> { let r = block_on(self.w()?.island_round(id(sale)?))?; Ok(IslandAsking { missing: all(r.seats), message: pack(SAY, &[r.short]) }) }
    /// The payer's bond instead of five keepers: a copy is possible.
    pub fn island_accept(&self, sale: &str) -> Result<IslandSaleItem> { Ok(block_on(self.w()?.island_accept(id(sale)?))?.into()) }
    /// A message from any other device on the island.
    pub fn island_message(&self, text: &str) -> Result<IslandHeard> {
        let (first, parts) = unpack(text)?;
        let mut w = self.w()?;
        if first {
            let v = block_on(w.island_look(parts.first().map(Vec::as_slice).unwrap_or_default()))?;
            return Ok(IslandHeard::Asked { amount: v.amount, to: v.to, digits: v.digits });
        }
        let (mut sale, mut replies) = (None, Vec::new());
        for p in parts {
            let (step, reply) = block_on(w.island_receive(&p))?;
            replies.extend(reply);
            if let Step::Sale(s) = step { sale = Some(s.into()); }
        }
        let answer = (!replies.is_empty()).then(|| pack(SAY, &replies));
        Ok(match sale { Some(sale) => IslandHeard::Sale { sale, answer }, None => IslandHeard::Noted { answer } })
    }
    /// Shows the network what was received. Call after a successful sync: who
    /// forgets it loses the money when its time is over.
    pub fn settle_islands(&self) -> Result<u32> {
        let mut w = self.w()?;
        let busy: Vec<_> = w.payments()?.into_iter().filter(|p| p.status == Status::Pending).filter_map(|p| if let Action::IslandClaim { sale } = p.action { Some(sale) } else { None }).collect();
        let due: Vec<_> = block_on(w.island_sales())?.into_iter().filter(|s| matches!(s.state, SaleState::IslandFinal | SaleState::Bonded | SaleState::UnknownIsland) && !busy.contains(&s.id)).collect();
        let mut n = 0u32;
        for s in due {
            let d = block_on(w.prepare(Action::IslandClaim { sale: s.id }))?;
            block_on(w.confirm(&d.draft))?;
            n = n.saturating_add(1);
        }
        Ok(n)
    }
    /// `minutes`: how long it can be paid.
    pub fn write_island_note(&self, island: &str, amount: &str, fallback: bool, minutes: u32) -> Result<WalletAction> { Ok(WalletAction::IslandLock { island: island.into(), amount: bhram_wallet::amount::parse(amount)?, fallback, minutes }) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn messages_survive_chat_programs_and_junk_is_refused() {
        let t = pack(SAY, &[vec![1, 2, 255], vec![9]]);
        let folded = format!(" {}\n{}\t", &t[..15], &t[15..]);
        assert_eq!(unpack(&folded).unwrap(), (false, vec![vec![1, 2, 255], vec![9]]));
        assert!(unpack(&pack(ASK, &[vec![7]])).unwrap().0 && is_message(&t) && !is_message("bhr1x"));
        for bad in ["", "bhram-island:", "bhram-island:!!", "bhram-island:AQ..AQ", "bhram-island:AQ.AQ.AQ.AQ.AQ", "bhram:AQ"] { assert!(unpack(bad).is_err(), "{bad}"); }
    }
}
