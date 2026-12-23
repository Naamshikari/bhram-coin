//! The vault: savings behind two keys, and one transaction signed on two
//! devices. The contract decides; what is possible now stands in `can`.
use crate::types::{id, PaymentPreview, WalletPayment};
use crate::{PhoneWallet, Result};
use bhram_wallet::savings::{Act, Move, Stage};
use bhram_wallet::{amount, joint, wallet};
use pollster::block_on;

/// Quiet: at rest. Owner: the owner's key asked for some, 24 hours. Recovery:
/// the recovery key asked for everything, 7 or 30 days. Both: both keys, 24
/// hours. Dispute: one key said no. Closed: gone, says the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VaultStage { Quiet, Owner, Recovery, Both, Dispute, Closed }
impl From<Stage> for VaultStage {
    fn from(s: Stage) -> Self { match s { Stage::Quiet => Self::Quiet, Stage::Owner => Self::Owner, Stage::Recovery => Self::Recovery, Stage::Both => Self::Both, Stage::Dispute => Self::Dispute, Stage::Closed => Self::Closed } }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VaultMove { PutIn, Ask, TakeBack, Rescue, RefuseFetch, Refuse, Fetch, Agree, Finish }
impl From<Move> for VaultMove {
    fn from(m: Move) -> Self { match m { Move::PutIn => Self::PutIn, Move::Ask => Self::Ask, Move::TakeBack => Self::TakeBack, Move::Rescue => Self::Rescue, Move::RefuseFetch => Self::RefuseFetch, Move::Refuse => Self::Refuse, Move::Fetch => Self::Fetch, Move::Agree => Self::Agree, Move::Finish => Self::Finish } }
}
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VaultLeaving {
    pub amount: u64, pub to: String, pub to_me: bool, pub ready_ms: u64,
    /// 0: the wait is over, and a no still counts until the coins are gone.
    pub left_ms: u64,
    /// Asked for on this phone.
    pub asked_here: bool,
}
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VaultItem {
    pub vault: String, pub amount: u64, pub owner: String, pub recovery: String, pub is_owner: bool, pub is_recovery: bool,
    /// The recovered wallet the role came from.
    pub inherited: Option<String>,
    pub stage: VaultStage, pub leaving: Option<VaultLeaving>,
    /// Coins are leaving and this wallet can say no. Above every page.
    pub alarm: bool,
    pub can: Vec<VaultMove>,
}
impl From<bhram_wallet::savings::VaultView> for VaultItem {
    fn from(v: bhram_wallet::savings::VaultView) -> Self {
        let recovery = v.stage == Stage::Recovery;
        Self { vault: v.vault.to_string(), amount: v.amount, owner: v.owner, recovery: v.recovery, is_owner: v.is_owner, is_recovery: v.is_recovery, inherited: v.inherited, stage: v.stage.into(), alarm: v.alarm,
            leaving: v.leaving.map(|l| VaultLeaving { amount: l.amount, to: l.to, to_me: l.to_me, ready_ms: l.ready_ms, left_ms: l.left_ms, asked_here: l.asked_here }),
            // Never as the answer to a fetch: it would give that key everything now.
            can: v.can.into_iter().filter(|m| !(recovery && *m == Move::Rescue)).map(Into::into).collect() }
    }
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum VaultAct {
    /// Publish the vault's code, once for the whole network.
    Rules,
    /// `recovery`: the address of a second wallet, kept somewhere else.
    Start { amount: u64, recovery: String },
    PutIn { vault: String, amount: u64 },
    /// `to`: this wallet if missing.
    Ask { vault: String, amount: u64, to: Option<String> },
    TakeBack { vault: String }, Rescue { vault: String }, RefuseFetch { vault: String }, Refuse { vault: String }, Fetch { vault: String }, Finish { vault: String },
    /// Everything to any address. The other key signs too: see `joint_text`.
    Agree { vault: String, to: String },
}
fn act(a: VaultAct) -> Result<Act> {
    Ok(match a {
        VaultAct::Rules => Act::Rules {},
        VaultAct::Start { amount, recovery } => Act::Start { amount, recovery },
        VaultAct::PutIn { vault, amount } => Act::PutIn { vault: id(&vault)?, amount },
        VaultAct::Ask { vault, amount, to } => Act::Ask { vault: id(&vault)?, amount, to },
        VaultAct::TakeBack { vault } => Act::TakeBack { vault: id(&vault)? },
        VaultAct::Rescue { vault } => Act::Rescue { vault: id(&vault)? },
        VaultAct::RefuseFetch { vault } => Act::RefuseFetch { vault: id(&vault)? },
        VaultAct::Refuse { vault } => Act::Refuse { vault: id(&vault)? },
        VaultAct::Fetch { vault } => Act::Fetch { vault: id(&vault)? },
        VaultAct::Finish { vault } => Act::Finish { vault: id(&vault)? },
        VaultAct::Agree { vault, to } => Act::Agree { vault: id(&vault)?, to },
    })
}

/// For the other device: as text, or as pictures one after another.
#[derive(Clone, Debug, uniffi::Record)]
pub struct JointHandover { pub text: String, pub parts: Vec<String> }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct JointSignature { pub address: String, pub signed: bool, pub mine: bool }
/// What the other device wants signed, worked out from the transaction and
/// the proven contract, never from the sender's word.
#[derive(Clone, Debug, uniffi::Record)]
pub struct JointItem {
    pub name: String, pub call: String, pub values: Vec<crate::NamedValue>,
    /// It empties a vault: this much, to this address.
    pub vault: Option<u64>, pub to: Option<String>,
    pub to_me: bool,
    pub gets: Vec<crate::ChangeView>,
    /// For this wallet; 0 if the other one pays.
    pub fee: u64,
    pub signers: Vec<JointSignature>,
    /// This wallet's signature is missing, or only the sending.
    pub to_sign: bool,
    pub until_ms: u64, pub expired: bool,
    pub refused_now: Option<String>,
}
impl JointItem {
    fn of(j: wallet::JointView, me: &str) -> Self {
        let to = j.vault.as_ref().and_then(|_| j.values.iter().find_map(|v| v.value.as_deref()?.strip_prefix('@').map(String::from)));
        Self { to_me: to.as_deref() == Some(me), to, vault: j.vault.map(|v| v.amount), name: j.name, call: j.call, values: j.values.into_iter().map(Into::into).collect(),
            gets: j.gets.into_iter().map(Into::into).collect(), fee: j.fee, to_sign: !j.expired && (j.complete || j.signers.iter().any(|s| s.mine && !s.signed)),
            signers: j.signers.into_iter().map(|s| JointSignature { address: s.address, signed: s.signed, mine: s.mine }).collect(), until_ms: j.until_ms, expired: j.expired, refused_now: j.refused_now }
    }
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum JointSigned {
    /// Every signature is there; it is on its way.
    Sent { payment: WalletPayment },
    /// Somebody else still has to sign.
    HandOn { handover: JointHandover },
}

#[uniffi::export]
impl PhoneWallet {
    /// Whether the vault's code is on this network. Asks the node.
    pub fn vault_rules(&self) -> Result<bool> { Ok(block_on(self.w()?.vault_rules())?) }
    pub fn prepare_vault(&self, a: VaultAct) -> Result<PaymentPreview> { let a = act(a)?; Ok(block_on(self.w()?.prepare_vault(&a))?.into()) }

