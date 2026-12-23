//! Armed money in the open wallet, at both sides of the till.
use super::*;
use crate::armed::{self, Act, ArmedView, Move, Own, Record, Stage, Taken};
use crate::says::Says;
use bhram_core::{Decode, Encode};
use bhram_slip::armed::Promise;

fn no<T>(w: &str) -> Result<T> { Err(WalletError::NotAllowed(w.into())) }

impl State {
    /// Contracts whose calls only bring money home or finish a payment.
    pub(crate) fn is_lock(&self, contract: &Id) -> bool { self.locks.open.contains_key(contract) }
    fn busy(&self, contract: &Id) -> bool {
        self.payments.iter().any(|p| p.status == Status::Pending && matches!(&p.action, Action::ProgramCall { contract: c, .. } if c == contract))
    }
    /// The secrets for it, unless an older or another copy of this wallet
    /// may have shown some already.
    fn secrets(&self, r: &Record) -> Option<&Own> {
        let o = self.locks.own.get(r.marks.first()?)?;
        self.restored.is_none_or(|w| w.at_ms > 0 && o.made_ms >= w.at_ms).then_some(o)
    }
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    /// Whether the code is published on this network.
    pub async fn armed_rules(&self) -> Result<bool> {
        let mut trust = self.open_session()?.state.trust.clone();
        Ok(self.chain.program_record(&mut trust, crate::programs::package_key(armed::code()?.id)).await?.is_some())
    }

    /// Locked money of this wallet and, at a shop, of its customers, as of
    /// the last refresh. Works without a network.
    pub fn armed(&self) -> Result<Vec<ArmedView>> {
        let s = self.open_session()?;
        let st = &s.state;
        if st.is_taken() { return Ok(Vec::new()); }
        let (mine, now) = (st.signs_for(s.vault.address()), self.chain_now()?);
        let mut out: Vec<ArmedView> = st.payments.iter().filter(|p| p.status == Status::Pending).filter_map(|p| {
            let end_ms = armed::ends(&p.action)?;
            let pot = p.input_total.saturating_sub(p.change).saturating_sub(p.fee);
            Some(ArmedView { id: p.id, is_shop: false, other: armed::shop(&p.action)?, pot, grain: armed::grain_for(pot), end_ms,
                take_until_ms: end_ms.saturating_sub(armed::SHOP_MARGIN_MS), stage: Stage::Arming, price: None, forgotten: false, can: vec![] })
        }).collect();
        for (id, r) in &st.locks.open {
            let is_shop = mine.contains(&r.shop);
            if !is_shop && !mine.contains(&r.payer) { continue; }
            let (over, own, taken, busy) = (now >= r.end_ms, st.secrets(r), st.locks.taken.get(id), st.busy(id));
            let price = if is_shop { taken.map(|t| t.worth) } else { own.and_then(|o| o.grains).map(|g| r.grain.saturating_mul(g.into())) };
            let early = now < r.take_until_ms();
            let mut can = Vec::new();
            if !busy {
                if is_shop {
                    if !over && early && taken.is_none() { can.push(Move::Take); }
                    if !over && taken.is_none() { can.push(Move::Release); }
                } else {
                    if !over && early && own.is_some_and(|o| o.grains.is_none()) { can.push(Move::Pay); }
                    if !over && price.is_some() { can.push(Move::Show); }
                    if over { can.push(Move::Back); }
                }
            }
            out.push(ArmedView { id: *id, is_shop, other: if is_shop { &r.payer } else { &r.shop }.clone(), pot: r.pot, grain: r.grain, end_ms: r.end_ms,
                take_until_ms: r.take_until_ms(), stage: if over { Stage::Over } else if price.is_some() { Stage::Promised } else { Stage::Ready },
                price, forgotten: !is_shop && own.is_none(), can });
        }
        out.sort_by_key(|v| (v.end_ms, v.id));
        Ok(out)
    }
    fn locked(&self, contract: Id, needs: Move) -> Result<(Record, ArmedView)> {
        let v = self.armed()?.into_iter().find(|v| v.id == contract).ok_or(WalletError::NotAllowed("this wallet knows no such locked money; refresh first".into()))?;
        if !v.can.contains(&needs) {
            return no(match (v.stage, needs) {
                (Stage::Arming, _) => "it is not in a block yet",
                (Stage::Over, _) => "its time is over",
                (_, Move::Back) => "it comes back only after its end; the shop can let it go before",
                _ if v.forgotten => "this wallet came back from its words or a backup and may have paid from this money already; ask the shop to let it go, or wait for the end",
                (Stage::Promised, Move::Pay | Move::Take) => "a price is fixed already",
                (_, Move::Pay | Move::Take) => "it is too close to its end",
                _ => "this wallet cannot do that with it now",
            });
        }
        let r = self.open_session()?.state.locks.open.get(&contract).cloned().ok_or(WalletError::Internal("locked money"))?;
        Ok((r, v))
    }

