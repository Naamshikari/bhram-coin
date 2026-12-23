//! Offline cash between two people. The wallet decides every step; this
//! turns its messages into text and pictures that people can carry.
use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use bhram_wallet::offline::{OfflineAccount, OfflineInfo, Role, Step, PARAMS};

/// The first message of a payment, and all others. The name in front
/// keeps people from pasting an address or their words here.
const ASK: &str = "bhram-ask:";
const SAY: &str = "bhram-say:";
const MAX_TEXT: usize = 256 * 1024;
const MAX_PARTS: usize = 4;
const WRONG: &str = "This is not a message for this payment. Copy all of it and try again.";

pub fn pack(name: &str, parts: &[Vec<u8>]) -> Handover {
    let body: Vec<String> = parts.iter().map(|p| B64.encode(p)).collect();
    let text = format!("{name}{}", body.join("."));
    // A long message gets no picture; copying the text always works.
    let squares = qrcode(&text);
    Handover { size: squares.len(), dark: dark_path(&squares), text }
}
fn qrcode(text: &str) -> Vec<Vec<bool>> {
    let Ok(c) = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::L) else { return Vec::new() };
    let n = c.width();
    c.to_colors().chunks(n.max(1)).map(|r| r.iter().map(|x| *x == qrcode::Color::Dark).collect()).collect()
}
/// (it is the first message, its parts)
pub fn unpack(ask: &str, say: &str, text: &str) -> Answer<(bool, Vec<Vec<u8>>)> {
    // Line breaks come from mail and chat programs.
    let text: String = text.chars().filter(|c| !c.is_whitespace()).take(MAX_TEXT + 1).collect();
    let (first, body) = match (text.strip_prefix(ask), text.strip_prefix(say)) {
        (Some(b), _) => (true, b),
        (_, Some(b)) => (false, b),
        _ => return Err(WRONG.into()),
    };
    if text.len() > MAX_TEXT || body.split('.').count() > MAX_PARTS {
        return Err(WRONG.into());
    }
    let parts: Vec<Vec<u8>> = body.split('.').map(|p| B64.decode(p).map_err(|_| WRONG.to_string())).collect::<Answer<_>>()?;
    if parts.iter().any(Vec::is_empty) { Err(WRONG.into()) } else { Ok((first, parts)) }
}
fn digits(n: u32) -> String {
    let n = n % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

fn view(a: &OfflineAccount, i: OfflineInfo) -> OfflineView {
    let t = PARAMS.plain;
    OfflineView {
        opened: a.opened,
        registered: a.device_registered,
        free: Micro(a.free),
        limit: Micro(t.limit),
        bond_times: t.bond_ratio,
        life_ms: t.zero_ms,
        from_ms: a.can_make_from_ms,
        fresh_until_ms: i.fresh_until_ms,
        flagged: a.flagged,
        notes: i.notes.into_iter().map(note).collect(),
    }
}
fn note(n: bhram_wallet::offline::OfflineNote) -> OfflineNote {
    let (state, settles_ms) = match n.status {
        Status::Draft | Status::Pending => (NoteState::Draft, None),
        Status::Bonded => (NoteState::Bonded, None),
        Status::Settling { until_ms } => (NoteState::Settling, Some(until_ms)),
        Status::Final { .. } => (NoteState::Final, None),
        Status::Refused { .. } => (NoteState::Refused, None),
    };
    OfflineNote {
        id: n.id.to_string(),
        amount: Micro(n.value),
        role: match n.role {
            Role::Ready => NoteRole::Ready,
            Role::Given => NoteRole::Given,
            Role::Received => NoteRole::Received,
        },
        state,
        with: n.with,
        usable_until_ms: n.usable_until_ms,
        claim_before_ms: n.claim_before_ms,
        settles_ms,
        contested: n.contested,
    }
}

impl<C: Chain> Desk<C> {
    /// Ask the chain about the deposit, then claim what was received: a
    /// person who only opens the app must not lose a note to the clock.
    pub(super) fn offline_sync(&mut self) {
        let Ok(a) = block_on(self.wallet.offline_account()) else { return };
        self.offline_look(&a);
        self.settle_received();
        self.account = Some(a);
    }
    /// Notes changed on this device; the deposit is as last seen.
    fn offline_refresh(&mut self) {
        if let Some(a) = self.account.clone() {
            self.offline_look(&a);
        }
    }
    fn offline_look(&mut self, a: &OfflineAccount) {
        if let Ok(i) = block_on(self.wallet.offline_info()) {
            self.offline = Some(view(a, i));
        }
    }
    fn settle_received(&mut self) {
        let due: Vec<Id> = self.offline.iter().flat_map(|o| &o.notes)
            .filter(|n| n.role == NoteRole::Received && n.state == NoteState::Bonded)
            .filter_map(|n| n.id.parse().ok()).collect();
        let busy: Vec<Id> = self.wallet.payments().unwrap_or_default().iter()
            .filter(|p| p.status == Status::Pending)
            .filter_map(|p| match p.action { Action::OfflineClaim { note } => Some(note), _ => None }).collect();
        for n in due.into_iter().filter(|n| !busy.contains(n)) {
            if let Ok(p) = block_on(self.wallet.prepare(Action::OfflineClaim { note: n })) {
                // A failure is tried again at the next look.
                let _ = block_on(self.wallet.confirm(&p.draft));
            }
        }
    }

    pub fn offline_invite(&mut self, amount: &str) -> Answer<Handover> {
        let amount = Self::money(amount)?;
        block_on(self.wallet.offline_invite(amount)).map(|m| pack(ASK, &[m])).map_err(say)
    }

    pub fn offline_message(&mut self, text: &str) -> Answer<OfflineStep> {
        let (first, parts) = unpack(ASK, SAY, text)?;
        let mut out = OfflineStep { step: StepKind::Noted, amount: None, with: None, digits: None, claim_before_ms: None, warned: false, reply: vec![] };
        if first {
            let invite = parts.first().ok_or(WRONG)?;
            let (j, reply) = block_on(self.wallet.offline_join(invite)).map_err(say)?;
            out.step = StepKind::Joined;
            out.amount = Some(Micro(j.amount));
            out.with = Some(j.to);
            out.digits = Some(digits(j.words));
            out.reply.push(pack(SAY, &reply));
            return Ok(out);
        }
        let mut replies = vec![];
        for p in parts {
            let (step, reply) = block_on(self.wallet.offline_receive(&p)).map_err(say)?;
            replies.extend(reply);
            match step {
                Step::Connected { words } => {
                    out.step = StepKind::Connected;
                    out.digits = Some(digits(words));
                }
                Step::Offered(o) => {
                    out.step = StepKind::Offered;
                    out.amount = Some(Micro(o.amount));
                    out.with = Some(o.from);
                    out.digits = Some(digits(o.words));
                    out.claim_before_ms = Some(o.claim_before_ms);
                    out.warned = o.warned;
                }
                Step::Accepted => out.step = StepKind::Accepted,
                Step::Refused => out.step = StepKind::Refused,
                Step::Received(n) => {
                    out.step = StepKind::Received;
                    out.amount = Some(Micro(n.value));
                    out.with = n.with;
                }
                Step::Delivered => out.step = StepKind::Delivered,
                // Computers cannot measure the distance.
                Step::Token { .. } | Step::Noted => {}
            }
        }
        if !replies.is_empty() {
            out.reply.push(pack(SAY, &replies));
        }
        self.offline_refresh();
        Ok(out)
    }

    pub fn offline_answer(&mut self, yes: bool) -> Answer<Handover> {
        block_on(self.wallet.offline_answer(yes)).map(|m| pack(SAY, &[m])).map_err(say)
    }
    pub fn offline_give(&mut self) -> Answer<Handover> {
        let m = block_on(self.wallet.offline_give()).map_err(say)?;
        self.offline_refresh();
        Ok(pack(SAY, &[m]))
    }
    pub fn offline_stop(&mut self) {
        self.wallet.offline_stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_way_and_rubbish_is_refused() {
        let m = pack(SAY, &[vec![1, 2, 3], vec![255; 40]]);
        assert!(m.size > 0 && m.text.starts_with(SAY));
        let broken: String = m.text.chars().enumerate().flat_map(|(i, c)| if i % 20 == 19 { vec!['\n', c] } else { vec![c] }).collect();
        assert_eq!(unpack(ASK, SAY, &broken).unwrap(), (false, vec![vec![1, 2, 3], vec![255; 40]]));
        assert!(unpack(ASK, SAY, &pack(ASK, &[vec![9]]).text).unwrap().0);
        assert_eq!(pack(SAY, &[vec![7; 5000]]).size, 0, "too long for a picture");
        for bad in ["", "bhr1abc", "bhram-say:", "bhram-say:.", "bhram-say:é", "bhram-say:AA.AA.AA.AA.AA", &format!("{SAY}{}", "A".repeat(MAX_TEXT))] {
            assert!(unpack(ASK, SAY, bad).is_err(), "{}", &bad[..bad.len().min(20)]);
        }
        assert_eq!(digits(481_906), "481 906");
        assert_eq!(digits(7), "000 007");
    }
}