    /// For a payment whose other key has to sign: `other_signs_until_ms`.
    pub fn joint_text(&self, payment: &str) -> Result<JointHandover> { handover(self.w()?.joint_text(id(payment)?)?) }
    pub fn joint_look(&self, text: &str) -> Result<JointItem> {
        let w = self.w()?;
        let j = block_on(w.joint_view(text.trim()))?;
        Ok(JointItem::of(j, &w.info()?.address))
    }
    /// Signs, and sends it if no signature is missing any more.
    pub fn joint_sign(&self, text: &str) -> Result<JointSigned> {
        let mut w = self.w()?;
        let j = block_on(w.joint_view(text.trim()))?;
        let signed = if j.signers.iter().any(|s| s.mine && !s.signed) { block_on(w.joint_sign(text.trim()))? } else { text.trim().into() };
        if block_on(w.joint_view(&signed))?.complete { return Ok(JointSigned::Sent { payment: block_on(w.joint_send(&signed))?.into() }); }
        Ok(JointSigned::HandOn { handover: handover(signed)? })
    }
}
fn handover(text: String) -> Result<JointHandover> { Ok(JointHandover { parts: joint::to_parts(&text)?, text }) }

/// What is happening in a vault, for its page and above every other one.
/// None: nothing is leaving.
#[uniffi::export]
pub fn vault_alarm(v: &VaultItem) -> Option<String> {
    let l = v.leaving.as_ref()?;
    let (sum, to) = (format!("{} BHRAM", amount::format(l.amount)), crate::short_address(&l.to));
    if l.left_ms == 0 { return Some(format!("The wait is over: {sum} can leave the vault at any moment. You can still say no.")); }
    let left = span(l.left_ms);
    Some(match v.stage {
        VaultStage::Recovery if v.is_owner => format!("Your recovery key wants to take everything from the vault, {sum}, in {left}. Not you? Say no now."),
        VaultStage::Recovery => format!("The recovery key takes everything from the vault, {sum}, in {left}."),
        VaultStage::Both => format!("Both keys sent {sum} from the vault to {to}. They leave in {left}."),
        _ if v.is_owner => format!("{sum} leave the vault for {to} in {left}. Not you? Say no now."),
        _ => format!("The owner's key takes {sum} from the vault to {to} in {left}. Not the owner? Say no now."),
    })
}
/// "2 hours", "25 minutes": rounded down, at least a minute.
fn span(ms: u64) -> String {
    let m = (ms / 60_000).max(1);
    let (n, w) = if m < 60 { (m, "minute") } else if m < 48 * 60 { (m / 60, "hour") } else { (m / 1440, "day") };
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(stage: VaultStage, is_owner: bool, left_ms: u64) -> VaultItem {
        VaultItem { vault: "00".repeat(32), amount: 9_000_000, owner: "o".into(), recovery: "r".into(), is_owner, is_recovery: !is_owner, inherited: None, stage, alarm: true, can: vec![],
            leaving: Some(VaultLeaving { amount: 2_500_000, to: "bhr1zzzz".into(), to_me: false, ready_ms: 1, left_ms, asked_here: false }) }
    }
    #[test]
    fn an_alarm_says_who_and_how_long() {
        let t = |s, o, l| vault_alarm(&item(s, o, l)).unwrap();
        assert_eq!(t(VaultStage::Owner, true, 7_200_000), "2.5 BHRAM leave the vault for bhr1zzzz in 2 hours. Not you? Say no now.");
        assert!(t(VaultStage::Owner, false, 60_000).ends_with("in 1 minute. Not the owner? Say no now."));
        assert!(t(VaultStage::Recovery, true, 604_800_000).contains("in 7 days"));
        assert!(t(VaultStage::Both, true, 0).starts_with("The wait is over"));
        assert_eq!(vault_alarm(&VaultItem { leaving: None, ..item(VaultStage::Quiet, true, 0) }), None);
    }
    #[test]
    fn rescue_is_not_offered_while_the_recovery_key_fetches() {
        use bhram_wallet::savings::Record;
        let r = |stage| Record { owner: "o".into(), recovery: "r".into(), amount: 9, stage, sum: 4, target: "r".into(), ready_ms: 100 };
        let see = |stage| VaultItem::from(r(stage).view(bhram_wallet::Id([1; 32]), &["o".into()], 0, false).unwrap());
        assert!(see(Stage::Quiet).can.contains(&VaultMove::Rescue));
        let v = see(Stage::Recovery);
        assert!(!v.can.contains(&VaultMove::Rescue) && v.can.contains(&VaultMove::RefuseFetch) && v.alarm);
    }
    #[test]
    fn a_vault_needs_a_real_number() {
        assert!(act(VaultAct::TakeBack { vault: "x".into() }).is_err() && act(VaultAct::TakeBack { vault: "0a".repeat(32) }).is_ok());
    }
}