    /// Worked out like any other payment. Then `confirm`.
    pub async fn prepare_armed(&mut self, act: &Act) -> Result<Preview> {
        let call = |contract: Id, call: &str| Action::ProgramCall { contract, call: call.into(), values: vec![], budget: None, slip_bps: 0, with: vec![] };
        let action = match act {
            Act::Rules {} => Action::ProgramPublish { package: hex::encode(&armed::code()?.bytes) },
            Act::Arm { shop, amount, lasts_ms } => self.arm(shop, *amount, *lasts_ms).await?,
            Act::Release { contract } => { self.locked(*contract, Move::Release)?; call(*contract, "release") }
            Act::Back { contract } => { self.locked(*contract, Move::Back)?; call(*contract, "give_back") }
        };
        self.prepare(action).await
    }
    /// New secrets, saved before anything on the chain names them.
    async fn arm(&mut self, shop: &str, amount: u64, lasts_ms: u64) -> Result<Action> {
        if !self.protocol.valid_address(shop) { return Err(WalletError::BadAddress("check it for a missing or wrong letter".into())); }
        if self.signs_for()?.iter().any(|a| a == shop) { return no("the shop has to be somebody else"); }
        if amount < armed::GRAIN { return Err(WalletError::BadAmount("must be at least 0.01")); }
        if amount > crate::amount::CAP_MICRO { return Err(WalletError::BadAmount("more than can ever exist")); }
        if !(armed::MIN_LIFE_MS..=armed::MAX_LIFE_MS).contains(&lasts_ms) { return no("it can be locked for two hours to seven days"); }
        let s = self.open_session()?;
        let (me, now) = (s.vault.address().to_string(), s.state.chain_ms);
        if now == 0 { return no("refresh first"); }
        let (own, grain) = (Own::new(random()?, now), armed::grain_for(amount));
        let marks = own.keys(amount, grain)?.marks();
        let first = marks.first().copied().map(Id).ok_or(WalletError::Internal("marks"))?;
        let marks: Vec<String> = marks.iter().map(|m| format!("#{}", hex::encode(m))).collect();
        let l = &mut self.session_mut()?.state.locks;
        l.tidy(now);
        l.own.insert(first, own);
        self.save().await?;
        let coins = |n: u64| format!("{} BHRAM", crate::programs::format_units(n, 6));
        Ok(Action::ProgramStart { package: armed::code()?.id, assets: vec![], budget: None, with: vec![], values: vec![
            format!("@{me}"), format!("@{shop}"), coins(grain), format!("[{}]", marks.join(", ")), format!("{} ms", now.saturating_add(lasts_ms)), coins(amount)] })
    }
    /// The same plan after its wait, with a fresh end and fresh secrets.
    pub(super) async fn arm_again(&mut self, a: Action, since_ms: u64) -> Result<Action> {
        let (Some(shop), Some(end)) = (armed::shop(&a), armed::ends(&a)) else { return Ok(a) };
        let Action::ProgramStart { values, .. } = &a else { return Ok(a) };
        let pot = values.get(5).and_then(|v| v.strip_suffix(" BHRAM")).and_then(|v| crate::amount::parse(v).ok()).ok_or(WalletError::Internal("a plan without its sum"))?;
        let lasts = end.saturating_sub(since_ms).clamp(armed::MIN_LIFE_MS, armed::MAX_LIFE_MS);
        self.arm(&shop, pot, lasts).await
    }

