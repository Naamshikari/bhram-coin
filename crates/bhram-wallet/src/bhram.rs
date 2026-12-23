//! BHRAM's own rules, on top of bhram-core: addresses, transactions,
//! locks. Nothing here talks to a node or a disk.
use crate::error::{Result, WalletError};
use crate::model::*;
use crate::programs::Order;
use crate::words::Secret;
use bhram_core::hash::{sha3_256, tagged_hash};
use bhram_core::{Address, Allowance, Amount, BackupKeyPair, CoreError, Decode, Encode, GenesisHash, Hash32, KeyPair, KeyRole,
    Lock, Mnemonic, NoteId, OwnerCommit, Payload, Tx, TxIn, TxOut, params};
use bhram_private::SpendingKey;
use serde::Serialize;
use std::collections::BTreeSet;
use zeroize::Zeroizing;

/// What one faucet request may take at most.
pub const FAUCET_MICRO: u64 = 100 * crate::amount::MICRO;

pub struct Bhram { genesis: GenesisHash }

/// A multi-key payment on its way around the members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SharedView {
    pub to: String,
    #[serde(with = "crate::amount::micro")]
    pub receives: u64,
    #[serde(with = "crate::amount::micro")]
    pub fee: u64,
    pub note: Id,
    pub needed: usize,
    pub signed_by: Vec<String>,
    pub complete: bool,
}

/// A lock in words a screen can use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "template", rename_all = "snake_case")]
pub enum LockView {
    Timelock { to: String, unlock_at_ms: u64 },
    Hashlock { to: String, hash: Id, refund_to: String, refund_at_ms: u64 },
    MultiKey { needed: u8, members: Vec<String> },
    Allowance { from: String, to: String, #[serde(with = "crate::amount::micro")] limit: u64, period_ms: u64, revocable: bool,
        /// After this the spender can take nothing and the giver everything.
        expires_at_ms: Option<u64>,
        /// If not empty, only these can be paid from it.
        payees: Vec<String>,
        #[serde(with = "crate::amount::micro")] available_now: u64, next_period_ms: u64 },
}

fn core(e: CoreError) -> WalletError { WalletError::NotAllowed(e.to_string()) }
fn amount(v: u64) -> Result<Amount> { Amount::from_micro(v).map_err(core) }
fn owner(address: &str) -> Result<OwnerCommit> {
    address.parse::<Address>().map(|a| a.commit()).map_err(|e| WalletError::BadAddress(e.to_string()))
}
fn text(c: OwnerCommit) -> String { Address(c).to_string() }

/// The open wallet's signing keys.
pub struct Keys { wallet: KeyPair, validator: KeyPair, pool: SpendingKey }
impl Keys {
    /// The key this wallet's validator votes with.
    pub(crate) fn voting(&self) -> &KeyPair { &self.validator }
}

pub fn keys(secret: &Secret, role: KeyRole) -> Result<KeyPair> {
    let bad = |_| WalletError::Internal("keys");
    match role {
        KeyRole::Wallet => KeyPair::from_mnemonic(&mnemonic(secret)?, "", role, 0).map_err(bad),
        KeyRole::Validator => {
            let seed = validator_seed(secret)?;
            KeyPair::from_seed(&seed, role).map_err(bad)
        }
    }
}

fn mnemonic(secret: &Secret) -> Result<Mnemonic> {
    Mnemonic::from_entropy(secret.bytes()).map_err(|_| WalletError::Internal("words"))
}

/// The voting key a node gets, as the 32 bytes `KeyPair::from_seed` takes.
/// It is a one-way hash: a stolen node can lose the bond, but the words and
/// the wallet key cannot be worked out from it.
pub fn validator_seed(secret: &Secret) -> Result<Zeroizing<[u8; 32]>> {
    let root = mnemonic(secret)?.seed("");
    Ok(Zeroizing::new(tagged_hash("wallet-validator-seed", &[root.as_slice()])))
}

pub(crate) fn lock_of(note: &NoteFact) -> Result<Option<Lock>> {
    note.lock.as_deref().map(|h| hex::decode(h).ok().and_then(|b| Lock::from_bytes(&b).ok())
        .ok_or(WalletError::BadNode("a lock that cannot be read".into()))).transpose()
}

/// The note as the script gate sees it.
fn gate_note(n: &NoteFact) -> Result<bhram_core::Note> {
    let own = n.owner.as_deref().map(owner).transpose()?.unwrap_or(OwnerCommit::ZERO);
    Ok(bhram_core::Note { id: NoteId(n.id.0), value: amount(n.value)?, owner: own, lock: lock_of(n)? })
}

impl Bhram {
    pub fn new(genesis: GenesisHash) -> Self { Self { genesis } }
    pub fn genesis(&self) -> &GenesisHash { &self.genesis }

    /// Address of the validator that belongs to these words.
    pub fn validator(secret: &Secret) -> Result<OwnerCommit> { Ok(keys(secret, KeyRole::Validator)?.commit()) }

