//! Island notes: seven keepers that somebody named confirm a payment on
//! the spot, without internet. The wallet keeps and checks everything;
//! this turns it into text, pictures and lists.
use super::offline_side::{pack, unpack};
use super::*;
use bhram_wallet::island::{IslandNote, IslandView, NoteState, Sale, SaleState, SeatView, Step};

/// A request to be paid, and all other messages.
const ASK: &str = "bhram-island-ask:";
const SAY: &str = "bhram-island:";

fn seats(list: Vec<SeatView>) -> Vec<Seat> {
    list.into_iter().map(|s| Seat { seat: s.seat, keeper: s.keeper, taken: s.taken }).collect()
}
fn island(i: IslandView) -> Island {
    Island {
        id: i.id.to_string(),
        bond: Micro(i.bond),
        cap: Micro(i.cap),
        locked: Micro(i.locked),
        fee_ppm: i.fee_ppm,
        seats: seats(i.seats),
        open: i.open,
        approved: i.approved,
    }
}
fn note(n: IslandNote) -> IslandNoteView {
    IslandNoteView {
        id: n.id.to_string(),
        island: n.island.to_string(),
        amount: Micro(n.value),
        bond: Micro(n.bond),
        state: match n.state {
            NoteState::Ready => IslandNoteState::Ready,
            NoteState::Given => IslandNoteState::Given,
            NoteState::Closed => IslandNoteState::Closed,
        },
        bonded_until_ms: n.bonded_until_ms,
        usable_until_ms: n.usable_until_ms,
        back_ms: n.back_ms,
    }
}
fn sale(s: Sale) -> IslandSale {
    let (state, ends_ms) = match s.state {
        SaleState::Open => (IslandSaleState::Open, None),
        SaleState::Waiting => (IslandSaleState::Waiting, None),
        SaleState::IslandFinal => (IslandSaleState::Final, None),
        SaleState::Bonded => (IslandSaleState::Bonded, None),
        SaleState::UnknownIsland => (IslandSaleState::Unknown, None),
        SaleState::Copied => (IslandSaleState::Copied, None),
        SaleState::Settling { until_ms } => (IslandSaleState::Settling, Some(until_ms)),
        SaleState::Paid => (IslandSaleState::Paid, None),
        SaleState::Closed => (IslandSaleState::Closed, None),
    };
    IslandSale {
        id: s.id.to_string(),
        digits: s.digits,
        amount: Micro(s.amount),
        state,
        votes: s.votes,
        island: s.island.map(|i| i.to_string()),
        at_ms: s.at_ms,
        claim_before_ms: s.claim_before_ms,
        bond_until_ms: s.bond_until_ms,
        ends_ms,
        copy_proof: s.copy_proof,
    }
}
/// Received here, and the chain does not know it yet.
pub(super) fn unclaimed(s: &IslandSale) -> bool {
    matches!(s.state, IslandSaleState::Final | IslandSaleState::Bonded | IslandSaleState::Unknown)
}
fn numbered(text: &str) -> Answer<Id> {
    text.trim().parse().map_err(|()| "That is not an island's number. One has 64 letters and digits.".to_string())
}

impl<C: Chain> Desk<C> {
    /// Islands as the chain has them, when there is a new block; what this
    /// device holds, always.
    pub(super) fn island_sync(&mut self, height: u64) {
        self.island_refresh();
        if self.islands_at != Some(height) {
            let mut ids = block_on(self.wallet.islands()).unwrap_or_default();
            ids.extend(self.keeper.as_ref().and_then(|k| k.island.as_ref()).and_then(|i| i.parse::<Id>().ok()));
            ids.sort();
            ids.dedup();
            let mut whole = true;
            let mut now = Vec::new();
            for id in ids {
                match block_on(self.wallet.island(id)) {
                    Ok(i) => now.push(island(i)),
                    Err(_) => {
                        whole = false;
                        now.extend(self.islands.iter().find(|i| i.id == id.to_string()).cloned());
                    }
                }
            }
            self.islands = now;
            self.islands_at = whole.then_some(height);
        }
        self.claim_sales();
    }
    fn island_refresh(&mut self) {
        if let Ok(n) = block_on(self.wallet.island_notes()) {
            self.island_notes = n.into_iter().map(note).collect();
        }
        if let Ok(s) = block_on(self.wallet.island_sales()) {
            self.island_sales = s.into_iter().map(sale).collect();
        }
        if let Ok(k) = block_on(self.wallet.island_keeper()) {
            self.keeper = k.map(|k| KeeperView {
                key: k.key,
                island: k.island.map(|i| i.to_string()),
                seat: k.seat,
                notes: k.notes,
                used_permille: k.used_permille,
                bond: k.office.as_ref().map(|o| Micro(o.bond)),
                earned: k.office.as_ref().map(|o| Micro(o.earned)),
                slashed: k.office.as_ref().is_some_and(|o| o.slashed),
                free_ms: k.office.as_ref().map(|o| o.free_ms).filter(|t| *t > 0),
            });
        }
    }
    /// What was received is shown to the chain by itself: who forgets it
    /// loses the money when its time is over.
    fn claim_sales(&mut self) {
        let due: Vec<Id> = self.island_sales.iter()
            .filter(|s| unclaimed(s))
            .filter_map(|s| s.id.parse().ok()).collect();
        let busy: Vec<Id> = self.wallet.payments().unwrap_or_default().iter()
            .filter(|p| p.status == Status::Pending)
            .filter_map(|p| match p.action { Action::IslandClaim { sale } => Some(sale), _ => None }).collect();
        for s in due.into_iter().filter(|s| !busy.contains(s)) {
            if let Ok(p) = block_on(self.wallet.prepare(Action::IslandClaim { sale: s })) {
                // A failure is tried again at the next look.
                let _ = block_on(self.wallet.confirm(&p.draft));
            }
        }
    }
    pub(super) fn island_show(&self) -> IslandSide {
        IslandSide {
            islands: self.islands.clone(),
            notes: self.island_notes.clone(),
            sales: self.island_sales.clone(),
            keeper: self.keeper.clone(),
        }
    }

