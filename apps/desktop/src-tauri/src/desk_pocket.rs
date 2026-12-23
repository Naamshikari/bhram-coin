//! The daily pocket, what waits, the vault every wallet starts with, its
//! heir, and money locked for a shop. The wallet decides; this only passes
//! it on.
use super::*;
use bhram_wallet::policy::{self, Values};
use bhram_wallet::{armed, savings, says::Says};

/// The name before a payment out of locked money, for the other device.
const AT_THE_TILL: &str = "BHRAM-ARMED:";

fn rules(v: &Values) -> PocketRules {
    PocketRules { limit: Micro(v.limit), large: Micro(v.large), wait_ms: v.stranger_wait_ms }
}
pub(super) fn notice(n: policy::Notice) -> Notice {
    Notice { code: n.code.into(), level: n.level, text: n.text, until_ms: n.until_ms }
}
fn lock(v: armed::ArmedView) -> ArmedView {
    ArmedView {
        id: v.id.to_string(), shop: v.is_shop, other: v.other, amount: Micro(v.pot), grain: Micro(v.grain), end_ms: v.end_ms,
        take_until_ms: v.take_until_ms, state: v.stage, price: v.price.map(Micro), forgotten: v.forgotten, can: v.can,
    }
}
/// Setting a limit to nothing is allowed: then everything waits.
fn sum<C: Chain>(text: &str) -> Answer<u64> {
    if text.trim().trim_matches(['0', '.', ',']).is_empty() && text.contains('0') {
        return Ok(0);
    }
    Desk::<C>::money(text)
}

impl<C: Chain> Desk<C> {
    pub(super) fn pocket_show(&self, v: &mut View) {
        v.pocket = self.wallet.pocket().ok().map(|p| PocketView {
            rules: rules(&p.rules),
            next: p.next.map(|(r, from_ms)| PocketNext { rules: rules(&r), from_ms }),
            left: Micro(p.left),
            reach: Micro(p.reach),
            offline: Micro(p.offline),
            spare: p.spare.map(Micro),
            address: p.address,
            vault: p.contract.map(|c| c.to_string()),
            first: Micro(self.wallet.first_amount().unwrap_or(0)),
            waits: p.waits.into_iter().map(|w| WaitView {
                id: w.id.to_string(), to: w.to, amount: Micro(w.amount), why: w.why, since_ms: w.since_ms, until_ms: w.until_ms, over: w.over,
            }).collect(),
        });
        v.armed = self.wallet.armed().unwrap_or_default().into_iter().map(lock).collect();
    }
    /// After each refresh. The wallet is open, so its owner is here. What
    /// cannot be done now is tried again at the next one.
    pub(super) fn pocket_sync(&mut self) {
        let _ = block_on(self.wallet.chores());
        let _ = block_on(self.wallet.armed_collect());
    }

    pub(super) fn pocket_action(&mut self, act: &Act) -> Answer<Option<bhram_wallet::Preview>> {
        let heir = |d: &Self, text: &str| if text.trim().is_empty() { Ok(None) } else { d.recipient(text).map(|r| Some(r.address)) };
        let act = match act {
            Act::SafeStart { recovery, limit, heir: who } => {
                let first = self.wallet.first_amount().map_err(say)?;
                if first == 0 {
                    return Err("There is too little here for a vault yet. It can start as soon as some coins are here.".into());
                }
                savings::Act::StartPocket { amount: first, recovery: self.recipient(recovery)?.address, limit: sum::<C>(limit)?, heir: heir(self, who)? }
            }
            Act::Heir { vault: v, heir: who } => savings::Act::SetHeir { vault: id(v)?, heir: heir(self, who)? },
            Act::HeirMove { vault: v, step } => {
                let vault = id(v)?;
                match step {
                    HeirStep::Alive => savings::Act::Alive { vault },
                    HeirStep::Inherit => savings::Act::Inherit { vault },
                    HeirStep::FinishInherit => savings::Act::FinishInherit { vault },
                }
            }
            Act::SafeFeed { vault: v } => savings::Act::Feed { vault: id(v)? },
            Act::Arm { to, amount, lasts_ms } => {
                let act = armed::Act::Arm { shop: self.recipient(to)?.address, amount: Self::money(amount)?, lasts_ms: *lasts_ms };
                return block_on(self.wallet.prepare_armed(&act)).map(Some).map_err(say);
            }
            Act::ArmedRelease { id: c } => return block_on(self.wallet.prepare_armed(&armed::Act::Release { contract: id(c)? })).map(Some).map_err(say),
            Act::ArmedBack { id: c } => return block_on(self.wallet.prepare_armed(&armed::Act::Back { contract: id(c)? })).map(Some).map_err(say),
            _ => return Ok(None),
        };
        block_on(self.wallet.prepare_vault(&act)).map(Some).map_err(say)
    }