    /// One-time id of a faucet turn, for telling two claims apart.
    pub fn faucet_claim(to: &OwnerCommit, turn: u64) -> Id {
        Id(tagged_hash("wallet-faucet-turn", &[&to.0, &turn.to_le_bytes()]))
    }

    pub fn describe(&self, note: &NoteFact, me: &str, now_ms: u64) -> Result<Option<LockView>> {
        let holder = note.owner.clone().unwrap_or_else(|| me.to_string());
        Ok(lock_of(note)?.map(|l| match &l {
            Lock::Timelock { unlock_at_ms } => LockView::Timelock { to: holder, unlock_at_ms: *unlock_at_ms },
            Lock::Hashlock { hash, refund_to, refund_at_ms } => LockView::Hashlock { to: holder, hash: Id(*hash),
                refund_to: text(*refund_to), refund_at_ms: *refund_at_ms },
            Lock::MultiKey { threshold, members } => LockView::MultiKey { needed: *threshold,
                members: members.iter().map(|m| text(*m)).collect() },
            Lock::Allowance(Allowance { spender, limit, period_ms, start_ms, revocable, expires_at_ms, payees, .. }) => {
                let p = now_ms.checked_sub(*start_ms).and_then(|e| e.checked_div(*period_ms));
                let next = p.map_or(0, |p| p.saturating_add(1)).saturating_mul(*period_ms).saturating_add(*start_ms);
                let left = gate_note(note).map(|n| bhram_script::drawable(&n, now_ms).micro()).unwrap_or(0);
                LockView::Allowance { expires_at_ms: *expires_at_ms, payees: payees.iter().map(|p| text(*p)).collect(), from: holder, to: text(*spender), limit: limit.micro(), period_ms: *period_ms,
                    revocable: *revocable, available_now: left, next_period_ms: next }
            }
        }))
    }

    fn locked_output(&self, me: OwnerCommit, t: &Template, value: u64, now_ms: u64) -> Result<TxOut> {
        let (own, lock) = match t {
            Template::Timelock { to, unlock_at_ms } => {
                if *unlock_at_ms <= now_ms { return Err(WalletError::NotAllowed("the unlock time is in the past".into())); }
                (owner(to)?, Lock::Timelock { unlock_at_ms: *unlock_at_ms })
            }
            Template::Hashlock { to, hash, refund_to, refund_at_ms } => {
                if *refund_at_ms <= now_ms { return Err(WalletError::NotAllowed("the refund time is in the past".into())); }
                let back = refund_to.as_deref().map(owner).transpose()?.unwrap_or(me);
                (owner(to)?, Lock::Hashlock { hash: hash.0, refund_to: back, refund_at_ms: *refund_at_ms })
            }
            Template::MultiKey { needed, members } => {
                let list: BTreeSet<OwnerCommit> = members.iter().map(|m| owner(m)).collect::<Result<_>>()?;
                if list.len() != members.len() { return Err(WalletError::NotAllowed("a member is listed twice".into())); }
                let members: Vec<OwnerCommit> = list.into_iter().collect();
                (Lock::multi_key_owner(*needed, &members), Lock::MultiKey { threshold: *needed, members })
            }
            Template::Allowance { to, limit, period_ms, revocable, expires_at_ms, payees } => {
                if expires_at_ms.is_some_and(|t| t <= now_ms) { return Err(WalletError::NotAllowed("the end is in the past".into())); }
                let list: BTreeSet<OwnerCommit> = payees.iter().map(|m| owner(m)).collect::<Result<_>>()?;
                (me, Lock::Allowance(Allowance { spender: owner(to)?, expires_at_ms: *expires_at_ms, payees: list.into_iter().collect(),
                limit: amount(*limit)?, period_ms: *period_ms, start_ms: now_ms, period: 0, spent: Amount::ZERO,
                revocable: *revocable }))
            }
        };
        lock.check(&own).map_err(core)?;
        Ok(TxOut { value: amount(value)?, owner: own, lock: Some(lock) })
    }