    fn grains(&self, contract: Id, price: u64) -> Result<(Record, u32)> {
        let (r, _) = self.locked(contract, Move::Pay)?;
        if price == 0 { return Err(WalletError::BadAmount("must be more than zero")); }
        if price > r.pot { return no("that is more than is locked for this shop"); }
        let (Some(n), Some(0)) = (price.checked_div(r.grain), price.checked_rem(r.grain)) else {
            return Err(WalletError::NotAllowed(format!("the price has to be a multiple of {} BHRAM", crate::amount::format(r.grain))));
        };
        Ok((r, u32::try_from(n).map_err(|_| WalletError::Internal("grains"))?))
    }
    /// What the person reads before `armed_promise`.
    pub fn armed_ask(&self, contract: Id, price: u64) -> Result<Says> {
        let (r, _) = self.grains(contract, price)?;
        Ok(crate::says::armed_price(&r, contract, price))
    }
    /// Sign the price: the message for the shop. Needs no network. The
    /// amount is on the disk before anybody sees a secret.
    pub async fn armed_promise(&mut self, contract: Id, price: u64) -> Result<String> {
        let (r, grains) = self.grains(contract, price)?;
        let first = *r.marks.first().ok_or(WalletError::Internal("marks"))?;
        let own = self.session_mut()?.state.locks.own.get_mut(&first).ok_or(WalletError::Internal("secrets"))?;
        own.grains = Some(grains);
        self.save().await?;
        let shown = self.open_session()?.state.locks.own.get(&first).and_then(|o| o.grains);
        if shown != Some(grains) { return no("another window of this wallet has just signed another price"); }
        self.message(contract, &r)
    }
    /// The same message once more.
    pub fn armed_show(&self, contract: Id) -> Result<String> {
        let (r, _) = self.locked(contract, Move::Show)?;
        self.message(contract, &r)
    }
    fn message(&self, contract: Id, r: &Record) -> Result<String> {
        let own = self.open_session()?.state.secrets(r).ok_or(WalletError::Internal("secrets"))?;
        let grains = own.grains.ok_or(WalletError::Internal("no price is fixed"))?;
        let p = own.keys(r.pot, r.grain)?.promise(&r.armed(contract), grains).map_err(|e| WalletError::NotAllowed(e.to_string()))?;
        Ok(crate::joint::pack(crate::joint::ARMED, &p.to_bytes()))
    }

    /// The shop's whole check, without a network: is this message worth the
    /// price? A good one is saved and collected by `armed_collect`.
    pub async fn armed_check(&mut self, contract: Id, price: u64, text: &str) -> Result<Says> {
        let (r, _) = self.locked(contract, Move::Take)?;
        if price == 0 { return Err(WalletError::BadAmount("must be more than zero")); }
        let bad = || WalletError::BadRequest("this is not a payment for this shop, or a part is missing; ask the customer to show it again");
        let p = crate::joint::unpack(crate::joint::ARMED, text).and_then(|b| Promise::from_bytes(&b).ok()).ok_or_else(bad)?;
        let worth = r.grain.saturating_mul(p.grains.into());
        if p.contract != contract.0 { return no("this payment is from other locked money; choose the right one in the list"); }
        if worth < price { return Err(WalletError::NotAllowed(format!("NOT PAID: the customer showed {} BHRAM", crate::amount::format(worth)))); }
        p.check(&r.armed(contract), price, self.chain_now()?).map_err(|_| bad())?;
        self.session_mut()?.state.locks.taken.insert(contract, Taken { promise: hex::encode(p.to_bytes()), worth });
        self.save().await?;
        Ok(crate::says::armed_good(&r, contract, worth, price))
    }
    /// Collect what was checked. Call it after each refresh; what fails is
    /// tried again next time. Returns how many were sent.
    pub async fn armed_collect(&mut self) -> Result<usize> {
        let st = &self.open_session()?.state;
        let now = self.chain_now()?;
        let mut due = Vec::new();
        for (i, t) in &st.locks.taken {
            let Some(r) = st.locks.open.get(i).filter(|r| now < r.end_ms && !st.busy(i)) else { continue };
            let Some(p) = hex::decode(&t.promise).ok().and_then(|b| Promise::from_bytes(&b).ok()) else { continue };
            let shown: Vec<String> = p.argument(r.marks.len()).iter().map(|b| format!("x\"{}\"", hex::encode(b))).collect();
            due.push(Action::ProgramCall { contract: *i, call: "collect".into(), values: vec![format!("[{}]", shown.join(", "))], budget: None, slip_bps: 0, with: vec![] });
        }
        let mut n = 0usize;
        for a in due {
            let Ok(p) = self.prepare(a).await else { continue };
            if self.confirm(&p.draft).await.is_ok() { n = n.saturating_add(1); }
        }
        Ok(n)
    }
}