    /// The rules for strangers change here; the limit too, and if a vault
    /// holds it, that change has to be signed: the preview for it.
    pub fn pocket_set(&mut self, limit: &str, large: &str, wait_ms: u64) -> Answer<Option<Preview>> {
        let to = Values { limit: sum::<C>(limit)?, large: sum::<C>(large)?, stranger_wait_ms: wait_ms };
        let before = self.wallet.pocket().map_err(say)?;
        block_on(self.wallet.set_pocket(to)).map_err(say)?;
        let Some(vault) = before.contract else { return Ok(None) };
        let waiting = before.next.is_some_and(|(v, _)| v.limit != before.rules.limit);
        if to.limit == before.rules.limit && !waiting {
            return Ok(None);
        }
        let p = block_on(self.wallet.prepare_vault(&savings::Act::SetLimit { vault, limit: to.limit })).map_err(say)?;
        self.preview(p).map(Some)
    }
    pub fn wait_start(&mut self, draft: &str) -> Answer<()> {
        block_on(self.wallet.wait_start(draft)).map(|_| ()).map_err(say)
    }
    pub fn wait_stop(&mut self, wait: &str) -> Answer<()> {
        block_on(self.wallet.wait_stop(id(wait)?)).map_err(say)
    }
    pub fn wait_send(&mut self, wait: &str) -> Answer<Preview> {
        let p = block_on(self.wallet.wait_send(id(wait)?)).map_err(say)?;
        self.preview(p)
    }

    /// Words for the recovery wallet. Never saved.
    pub fn safe_words(&mut self) -> Answer<(Vec<String>, [usize; 3])> {
        let list: Vec<String> = self.wallet.second_words().map_err(say)?.split(' ').map(str::to_owned).collect();
        let ask = random3(list.len())?;
        self.second_ask = ask;
        Ok((list, ask))
    }
    /// The recovery address, once three of them came from the paper.
    pub fn safe_words_check(&mut self, answers: &[String]) -> Answer<String> {
        let given: Vec<(usize, String)> = self.second_ask.iter().zip(answers).map(|(i, a)| (i + 1, a.trim().to_lowercase())).collect();
        let asked: Vec<(usize, &str)> = given.iter().map(|(i, a)| (*i, a.as_str())).collect();
        self.wallet.second_words_written(&asked).map_err(|_| "One of these words does not match. Look at your paper again.".into())
    }
    pub fn safe_follow(&mut self, address: &str) -> Answer<()> {
        block_on(self.wallet.follow_safe(address.trim())).map_err(say)?;
        // Without a connection the next check finds it.
        let _ = self.sync();
        Ok(())
    }

    pub fn armed_ask(&self, lock: &str, price: &str) -> Answer<Says> {
        self.wallet.armed_ask(id(lock)?, Self::money(price)?).map_err(say)
    }
    pub fn armed_promise(&mut self, lock: &str, price: &str) -> Answer<Handover> {
        let text = block_on(self.wallet.armed_promise(id(lock)?, Self::money(price)?)).map_err(say)?;
        Ok(at_the_till(text))
    }
    pub fn armed_show(&self, lock: &str) -> Answer<Handover> {
        self.wallet.armed_show(id(lock)?).map(at_the_till).map_err(say)
    }
    pub fn armed_check(&mut self, lock: &str, price: &str, text: &str) -> Answer<Says> {
        if !text.trim().to_ascii_uppercase().starts_with(AT_THE_TILL) {
            return Err("This is not a payment for this shop. Ask the customer to show it again.".into());
        }
        block_on(self.wallet.armed_check(id(lock)?, Self::money(price)?, text)).map_err(say)
    }
}
fn at_the_till(text: String) -> Handover {
    let squares = bhram_wallet::request::qr(&text).unwrap_or_default();
    Handover { size: squares.len(), dark: dark_path(&squares), text }
}