    fn build(&self, me: OwnerCommit, validator: &KeyPair, p: &Plan<'_>) -> Result<Tx> {
        let plain = |v: u64, to: OwnerCommit| Ok::<_, WalletError>(TxOut { value: amount(v)?, owner: to, lock: None });
        let left = |v: u64| v.checked_sub(p.fee).ok_or(WalletError::Internal("fee over income"));
        let mut outputs = Vec::new();
        let mut inputs: Vec<TxIn> = p.notes.iter()
            .map(|n| TxIn { note: NoteId(n.id.0), unlock: bhram_core::Unlock::Key }).collect();
        let payload = match p.action {
            Action::Send { to, amount, .. } => { outputs.push(plain(*amount, owner(to)?)?); Payload::Transfer }
            Action::LockUp { template, amount, .. } => {
                outputs.push(self.locked_output(me, template, *amount, p.now_ms)?);
                Payload::Transfer
            }
            // Private payments are built by the pool side.
            Action::Recover { .. } => return Err(WalletError::Internal("a recovery is built apart")),
            Action::Combine {} | Action::Collect { .. } | Action::Cancel { .. } | Action::PrivateIn { .. } | Action::PrivateSend { .. }
            | Action::PrivateOut { .. } | Action::PrivateCombine {} => Payload::Transfer,
            Action::OfflineDeposit { .. } | Action::OfflineWithdraw { .. } | Action::OfflineRegister { .. }
            | Action::OfflineMake { .. } | Action::OfflineClaim { .. } | Action::IslandOpen { .. } | Action::IslandJoin { .. }
            | Action::IslandLeave { .. } | Action::IslandCollect { .. } | Action::IslandLock { .. } | Action::IslandClaim { .. }
            | Action::IslandReport { .. } => return Err(WalletError::Internal("no module call")),
            Action::ZoneIn { .. } | Action::ZonePay { .. } | Action::ZoneOut { .. } | Action::ZoneAsk { .. } | Action::ZoneOpen { .. } =>
                return Err(WalletError::Internal("no call for a zone")),
            Action::ProgramPublish { .. } | Action::ProgramStart { .. } | Action::ProgramCall { .. } | Action::ProgramUpgrade { .. }
            | Action::AssetSend { .. } => return Err(WalletError::Internal("no contract call")),
            Action::Stake { amount: a } => Payload::Stake { owner: me, amount: amount(*a)? },
            Action::Unstake { position } => Payload::Unstake { id: Hash32(position.0) },
            Action::Bond { amount: a } => {
                // A new validator's chain starts after the last block that
                // may still contain this transaction, plus the ledger's wait.
                let (number, first) = p.leads.unwrap_or((bhram_ledger::params::chain_number(p.now_ms), p.valid_until
                    .saturating_add(bhram_ledger::params::CHAIN_LEAD_HEIGHTS).saturating_add(1)));
                Payload::Bond { validator: validator.commit(), owner: me, amount: amount(*a)?,
                    chain: *validator.leader_chain(number, first).public() }
            }
            Action::Unbond { amount: a, position } => {
                Payload::Unbond { validator: position.map_or(validator.commit(), |p| OwnerCommit(p.0)), amount: amount(*a)? }
            }
            Action::CancelRecovery {} => Payload::CancelRecovery { owner: me },
            Action::Withdraw { position } => {
                outputs.push(plain(left(p.income)?, me)?);
                Payload::Withdraw { id: Hash32(position.0) }
            }
            Action::Faucet { amount: a } => Payload::Faucet { to: me, amount: amount(*a)?, nonce: p.turn },
            Action::Release { how, to, .. } => {
                let n = p.extra.ok_or(WalletError::Internal("no locked note"))?;
                let to = to.as_deref().map(owner).transpose()?.unwrap_or(me);
                let (unlock, rest) = self.open(n, how, p.income, p.now_ms)?;
                inputs.push(TxIn { note: NoteId(n.id.0), unlock });
                // The gate wants what stays locked first.
                outputs.extend(rest);
                outputs.push(plain(left(p.income)?, to)?);
                Payload::Transfer
            }
        };
        if p.change > 0 { outputs.push(plain(p.change, me)?); }
        Ok(Tx::new(self.genesis, payload, inputs, outputs, amount(p.fee)?, p.valid_until))
    }

    /// The unlock for the input, and what stays locked.
    fn open(&self, n: &NoteFact, how: &Unlock, taken: u64, now_ms: u64)
        -> Result<(bhram_core::Unlock, Option<TxOut>)> {
        Ok(match how {
            Unlock::Key => (bhram_core::Unlock::Key, None),
            Unlock::Refund => (bhram_core::Unlock::Refund, None),
            Unlock::Claim { preimage } => (bhram_core::Unlock::Claim {
                preimage: hex::decode(preimage).map_err(|_| WalletError::NotAllowed("the secret is not hex".into()))? }, None),
            Unlock::Draw { .. } => (bhram_core::Unlock::Draw, bhram_script::draw(&gate_note(n)?, amount(taken)?, now_ms)
                .map_err(|e| WalletError::NotAllowed(e.to_string()))?),
        })
    }

    // ---- multi-key payments ----

    /// Start spending a shared note: everything goes to `to`, minus the fee.
    fn ordered(&self, me: OwnerCommit, notes: &[NoteFact], change: u64, o: &Order, valid_until: u64) -> Result<Tx> {
        let inputs = notes.iter().map(|n| TxIn { note: NoteId(n.id.0), unlock: bhram_core::Unlock::Key }).collect();
        let out = if change > 0 { vec![TxOut { value: amount(change)?, owner: me, lock: None }] } else { Vec::new() };
        Ok(Tx::new(self.genesis, Payload::Module { kind: o.kind, body: o.body.clone() }, inputs, out, amount(o.fee)?, valid_until))
    }