    pub fn island_look(&mut self, number: &str) -> Answer<Island> {
        block_on(self.wallet.island(numbered(number)?)).map(island).map_err(say)
    }
    /// Only the person can say whether these seven are who they should be.
    pub fn island_approve(&mut self, number: &str, yes: bool) -> Answer<()> {
        block_on(self.wallet.island_approve(numbered(number)?, yes)).map_err(say)?;
        self.islands_at = None;
        Ok(())
    }
    pub fn island_key(&mut self, fresh: bool) -> Answer<String> {
        let k = block_on(self.wallet.island_keeper_key(fresh)).map_err(say)?;
        self.island_refresh();
        Ok(k)
    }
    pub fn island_admit(&mut self, seat: u8, key: &str, owner: &str) -> Answer<String> {
        block_on(self.wallet.island_admit(seat, key.trim(), owner.trim())).map_err(say)
    }

    pub fn island_sell(&mut self, amount: &str) -> Answer<(String, Handover)> {
        let (s, m) = block_on(self.wallet.island_sell(Self::money(amount)?)).map_err(say)?;
        self.island_refresh();
        Ok((s.digits, pack(ASK, &[m])))
    }
    /// Pay a request that was looked at before. This cannot be undone.
    pub fn island_pay(&mut self, text: &str, note: Option<&str>) -> Answer<Handover> {
        let (first, parts) = unpack(ASK, SAY, text)?;
        let m = parts.first().filter(|_| first).ok_or("This is not a request to be paid.")?;
        let note = note.map(id).transpose()?;
        let (_, reply) = block_on(self.wallet.island_pay(m, note)).map_err(say)?;
        self.island_refresh();
        Ok(pack(SAY, &[reply]))
    }
    pub fn island_meet(&mut self, note: &str) -> Answer<Handover> {
        block_on(self.wallet.island_meet(id(note)?)).map(|m| pack(SAY, &[m])).map_err(say)
    }
    /// Which keepers have not answered yet, and what to show them.
    pub fn island_round(&mut self, sale: &str) -> Answer<IslandRound> {
        let r = block_on(self.wallet.island_round(id(sale)?)).map_err(say)?;
        Ok(IslandRound { seats: seats(r.seats), message: pack(SAY, &[r.short]) })
    }
    pub fn island_accept(&mut self, sale_id: &str) -> Answer<()> {
        block_on(self.wallet.island_accept(id(sale_id)?)).map_err(say)?;
        self.island_refresh();
        Ok(())
    }
    /// A message from any other device on the island.
    pub fn island_message(&mut self, text: &str) -> Answer<IslandStep> {
        let (first, parts) = unpack(ASK, SAY, text)?;
        let mut out = IslandStep { step: IslandStepKind::Noted, amount: None, to: None, digits: None, sale: None, reply: None };
        if first {
            let v = block_on(self.wallet.island_look(parts.first().ok_or("This message is empty.")?)).map_err(say)?;
            out.step = IslandStepKind::Asked;
            out.amount = Some(Micro(v.amount));
            out.to = Some(v.to);
            out.digits = Some(v.digits);
            return Ok(out);
        }
        let mut replies = Vec::new();
        for p in parts {
            let (step, reply) = block_on(self.wallet.island_receive(&p)).map_err(say)?;
            replies.extend(reply);
            match step {
                Step::Sale(s) => {
                    out.step = IslandStepKind::Sale;
                    out.amount = Some(Micro(s.amount));
                    out.sale = Some(sale(s));
                }
                Step::Voted { .. } => out.step = IslandStepKind::Voted,
                Step::Conflict { .. } => out.step = IslandStepKind::Conflict,
                Step::Noted => {}
            }
        }
        if !replies.is_empty() {
            out.reply = Some(pack(SAY, &replies));
        }
        self.island_refresh();
        Ok(out)
    }

    pub(super) fn island_action(&self, act: &IslandAct) -> Answer<Action> {
        let mine = || self.keeper.as_ref().map(|k| k.key.clone()).ok_or("This computer is not a keeper.");
        Ok(match act {
            IslandAct::Open { keepers, bond, cap, fee } => {
                // "0.1" percent is 1000 millionths.
                let fee_ppm = if fee.trim().is_empty() { 0 } else {
                    let millionths = amount::parse(&fee.trim().replace(',', ".")).map_err(|_| "Type the fee as a percentage, for example 0.1.")?;
                    u32::try_from(millionths / 100).map_err(|_| "That fee is far too high.")?
                };
                Action::IslandOpen { keepers: keepers.split_whitespace().map(str::to_owned).collect(), bond: Self::money(bond)?, cap: Self::money(cap)?, fee_ppm }
            }
            IslandAct::Join { island, seat, approvals } => Action::IslandJoin {
                island: numbered(island)?, seat: *seat, approvals: approvals.split_whitespace().map(str::to_owned).collect(),
            },
            IslandAct::Leave => Action::IslandLeave { keeper: mine()? },
            IslandAct::Collect => Action::IslandCollect { keeper: mine()? },
            IslandAct::Lock { island, amount, fallback, minutes } =>
                Action::IslandLock { island: numbered(island)?, amount: Self::money(amount)?, fallback: *fallback, minutes: *minutes },
            IslandAct::Report { sale } => Action::IslandReport { sale: id(sale)? },
        })
    }
}
