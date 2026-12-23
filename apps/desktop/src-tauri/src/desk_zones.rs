//! Zones: which there are, moving coins in, out and across, going past
//! witnesses who are late, and opening one with others.
use super::*;
use bhram_wallet::joint;
use bhram_wallet::wallet::{zone_name, ZoneRow};
use view::{ZoneOpening, ZoneView};

const MAIN: &str = "main";

fn show(z: &ZoneRow) -> ZoneView {
    ZoneView {
        id: z.id.to_string(),
        name: zone_name(&z.id),
        balance: Micro(z.mine),
        reserve: Micro(z.reserve),
        validators: z.witnesses,
        waiting: z.waiting,
        late: z.late,
        used: z.kept,
    }
}

impl<C: Chain> Desk<C> {
    pub(super) fn zone_action(&self, act: &Act) -> Answer<Action> {
        let to = |who: &str| -> Answer<Option<String>> {
            if who.trim().is_empty() { Ok(None) } else { Ok(Some(self.recipient(who)?.address)) }
        };
        Ok(match act {
            Act::Zone { from, to: place, amount, who } => {
                let amount = Self::money(amount)?;
                match (from.as_str(), place.as_str()) {
                    (a, b) if a == b => return Err("Choose two different places.".into()),
                    (MAIN, zone) => Action::ZoneIn { zone: id(zone)?, amount, to: to(who)? },
                    (zone, MAIN) => Action::ZoneOut { zone: id(zone)?, amount, to: to(who)?, into: None },
                    (zone, other) => Action::ZoneOut { zone: id(zone)?, amount, to: to(who)?, into: Some(id(other)?) },
                }
            }
            Act::ZonePay { zone, to, amount } => {
                Action::ZonePay { zone: id(zone)?, to: self.recipient(to)?.address, amount: Self::money(amount)? }
            }
            Act::ZoneAsk { payment } => Action::ZoneAsk { payment: id(payment)? },
            Act::ZoneOpen { validators, amount } => Action::ZoneOpen {
                witnesses: validators.split_whitespace().map(str::to_string).collect(),
                amount: Self::money(amount)?,
            },
            _ => return Err("This is not about a zone.".into()),
        })
    }
    /// What the node says now; what it cannot say keeps its last state.
    pub(super) fn zones_sync(&mut self) {
        if let Ok(all) = block_on(self.wallet.zones()) {
            self.zones = all.iter().map(show).collect();
        }
    }
    /// See the own coins in a zone.
    pub fn zone_use(&mut self, zone: &str) -> Answer<()> {
        block_on(self.wallet.zone_use(id(zone)?)).map_err(say)?;
        let _ = self.sync();
        Ok(())
    }
    /// Make the step its witnesses do not make.
    pub fn zone_finish(&mut self, zone: &str) -> Answer<()> {
        block_on(self.wallet.zone_finish(id(zone)?)).map(drop).map_err(say)
    }
    /// The name others need to ask this validator as a witness.
    pub fn zone_validator(&self) -> Answer<String> {
        self.wallet.zone_witness().map_err(say)
    }
    pub fn zone_open_text(&self, payment: &str) -> Answer<JointOut> {
        joint_side::out(self.wallet.zone_open_text(id(payment)?).map_err(say)?, None)
    }
    pub fn zone_open_look(&self, text: &str) -> Answer<ZoneOpening> {
        let o = self.wallet.zone_opening(text).map_err(say)?;
        Ok(ZoneOpening {
            reserve: Micro(o.reserve),
            validators: o.witnesses.into_iter().map(|(address, signed, mine)| view::JointSigner { address, signed, mine }).collect(),
            complete: o.complete,
        })
    }
    /// Sign as a witness. The last signature sends it.
    pub fn zone_open_sign(&mut self, text: &str) -> Answer<JointOut> {
        let (text, _) = block_on(self.wallet.zone_open_sign(text)).map_err(say)?;
        debug_assert!(joint::from_text(&text).is_ok());
        joint_side::out(text, None)
    }
}