    pub fn shared_start(&self, keys: &Keys, note: &NoteFact, to: &str) -> Result<String> {
        let Some(Lock::MultiKey { .. }) = lock_of(note)? else {
            return Err(WalletError::NotAllowed("this note is not shared".into()));
        };
        let fee = params::MIN_FEE_MICRO;
        let v = note.value.checked_sub(fee).filter(|v| *v > 0)
            .ok_or(WalletError::NotAllowed("the fee is more than the money in it".into()))?;
        // No last block: collecting signatures takes people's time. The
        // note itself can still be spent only once.
        let tx = Tx::new(self.genesis, Payload::Transfer,
            vec![TxIn { note: NoteId(note.id.0), unlock: bhram_core::Unlock::Key }],
            vec![TxOut { value: amount(v)?, owner: owner(to)?, lock: None }], amount(fee)?, 0);
        self.shared_sign_tx(keys, note, tx)
    }

    /// Check a shared payment against the note it spends, as this wallet
    /// knows it. The text itself is not trusted.
    pub fn shared_view(&self, note: &NoteFact, tx: &Tx) -> Result<SharedView> {
        let odd = |w: &str| WalletError::NotAllowed(format!("this shared payment is not acceptable: {w}"));
        tx.check_shape(&self.genesis).map_err(core)?;
        let Some(Lock::MultiKey { threshold, members }) = lock_of(note)? else { return Err(odd("the note is not shared")) };
        let ([i], [o]) = (tx.inputs.as_slice(), tx.outputs.as_slice()) else { return Err(odd("more than one payment")) };
        if tx.payload != Payload::Transfer || i.note.0 != note.id.0 || i.unlock != bhram_core::Unlock::Key || o.lock.is_some() {
            return Err(odd("it does something else"));
        }
        if tx.total_out().map_err(core)?.micro() != note.value { return Err(odd("the amounts do not add up")); }
        let id = tx.hash();
        for s in &tx.signers {
            if !members.contains(&s.keys.commit()) { return Err(odd("signed by a stranger")); }
            s.keys.verify(bhram_core::SigPurpose::Transaction, &id.0, &s.sig).map_err(|_| odd("a signature is wrong"))?;
        }
        let signed: BTreeSet<OwnerCommit> = tx.signer_commits().into_iter().collect();
        Ok(SharedView { to: text(o.owner), receives: o.value.micro(), fee: tx.fee.micro(), note: note.id,
            needed: threshold.into(), complete: signed.len() >= usize::from(threshold),
            signed_by: signed.into_iter().map(text).collect() })
    }

    fn shared_sign_tx(&self, keys: &Keys, note: &NoteFact, mut tx: Tx) -> Result<String> {
        self.shared_view(note, &tx)?;
        let k = &keys.wallet;
        match lock_of(note)? {
            Some(Lock::MultiKey { members, .. }) if members.contains(&k.commit()) => {}
            _ => return Err(WalletError::NotAllowed("this wallet is not a member".into())),
        }
        tx.sign(k).map_err(core)?;
        Ok(shared_text(&tx))
    }

    /// Sign what another wallet has signed already. The caller has checked
    /// what it is.
    pub(crate) fn sign_too(&self, keys: &Keys, tx: &mut Tx) -> Result<()> {
        tx.sign(&keys.wallet).map_err(core)?;
        tx.check(&self.genesis).map_err(core)
    }

    pub fn shared_approve(&self, keys: &Keys, note: &NoteFact, tx: Tx) -> Result<String> {
        self.shared_sign_tx(keys, note, tx)
    }
}

const SHARED: &str = "bhram-shared:";
fn shared_text(tx: &Tx) -> String { format!("{SHARED}{}", hex::encode(tx.to_bytes())) }
pub fn shared_parse(t: &str) -> Result<Tx> {
    let t = t.trim();
    if t.len() > params::MAX_TX_BYTES.saturating_mul(2).saturating_add(64) { return Err(WalletError::BadRequest("too long")); }
    let h = t.strip_prefix(SHARED).ok_or(WalletError::BadRequest("it is not a shared payment"))?;
    hex::decode(h).ok().and_then(|b| Tx::from_bytes(&b).ok()).ok_or(WalletError::BadRequest("the shared payment is damaged"))
}

/// SHA3-256, the hash a hashlock uses. Only for a secret that can be
/// claimed with: 32 bytes.
pub fn secret_hash(preimage: &[u8]) -> Result<Id> {
    if preimage.len() != params::PREIMAGE_BYTES { return Err(WalletError::BadRequest("a secret must be 32 bytes")); }
    Ok(Id(sha3_256(preimage)))
}

impl Protocol for Bhram {
    fn network(&self) -> &str { params::NETWORK_ID }
    type Keys = Keys;
    fn unlock(&self, secret: &Secret) -> Result<Keys> {
        Ok(Keys { wallet: keys(secret, KeyRole::Wallet)?, validator: keys(secret, KeyRole::Validator)?,
            pool: SpendingKey::from_mnemonic(&mnemonic(secret)?, "", 0) })
    }
    fn offline(&self) -> Option<GenesisHash> { Some(self.genesis) }
    fn unsigned(&self, me: &str, notes: &[NoteFact], change: u64, order: &Order, valid_until: u64) -> Result<Vec<u8>> {
        Ok(self.ordered(owner(me)?, notes, change, order, valid_until)?.to_bytes())
    }
    fn pool(&self, keys: &Keys, saved: &crate::pool::PoolState) -> Option<crate::pool::Pool> {
        Some(crate::pool::Pool::open(keys.pool.clone(), self.genesis, saved))
    }
    fn address_of(&self, keys: &Keys) -> String { keys.wallet.address().to_string() }
    fn valid_address(&self, a: &str) -> bool { a.parse::<Address>().is_ok() }
    // One output less than the limit is never needed; the size limit is.
    fn max_inputs(&self) -> usize { params::MAX_TX_INPUTS }

