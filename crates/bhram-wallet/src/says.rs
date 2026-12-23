//! What a person reads before signing. The only place that writes it.
//!
//! Desktop, command line and web print these lines and add none of their
//! own about who is paid, how much or when. Every kind of action has its arm
//! in `says`, and there is no arm for "all others": a new action does not
//! compile before it is worded, and one that cannot be worded is an error,
//! so there is no draft to sign.
use crate::amount;
use crate::armed;
use crate::error::{Result, WalletError};
use crate::model::*;
use crate::programs::{format_units, CallPreview, CodeChange};
use crate::savings::{self, Record, Stage, DISPUTE_WAIT_MS, HEIR_WAIT_MS, OWNER_WAIT_MS, RECOVERY_WAIT_MS, SILENCE_MS};
use crate::wallet::Asked;
use serde::Serialize;

/// How a value is to be shown. Never cut any of them short.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Text,
    Amount,
    /// A whole address, public or private.
    Address,
    /// The number of a contract, code, asset, island or payment.
    Number,
    /// Milliseconds since 1970; the app shows them in the person's own time.
    Date,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line { pub label: String, pub value: String, pub kind: LineKind }
impl Line {
    /// For a terminal. Dates in UTC, and it says so.
    pub fn plain(&self) -> String {
        match (self.kind, self.value.parse()) {
            (LineKind::Date, Ok(ms)) => format!("{}: {}", self.label, utc(ms)),
            _ => format!("{}: {}", self.label, self.value),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Says {
    pub title: String,
    pub lines: Vec<Line>,
    /// What can go wrong. Show all of them.
    pub warnings: Vec<String>,
}

/// What the wallet knows about the draft besides the action itself.
pub struct Facts<'a> {
    pub me: &'a str,
    pub fee: u64,
    /// Goes out besides the fee, or into a module.
    pub amount: u64,
    pub receives: u64,
    /// In the purse that pays, afterwards.
    pub left: u64,
    pub again: bool,
    /// What the person typed, if the wallet makes it out of or into a vault.
    pub asked: Option<&'a Asked>,
    pub call: Option<&'a CallPreview>,
    /// The vault that is called.
    pub vault: Option<&'a Record>,
    /// The locked money that is called.
    pub locked: Option<&'a armed::Record>,
    /// The stake or bond it is about.
    pub position: Option<&'a Position>,
    /// The payment to be taken back.
    pub payment: Option<&'a Payment>,
    /// Name and decimals of the asset sent.
    pub asset: Option<(&'a str, u8)>,
}

impl Says {
    fn new(title: &str) -> Self { Self { title: title.into(), ..Self::default() } }
    fn put(mut self, label: &str, value: String, kind: LineKind) -> Self { self.lines.push(Line { label: label.into(), value, kind }); self }
    fn text(self, label: &str, v: impl Into<String>) -> Self { self.put(label, v.into(), LineKind::Text) }
    fn coins(self, label: &str, micro: u64) -> Self { self.put(label, bhram(micro), LineKind::Amount) }
    fn to(self, label: &str, a: &str) -> Self { self.put(label, a.trim_start_matches('@').into(), LineKind::Address) }
    fn number(self, label: &str, i: &Id) -> Self { self.put(label, i.to_string(), LineKind::Number) }
    fn date(self, label: &str, ms: u64) -> Self { self.put(label, ms.to_string(), LineKind::Date) }
    fn warn(mut self, w: &str) -> Self { self.warnings.push(w.into()); self }
    fn warn_if(self, yes: bool, w: &str) -> Self { if yes { self.warn(w) } else { self } }
    /// As text for a terminal.
    pub fn plain(&self) -> String {
        let mut out = self.title.clone();
        for l in &self.lines { out.push('\n'); out.push_str(&l.plain()); }
        for w in &self.warnings { out.push_str("\n! "); out.push_str(w); }
        out
    }
}

fn bhram(micro: u64) -> String { format!("{} BHRAM", amount::format(micro)) }

/// "3 days", "24 hours", "90 minutes": exact, never rounded.
fn span(ms: u64) -> String {
    for (unit, name) in [(86_400_000u64, "day"), (3_600_000, "hour"), (60_000, "minute"), (1_000, "second")] {
        let (Some(n), Some(0)) = (ms.checked_div(unit), ms.checked_rem(unit)) else { continue };
        if n > 0 && !(name == "day" && n == 1) { return format!("{n} {name}{}", if n == 1 { "" } else { "s" }); }
    }
    format!("{ms} ms")
}

/// Days since 1970 to a date (Howard Hinnant's algorithm).
fn utc(ms: u64) -> String {
    let all = i128::from(ms.checked_div(1000).unwrap_or(0));
    let (days, secs) = (all.div_euclid(86_400), all.rem_euclid(86_400));
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let part = |a: i128, b: i128| a.div_euclid(b);
    let yoe = part(doe.saturating_sub(part(doe, 1_460)).saturating_add(part(doe, 36_524)).saturating_sub(part(doe, 146_096)), 365);
    let doy = doe.saturating_sub(yoe.saturating_mul(365).saturating_add(part(yoe, 4)).saturating_sub(part(yoe, 100)));
    let mp = part(doy.saturating_mul(5).saturating_add(2), 153);
    let day = doy.saturating_sub(part(mp.saturating_mul(153).saturating_add(2), 5)).saturating_add(1);
    let month = if mp < 10 { mp.saturating_add(3) } else { mp.saturating_sub(9) };
    let year = yoe.saturating_add(era.saturating_mul(400)).saturating_add(i128::from(month <= 2));
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", part(secs, 3600), part(secs.rem_euclid(3600), 60))
}

const FOR_GOOD: &str = "This cannot be taken back once it is approved.";
const COMPARE: &str = "Compare the whole address with one you got another way. Bad programs swap addresses on their way through the clipboard.";

/// The words for one draft.
pub fn says(a: &Action, f: &Facts<'_>) -> Result<Says> {
    let missing = || WalletError::Internal("a draft without its facts");
    let position = || f.position.ok_or_else(missing);
    let noted = |s: Says, n: &Option<String>| match n { Some(n) => s.text("Note, kept on this device", n.as_str()), None => s };
    let s = match a {
        Action::Send { to, amount, note } => {
            let s = noted(Says::new("Send").coins("Amount", *amount).to("To", to), note);
            if to == f.me { s.warn("This is your own address. You would only pay the fee.") } else { s.warn(FOR_GOOD).warn(COMPARE) }
        }
        Action::PrivateSend { to, amount, note } => noted(Says::new("Send privately").coins("Amount", *amount).to("To", to).text("Check code of that address", check_code(to)), note)
            .warn(FOR_GOOD).warn("Ask the receiver for the check code of their private address, by voice or in person. It has to be the same."),
        Action::PrivateIn { amount } => Says::new("Make coins private").coins("Amount", *amount).text("To", "your own private balance")
            .warn("Everyone can see this amount going in."),
        Action::PrivateOut { amount, to } => Says::new("Make coins public").coins("Amount", *amount).to("To", to.as_deref().unwrap_or(f.me))
            .warn("Everyone can see this amount coming out, and where it goes."),
        Action::PrivateCombine {} => Says::new("Join private coins").text("To", "your own private balance"),
        Action::Stake { amount } => Says::new("Stake").coins("Amount", *amount).warn("Staked coins cannot be spent. They come back after a waiting time once you unstake."),
        Action::Unstake { .. } => Says::new("Unstake").coins("Amount", position()?.amount).to("Back to", f.me).warn("They arrive after a waiting time and earn nothing meanwhile."),
        Action::Duty { on: true, .. } => Says::new("Let this node answer for your stake").coins("Stake", position()?.amount)
            .warn("The node you are connected to answers from now on, and nobody else. It cannot move the stake. While it is off, the stake earns nothing."),
        Action::Duty { on: false, .. } => Says::new("Let nobody answer for your stake").coins("Stake", position()?.amount).warn("It earns nothing until you name a node again."),
        Action::Bond { amount } => Says::new("Post a bond").coins("Amount", *amount)
            .warn("The network destroys the bond if this wallet's voting key signs two versions of a block, which happens when it runs on two computers."),
        Action::Unbond { amount, .. } => Says::new("Take the bond back").coins("Amount", *amount).to("Back to", f.me).warn("You stop validating. The bond arrives after a waiting time."),
        Action::Withdraw { .. } => Says::new("Take out").coins("Amount", position()?.amount).to("To", f.me),
        Action::Faucet { amount } => Says::new("First coins").coins("Amount", *amount).to("To", f.me),
        Action::LockUp { template, amount, note } => noted(lock(template, *amount, f.me), note),
        Action::Release { note, how, to } => {
            let s = Says::new("Take coins out of a lock").to("To", to.as_deref().unwrap_or(f.me)).number("Lock", note);
            match how {
                Unlock::Key => s,
                Unlock::Claim { .. } => s.warn("Your secret becomes public. Anyone can then use it wherever else it opens something."),
                Unlock::Refund => s.text("Why", "it was not claimed in time"),
                Unlock::Draw { amount } => s.coins("Taken now", *amount),
            }
        }
        Action::Combine {} => Says::new("Join small coins").to("To", f.me),
        Action::Cancel { payment } => {
            let p = f.payment.ok_or_else(missing)?;
            let s = Says::new("Take coins back").to("Back to", f.me).number("Instead of payment", payment);
            let s = match (&p.action, p.action.amount()) {
                (Action::Send { to, amount, .. } | Action::PrivateSend { to, amount, .. }, _) => s.coins("That one pays", *amount).to("That one pays to", to),
                (_, 0) => s,
                (_, n) => s.coins("That one moves", n),
            };
            s.warn("Only one of the two can happen. If the first is approved before this one, it stands.")
        }
        Action::OfflineDeposit { amount } => Says::new("Add to the offline deposit").coins("Amount", *amount).warn("If this wallet ever hands one note to two people, the deposit pays them."),
        Action::OfflineWithdraw { amount } => Says::new("Take out of the offline deposit").coins("Amount", *amount).to("To", f.me),
        Action::OfflineRegister { evidence } => Says::new("Allow offline notes on this device")
            .text("Security chip", if evidence.is_some() { "shown to the network" } else { "none" }).warn("Whoever has this device open can hand out notes from your deposit."),
        Action::OfflineMake { amount } => Says::new("Prepare an offline note").coins("Worth", *amount)
            .warn("Part of your deposit stands behind it until it is settled. Give it to one person only: a second copy costs the deposit and marks this wallet for good."),
        Action::OfflineClaim { note } => Says::new("Settle an offline note").to("To", f.me).number("Note", note).warn("It is final only after the waiting time, if no copy turns up."),
        Action::IslandOpen { keepers, bond, cap, fee_ppm } => {
            let mut s = Says::new("Open an island").coins("Bond of each keeper", *bond).coins("All notes together at most", *cap).text("For the keepers", percent(*fee_ppm));
            for (i, k) in keepers.iter().enumerate() { s = s.to(&format!("Keeper {}", i.saturating_add(1)), k); }
            s.warn("The seven cannot be changed by you later. Together they decide every payment there.")
        }
        Action::IslandJoin { island, seat, .. } => Says::new("Take a keeper's seat").coins("Your bond", f.amount).number("Island", island).text("Seat", seat.saturating_add(1).to_string())
            .warn("You lose the bond if this device ever signs two payments of one note. Keep only one copy of it."),
        Action::IslandLeave { keeper } => Says::new("Leave the keeper's seat").to("Keeper key", keeper).to("Bond back to", f.me).warn("The bond arrives after a waiting time."),
        Action::IslandCollect { keeper } => Says::new("Take out what the keeper earned").to("Keeper key", keeper).to("To", f.me),
        Action::IslandLock { island, amount, fallback, minutes } => Says::new("Prepare an island note").coins("Worth", *amount).coins("Set aside with fee and bond", f.amount).number("Island", island)
            .text("Can be paid for", span(u64::from(*minutes).saturating_mul(60_000)))
            .text("With fewer than five keepers", if *fallback { "possible, on your bond" } else { "not possible" })
            .warn("Pay it to one person only: a second payment costs the bond."),
        Action::IslandClaim { sale } => Says::new("Show a received island payment to the network").to("To", f.me).number("Sale", sale),
        Action::IslandReport { sale } => Says::new("Report a copied island note").number("Sale", sale).warn("The network takes the cheater's bond if the proof is right."),
        Action::Recover { from } => return Ok(Says::new("Recover a wallet").to("Everything of", from).to("Passes to", f.me).text("After", span(bhram_core::params::RECOVERY_WAIT_MS))
            .coins("Fee, paid by that wallet", f.fee).warn("Until then its owner can stop it.").warn("Coins received offline are not part of it.")),
        Action::CancelRecovery {} => Says::new("Stop the recovery of this wallet").to("Stays with", f.me)
            .warn("Whoever started it has your 24 words. Move your coins to a new wallet right after this."),
        Action::Collect { from } => Says::new("Bring coins here").to("From", from).to("To", f.me),
        Action::AssetSend { asset, units, to } => {
            let (name, decimals) = f.asset.ok_or_else(missing)?;
            Says::new("Send an asset").put("Amount", format!("{} {name}", format_units(*units, decimals)), LineKind::Amount).number("Asset", asset).to("To", to)
                .warn("Names of assets can be copied; only the number tells two apart.").warn(FOR_GOOD).warn(COMPARE)
        }
        Action::ProgramPublish { .. } => {
            let c = f.call.ok_or_else(missing)?;
            Says::new("Publish a contract's code").text("Name", c.name.as_str()).number("Code", &c.package).text("Its rules", changing(c.can_change))
                .warn("It becomes public and can never be removed.")
        }
        Action::ProgramStart { package, .. } => {
            let c = f.call.ok_or_else(missing)?;
            if *package == savings::pocket_code()?.id { safe_start(c)? } else if *package == savings::code()?.id { vault_start(c)? } else if *package == armed::code()?.id { armed_start(c)? } else { called(c, "Start a contract")? }
        }
        Action::ProgramCall { slip_bps, .. } => {
            let c = f.call.ok_or_else(missing)?;
            if let Some(x) = f.asked { by_safe(x) } else if let Some(v) = f.vault { vault(c, v)? } else if let Some(l) = f.locked { armed_call(c, l)? } else {
                let s = called(c, "Ask a contract")?;
                if *slip_bps > 0 { s.text("It may turn out worse by", percent(u32::from(*slip_bps).saturating_mul(100))) } else { s }
            }
        }
        Action::ProgramUpgrade { contract, change } => match change {
            CodeChange::Announce { package } => Says::new("Announce new rules").number("Contract", contract).number("New code", package)
                .warn("Everyone who uses the contract gets these rules after its waiting time. Be sure what this code does."),
            CodeChange::Withdraw => Says::new("Take an announcement back").number("Contract", contract),
            CodeChange::Activate => Says::new("Use the new rules").number("Contract", contract).warn("Everyone who uses this contract gets the new rules at once."),
        },
    };
    let s = if f.receives > 0 { s.coins("You receive", f.receives) } else { s };
    Ok(s.coins("Fee", f.fee).coins(if private_purse(a) { "Left in your private balance" } else { "Left to spend after" }, f.left)
        .warn_if(f.again, "The same payment is already waiting for approval. Go on only if you want it twice."))
}
/// Paid out of private money.
pub fn private_purse(a: &Action) -> bool { matches!(a, Action::PrivateSend { .. } | Action::PrivateOut { .. } | Action::PrivateCombine {}) }

fn percent(ppm: u32) -> String { format!("{}%", amount::format(u64::from(ppm).saturating_mul(100))) }
fn changing(can: bool) -> &'static str { if can { "can be replaced after a public waiting time" } else { "can never change" } }

/// Six digits of an address too long to compare by eye.
pub fn check_code(address: &str) -> String { digits(&crate::host::digest(address.as_bytes())) }
/// Two people compare these on two screens.
pub(crate) fn digits(hash: &[u8; 32]) -> String {
    let n = hash.iter().take(8).fold(0u64, |n, b| n.wrapping_shl(8) | u64::from(*b)).checked_rem(1_000_000).unwrap_or(0);
    format!("{:03} {:03}", n.checked_div(1000).unwrap_or(0), n.checked_rem(1000).unwrap_or(0))
}

fn lock(t: &Template, value: u64, me: &str) -> Says {
    match t {
        Template::Timelock { to, unlock_at_ms } => Says::new("Lock until a date").coins("Amount", value).to("For", to).date("Can be spent from", *unlock_at_ms)
            .warn("Nobody can move these coins before that, not even you.").warn_if(to != me, "Then they belong to that address, not to you.").warn_if(to != me, COMPARE),
        Template::Hashlock { to, hash, refund_to, refund_at_ms } => Says::new("Lock against a secret").coins("Amount", value).to("For whoever has the secret at", to)
            .number("Hash of the secret", hash).date("Goes back from", *refund_at_ms).to("Back to", refund_to.as_deref().unwrap_or(me)).warn(COMPARE),
        Template::MultiKey { needed, members } => {
            let mut s = Says::new("Lock for a group").coins("Amount", value).text("Needed to pay it out", format!("{needed} of {}", members.len()));
            for (i, m) in members.iter().enumerate() { s = s.to(&format!("Member {}", i.saturating_add(1)), m); }
            s.warn("If too many of them lose their keys, the coins are lost.")
        }
        Template::Allowance { to, limit, period_ms, revocable, expires_at_ms, payees } => {
            let mut s = Says::new("Set a spending limit").coins("Set aside in all", value).to("Who may spend it", to).coins("At most", *limit).text("In every", span(*period_ms));
            s = match expires_at_ms { Some(t) => s.date("Ends", *t), None => s.text("Ends", "never by itself") };
            if payees.is_empty() { s = s.text("May pay", "anyone, itself included"); }
            for p in payees { s = s.to("May pay only", p); }
            s.warn("It can spend up to the limit without asking you. What it has paid does not come back.")
                .warn_if(!*revocable, "You cannot take it back before it ends.").warn(COMPARE)
        }
    }
}

fn value<'a>(c: &'a CallPreview, name: &str) -> Result<&'a str> {
    c.values.iter().find(|v| v.name == name).and_then(|v| v.value.as_deref()).ok_or(WalletError::Internal("a value of the vault"))
}
fn vault_start(c: &CallPreview) -> Result<Says> {
    Ok(Says::new("Fill a new vault").put("Amount", value(c, "money")?.into(), LineKind::Amount).to("Owner", value(c, "owner")?).to("Recovery wallet", value(c, "recovery")?)
        .text("Coins leave only after", span(OWNER_WAIT_MS))
        .warn("The recovery address can never be changed. Be sure that you, and nobody else, can open that wallet.").warn(COMPARE))
}

/// The two sentences of docs/SLIPS.md, 7.5. Everybody has to read them
/// before money is locked.
pub const ARMED_OPEN: &str = "Everyone can see this: who pays, which shop, how much you lock, what you spend, and when. For a private payment, pay the normal way.";
pub const ARMED_STUCK: &str = "Until the shop finishes or the time runs out, you cannot use this money for anything else.";
fn armed_start(c: &CallPreview) -> Result<Says> {
    let end = value(c, "end")?.strip_suffix(" ms").and_then(|t| t.parse().ok()).ok_or(WalletError::Internal("the end of a lock"))?;
    Ok(Says::new("Lock money for a shop").put("Amount", value(c, "pot")?.into(), LineKind::Amount).to("Only this shop can take it", value(c, "shop")?)
        .date("The rest comes back at the latest", end).put("Prices in steps of", value(c, "grain")?.into(), LineKind::Amount)
        .warn(ARMED_OPEN).warn(ARMED_STUCK).warn(COMPARE))
}
/// A call on locked money. One that is not known here cannot be signed.
fn armed_call(c: &CallPreview, r: &armed::Record) -> Result<Says> {
    let s = match c.action.as_str() {
        "collect" => Says::new("Collect a customer's payment").coins("Was locked", r.pot).to("From", &r.payer),
        "release" => Says::new("Let a customer's money go").coins("All of it", r.pot).to("Back to", &r.payer).warn("If the customer has paid you from it, do not do this."),
        "give_back" => Says::new("Take locked money back").coins("All of it", r.pot).to("Back to", &r.payer),
        other => return Err(WalletError::NotAllowed(format!("this app does not know what \"{other}\" does to locked money, so it does not sign it"))),
    };
    Ok(waits(if let Some(i) = &c.contract { s.number("Locked money", i) } else { s }, c))
}
/// At the till, before the price is signed.
pub fn armed_price(r: &armed::Record, contract: Id, price: u64) -> Says {
    Says::new("Pay from locked money").coins("Price", price).to("To", &r.shop).coins("Comes back to you", r.pot.saturating_sub(price)).number("Locked money", &contract)
        .warn("You can sign one price only. If it is wrong, the shop has to let the money go and you begin again.").warn(FOR_GOOD)
}
/// What the shop reads after a good check.
pub fn armed_good(r: &armed::Record, contract: Id, worth: u64, price: u64) -> Says {
    Says::new("Paid").coins("The customer showed", worth).to("From", &r.payer).number("Locked money", &contract)
        .warn_if(worth > price, "This is more than the price.")
        .put("Collect before", r.end_ms.to_string(), LineKind::Date).warn("It is yours only when it is collected. This wallet does that as soon as it is connected: connect it before that time.")
}

/// The vault that is paid, or the person where no vault is named.
fn receiver(c: &CallPreview) -> Result<String> {
    let door = c.values.iter().find(|v| v.name == "door").and_then(|v| v.value.as_deref()).and_then(savings::door_of);
    match door {
        Some(i) => bhram_core::contract_text(&i.0).map_err(|_| WalletError::Internal("the address of a vault")),
        None => Ok(value(c, "to")?.to_string()),
    }
}
fn coins_in(text: &str) -> Option<u64> { amount::parse(text.strip_suffix(" BHRAM")?.trim()).ok() }
/// The vault every wallet starts with.
fn safe_start(c: &CallPreview) -> Result<Says> {
    let (owner, heir) = (value(c, "owner")?, value(c, "heir")?);
    let s = Says::new("Start your vault").put("Goes in", value(c, "money")?.into(), LineKind::Amount).put("Can leave in 24 hours at once", value(c, "limit")?.into(), LineKind::Amount)
        .text("Everything else leaves after", span(OWNER_WAIT_MS)).to("Recovery address", value(c, "recovery")?);
    let s = if heir == owner { s.text("Heir", "nobody yet") } else { s.to("Heir", heir) };
    Ok(s.warn("The recovery address can never be changed. Be sure that you, and nobody else, can open that wallet.")
        .warn("Everybody can read how much is in a vault, its limit and these addresses."))
}
/// A payment that the wallet makes out of or into a vault, as it was typed.
fn by_safe(x: &Asked) -> Says {
    let s = Says::new("Send").coins("Amount", x.amount).to("To", &x.to);
    let s = if x.from_safe { s.text("From", "your vault") } else { s };
    let s = match &x.note { Some(n) => s.text("Note, kept on this device", n.as_str()), None => s };
    if x.waits { s.text("Leaves after", span(OWNER_WAIT_MS)).warn("It is more than your pocket has left. You can stop it until it has left.").warn(COMPARE) } else { s.warn(FOR_GOOD).warn(COMPARE) }
}

/// A call on the app's own vault, in its own words. One that is not known
/// here cannot be signed.
fn vault(c: &CallPreview, v: &Record) -> Result<Says> {
    let s = match c.action.as_str() {
        "deposit" => Says::new("Put coins into the vault").put("Amount", value(c, "more")?.into(), LineKind::Amount).text("Coins leave only after", span(OWNER_WAIT_MS)),
        "ask" => Says::new("Take coins out of the vault").put("Amount", value(c, "n")?.into(), LineKind::Amount).to("To", &receiver(c)?).text("Leaves after", span(OWNER_WAIT_MS))
            .warn("You can say no until they have left.").warn(COMPARE),
        "take_request_back" => Says::new("Keep the coins in the vault").coins("Stays in", v.amount),
        "refuse" => Says::new("Say no to the owner's key").coins("Stays in", v.amount).warn("From now on only both keys together can move the coins."),
        "refuse_fetch" => Says::new("Say no to the recovery key").coins("Stays in", v.amount)
            .warn("From now on you alone cannot take coins out any more, only both keys together. If the recovery key was stolen, move the coins with both keys next."),
        "fetch" => Says::new("Fetch everything with the recovery key").coins("All of it", v.amount).to("To", &v.recovery)
            .text("Leaves after", span(if v.stage == Stage::Dispute { DISPUTE_WAIT_MS } else { RECOVERY_WAIT_MS })).warn("The owner's key can say no until then."),
        "agree" => Says::new("Move a vault with both keys").coins("All of it", v.amount).to("To", value(c, "to")?).text("Leaves after", span(OWNER_WAIT_MS))
            .warn("Both keys have to sign. After that nobody but the two together can stop it.").warn(COMPARE),
        "finish" => Says::new("Let the coins leave the vault").coins("Amount", v.sum).to("To", &v.target),
        "finish_all" => Says::new("Let everything leave the vault").coins("All of it", v.amount).to("To", &v.target),
        "spend" => Says::new("Pay from your vault").put("Amount", value(c, "n")?.into(), LineKind::Amount).to("To", &receiver(c)?).warn(FOR_GOOD).warn(COMPARE),
        "set_limit" => {
            let raise = v.pocket.as_ref().is_none_or(|p| value(c, "n").ok().and_then(coins_in).is_none_or(|n| n > p.limit));
            Says::new("Change your pocket").put("Can leave in 24 hours at once", value(c, "n")?.into(), LineKind::Amount)
                .text("Counts", if raise { "after 24 hours; you can put it back until then" } else { "at once" })
        }
        "set_heir" => {
            let to = value(c, "k")?;
            if to.trim_start_matches('@') == v.owner { Says::new("Name nobody as heir").warn("If both keys are lost, what is in the vault stays there for good.") } else {
                Says::new("Name an heir").to("Heir", to).text("May ask after", format!("{} without a signature of yours", span(SILENCE_MS))).text("Then waits", span(HEIR_WAIT_MS))
                    .warn("Everybody can read this address. Use one that is used for nothing else.").warn("Tell them about it. BHRAM does not.").warn(COMPARE)
            }
        }
        "alive" => Says::new("Say that you are here").coins("Stays in", v.amount).text("The heir", "can ask again only after a year without a signature"),
        "inherit" => Says::new("Ask for everything as heir").coins("All of it", v.amount).to("From", &v.owner).text("Yours after", span(HEIR_WAIT_MS)).warn("A signature of either key of this vault ends it."),
        "finish_inherit" => Says::new("Let everything go to the heir").coins("All of it", v.amount).to("To", v.pocket.as_ref().map_or("", |p| p.heir.as_str())),
        "rescue" => Says::new("Send everything to the recovery wallet at once").coins("All of it", v.amount).to("To", &v.recovery).text("Leaves", "at once, with no way to say no")
            .warn("If the words of the recovery wallet were stolen or lost, the coins are gone. Say no instead."),
        other => return Err(WalletError::NotAllowed(format!("this app does not know what \"{other}\" does to a vault, so it does not sign it"))),
    };
    let s = if let Some(i) = &c.contract { s.number("Vault", i) } else { s };
    Ok(waits(s, c))
}
fn waits(mut s: Says, c: &CallPreview) -> Says {
    for w in &c.with { s = s.to("Has to sign too", w); }
    if let Some(t) = c.until_ms { s = s.date("Void after", t); }
    s
}

/// Any other contract: number, values and the worst it can do.
fn called(c: &CallPreview, title: &str) -> Result<Says> {
    let mut s = Says::new(title).text("Name, as its author wrote it", c.name.as_str());
    s = match &c.contract { Some(i) => s.number("Contract", i), None => s.number("Code", &c.package) };
    s = s.text("Action", c.action.as_str());
    for (name, id) in &c.assets { let l = format!("Asset {name}"); s = match id { Some(i) => s.number(&l, i), None => s.text(&l, "BHRAM") }; }
    for v in &c.values { s = named(s, &v.name, v.value.as_deref().ok_or(WalletError::Internal("a value of the call"))?); }
    for x in &c.changes {
        let sum = format!("{} {}", format_units(x.units, x.decimals), if x.symbol.is_empty() { "of an asset without a name" } else { &x.symbol });
        s = s.put(if x.gives { "You give at most" } else { "You get at least" }, sum, LineKind::Amount);
        if let Some(a) = &x.asset { s = s.number("That asset", a); }
    }
    s = s.text("Its rules", changing(c.can_change));
    Ok(waits(s, c).warn_if(c.changes.is_empty() && c.contract.is_some(), "Nothing comes to you or leaves you now, except the fee.")
        .warn_if(c.signs_inside, "The contract sees your signature and may use your rights inside it, for this one call.")
        .warn("The network holds the contract to its rules, good or bad. Names can be copied: compare the number."))
}
/// A value as BHRAM Script writes it.
fn named(s: Says, name: &str, v: &str) -> Says {
    if let Some(a) = v.strip_prefix('@') { return s.to(name, a); }
    match v.strip_suffix(" ms").and_then(|t| t.parse::<u64>().ok()).filter(|t| *t > 1_000_000_000_000) { Some(t) => s.date(name, t), None => s.text(name, v) }
}

/// Somebody else's transaction that this wallet should sign as well.
pub struct Joint<'a> {
    pub call: &'a CallPreview,
    pub vault: Option<&'a Record>,
    pub payer: &'a str,
    pub until_ms: u64,
    /// This wallet has used the contract before.
    pub known: bool,
}
pub fn joint(j: &Joint<'_>) -> Result<Says> {
    let s = match j.vault {
        // One key alone can do everything else. Being asked to add one's
        // own to it is a trick.
        Some(v) if j.call.action == "agree" => vault(j.call, v)?,
        Some(_) => return Err(WalletError::NotAllowed("only moving everything with both keys needs a second signature; what this text asks for, one key could do alone. Do not trust whoever sent it".into())),
        None => called(j.call, "Sign a contract together")?,
    };
    Ok(s.to("Made and paid for by", j.payer).date("Void after", j.until_ms)
        .warn_if(!j.known, "This wallet has never used this contract.")
        .warn("Sign only if you asked for this yourself."))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn facts() -> Facts<'static> {
        Facts { me: "bhr1me", fee: 1000, amount: 0, receives: 0, left: 5_000_000, again: false, asked: None, call: None, vault: None, locked: None, position: None, payment: None, asset: None }
    }
    fn has(s: &Says, kind: LineKind, v: &str) -> bool { s.lines.iter().any(|l| l.kind == kind && l.value == v) }

    #[test]
    fn everyone_who_gets_something_is_named_whole() {
        let far = "bhr1".to_string() + &"q".repeat(58);
        for a in [
            Action::Send { to: far.clone(), amount: 7, note: Some("order 7".into()) },
            Action::PrivateSend { to: far.clone(), amount: 7, note: None },
            Action::PrivateOut { amount: 7, to: Some(far.clone()) },
            Action::LockUp { template: Template::Timelock { to: far.clone(), unlock_at_ms: 9 }, amount: 7, note: None },
            Action::LockUp { template: Template::Allowance { to: far.clone(), limit: 3, period_ms: 86_400_000, revocable: true, expires_at_ms: None, payees: vec![] }, amount: 7, note: None },
            Action::LockUp { template: Template::MultiKey { needed: 1, members: vec![far.clone()] }, amount: 7, note: None },
            Action::Release { note: Id([1; 32]), how: Unlock::Key, to: Some(far.clone()) },
            Action::Collect { from: far.clone() }, Action::Recover { from: far.clone() },
        ] {
            let s = says(&a, &facts()).unwrap();
            assert!(has(&s, LineKind::Address, &far), "{a:?}");
            assert!(s.lines.iter().any(|l| l.label.starts_with("Fee")), "{a:?}");
        }
        let s = says(&Action::Send { to: far, amount: 7, note: Some("order 7".into()) }, &facts()).unwrap();
        assert!(has(&s, LineKind::Text, "order 7") && has(&s, LineKind::Amount, "0.000007 BHRAM"));
    }

    fn call(action: &str, values: &[(&str, &str)]) -> CallPreview {
        CallPreview { contract: Some(Id([3; 32])), package: savings::code().unwrap().id, name: "Savings".into(), action: action.into(),
            values: values.iter().map(|(n, v)| crate::programs::Named { name: (*n).into(), kind: String::new(), value: Some((*v).into()) }).collect(),
            assets: vec![], changes: vec![], signs_inside: true, promises: vec![], can_change: false, with: vec![], until_ms: None }
    }
    fn record() -> Record {
        Record { owner: "bhr1owner".into(), recovery: "bhr1cold".into(), amount: 50_000_000, stage: Stage::Quiet, sum: 0, target: "bhr1cold".into(), ready_ms: 0, into: None, pocket: None }
    }
    #[test]
    fn the_whole_vault_is_worded_and_nothing_unknown_is_signed() {
        let v = record();
        for f in savings::code().unwrap().package.actions.iter().chain(&savings::pocket_code().unwrap().package.actions) {
            let c = call(&f.name, &[("more", "1.0 BHRAM"), ("n", "1.0 BHRAM"), ("to", "@bhr1far"), ("k", "@bhr1kid")]);
            assert!(vault(&c, &v).is_ok(), "{}", f.name);
        }
        assert!(matches!(vault(&call("sweep", &[]), &v), Err(WalletError::NotAllowed(_))));
        let s = vault(&call("rescue", &[]), &v).unwrap();
        assert!(s.plain().contains("at once") && has(&s, LineKind::Address, "bhr1cold"));
    }
    #[test]
    fn a_second_signature_on_a_vault_is_for_agree_only() {
        let v = record();
        let ask = |c: &CallPreview| joint(&Joint { call: c, vault: Some(&v), payer: "bhr1cold", until_ms: 5, known: true });
        for one in ["rescue", "ask", "fetch", "refuse", "refuse_fetch", "take_request_back", "finish", "finish_all", "deposit"] {
            assert!(ask(&call(one, &[("more", "1.0 BHRAM"), ("n", "1.0 BHRAM"), ("to", "@bhr1far")])).is_err(), "{one}");
        }
        let s = ask(&call("agree", &[("to", "@bhr1far")])).unwrap();
        assert!(has(&s, LineKind::Address, "bhr1far") && has(&s, LineKind::Amount, "50 BHRAM") && s.plain().contains("24 hours"));
    }
    #[test]
    fn locked_money_says_that_it_is_public_and_stuck_and_signs_nothing_unknown() {
        let r = armed::Record { payer: "bhr1me".into(), shop: "bhr1shop".into(), pot: 50_000_000, grain: 10_000, marks: vec![Id([1; 32])], end_ms: 1_800_000_000_000 };
        for f in &armed::code().unwrap().package.actions { assert!(armed_call(&call(&f.name, &[]), &r).is_ok(), "{}", f.name); }
        assert!(armed_call(&call("sweep", &[]), &r).is_err());
        let s = armed_start(&call("create", &[("pot", "50.000000 BHRAM"), ("shop", "@bhr1shop"), ("end", "1800000000000 ms"), ("grain", "0.010000 BHRAM")])).unwrap();
        assert!(s.warnings.iter().any(|w| w == ARMED_OPEN) && s.warnings.iter().any(|w| w == ARMED_STUCK));
        assert!(has(&s, LineKind::Address, "bhr1shop") && has(&s, LineKind::Date, "1800000000000"));
        assert!(has(&armed_price(&r, Id([2; 32]), 12_340_000), LineKind::Amount, "37.66 BHRAM"));
        assert!(armed_good(&r, Id([2; 32]), 6_000_000, 5_000_000).plain().contains("more than the price"));
    }
    #[test]
    fn dates_and_spans() {
        assert_eq!((utc(0), utc(951_782_400_000), utc(1_798_761_599_000)), ("1970-01-01 00:00 UTC".into(), "2000-02-29 00:00 UTC".into(), "2026-12-31 23:59 UTC".into()));
        assert_eq!((span(OWNER_WAIT_MS), span(RECOVERY_WAIT_MS), span(90 * 60_000), span(60_000)), ("24 hours".into(), "7 days".into(), "90 minutes".into(), "1 minute".into()));
        assert_eq!(check_code("bhrp1a").len(), 7);
        assert_ne!(check_code("bhrp1a"), check_code("bhrp1b"));
    }
}