    fn release(&self, me: &[String], note: &NoteFact, how: &Unlock, to: Option<&str>, now_ms: u64) -> Result<u64> {
        let all: Vec<OwnerCommit> = me.iter().map(|a| owner(a)).collect::<Result<_>>()?;
        let me = *all.first().ok_or(WalletError::Internal("no address"))?;
        let other = |c: &OwnerCommit| !all.contains(c);
        let holder = note.owner.as_deref().map(owner).transpose()?.unwrap_or(me);
        let no = |w: &str| Err(WalletError::NotAllowed(w.into()));
        let lock = lock_of(note)?.ok_or(WalletError::NoteUsed)?;
        match (&lock, how) {
            (Lock::Timelock { unlock_at_ms }, Unlock::Key) => {
                if other(&holder) { return no("this note belongs to someone else"); }
                if now_ms < *unlock_at_ms { return no("its time has not come yet"); }
                Ok(note.value)
            }
            (Lock::Hashlock { hash, refund_at_ms, .. }, Unlock::Claim { preimage }) => {
                if other(&holder) { return no("only the recipient can claim it"); }
                if now_ms >= *refund_at_ms { return no("the time to claim is over"); }
                let p = hex::decode(preimage).unwrap_or_default();
                if p.len() != params::PREIMAGE_BYTES || sha3_256(&p) != *hash { return no("this is not the right secret"); }
                Ok(note.value)
            }
            (Lock::Hashlock { refund_to, refund_at_ms, .. }, Unlock::Refund) => {
                if other(refund_to) { return no("the refund goes to someone else"); }
                if now_ms < *refund_at_ms { return no("the refund time has not come yet"); }
                Ok(note.value)
            }
            (Lock::Allowance(a), Unlock::Draw { amount }) => {
                if other(&a.spender) { return no("this allowance is for someone else"); }
                if a.expires_at_ms.is_some_and(|t| now_ms >= t) { return no("this budget has ended"); }
                let pays = to.map(owner).transpose()?.unwrap_or(me);
                if !a.payees.is_empty() && !a.payees.contains(&pays) { return no("this budget only pays the addresses it was made for"); }
                let left = bhram_script::drawable(&gate_note(note)?, now_ms).micro();
                if *amount == 0 || *amount > left { return no("more than can be taken in this period"); }
                Ok(*amount)
            }
            (Lock::Allowance(a), Unlock::Key) => {
                if other(&holder) { return no("only the giver can take it back"); }
                if !a.revocable && a.expires_at_ms.is_none_or(|t| now_ms < t) { return no("this allowance cannot be taken back yet"); }
                Ok(note.value)
            }
            (Lock::MultiKey { .. }, _) => no("shared notes need the other members; use a shared payment"),
            _ => no("this lock does not open that way"),
        }
    }

    fn concerns(&self, me: &[String], note: &NoteFact) -> bool {
        let Ok(Some(lock)) = lock_of(note) else { return false };
        let me: Vec<OwnerCommit> = me.iter().filter_map(|a| owner(a).ok()).collect();
        match lock {
            Lock::Hashlock { refund_to, .. } => me.contains(&refund_to),
            Lock::MultiKey { members, .. } => members.iter().any(|m| me.contains(m)),
            Lock::Allowance(a) => me.contains(&a.spender),
            Lock::Timelock { .. } => false,
        }
    }

    fn watch_after(&self, me: &str, t: &Template) -> Result<Option<String>> {
        let me = owner(me)?;
        Ok(match t {
            Template::Hashlock { to, .. } if owner(to)? != me => Some(to.clone()),
            Template::MultiKey { .. } => Some(text(self.locked_output(me, t, 1, 0)?.owner)),
            _ => None,
        })
    }

    fn claims(&self, me: &str, action: &Action, turn: u64) -> Vec<Id> {
        match action {
            Action::Withdraw { position } => vec![*position],
            Action::Faucet { .. } => owner(me).map(|o| vec![Self::faucet_claim(&o, turn)]).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn recover(&self, keys: &Keys, lost: &Secret, note: &NoteFact, fee: u64, valid_until: u64) -> Result<Signed> {
        let words = mnemonic(lost)?;
        let bad = |_| WalletError::Internal("keys");
        let normal = KeyPair::from_mnemonic(&words, "", KeyRole::Wallet, 0).map_err(bad)?.public().normal_hash();
        let backup = BackupKeyPair::from_mnemonic(&words, "", KeyRole::Wallet, 0).map_err(bad)?;
        let back = note.value.checked_sub(fee).filter(|v| *v > 0).ok_or(WalletError::Internal("fee over note"))?;
        let mut tx = Tx::recover(self.genesis, normal, &backup, keys.wallet.commit(),
            vec![TxIn { note: NoteId(note.id.0), unlock: bhram_core::Unlock::Key }], amount(back)?, amount(fee)?, valid_until).map_err(core)?;
        tx.sign(&keys.wallet).map_err(core)?;
        tx.check(&self.genesis).map_err(core)?;
        Ok(Signed { id: Id(tx.hash().0), bytes: tx.to_bytes() })
    }

    fn main_network(&self) -> GenesisHash { self.genesis }
    fn sign_inside(&self, keys: &Keys, tx: &mut Tx) -> Result<()> {
        if tx.network == self.genesis { return Err(WalletError::Internal("not inside a zone")); }
        tx.sign(&keys.wallet).map_err(core)?;
        let network = tx.network;
        tx.check(&network).map_err(core)
    }
    fn sign_step(&self, keys: &Keys, tx: &mut Tx) -> Result<()> {
        tx.sign(&keys.wallet).map_err(core)?;
        tx.check(&self.genesis).map_err(core)
    }
    fn fee(&self, action: &Action, notes: usize, change: bool) -> Result<u64> {
        let plain = bhram_core::note_bytes(&None);
        Ok(match action {
            // A lock may be larger than what the smallest fee pays for.
            Action::LockUp { template, .. } => {
                let locked = self.locked_output(OwnerCommit([1; 32]), template, 1, 1)?;
                let left = bhram_core::note_bytes(&locked.lock).saturating_add(if change { plain } else { 0 });
                bhram_core::state_fee(left, plain.saturating_mul(u64::try_from(notes).unwrap_or(0)))
            }
            Action::Faucet { .. } => 0,
            Action::PrivateIn { .. } => crate::pool::FEE,
            _ => params::MIN_FEE_MICRO,
        })
    }

    fn sign(&self, keys: &Keys, p: &Plan<'_>) -> Result<Signed> {
        let k = &keys.wallet;
        let mut into_pool = 0;
        let mut freed = 0;
        let mut tx = if let Action::PrivateIn { amount: v } = p.action {
            into_pool = *v;
            // An ordinary payment of the change alone has the right inputs.
            let t = self.build(k.commit(), &keys.validator, &Plan { action: &Action::Combine {}, ..*p })?;
            crate::pool::shield(&keys.pool, self.genesis, t.inputs, t.outputs, *v, p.fee, p.valid_until)?
        } else if let Some(call) = p.call {
            (into_pool, freed) = (call.deposit, call.release);
            let mut out = Vec::new();
            for v in [if call.pays_fee { 0 } else { freed }, p.change] {
                if v > 0 { out.push(TxOut { value: amount(v)?, owner: k.commit(), lock: None }); }
            }
            let inputs = p.notes.iter().map(|n| TxIn { note: NoteId(n.id.0), unlock: bhram_core::Unlock::Key }).collect();
            Tx::new(self.genesis, Payload::Module { kind: call.kind, body: call.body.clone() }, inputs, out, amount(p.fee)?, p.valid_until)
        } else if let Some(o) = p.order {
            into_pool = o.deposit;
            self.ordered(k.commit(), p.notes, p.change, o, p.valid_until)?
        } else { self.build(k.commit(), &keys.validator, p)? };
        tx.sign(k).map_err(core)?;
        if matches!(p.action, Action::Bond { .. }) { tx.sign(&keys.validator).map_err(core)?; }
        if let Some(d) = p.device { tx.sign(d).map_err(core)?; }
        // Check our own work with the rules every node uses.
        tx.check(&self.genesis).map_err(core)?;
        let bring = if matches!(p.action, Action::Faucet { .. }) { 0 } else if p.call.is_some() { freed } else { p.income };
        if let Some(n) = p.extra {
            // A draw needs the note's owner; other locks compare with "me".
            let mut g = gate_note(n)?;
            if n.owner.is_none() { g.owner = k.commit(); }
            bhram_script::check_spends(&tx, &[g], &bhram_script::BlockContext { height: 0, time_ms: p.now_ms },
                |who| if p.heir_of.contains(&text(*who)) { k.commit() } else { *who })
                .map_err(|e| WalletError::NotAllowed(e.to_string()))?;
        }
        let whole = p.extra.map_or(bring, |n| n.value);
        let value_in = p.notes.iter().try_fold(whole, |a, n| a.checked_add(n.value)).ok_or(WalletError::Internal("sum"))?;
        if Some(value_in) != tx.total_out().map_err(core)?.micro().checked_add(into_pool) { return Err(WalletError::Internal("the amounts do not add up")); }
        let bytes = tx.to_bytes();
        if bytes.len() > params::MAX_TX_BYTES { return Err(WalletError::NotAllowed("too large for one transaction".into())); }
        Ok(Signed { id: Id(tx.hash().0), bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_800_000_000_000;

    fn some(n: u8) -> Keys { Bhram::new(GenesisHash([7; 32])).unlock(&Secret::from_bytes([n; 32])).unwrap() }
    fn world() -> (Bhram, Keys, String, String) {
        let b = Bhram::new(GenesisHash([7; 32]));
        let (s, o) = (some(1), some(2));
        let (me, other) = (b.address_of(&s), b.address_of(&o));
        (b, s, me, other)
    }
    fn note(v: u64) -> NoteFact {
        NoteFact { id: Id([v as u8; 32]), value: v, height: 1, lock: None, owner: None, proven: true }
    }
    fn plan<'a>(a: &'a Action, notes: &'a [NoteFact], change: u64) -> Plan<'a> {
        Plan { action: a, notes, extra: None, change, fee: 1_000, income: 0, turn: 0, valid_until: 99, leads: None, heir_of: &[], now_ms: NOW, call: None, device: None, order: None }
    }

    #[test]
    fn every_action_builds_a_valid_transaction() {
        let (b, s, me, other) = world();
        assert!(me.starts_with("bhr1") && b.valid_address(&me) && !b.valid_address(&me.replace("bhr1", "bhr1q")));
        let notes = [note(50_000), note(60_000)];
        for (a, out) in [
            (Action::Send { to: other.clone(), amount: 9_000, note: None }, 9_000),
            (Action::Stake { amount: 9_000 }, 9_000), (Action::Bond { amount: 9_000 }, 9_000),
            (Action::Unbond { amount: 9_000, position: None }, 0), (Action::CancelRecovery {}, 0), (Action::Unstake { position: Id([9; 32]) }, 0),
            (Action::Combine {}, 0),
            (Action::LockUp { amount: 9_000, note: None, template: Template::Timelock { to: other.clone(), unlock_at_ms: NOW + 1 } }, 9_000),
            (Action::LockUp { amount: 9_000, note: None, template: Template::Hashlock { to: other.clone(), hash: Id([3; 32]), refund_to: None, refund_at_ms: NOW + 1 } }, 9_000),
            (Action::LockUp { amount: 9_000, note: None, template: Template::MultiKey { needed: 2, members: vec![me.clone(), other.clone()] } }, 9_000),
            (Action::LockUp { amount: 9_000, note: None, template: Template::Allowance { to: other.clone(), limit: 5_000, period_ms: 60_000, revocable: true, expires_at_ms: None, payees: vec![] } }, 9_000),
        ] {
            let x = b.sign(&s, &plan(&a, &notes, 110_000 - 1_000 - out)).unwrap();
            let tx = Tx::from_bytes(&x.bytes).unwrap();
            assert_eq!((tx.hash().0, tx.valid_until), (x.id.0, 99), "{a:?}");
            // Wrong change is caught before anything leaves the wallet.
            assert!(b.sign(&s, &plan(&a, &notes, 110_000 - 1_001 - out)).is_err());
        }
        let f = Action::Faucet { amount: 5 };
        assert!(b.sign(&s, &Plan { fee: 0, income: 5, ..plan(&f, &[], 0) }).is_ok());
    }

    fn locked(b: &Bhram, by: &str, t: &Template, me: &str, v: u64) -> NoteFact {
        let o = b.locked_output(owner(by).unwrap(), t, v, NOW).unwrap();
        let own = text(o.owner);
        NoteFact { lock: Some(hex::encode(o.lock.unwrap().to_bytes())), owner: (own != me).then_some(own), ..note(v) }
    }

    #[test]
    fn locks_open_only_as_agreed() {
        let (b, s, me, other) = world();
        let t = locked(&b, &other, &Template::Timelock { to: me.clone(), unlock_at_ms: NOW + 10 }, &me, 50_000);
        assert!(b.release(&[me.clone()], &t, &Unlock::Key, None, NOW + 9).is_err());
        assert_eq!(b.release(&[me.clone()], &t, &Unlock::Key, None, NOW + 10), Ok(50_000));
        assert!(b.release(&[me.clone()], &t, &Unlock::Refund, None, NOW + 10).is_err());

        let secret = b"open sesame, 32 bytes, no less..";
        let h = Template::Hashlock { to: me.clone(), hash: secret_hash(secret).unwrap(), refund_to: None, refund_at_ms: NOW + 10 };
        let n = locked(&b, &other, &h, &me, 50_000);
        let claim = |p: &[u8]| Unlock::Claim { preimage: hex::encode(p) };
        assert_eq!(b.release(&[me.clone()], &n, &claim(secret), None, NOW), Ok(50_000));
        assert!(b.release(&[me.clone()], &n, &claim(b"wrong"), None, NOW).is_err());
        assert!(b.release(&[me.clone()], &n, &claim(secret), None, NOW + 10).is_err());
        assert!(b.release(&[me.clone()], &n, &Unlock::Refund, None, NOW + 10).is_err());
        let back = locked(&b, &me, &Template::Hashlock { to: other.clone(), hash: secret_hash(secret).unwrap(), refund_to: None, refund_at_ms: NOW + 10 }, &me, 50_000);
        assert!(b.concerns(&[me.clone()], &back) && b.release(&[me.clone()], &back, &claim(secret), None, NOW).is_err());
        assert_eq!(b.release(&[me.clone()], &back, &Unlock::Refund, None, NOW + 10), Ok(50_000));

        let a = Action::Release { note: n.id, how: claim(secret), to: None };
        let x = b.sign(&s, &Plan { extra: Some(&n), income: 50_000, ..plan(&a, &[], 0) }).unwrap();
        assert_eq!(Tx::from_bytes(&x.bytes).unwrap().outputs[0].value.micro(), 49_000);
    }

    #[test]
    fn allowance_returns_the_rest_to_the_lock() {
        let (b, s, me, other) = world();
        let t = Template::Allowance { to: me.clone(), limit: 10_000, period_ms: 60_000, revocable: false, expires_at_ms: None, payees: vec![] };
        let n = locked(&b, &other, &t, &me, 50_000);
        assert!(b.concerns(&[me.clone()], &n));
        let draw = |v| Unlock::Draw { amount: v };
        assert!(b.release(&[me.clone()], &n, &draw(10_001), None, NOW).is_err() && b.release(&[me.clone()], &n, &draw(10), None, NOW - 1).is_err());
        assert_eq!(b.release(&[me.clone()], &n, &draw(6_000), None, NOW), Ok(6_000));
        let a = Action::Release { note: n.id, how: draw(6_000), to: None };
        let x = b.sign(&s, &Plan { extra: Some(&n), income: 6_000, ..plan(&a, &[], 0) }).unwrap();
        let tx = Tx::from_bytes(&x.bytes).unwrap();
        assert_eq!((tx.outputs[1].value.micro(), tx.outputs[0].value.micro()), (5_000, 44_000));
        assert_eq!(text(tx.outputs[0].owner), other);
        let rest = NoteFact { value: 44_000, lock: Some(hex::encode(tx.outputs[0].lock.as_ref().unwrap().to_bytes())), ..n.clone() };
        assert!(b.release(&[me.clone()], &rest, &draw(4_001), None, NOW).is_err());
        assert_eq!(b.release(&[me.clone()], &rest, &draw(4_000), None, NOW), Ok(4_000));
        assert_eq!(b.release(&[me.clone()], &rest, &draw(10_000), None, NOW + 60_000), Ok(10_000));
        assert!(b.release(&[other.clone()], &NoteFact { owner: None, ..rest }, &Unlock::Key, None, NOW).is_err(), "not revocable");
    }

    #[test]
    fn shared_payments_need_enough_members_and_no_tricks() {
        let (b, s, me, other) = world();
        let (o, third) = (some(2), some(3));
        let t3 = b.address_of(&third);
        let t = Template::MultiKey { needed: 2, members: vec![me.clone(), other.clone(), t3.clone()] };
        let n = locked(&b, &me, &t, &me, 50_000);
        assert_eq!(b.watch_after(&me, &t).unwrap(), n.owner);
        assert!(b.concerns(&[me.clone()], &n) && b.release(&[me.clone()], &n, &Unlock::Key, None, NOW).is_err());
        let one = b.shared_start(&s, &n, &t3).unwrap();
        let v = b.shared_view(&n, &shared_parse(&one).unwrap()).unwrap();
        assert_eq!((v.to.as_str(), v.receives, v.complete, v.signed_by.len()), (t3.as_str(), 49_000, false, 1));
        // Signing twice does not count twice.
        assert_eq!(b.shared_approve(&s, &n, shared_parse(&one).unwrap()).unwrap(), one);
        let two = shared_parse(&b.shared_approve(&o, &n, shared_parse(&one).unwrap()).unwrap()).unwrap();
        assert!(b.shared_view(&n, &two).unwrap().complete && two.check(b.genesis()).is_ok());
        // A changed recipient loses every signature; strangers are refused.
        let mut evil = two.clone();
        evil.outputs[0].owner = owner(&me).unwrap();
        assert!(b.shared_view(&n, &evil).is_err());
        let mut small = shared_parse(&one).unwrap();
        small.outputs[0].value = amount(1).unwrap();
        small.signers.clear();
        assert!(b.shared_approve(&o, &n, small).is_err());
        assert!(b.shared_approve(&some(9), &n, shared_parse(&one).unwrap()).is_err());
        assert!(shared_parse("bhram-shared:00").is_err() && shared_parse("junk").is_err());
    }
}
