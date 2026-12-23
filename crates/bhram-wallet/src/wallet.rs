//! The wallet itself.
//!
//! How a payment cannot be lost or made twice:
//! 1. `prepare` picks notes and shows the exact cost. Nothing is signed.
//! 2. `confirm` signs once, saves the signed bytes, and only then sends.
//!    If saving fails, nothing is sent.
//! 3. From then on the same bytes are resent until the chain proves an
//!    outcome. Errors, timeouts and refusals from a node prove nothing.
//! 4. The notes of an unfinished payment are not offered to another one, so
//!    a second attempt cannot pay twice with different notes by accident.
use crate::amount;
use crate::coins::{self, Coin};
use crate::error::{Result, WalletError};
use crate::host::{digest, Clock, Expect, Slot, Storage, Swap};
use crate::model::*;
use crate::island::{Desk, Seat};
use crate::offline::Phone;
use crate::pool::{self, Dest, Pool, PoolState, Record};
use crate::vault::{self, Guard, Opened, Purpose, Vault};
use crate::words::{random, Secret};
use serde::Serialize;
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const MAX_DRAFTS: usize = 32;
const DRAFT_LIFE_MS: u64 = 10 * 60_000;
const RESEND_MAX_MS: u64 = 5 * 60_000;
const MAX_LOCAL_PAYMENTS: usize = 10_000;
const MAX_WATCHED: usize = 64;
/// Proofs asked for in one refresh; the next one goes on.
const MAX_PROOFS: usize = 500;
/// How long a transaction may wait for a block. Short enough that a stuck
/// payment is decided the same day even when blocks come once a minute.
/// Notes a first block hands out, at most; they are nobody's reward.
const MAX_FIRST_NOTES: u32 = 256;
const LIFE_MS: u64 = 60 * 60_000;
/// Marks payments out of a shared note, which have no draft.
const SHARED: &str = "shared-";
/// Without a fresh answer from a node we still sign if our view of the
/// chain is at most this old.
const STALE_MS: u64 = 10 * 60_000;

struct Session<Keys> {
    vault: Vault,
    secret: Secret,
    keys: Keys,
    pool: Option<Pool>,
    state: State,
    /// Digest of the file our state is based on.
    disk: [u8; 32],
}

struct New { draft: String, inputs: Vec<Id>, notes: Vec<Id>, private: bool, replaces: Option<Id>, /** Newest block time known then. */ chain_ms: u64 }

/// The notes exist, are unspent and belong to no other live payment
/// (except the one being cancelled).
fn still_free(st: &State, inputs: &[Id], notes: &[Id], replaces: Option<Id>) -> Result<()> {
    let clash = st.payments.iter().any(|p| p.status == Status::Pending && Some(p.id) != replaces
        && p.inputs.iter().any(|i| inputs.contains(i)));
    let open = replaces.is_none_or(|r| st.payments.iter().any(|p| p.id == r && p.status == Status::Pending));
    if clash || !open || notes.iter().any(|i| !st.notes.contains_key(i)) { return Err(WalletError::NoteUsed); }
    Ok(())
}

fn private_free(pool: Option<&Pool>, ids: &[Id]) -> Result<()> {
    let have: Vec<Id> = pool.map(Pool::notes).unwrap_or_default().iter().map(|n| n.id).collect();
    if ids.iter().all(|i| have.contains(i)) { Ok(()) } else { Err(WalletError::NoteUsed) }
}

struct Draft { leads: Option<(u32, u64)>, duty: Id, /** Words of the wallet to take over. */ lost: Option<Secret>, /** A contract call. */ order: Option<crate::programs::Order>,
    action: Action, private: bool, notes: Vec<NoteFact>, extra: Option<NoteFact>, claims: Vec<Id>,
    change: u64, fee: u64, income: u64, turn: u64, base: u64,
    /// Time of block `base`.
    base_ms: u64, at: u64,
    /// Into the island module.
    deposit: u64,
    /// What the preview says leaves the wallet.
    total: u64,
    asked: Option<Asked> }

pub struct Wallet<S, C, P: Protocol, K> {
    storage: S, chain: C, protocol: P, clock: K,
    session: Option<Session<P::Keys>>,
    drafts: BTreeMap<String, Draft>,
    /// This device's offline cash, once it was needed.
    phone: Option<Phone>,
    /// The same for island payments and this device's island keeper.
    desk: Option<Desk>,
    seat: Option<Seat>,
    /// What an app saw in the clipboard.
    clip: Option<crate::policy::Clip>,
    /// A new recovery wallet whose words are being written down.
    second: Option<Secret>,
}

#[path = "wallet_offline.rs"]
mod offline_side;
pub use offline_side::NoteText;
#[path = "wallet_island.rs"]
mod island_side;
#[path = "wallet_programs.rs"]
mod program_side;
pub use program_side::read_package;
use program_side::Limited;
#[path = "wallet_joint.rs"]
mod joint_side;
pub use joint_side::{JointSigner, JointView};
#[path = "wallet_vaults.rs"]
mod vault_side;
#[path = "wallet_armed.rs"]
mod armed_side;
#[path = "wallet_restore.rs"]
mod restore_side;
#[path = "wallet_policy.rs"]
mod policy_side;
#[path = "wallet_pocket.rs"]
mod pocket_side;
pub use pocket_side::Asked;
pub use policy_side::{Pocket, WaitView, Waiting};
pub use restore_side::{PaidBefore, RestoreWait, Restored};
#[path = "wallet_recovery.rs"]
mod recovery_side;
pub use recovery_side::{RecoveryState, RecoveryView};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence { None, Locked, Open }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Info { pub address: String,
    /// For private payments; about 2,500 letters. None: no pool here.
    pub private_address: Option<String>,
    pub network: String, pub created_ms: u64,
    pub backed_up: bool, pub synced_height: u64, pub synced_ms: u64,
    /// Not None: SHOW THIS LOUDLY. Somebody uses the backup key to take
    /// this wallet over. While it waits, `cancel_recovery` stops it.
    pub taken_over: Option<RecoveryView>,
    /// Not None: this wallet was restored and does not pay others yet.
    pub restore_wait: Option<RestoreWait> }

/// Every micro unit the wallet knows of is in exactly one field.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Balance {
    #[serde(with = "crate::amount::micro")]
    pub available: u64,
    /// In the private pool.
    #[serde(with = "crate::amount::micro")]
    pub private: u64,
    /// Held by payments that are not decided yet, change included.
    #[serde(with = "crate::amount::micro")]
    pub pending: u64,
    #[serde(with = "crate::amount::micro")]
    pub staked: u64,
    #[serde(with = "crate::amount::micro")]
    pub bonded: u64,
    #[serde(with = "crate::amount::micro")]
    pub unbonding: u64,
    /// Yours, but in a BHRAM Script lock.
    #[serde(with = "crate::amount::micro")]
    pub locked: u64,
    /// Ordinary money of wallets this one has taken over; `collect` it.
    #[serde(with = "crate::amount::micro")]
    pub recovered: u64,
    /// Was this wallet's, but its rights passed to a new owner.
    #[serde(with = "crate::amount::micro")]
    pub passed_on: u64,
    /// What the node claims but could not prove. Not usable.
    #[serde(with = "crate::amount::micro")]
    pub reported: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub draft: String,
    pub action: Action,
    #[serde(with = "crate::amount::micro")]
    pub amount: u64,
    #[serde(with = "crate::amount::micro")]
    pub fee: u64,
    /// Leaves the free balance for good: amount + fee.
    #[serde(with = "crate::amount::micro")]
    pub total: u64,
    /// Comes in: from a lock, a finished release or the faucet, after the fee.
    #[serde(with = "crate::amount::micro")]
    pub receives: u64,
    #[serde(with = "crate::amount::micro")]
    pub change: u64,
    pub notes_used: usize,
    /// Set if an unfinished payment to the same place with the same amount
    /// exists, so the app can ask "again?".
    pub same_as_pending: Option<Id>,
    /// In the purse that pays, public or private, afterwards.
    #[serde(with = "crate::amount::micro")]
    pub left: u64,
    /// PRINT ALL OF IT before asking for a yes, and nothing of your own.
    pub says: crate::says::Says,
    /// Payments of the same amount before this wallet was restored. If there
    /// are any, ask "was it one of these?" first.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub paid_before: Vec<PaidBefore>,
    /// What the rules of this wallet say, the most serious first. With
    /// `wait` or `block` among them `confirm` refuses: see `wait_start`.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub notices: Vec<crate::policy::Notice>,
    /// The payment as the person asked for it, if a vault is part of it.
    #[serde(skip_serializing_if = "Option::is_none")] pub asked: Option<Asked>,
    /// Only for contracts.
    #[serde(skip_serializing_if = "Option::is_none")] pub call: Option<crate::programs::CallPreview>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SyncReport { pub height: u64, pub new_transactions: usize, pub finished: Vec<Id>, pub resent: usize,
    /// Why private money could not be refreshed. The rest was.
    pub private_error: Option<String>,
    /// The same for offline cash.
    pub offline_error: Option<String>,
    /// The same for island notes.
    pub island_error: Option<String>,
    /// Why the assets of contracts could not be refreshed.
    pub program_error: Option<String>,
    /// The same warning as in `Info`.
    pub taken_over: Option<RecoveryView>,
    /// Whether somebody takes this wallet over could not be checked.
    pub recovery_error: Option<String> }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    pub address: String,
    pub created_ms: u64,
    /// False: this device already had the wallet and the backup was merged in.
    pub new_on_this_device: bool,
    pub payments_added: usize,
    pub payments_already_here: usize,
    pub unfinished_payments: usize,
    pub history_entries: usize,
    /// Always true for a file that opens: the recovery secret is inside.
    pub recovery_secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LockedNote {
    pub id: Id,
    #[serde(with = "crate::amount::micro")]
    pub value: u64,
    pub mine: bool,
    pub proven: bool,
    pub lock: crate::bhram::LockView,
}

fn storage(e: crate::host::StorageError) -> WalletError { WalletError::Storage(e.0) }

fn read_state(b: &[u8]) -> Result<State> {
    serde_json::from_slice(b).map_err(|_| WalletError::BadFile("the contents do not fit this version"))
}

impl<Keys> Session<Keys> {
    fn seal(&self) -> Result<Vec<u8>> {
        let s = Zeroizing::new(serde_json::to_vec(&self.state).map_err(|_| WalletError::Internal("state"))?);
        self.vault.seal(&self.secret, &s)
    }
}

impl<S: Storage, C: Chain, P: Protocol, K: Clock> Wallet<S, C, P, K> {
    pub fn new(storage: S, chain: C, protocol: P, clock: K) -> Self {
        Self { storage, chain, protocol, clock, session: None, drafts: BTreeMap::new(), phone: None, desk: None, seat: None, clip: None, second: None }
    }
    pub fn chain(&self) -> &C { &self.chain }
    pub fn storage(&self) -> &S { &self.storage }
    pub fn protocol(&self) -> &P { &self.protocol }
    fn open_session(&self) -> Result<&Session<P::Keys>> { self.session.as_ref().ok_or(WalletError::Locked) }
    fn session_mut(&mut self) -> Result<&mut Session<P::Keys>> { self.session.as_mut().ok_or(WalletError::Locked) }

    // ---- opening and closing ----

    pub async fn presence(&self) -> Result<Presence> {
        if self.session.is_some() { return Ok(Presence::Open); }
        Ok(match self.storage.load(Slot::Wallet).await.map_err(storage)? {
            Some(_) => Presence::Locked, None => Presence::None })
    }

    /// New wallet. The words are not returned: show them with `reveal`.
    pub async fn create(&mut self, password: &str) -> Result<Info> {
        // Read before the words exist: whatever is in the pool by now cannot
        // be meant for them. Without a node the whole pool is read later.
        let mut trust = String::new();
        let begin = self.chain.pool_record(&mut trust).await.ok().flatten();
        self.start_at(password, Secret::generate()?, State { trust, ..State::default() }, begin).await
    }

    /// Wallet from existing words or shares. Those already exist somewhere,
    /// so it does not nag for a backup.
    pub async fn restore(&mut self, password: &str, secret: Secret) -> Result<Info> {
        self.start(password, secret, State { backed_up: true, restored: Some(Restored::default()), ..State::default() }).await
    }

    async fn start(&mut self, password: &str, secret: Secret, state: State) -> Result<Info> {
        self.start_at(password, secret, state, None).await
    }
    async fn start_at(&mut self, password: &str, secret: Secret, mut state: State, begin: Option<Record>) -> Result<Info> {
        crate::password::check(password)?;
        if self.storage.load(Slot::Wallet).await.map_err(storage)?.is_some() {
            return Err(WalletError::WalletExists);
        }
        let keys = self.protocol.unlock(&secret)?;
        let address = self.protocol.address_of(&keys);
        let vault = Vault::create(password, self.protocol.network(), &address, self.clock.now_ms())?;
        let mut pool = self.protocol.pool(&keys, &state.pool, state.restored.map(|r| r.at_ms));
        if let (Some(p), Some(r)) = (&mut pool, begin) { p.start_at(&r, &mut state.pool); }
        let mut s = Session { pool, vault, secret, keys, state, disk: [0; 32] };
        let bytes = s.seal()?;
        s.disk = digest(&bytes);
        match self.storage.swap(Slot::Wallet, Expect::Nothing, &bytes).await.map_err(storage)? {
            Swap::Conflict => return Err(WalletError::WalletExists),
            Swap::Done => {}
        }
        self.session = Some(s);
        self.drafts.clear();
        self.info()
    }

    /// Run a password check behind the growing delay. The attempt is counted
    /// before it is made, so closing the app does not give free tries.
    async fn guarded<T>(&self, check: impl FnOnce() -> Result<T>) -> Result<T> {
        let raw = self.storage.load(Slot::Guard).await.map_err(storage)?;
        let guard = Guard::from_bytes(raw.as_deref());
        let now = self.clock.now_ms();
        guard.check(now)?;
        self.storage.swap(Slot::Guard, Expect::Anything, &guard.failed(now).to_bytes())
            .await.map_err(storage)?;
        let r = check();
        if !matches!(r, Err(WalletError::WrongPassword)) {
            let back = if r.is_ok() { Guard::default() } else { guard };
            self.storage.swap(Slot::Guard, Expect::Anything, &back.to_bytes()).await.map_err(storage)?;
        }
        r
    }

    pub async fn open(&mut self, password: &str) -> Result<Info> {
        let bytes = self.storage.load(Slot::Wallet).await.map_err(storage)?.ok_or(WalletError::NoWallet)?;
        let l = vault::label(&bytes)?;
        if l.is_backup { return Err(WalletError::BadFile("this is a backup file; import it instead")); }
        if l.network != self.protocol.network() { return Err(WalletError::WrongNetwork(l.network)); }
        let Opened { vault, secret, state } = self.guarded(|| Vault::open(&bytes, password)).await?;
        let keys = self.protocol.unlock(&secret)?;
        if self.protocol.address_of(&keys) != vault.address() {
            return Err(WalletError::BadFile("the address does not belong to the words"));
        }
        let mut state = read_state(&state)?;
        state.settle();
        self.session = Some(Session { pool: self.protocol.pool(&keys, &state.pool, state.restored.map(|r| r.at_ms)), vault, secret, keys, state, disk: digest(&bytes) });
        self.drafts.clear();
        self.info()
    }

    /// Forget the key, the words and all previews.
    pub fn lock(&mut self) { self.session = None; self.phone = None; self.desk = None; self.seat = None; self.clip = None; self.second = None; self.drafts.clear(); }

    pub fn info(&self) -> Result<Info> {
        let s = self.open_session()?;
        Ok(Info { address: s.vault.address().into(), private_address: s.pool.as_ref().map(Pool::address),
            network: s.vault.network().into(),
            created_ms: s.vault.created_ms(), backed_up: s.state.backed_up,
            synced_height: s.state.synced_height, synced_ms: s.state.synced_ms,
            taken_over: s.state.taken.as_ref().map(|t| s.state.recovery_view(s.vault.address(), s.vault.address(), Some(t))),
            restore_wait: self.restore_wait()? })
    }

    // ---- recovery secret ----

    /// The 24 words, after asking for the password again.
    pub async fn reveal(&self, password: &str) -> Result<Zeroizing<String>> {
        let s = self.open_session()?;
        self.guarded(|| s.vault.check_password(password)).await?;
        s.secret.words()
    }

    pub async fn reveal_shares(&self, password: &str, needed: u8, total: u8)
        -> Result<Vec<Zeroizing<String>>> {
        let s = self.open_session()?;
        self.guarded(|| s.vault.check_password(password)).await?;
        s.secret.split(needed, total)
    }

    /// Clears "words not backed up yet" once the person proves they wrote
    /// them down: at least three (position from 1, word) pairs.
    pub async fn confirm_backup(&mut self, answers: &[(usize, &str)]) -> Result<()> {
        let s = self.open_session()?;
        s.secret.check_answers(answers)?;
        self.session_mut()?.state.backed_up = true;
        self.save().await
    }

    pub async fn change_password(&mut self, old: &str, new: &str) -> Result<()> {
        crate::password::check(new)?;
        // Take in anything another window saved before the key changes.
        self.save().await?;
        let s = self.open_session()?;
        self.guarded(|| s.vault.check_password(old)).await?;
        let vault = Vault::create(new, s.vault.network(), s.vault.address(), s.vault.created_ms())?;
        let s = self.session_mut()?;
        let previous = core::mem::replace(&mut s.vault, vault);
        let bytes = s.seal()?;
        let expect = Expect::Digest(s.disk);
        match self.storage.swap(Slot::Wallet, expect, &bytes).await {
            Ok(Swap::Done) => { self.session_mut()?.disk = digest(&bytes); Ok(()) }
            Ok(Swap::Conflict) => { self.session_mut()?.vault = previous; Err(WalletError::ChangedElsewhere) }
            // Either password may be the right one now; opening again tells.
            Err(e) => { self.lock(); Err(storage(e)) }
        }
    }

    // ---- saving ----

    /// Write the state. If another window saved first, take its payments in
    /// and try again. On a storage error, look at what is really on disk.
    async fn save(&mut self) -> Result<()> { self.save_new(None).await }

    /// `new` is a payment being saved for the first time. If the other
    /// window's payments already use its notes, it is not written at all.
    async fn save_new(&mut self, new: Option<New>) -> Result<()> {
        for _ in 0..8 {
            let s = self.open_session()?;
            let (bytes, before) = (s.seal()?, s.disk);
            let after = digest(&bytes);
            let e = match self.storage.swap(Slot::Wallet, Expect::Digest(before), &bytes).await {
                Ok(Swap::Done) => { self.session_mut()?.disk = after; return Ok(()); }
                Ok(Swap::Conflict) => {
                    let Some(theirs) = self.storage.load(Slot::Wallet).await.map_err(storage)? else {
                        self.lock();
                        return Err(WalletError::ChangedElsewhere);
                    };
                    let s = self.session_mut()?;
                    let Ok((_, state)) = s.vault.unseal(&theirs) else {
                        // Password changed or another wallet put in place.
                        self.lock();
                        return Err(WalletError::ChangedElsewhere);
                    };
                    let own = new.as_ref().and_then(|n| s.state.payments.iter()
                        .position(|p| p.draft == n.draft)).map(|i| s.state.payments.remove(i));
                    // Looked at again below: the other window may have
                    // stopped it.
                    if let Some(p) = &own { s.state.wait_unpaid(p.id); }
                    s.state.merge(read_state(&state)?);
                    if let Some(p) = &mut s.pool { p.reload(&s.state.pool, s.state.restored.map(|r| r.at_ms)); }
                    s.disk = digest(&theirs);
                    if let (Some(n), Some(p)) = (&new, own) {
                        // The other window may have used the pocket.
                        if !p.draft.starts_with(SHARED) { self.policy_gate(&p.action, p.input_total.saturating_sub(p.change), n.chain_ms)?; }
                        let s = self.session_mut()?;
                        still_free(&s.state, &n.inputs, &n.notes, n.replaces)?;
                        if n.private { private_free(s.pool.as_ref(), &n.inputs)?; }
                        s.state.wait_paid(&p.action, s.state.chain_ms.max(n.chain_ms), p.id);
                        s.state.payments.push(p);
                    }
                    continue;
                }
                Err(e) => storage(e),
            };
            match self.storage.load(Slot::Wallet).await {
                Ok(Some(now)) if digest(&now) == after => {
                    self.session_mut()?.disk = after;
                    return Ok(());
                }
                Ok(Some(now)) if digest(&now) == before => return Err(e),
                // We do not know what was saved. Start over from the file.
                _ => { self.lock(); return Err(e); }
            }
        }
        Err(WalletError::ChangedElsewhere)
    }

    // ---- looking ----

    pub fn balance(&self) -> Result<Balance> {
        let st = &self.open_session()?.state;
        let reserved = st.reserved();
        let mut b = Balance::default();
        let add = |to: &mut u64, v: u64| *to = to.saturating_add(v);
        let me = self.open_session()?.vault.address();
        let held = st.signs_for(me);
        let taken = st.is_taken();
        for n in st.notes.values() {
            if reserved.contains(&n.id) { continue; }
            if let Some(o) = &n.owner {
                if n.proven && held.contains(o) { add(if n.lock.is_some() { &mut b.locked } else { &mut b.recovered }, n.value); }
                continue;
            }
            add(if taken && n.proven { &mut b.passed_on } else if n.lock.is_some() { &mut b.locked } else if n.proven { &mut b.available }
                else { &mut b.reported }, n.value);
        }
        for n in self.open_session()?.pool.iter().flat_map(Pool::notes) {
            if !reserved.contains(&n.id) { add(&mut b.private, n.value); }
        }
        for p in st.payments.iter().filter(|p| p.status == Status::Pending) {
            // Two payments can share notes (a payment and its cancellation).
            if !st.payments.iter().take_while(|q| q.id != p.id)
                .any(|q| q.status == Status::Pending && q.inputs.iter().any(|i| p.inputs.contains(i))) {
                add(&mut b.pending, p.input_total);
            }
        }
        for p in &st.positions {
            add(match p.kind { PositionKind::Stake => &mut b.staked, PositionKind::Bond => &mut b.bonded,
                PositionKind::Unbonding => &mut b.unbonding }, p.amount);
        }
        Ok(b)
    }

    pub fn notes(&self) -> Result<Vec<NoteFact>> { Ok(self.open_session()?.state.notes.values().cloned().collect()) }
    pub fn positions(&self) -> Result<Vec<Position>> { Ok(self.open_session()?.state.positions.clone()) }

    /// Payments made on this device, newest first.
    pub fn payments(&self) -> Result<Vec<Payment>> {
        Ok(self.open_session()?.state.payments.iter().rev().cloned().collect())
    }
    pub fn payment(&self, id: Id) -> Result<Payment> {
        self.open_session()?.state.payments.iter().find(|p| p.id == id).cloned()
            .ok_or(WalletError::UnknownPayment)
    }
    /// Proven transactions, newest first.
    pub fn history(&self, skip: usize, limit: usize) -> Result<Vec<TxFact>> {
        let st = &self.open_session()?.state;
        let mut all: Vec<TxFact> = st.history.clone();
        let at: BTreeMap<Id, usize> = all.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        for p in &st.pool.history {
            // One transaction can have a public and a private side.
            if let Some(t) = at.get(&p.id).and_then(|i| all.get_mut(*i)) {
                t.private_received = p.private_received;
                t.private_sent = p.private_sent;
                continue;
            }
            let mut p = p.clone();
            if let Some(own) = st.payments.iter().find(|o| o.id == p.id) {
                p.fee = own.fee;
                match &own.action {
                    Action::PrivateSend { to, .. } => p.with = vec![to.clone()],
                    Action::PrivateOut { .. } => p.kind = "private_out".into(),
                    _ => {}
                }
            }
            all.push(p);
        }
        all.sort_by_key(|t| t.height);
        Ok(all.into_iter().rev().skip(skip).take(limit).collect())
    }

    // ---- syncing ----

    pub async fn sync(&mut self) -> Result<SyncReport> {
        let now = self.clock.now_ms();
        let s = self.session.as_mut().ok_or(WalletError::Locked)?;
        let address = s.vault.address().to_string();
        let mut trust = s.state.trust.clone();
        let (height, chain_ms) = self.chain.tip(&mut trust).await?;
        // An older node knows less, not something else.
        if height < s.state.synced_height {
            return Err(WalletError::BadNode("it is behind what this wallet has already seen".into()));
        }
        let fresh = self.chain.history(&mut trust, &address, s.state.synced_height).await?;
        let gone: Vec<Id> = fresh.iter().flat_map(|t| t.spent.iter().copied()).collect();
        let mut reported = self.chain.reported_notes(&address).await?;
        for n in &mut reported { n.owner = None; }
        s.state.chain_ms = chain_ms;
        s.state.restore_begins();
        if let (Some(p), Some(r)) = (&mut s.pool, s.state.restored) { p.restored_at(r.at_ms); }
        let recovery_error = Self::sync_recovery(&self.chain, &mut s.state, &fresh, &address, &mut trust).await;
        let held = s.state.signs_for(&address);
        for a in held.iter().skip(1) {
            for mut n in self.chain.reported_notes(a).await? { n.owner = Some(a.clone()); reported.push(n); }
        }
        for a in s.state.watched.iter().filter(|a| !held.contains(a)) {
            for mut n in self.chain.reported_notes(a).await? {
                n.owner = Some(a.clone());
                if n.lock.is_some() && self.protocol.concerns(&held, &n) { reported.push(n); }
            }
        }
        let mut positions = self.chain.positions(&address).await?;
        for a in held.iter().skip(1) {
            positions.extend(self.chain.positions(a).await?.into_iter().map(|p| Position { owner: Some(a.clone()), ..p }));
        }
        // The node says a note of ours is spent, but no transaction we were
        // shown did that. Either it happened this second, or an earlier
        // answer left something out.
        let listed: std::collections::BTreeSet<Id> = reported.iter().map(|n| n.id).collect();
        let lost: Vec<Id> = s.state.notes.values().filter(|n| n.proven && n.owner.is_none() && !listed.contains(&n.id) && !gone.contains(&n.id))
            .map(|n| n.id).collect();
        let mut gap = false;
        if !lost.is_empty() {
            let now: Vec<Id> = self.chain.history(&mut trust, &address, height).await?.into_iter().flat_map(|t| t.spent).collect();
            gap = lost.iter().any(|i| !now.contains(i));
        }

        let was: Vec<Id> = s.state.payments.iter().filter(|p| p.status == Status::Pending).map(|p| p.id).collect();
        let mut r = SyncReport { height, new_transactions: s.state.learn(fresh), recovery_error,
            taken_over: s.state.taken.as_ref().map(|t| s.state.recovery_view(&address, &address, Some(t))), ..Default::default() };
        // For a payment that ran out of time, being told nothing is not
        // proof. Read those blocks.
        let mut over = Vec::new();
        for p in &s.state.payments {
            let by_note = p.joint.is_some() || shared_note(p, &s.state).is_some();
            if p.private || by_note || p.status != Status::Pending || p.valid_until_ms == 0 || p.valid_until_ms >= chain_ms
                || s.state.history.iter().any(|t| t.id == p.id) { continue; }
            match self.chain.absent(&mut trust, p.id, p.base_height, p.valid_until_ms).await {
                Ok(true) => over.push(p.id),
                // It is in a block the history did not mention.
                Ok(false) => gap = true,
                Err(_) => {}
            }
        }
        // One that waited too long for the other signature, or was sent by
        // the other wallet: a block after its time in which its first note
        // is still there proves that it cannot happen any more.
        for p in s.state.payments.iter().filter(|p| p.status == Status::Pending) {
            let Some(note) = p.inputs.first() else { continue };
            let late = p.valid_until_ms > 0 && p.valid_until_ms < chain_ms;
            let (holder, ended) = match (&p.joint, shared_note(p, &s.state)) {
                (Some(j), _) => (j.payer.clone(), late || chain_ms >= j.until_ms),
                (None, Some(n)) => (n.owner.clone().unwrap_or_else(|| address.clone()), late),
                (None, None) => continue,
            };
            if !ended || s.state.history.iter().any(|t| t.id == p.id) { continue; }
            if self.chain.prove_notes(&mut trust, &holder, &[*note]).await.is_ok_and(|n| n.iter().any(|n| n.height >= height)) { over.push(p.id); }
        }
        if gap {
            // Start over, but never forget something proven because this
            // node does not mention it.
            let all = self.chain.history(&mut trust, &address, 0).await?;
            // A payout that was spent since cannot be proven again; it stays.
            let kept: Vec<TxFact> = s.state.history.iter().filter(|t| t.is_payout() && !all.iter().any(|a| a.id == t.id)).cloned().collect();
            if s.state.history.iter().all(|t| t.is_payout() || all.iter().any(|a| a.id == t.id)) {
                let before = s.state.history.len();
                s.state.history.clear();
                s.state.notes.clear();
                r.new_transactions = r.new_transactions.saturating_add(s.state.learn(all).saturating_add(kept.len()).saturating_sub(before));
                s.state.history.extend(kept);
                s.state.history.sort_by_key(|t| t.height);
            }
        }
        // Most notes come from proven transactions. Epoch rewards and other
        // people's locks do not; the node has to prove those from the state.
        // What it only claims is shown apart while it claims it.
        s.state.notes.retain(|i, n| n.proven && (n.owner.is_none() || listed.contains(i)));
        let mut unknown: BTreeMap<Option<String>, Vec<Id>> = BTreeMap::new();
        for n in reported.iter().filter(|n| !s.state.notes.contains_key(&n.id)).take(MAX_PROOFS) {
            unknown.entry(n.owner.clone()).or_default().push(n.id);
        }
        let mut paid = Vec::new();
        for (owner, ids) in unknown {
            for mut n in self.chain.prove_notes(&mut trust, owner.as_deref().unwrap_or(&address), &ids).await? {
                n.owner = owner.clone();
                if owner.is_none() { paid.push((n.id, n.value)); }
                s.state.notes.insert(n.id, n);
            }
        }
        let credited = self.protocol.offline().map(|g| crate::programs::credit(&g, &mut s.state.history, &paid)).unwrap_or_default();
        // Coins that are proven and that nobody sent are rewards. A node that
        // only talks of rewards adds nothing here.
        let first: Vec<Id> = (0..MAX_FIRST_NOTES).map(|i| Id(bhram_core::NoteId::genesis(i).0)).collect();
        for (id, value) in paid {
            if credited.contains(&id) || first.contains(&id) || s.state.notes.get(&id).is_none_or(|n| n.lock.is_some()) || s.state.history.iter().any(|t| t.id == id) { continue; }
            s.state.history.push(TxFact { id, height, time_ms: chain_ms, kind: REWARD.into(), spent: vec![], created: vec![], received: value, sent: 0, fee: 0,
                private_received: 0, private_sent: 0, contracts: vec![], with: vec![] });
        }
        for mut n in reported {
            n.proven = false;
            s.state.notes.entry(n.id).or_insert(n);
        }
        s.state.positions = positions;
        if let Err(e) = Self::sync_theirs(&self.chain, &mut s.state, &address, height, &mut trust).await { r.program_error = Some(e.to_string()); }
        if let Err(e) = Self::sync_vaults(&self.chain, &mut s.state, &address, &mut trust).await { r.program_error = Some(e.to_string()); }
        if let Err(e) = Self::sync_assets(&self.chain, &mut s.state, &address, &mut trust).await { r.program_error = Some(e.to_string()); }
        if let Some(pool) = &mut s.pool {
            let r2 = Self::sync_pool(&self.chain, pool, &mut s.state, &mut trust).await;
            match r2 {
                Ok(n) => r.new_transactions = r.new_transactions.saturating_add(n),
                Err(e) => r.private_error = Some(e.to_string()),
            }
        }
        s.state.trust = trust;
        s.state.synced_height = height;
        s.state.synced_ms = now;
        if r.private_error.is_none() { s.state.restore_ends(); }
        s.state.settle();
        for p in &mut s.state.payments {
            // Every private payment up to that block was checked against the
            // chain's record, and none used these notes.
            let missed = p.private && p.valid_until_ms > 0 && chain_ms > p.valid_until_ms && s.state.pool.height >= height;
            if p.status == Status::Pending && (missed || over.contains(&p.id)) {
                p.status = Status::Refused { by: None };
                p.node_said = None;
            }
        }
        r.finished = s.state.payments.iter()
            .filter(|p| p.status != Status::Pending && was.contains(&p.id)).map(|p| p.id).collect();
        self.save().await?;
        if let Err(e) = self.sync_offline().await {
            if self.session.is_none() { return Err(e); }
            r.offline_error = Some(e.to_string());
        }
        if let Err(e) = self.sync_island().await {
            if self.session.is_none() { return Err(e); }
            r.island_error = Some(e.to_string());
        }
        r.resent = self.resend(false).await?;
        Ok(r)
    }

    async fn sync_pool(chain: &C, pool: &mut Pool, st: &mut State, trust: &mut String) -> Result<usize> {
        let bad = |w: &str| WalletError::BadNode(w.into());
        let Some(record) = chain.pool_record(trust).await? else {
            return if pool.count() == 0 { Ok(0) } else { Err(bad("it denies that there is a private pool")) };
        };
        if record.meta.payments < pool.count() || record.height < st.pool.height {
            return Err(bad("its private pool is behind what this wallet has already seen"));
        }
        let mut round = pool.round(st.pool.height, st.payments.iter()
            .filter(|p| p.status == Status::Pending).map(|p| (p.id, p.raw.as_str())));
        while round.count() < record.meta.payments {
            let page = chain.pool_feed(round.count()).await?;
            if page.is_empty() { return Err(bad("it leaves out private payments")); }
            for i in &page {
                if round.count() < record.meta.payments { round.add(i)?; }
            }
        }
        pool.finish(round, &record, &mut st.pool)
    }

    /// Forget what was read from the chain and read all of it again.
    /// Payments, words and settings stay.
    pub async fn resync(&mut self) -> Result<SyncReport> {
        let st = &mut self.session_mut()?.state;
        st.synced_height = 0;
        st.history.clear();
        st.notes.clear();
        st.assets.clear();
        st.theirs.clear();
        st.named.clear();
        st.vaults.clear();
        st.no_vaults.clear();
        st.pool = PoolState::default();
        let s = self.session_mut()?;
        s.pool = None;
        let pool = { let s = self.open_session()?; self.protocol.pool(&s.keys, &s.state.pool, s.state.restored.map(|r| r.at_ms)) };
        self.session_mut()?.pool = pool;
        self.sync().await
    }

    /// Send unfinished payments again, byte for byte.
    pub async fn resend(&mut self, all: bool) -> Result<usize> {
        let now = self.clock.now_ms();
        let st = &self.open_session()?.state;
        // Once a cancellation exists, stop pushing the original.
        let given_up: Vec<Id> = st.payments.iter().filter(|p| p.status == Status::Pending)
            .filter_map(|p| if let Action::Cancel { payment } = p.action { Some(payment) } else { None }).collect();
        let due: Vec<Id> = st.payments.iter()
            .filter(|p| p.status == Status::Pending && !given_up.contains(&p.id) && !p.joint.as_ref().is_some_and(|j| j.waits))
            .filter(|p| {
                let wait = 2_000u64.saturating_mul(1u64 << p.sends.min(10)).min(RESEND_MAX_MS);
                all || p.sends == 0 || now < p.last_send_ms || now.saturating_sub(p.last_send_ms) >= wait
            }).map(|p| p.id).collect();
        for id in &due { self.send(*id).await?; }
        Ok(due.len())
    }

    async fn send(&mut self, id: Id) -> Result<()> {
        let raw = hex::decode(self.payment(id)?.raw).map_err(|_| WalletError::Internal("stored bytes"))?;
        let said = self.chain.submit(&raw).await;
        let now = self.clock.now_ms();
        let s = self.session_mut()?;
        if let Some(p) = s.state.payments.iter_mut().find(|p| p.id == id) {
            p.sends = p.sends.saturating_add(1);
            p.last_send_ms = now;
            // Kept as a remark. Only the chain decides.
            p.node_said = match said {
                Submitted::Rejected { code, message } => {
                    Some(crate::request::clean_line(&format!("{code}: {message}"), 300))
                }
                Submitted::Taken => None,
                Submitted::NoAnswer => p.node_said.take(),
            };
        }
        // Losing this bookkeeping only means one more identical resend.
        match self.save().await {
            Err(WalletError::Storage(_)) if self.session.is_some() => Ok(()),
            r => r,
        }
    }

    // ---- paying ----

    /// Newest block and its time, asking the node if it answers.
    async fn newest(&self) -> Result<(u64, u64)> {
        let st = &self.open_session()?.state;
        let mut trust = st.trust.clone();
        match self.chain.tip(&mut trust).await {
            Ok((h, t)) => Ok((h.max(st.synced_height), t.max(st.chain_ms))),
            Err(_) if self.clock.now_ms().saturating_sub(st.synced_ms) <= STALE_MS => Ok((st.synced_height, st.chain_ms)),
            Err(e) => Err(e),
        }
    }

    /// Look for locked notes at someone else's address that concern this
    /// wallet, such as an allowance they gave you.
    pub async fn watch(&mut self, address: &str) -> Result<()> {
        if !self.protocol.valid_address(address) { return Err(WalletError::BadAddress("check it for a missing or wrong letter".into())); }
        let st = &mut self.session_mut()?.state;
        if st.watched.len() >= MAX_WATCHED { return Err(WalletError::NotAllowed("too many watched addresses".into())); }
        st.watched.insert(address.to_string());
        self.save().await
    }

    /// Work out exactly what an action costs. Nothing is signed or saved.
    pub async fn prepare(&mut self, action: Action) -> Result<Preview> {
        let now = self.clock.now_ms();
        let (base, base_ms) = self.newest().await?;
        let me = self.info()?.address;
        self.after_restore(&action)?;
        let (action, asked) = self.by_safe(action, base_ms).await?;
        let turn = if matches!(action, Action::Faucet { .. }) { self.chain.faucet_turn(&me).await? } else { 0 };
        // Adding to a bond has to repeat what the chain has for it.
        let duty = match &action {
            Action::Duty { position, on: true } => {
                let p = self.chain.positions(&me).await?.into_iter().find(|p| p.id == *position);
                let key = p.and_then(|p| p.duty).and_then(|d| d.node_key);
                key.ok_or(WalletError::NotAllowed("this node cannot answer for a stake".into()))?
            }
            _ => Id::default(),
        };
        let leads = if matches!(action, Action::Bond { .. }) {
            self.chain.positions(&me).await?.into_iter().find(|p| p.kind == PositionKind::Bond).and_then(|p| p.leads)
        } else { None };
        self.offline_allowed(&action).await?;
        let terms = self.island_terms(&action).await?;
        let mut order = self.order(&action, now).await?;
        let st = &self.open_session()?.state;
        let holders = st.signs_for(&me);
        if st.is_taken() && !matches!(action, Action::PrivateSend { .. } | Action::PrivateOut { .. } | Action::PrivateCombine {}) {
            return Err(WalletError::NotAllowed("this wallet was taken over with its backup key; only its private money is still here".into()));
        }
        let check = |a: &str| if self.protocol.valid_address(a) { Ok(()) }
            else { Err(WalletError::BadAddress("check it for a missing or wrong letter".into())) };
        if matches!(&action, Action::Send { amount: 0, .. } | Action::Stake { amount: 0 }
            | Action::Bond { amount: 0 } | Action::Unbond { amount: 0, .. } | Action::Faucet { amount: 0 }
            | Action::LockUp { amount: 0, .. } | Action::PrivateIn { amount: 0 } | Action::OfflineDeposit { amount: 0 }
            | Action::OfflineWithdraw { amount: 0 } | Action::OfflineMake { amount: 0 } | Action::PrivateSend { amount: 0, .. }
            | Action::PrivateOut { amount: 0, .. }) {
            return Err(WalletError::BadAmount("must be more than zero"));
        }
        if matches!(action, Action::Stake { amount } if amount < bhram_ledger::params::MIN_STAKE) {
            return Err(WalletError::BadAmount("below the smallest stake, 10 BHRAM"));
        }
        if action.amount() > amount::CAP_MICRO { return Err(WalletError::BadAmount("more than can ever exist")); }
        match &action {
            Action::Send { to, note, .. } => {
                check(to)?;
                if let Some(n) = note { crate::request::clean_note(n)?; }
            }
            Action::LockUp { template, note, .. } => {
                match template {
                    Template::Timelock { to, .. } => check(to)?,
                    Template::Allowance { to, payees, .. } => { check(to)?; for p in payees { check(p)?; } }
                    Template::Hashlock { to, refund_to, .. } => { check(to)?; if let Some(r) = refund_to { check(r)?; } }
                    Template::MultiKey { members, .. } => for m in members { check(m)?; },
                }
                if let Some(n) = note { crate::request::clean_note(n)?; }
            }
            Action::Release { to: Some(to), .. } | Action::PrivateOut { to: Some(to), .. } => check(to)?,
            Action::PrivateSend { to, note, .. } => {
                if !pool::valid_address(to) { return Err(WalletError::BadAddress("a private payment needs a private address (bhrp2...)".into())); }
                if let Some(n) = note { crate::request::clean_note(n)?; }
            }
            Action::Unstake { position } | Action::Withdraw { position } | Action::Duty { position, .. } => {
                let p = st.positions.iter().find(|p| p.id == *position)
                    .ok_or(WalletError::NotAllowed("this position does not exist any more".into()))?;
                if matches!(action, Action::Withdraw { .. }) && p.ready_ms.is_some_and(|t| t > now) {
                    return Err(WalletError::NotAllowed("this money is still in its waiting time".into()));
                }
            }
            Action::Recover { .. } => return Err(WalletError::NotAllowed("a recovery needs the words of that wallet".into())),
            Action::CancelRecovery {} if st.taken.is_none() => {
                return Err(WalletError::NotAllowed("nobody is recovering this wallet".into()));
            }
            _ => {}
        }

        let max = self.protocol.max_inputs();
        let pool_fee = st.pool.fee();
        let set_fee = order.as_ref().map(|o| o.fee).or(matches!(action, Action::PrivateIn { .. }).then_some(pool_fee));
        let fees = |n: usize, change: bool| set_fee.map_or_else(|| self.protocol.fee(&action, n, change), Ok);
        let free = st.free_notes();
        let coin = |n: &NoteFact| Coin { value: n.value, id: n.id };
        let need = |income: u64, fee: u64| income.checked_sub(fee).filter(|v| *v > 0)
            .ok_or(WalletError::NotAllowed("the fee is more than the money in it".into()));
        let mut income = 0u64;
        let mut private = false;
        let held = st.reserved();
        let pool = || self.open_session()?.pool.as_ref().filter(|_| st.pool.height > 0)
            .ok_or(WalletError::NotAllowed("this network has no private pool, or it was not read yet; refresh first".into()));
        let sum = |n: &[NoteFact]| n.iter().try_fold(0u64, |a, n| a.checked_add(n.value)).ok_or(WalletError::Internal("sum"));
        let (mut notes, extra, mut change, mut fee) = match &action {
            Action::Faucet { amount } => { income = *amount; (Vec::new(), None, 0, 0) }
            Action::Withdraw { position } => {
                income = st.positions.iter().find(|p| p.id == *position).map(|p| p.amount).unwrap_or(0);
                let fee = fees(0, false)?;
                need(income, fee)?;
                (Vec::new(), None, 0, fee)
            }
            Action::Release { note, how, to } => {
                let n = st.notes.get(note).filter(|n| n.lock.is_some() && !st.reserved().contains(&n.id))
                    .cloned().ok_or(WalletError::NoteUsed)?;
                income = self.protocol.release(&holders, &n, how, to.as_deref(), now)?;
                let fee = fees(0, false)?;
                need(income, fee)?;
                (Vec::new(), Some(n), 0, fee)
            }
            Action::PrivateSend { amount, .. } | Action::PrivateOut { amount, .. } => {
                private = true;
                let need = amount.checked_add(pool_fee).ok_or(WalletError::BadAmount("too large"))?;
                let notes = pool()?.choose(need, pool_fee, &held)?;
                let change = sum(&notes)?.checked_sub(need).ok_or(WalletError::Internal("change"))?;
                (notes, None, change, pool_fee)
            }
            Action::PrivateCombine {} => {
                private = true;
                let notes = pool()?.smallest(&held)?;
                let change = need(sum(&notes)?, pool_fee)?;
                (notes, None, change, pool_fee)
            }
            Action::Cancel { payment } if st.payments.iter().any(|p| p.id == *payment && p.private && p.status == Status::Pending) => {
                private = true;
                let p = st.payments.iter().find(|p| p.id == *payment).ok_or(WalletError::UnknownPayment)?;
                let notes: Vec<NoteFact> = pool()?.notes().into_iter().filter(|n| p.inputs.contains(&n.id)).collect();
                if notes.len() != p.inputs.len() {
                    return Err(WalletError::NotAllowed("refresh first: this payment may already be going through".into()));
                }
                let fee = st.pool.fee_over(p.fee)?;
                let change = need(sum(&notes)?, fee)?;
                (notes, None, change, fee)
            }
            Action::Cancel { payment } => {
                let p = st.payments.iter().find(|p| p.id == *payment).ok_or(WalletError::UnknownPayment)?;
                if p.status != Status::Pending {
                    return Err(WalletError::NotAllowed("this payment is already decided".into()));
                }
                let notes: Vec<NoteFact> = p.inputs.iter().filter_map(|i| st.notes.get(i)).cloned().collect();
                let assets = p.inputs.iter().filter(|i| st.assets.contains_key(i)).count();
                if notes.len().saturating_add(assets) != p.inputs.len() || notes.iter().any(|n| n.lock.is_some()) {
                    return Err(WalletError::NotAllowed("refresh first: this payment may already be going through".into()));
                }
                let fee = fees(notes.len(), true)?;
                let total = p.input_total;
                let change = total.checked_sub(fee).filter(|c| *c > 0)
                    .ok_or(WalletError::NotAllowed("the fee is more than the money in it".into()))?;
                (notes, None, change, fee)
            }
            Action::Collect { from } => {
                if !holders.iter().skip(1).any(|a| a == from) {
                    return Err(WalletError::NotAllowed("this wallet does not hold the rights of that one (yet)".into()));
                }
                let mut notes = st.notes_of(from);
                notes.sort_by_key(|n| (core::cmp::Reverse(n.value), n.id));
                notes.truncate(max);
                let fee = fees(notes.len(), true)?;
                let change = need(sum(&notes)?, fee)?;
                (notes, None, change, fee)
            }
            Action::Combine {} => {
                let mut small = free.clone();
                small.sort_by_key(|n| (n.value, n.id));
                small.truncate(max);
                if small.len() < 2 { return Err(WalletError::NotAllowed("there is nothing to combine".into())); }
                let total = small.iter().try_fold(0u64, |a, n| a.checked_add(n.value)).ok_or(WalletError::Internal("sum"))?;
                let fee = fees(small.len(), true)?;
                let change = total.checked_sub(fee).filter(|c| *c > 0)
                    .ok_or(WalletError::NotAllowed("these notes are worth less than the fee".into()))?;
                (small, None, change, fee)
            }
            _ => {
                if matches!(action, Action::PrivateIn { .. }) { pool()?; }
                if let Action::OfflineWithdraw { amount } = action { income = amount; }
                if terms.income > 0 { income = terms.income; }
                let needed = order.as_ref().map(|o| o.deposit).or(terms.deposit).unwrap_or_else(|| action.amount());
                match coins::choose(free.iter().map(coin).collect(), needed, max, &fees) {
                    // Without any other money the note pays the fee itself.
                    Err(WalletError::Insufficient { .. }) if matches!(action, Action::IslandClaim { .. }) && income > 0 => (Vec::new(), None, 0, fees(0, false)?),
                    c => {
                        let c = c?;
                        let notes = c.inputs.iter().filter_map(|c| st.notes.get(&c.id)).cloned().collect();
                        (notes, None, c.change, c.fee)
                    }
                }
            }
        };
        let same_as_pending = st.payments.iter().rev().find(|p| p.status == Status::Pending
            && match (&p.action, &action) {
                (Action::Send { to: a, amount: x, .. }, Action::Send { to: b, amount: y, .. }) => a == b && x == y,
                (a, b) => a == b,
            }).map(|p| p.id);

        let mut claims = self.protocol.claims(&me, &action, turn);
        let mut net = None;
        if let Some(o) = &mut order {
            claims.extend(&o.notes);
            o.fee = fee;
            let slip = if let Action::ProgramCall { slip_bps, .. } = action { slip_bps } else { 0 };
            let until = base_ms.saturating_add(LIFE_MS);
            net = Some(match self.limit(o, &notes, change, until, slip).await? {
                Limited::Net(n) => n,
                Limited::NeedsFee(more) => {
                    let c = coins::choose(free.iter().map(coin).collect(), o.deposit, max, &|_: usize, _: bool| Ok(more))?;
                    notes = c.inputs.iter().filter_map(|c| st.notes.get(&c.id)).cloned().collect();
                    (change, fee, o.fee) = (c.change, c.fee, c.fee);
                    match self.limit(o, &notes, change, until, slip).await? {
                        Limited::Net(n) => n,
                        Limited::NeedsFee(_) => return Err(WalletError::NotAllowed("the contract is changing right now; try again".into())),
                    }
                }
            });
        }
        let used = st.reserved();
        if claims.iter().any(|c| used.contains(c)) { return Err(WalletError::NoteUsed); }
        let deposit = terms.deposit.unwrap_or(0);
        let amount = if deposit > 0 { deposit } else { action.amount() };
        // A lock or release pays its own fee, out of what it brings.
        let outside = income > 0;
        let collect = matches!(action, Action::Collect { .. });
        let mut preview = Preview { draft: hex::encode(random::<16>()?), amount, fee,
            total: if outside || collect { 0 } else { amount.checked_add(fee).ok_or(WalletError::Internal("total"))? },
            receives: if collect { change } else { income.saturating_sub(if outside { fee } else { 0 }) }, change,
            notes_used: notes.len(), same_as_pending, left: 0, paid_before: st.paid_before(&action), notices: Vec::new(), asked: asked.clone(), says: Default::default(), action: action.clone(), call: order.as_ref().and_then(|o| o.call.clone()) };
        if let Some(n) = net {
            // What the call leaves behind of the budget is not a cost.
            let units = u64::try_from(n.unsigned_abs()).unwrap_or(u64::MAX);
            (preview.total, preview.receives) = if n < 0 { (units, 0) } else { (0, units) };
            preview.amount = preview.total.saturating_sub(fee);
        }
        let b = self.balance()?;
        let purse = if crate::says::private_purse(&action) { b.private } else { b.available };
        // Private money pays its fee itself, also when it comes out.
        preview.left = purse.saturating_sub(preview.total);
        preview.says = self.words(&action, &preview, &me).await?;
        if matches!(action, Action::OfflineDeposit { .. } | Action::IslandLock { .. }) { self.look_offline().await?; }
        // What comes out of a lock can go straight to somebody else.
        let total = if matches!(action, Action::Release { .. }) { income } else { preview.total };
        preview.notices = self.policy_says(&action, total, base_ms)?;
        self.keep_draft(&preview.draft, Draft { total, asked, action, order, private, notes, extra, claims, change, fee,
            income, turn, leads, duty, lost: None, base, base_ms, at: now, deposit });
        Ok(preview)
    }
    /// What the person reads. Without it there is no draft.
    async fn words(&self, action: &Action, p: &Preview, me: &str) -> Result<crate::says::Says> {
        let st = &self.open_session()?.state;
        let vault = match (action, &p.call) {
            (Action::ProgramCall { contract, .. }, Some(c)) if crate::savings::known(c.package) => {
                let mut trust = st.trust.clone();
                Some(crate::savings::read(&self.contract_at(&mut trust, *contract).await?.1)?)
            }
            _ => None,
        };
        let position = match action { Action::Unstake { position } | Action::Withdraw { position } | Action::Duty { position, .. } => st.positions.iter().find(|p| p.id == *position), _ => None };
        let payment = match action { Action::Cancel { payment } => st.payments.iter().find(|p| p.id == *payment), _ => None };
        let asset = match action { Action::AssetSend { asset, .. } => Some(st.asset_names.get(asset).map_or(("of an asset without a name", 0), |n| (n.symbol.as_str(), n.decimals))), _ => None };
        let locked = match (action, &p.call) {
            (Action::ProgramCall { contract, .. }, Some(c)) if c.package == crate::armed::code()?.id => {
                let mut trust = st.trust.clone();
                Some(crate::armed::read(&self.contract_at(&mut trust, *contract).await?.1)?)
            }
            _ => None,
        };
        crate::says::says(action, &crate::says::Facts { locked: locked.as_ref(), asked: p.asked.as_ref(), me, fee: p.fee, amount: p.amount, receives: p.receives, left: p.left, again: p.same_as_pending.is_some(),
            call: p.call.as_ref(), vault: vault.as_ref(), position, payment, asset })
    }
    fn keep_draft(&mut self, name: &str, new: Draft) {
        self.drafts.retain(|_, d| new.at.saturating_sub(d.at) < DRAFT_LIFE_MS);
        while self.drafts.len() >= MAX_DRAFTS {
            let Some(oldest) = self.drafts.iter().min_by_key(|(_, d)| d.at).map(|(k, _)| k.clone()) else { break };
            self.drafts.remove(&oldest);
        }
        self.drafts.insert(name.into(), new);
    }

    /// The most `prepare` would accept for a plain payment.
    pub fn max_sendable(&self) -> Result<u64> {
        let st = &self.open_session()?.state;
        let a = Action::Send { to: String::new(), amount: 0, note: None };
        let coins: Vec<Coin<Id>> = st.free_notes().iter().map(|n| Coin { value: n.value, id: n.id }).collect();
        coins::max_sendable(&coins, self.protocol.max_inputs(), &|n: usize, c: bool| self.protocol.fee(&a, n, c))
    }

    /// The same for a private payment, with at most two private notes.
    pub fn max_private(&self) -> Result<u64> {
        let s = self.open_session()?;
        Ok(s.pool.as_ref().map_or(0, |p| p.max(&s.state.reserved(), s.state.pool.fee())))
    }

    /// Sign, save, send, in that order. Calling it again with the same
    /// preview returns the same payment and never makes a second one.
    pub async fn confirm(&mut self, draft: &str) -> Result<Payment> {
        let now = self.clock.now_ms();
        if let Some(p) = self.open_session()?.state.payments.iter().find(|p| p.draft == draft) {
            return Ok(p.clone());
        }
        let d = self.drafts.remove(draft).ok_or(WalletError::StaleDraft("make a new one"))?;
        if now.saturating_sub(d.at) >= DRAFT_LIFE_MS { return Err(WalletError::StaleDraft("it is too old; make a new one")); }
        let s = self.open_session()?;
        if s.state.payments.len() >= MAX_LOCAL_PAYMENTS {
            return Err(WalletError::NotAllowed("the payment list is full".into()));
        }
        // Again, not only in the preview: another payment may have used the
        // pocket since, or somebody pressed stop.
        self.policy_gate(&d.action, d.total, d.base_ms)?;
        let note_ids: Vec<Id> = d.notes.iter().chain(d.extra.iter()).map(|n| n.id).collect();
        let inputs: Vec<Id> = note_ids.iter().copied().chain(d.claims).collect();
        let replaces = if let Action::Cancel { payment } = d.action { Some(payment) } else { None };
        // Private notes are kept by the pool side; a recovery spends the
        // other wallet's note.
        let public_ids = if d.private || d.lost.is_some() { Vec::new() } else { note_ids };
        still_free(&s.state, &inputs, &public_ids, replaces)?;
        if d.private { private_free(s.pool.as_ref(), &inputs)?; }

        // With another wallet the call has an end of its own as well.
        let joint = d.order.as_ref().and_then(|o| o.call.as_ref()).and_then(|c| c.until_ms)
            .map(|until_ms| Joint { payer: s.vault.address().into(), until_ms, waits: true });
        let valid_until_ms = if d.private || matches!(d.action, Action::PrivateIn { .. }) { pool::end_ms(d.base_ms) }
            else { d.base_ms.saturating_add(if joint.is_some() { crate::programs::JOINT_LIFE_MS } else { LIFE_MS }) };
        // May write this device's own file first.
        let call = match self.offline_call(&d.action, now).await? {
            None => self.island_call(&d.action, d.deposit, d.notes.is_empty().then_some(d.fee)).await?,
            some => some,
        };
        let s = self.open_session()?;
        let heir_of: Vec<String> = s.state.signs_for(s.vault.address()).into_iter().skip(1).collect();
        let signed = if let Some(lost) = &d.lost {
            let note = d.notes.first().ok_or(WalletError::NoteUsed)?;
            self.protocol.recover(&s.keys, lost, note, d.fee, valid_until_ms)?
        } else if d.private {
            let pool = s.pool.as_ref().ok_or(WalletError::NoteUsed)?;
            let (to, value) = match &d.action {
                Action::PrivateSend { to, amount, .. } => (Dest::Private(to), *amount),
                Action::PrivateOut { to, amount } => (Dest::Public(to.as_deref().unwrap_or(s.vault.address())), *amount),
                _ => (Dest::Own, d.change),
            };
            pool.sign(&d.notes, &to, value, d.fee, d.base_ms)?
        } else { self.protocol.sign(&s.keys, &Plan { action: &d.action, notes: &d.notes,
            extra: d.extra.as_ref(), change: d.change, fee: d.fee, income: d.income, turn: d.turn, leads: d.leads, heir_of: &heir_of,
            valid_until_ms, base: d.base, base_ms: d.base_ms, now_ms: now, order: d.order.as_ref(), call: call.as_ref(),
            device: self.phone.as_ref().filter(|_| matches!(d.action, Action::OfflineRegister { .. })).map(Phone::key)
                .or_else(|| self.island_signer(&d.action)) })? };
        let input_total = if d.lost.is_some() { 0 } else { d.notes.iter().chain(d.extra.iter()).try_fold(0u64, |a, n| a.checked_add(n.value))
            .ok_or(WalletError::Internal("sum"))? };
        let watch = match &d.action {
            Action::LockUp { template, .. } => self.protocol.watch_after(s.vault.address(), template)?,
            _ => None,
        };
        let p = Payment { id: signed.id, draft: draft.into(), action: d.action, asked: d.asked,
            private: d.private, base_height: d.base, valid_until_ms, inputs: inputs.clone(),
            input_total, change: d.change, fee: d.fee, raw: hex::encode(&signed.bytes), created_ms: now,
            joint, status: Status::Pending, sends: 0, last_send_ms: 0, node_said: None };
        let alone = p.joint.is_none();
        let st = &mut self.session_mut()?.state;
        if let Action::Recover { from } = &p.action { st.takes.entry(from.clone()).or_insert(None); }
        st.wait_paid(&p.action, st.chain_ms.max(d.base_ms), p.id);
        st.payments.push(p);
        if let Some(a) = watch.filter(|_| st.watched.len() < MAX_WATCHED) { st.watched.insert(a); }
        if let Err(e) = self.save_new(Some(New { draft: draft.into(), inputs, notes: public_ids, private: d.private, replaces, chain_ms: d.base_ms })).await {
            // Not on disk, so it must not exist here either.
            // (By preview, not by id: another window can have made the very
            // same transaction, and that one stays.)
            if let Some(s) = self.session.as_mut() { s.state.payments.retain(|p| p.draft != draft); s.state.wait_unpaid(signed.id); }
            return Err(e);
        }
        if alone { self.send(signed.id).await?; }
        self.payment(signed.id)
    }

    // ---- backup files ----

    /// The whole wallet in one encrypted file: recovery secret, payments
    /// with their signed bytes, and notes to yourself.
    pub async fn export_backup(&self, password: &str, backup_password: &str) -> Result<Vec<u8>> {
        let s = self.open_session()?;
        self.guarded(|| s.vault.check_password(password)).await?;
        let v = Vault::create_for(Purpose::Backup, backup_password, s.vault.network(), s.vault.address(),
            s.vault.created_ms())?;
        let state = Zeroizing::new(serde_json::to_vec(&s.state).map_err(|_| WalletError::Internal("state"))?);
        v.seal(&s.secret, &state)
    }

    /// Bring a backup in. On an empty device it becomes the wallet, locked
    /// with `new_password`. On a device that has the same wallet open, its
    /// payments are added. It never replaces a different wallet.
    pub async fn import_backup(&mut self, file: &[u8], backup_password: &str, new_password: &str)
        -> Result<ImportReport> {
        let l = vault::label(file)?;
        if l.network != self.protocol.network() { return Err(WalletError::WrongNetwork(l.network)); }
        let Opened { secret, state, .. } = Vault::open(file, backup_password)?;
        if self.protocol.address(&secret)? != l.address {
            return Err(WalletError::BadFile("the address does not belong to the words"));
        }
        let mut theirs = read_state(&state)?;
        theirs.settle();
        let (total, history_entries) = (theirs.payments.len(), theirs.history.len());
        let presence = self.presence().await?;
        let (new, before) = match presence {
            Presence::Locked => return Err(WalletError::Locked),
            Presence::None => {
                theirs.backed_up = true;
                // The backup may be older than the last payment.
                theirs.restored = Some(Restored::default());
                self.start(new_password, secret, theirs).await?;
                (true, 0)
            }
            Presence::Open => {
                let s = self.session_mut()?;
                if s.vault.address() != l.address {
                    return Err(WalletError::NotAllowed("this backup belongs to another wallet".into()));
                }
                let before = s.state.payments.len();
                let undecided = theirs.payments.iter().any(|p| p.status == Status::Pending);
                s.state.merge(theirs);
                if undecided {
                    // Their outcome may lie in history we no longer keep.
                    s.state.synced_height = 0;
                    s.state.history.clear();
                    s.state.notes.clear();
                }
                self.save().await?;
                (false, before)
            }
        };
        let st = &self.open_session()?.state;
        let added = st.payments.len().saturating_sub(before);
        Ok(ImportReport { address: l.address, created_ms: l.created_ms, new_on_this_device: new,
            payments_added: added, payments_already_here: total.saturating_sub(added),
            unfinished_payments: st.payments.iter().filter(|p| p.status == Status::Pending).count(),
            history_entries, recovery_secret: true })
    }
}

/// The note a payment out of a multi-key lock spends, while it is there.
fn shared_note<'a>(p: &Payment, st: &'a State) -> Option<&'a NoteFact> {
    if !p.draft.starts_with(SHARED) { return None; }
    p.inputs.first().and_then(|n| st.notes.get(n))
}

/// Payments out of a multi-key lock. The text travels between members by
/// any means; nobody has to trust it.
impl<S: Storage, C: Chain, K: Clock> Wallet<S, C, crate::bhram::Bhram, K> {
    /// The seed of this wallet's voting key as 64 hex characters, for
    /// `bhram keys import --stdin`. It can vote and can lose the bond by
    /// voting twice, so only one node may have it. It cannot spend.
    pub async fn reveal_validator_seed(&self, password: &str) -> Result<Zeroizing<String>> {
        // Same check, and the same wait after mistakes, as for the words.
        drop(self.reveal(password).await?);
        let seed = crate::bhram::validator_seed(&self.open_session()?.secret)?;
        Ok(Zeroizing::new(hex::encode(*seed)))
    }

    /// Notes in a lock that this wallet owns or has a say in.
    pub fn locks(&self) -> Result<Vec<LockedNote>> {
        let s = self.open_session()?;
        let now = self.clock.now_ms();
        let held = s.state.signs_for(s.vault.address());
        s.state.notes.values().filter_map(|n| match self.protocol.describe(n, s.vault.address(), now) {
            Ok(None) => None,
            Ok(Some(lock)) => Some(Ok(LockedNote { id: n.id, value: n.value, mine: n.owner.as_ref().is_none_or(|o| held.contains(o)), proven: n.proven, lock })),
            Err(e) => Some(Err(e)),
        }).collect()
    }
    fn shared_note(&self, id: Id) -> Result<NoteFact> {
        let st = &self.open_session()?.state;
        st.notes.get(&id).filter(|n| n.lock.is_some()).cloned()
            .ok_or(WalletError::NotAllowed("this wallet does not see that shared note; watch the group's address and refresh".into()))
    }
    fn shared_tx(&self, text: &str) -> Result<(NoteFact, bhram_core::Tx)> {
        let tx = crate::bhram::shared_parse(text)?;
        let id = tx.inputs.first().map(|i| Id(i.note.0)).ok_or(WalletError::BadRequest("it spends nothing"))?;
        let note = self.shared_note(id)?;
        // By the chain's clock, as the network will judge it.
        let chain_ms = self.open_session()?.state.chain_ms;
        let odd = |w: &str| Err(WalletError::NotAllowed(format!("{w}; start a new one")));
        if tx.valid_until_ms <= chain_ms { return odd("this shared payment has no end or its time is over"); }
        if tx.check_expiry(chain_ms).is_err() { return odd("this shared payment would last longer than a day"); }
        Ok((note, tx))
    }

    pub async fn shared_start(&self, note: Id, to: &str) -> Result<String> {
        let n = self.shared_note(note)?;
        self.after_restore(&Action::Send { to: to.into(), amount: n.value, note: None })?;
        // Members who approve it later decide for themselves; that is what
        // several owners are for.
        self.policy_gate(&Action::Release { note, how: Unlock::Key, to: Some(to.into()) }, n.value, 0)?;
        let s = self.open_session()?;
        self.protocol.shared_start(&s.keys, &n, to, s.state.chain_ms.saturating_add(crate::programs::JOINT_LIFE_MS))
    }
    /// Show this before approving.
    pub fn shared_view(&self, text: &str) -> Result<crate::bhram::SharedView> {
        let (n, tx) = self.shared_tx(text)?;
        self.protocol.shared_view(&n, &tx)
    }
    pub async fn shared_approve(&self, text: &str) -> Result<String> {
        let (n, tx) = self.shared_tx(text)?;
        self.protocol.shared_approve(&self.open_session()?.keys, &n, tx)
    }
    /// Save and send once enough members signed.
    pub async fn shared_send(&mut self, text: &str) -> Result<Payment> {
        use bhram_core::Encode;
        let (n, tx) = self.shared_tx(text)?;
        let v = self.protocol.shared_view(&n, &tx)?;
        if !v.complete { return Err(WalletError::NotAllowed("more members have to sign first".into())); }
        let id = Id(tx.hash().0);
        let draft = format!("{SHARED}{id}");
        let st = &self.open_session()?.state;
        if let Some(p) = st.payments.iter().find(|p| p.id == id) { return Ok(p.clone()); }
        still_free(st, &[n.id], &[n.id], None)?;
        let now = self.clock.now_ms();
        let p = Payment { id, draft: draft.clone(), action: Action::Release { note: n.id, how: Unlock::Key, to: Some(v.to) },
            inputs: vec![n.id], input_total: 0, change: 0, fee: v.fee, raw: hex::encode(tx.to_bytes()), created_ms: now,
            private: false, asked: None, joint: None, base_height: st.synced_height, valid_until_ms: tx.valid_until_ms, status: Status::Pending, sends: 0,
            last_send_ms: 0, node_said: None };
        let st = &mut self.session_mut()?.state;
        st.wait_paid(&p.action, st.chain_ms, id);
        st.payments.push(p);
        if let Err(e) = self.save_new(Some(New { draft: draft.clone(), inputs: vec![n.id], notes: vec![n.id], private: false, replaces: None, chain_ms: 0 })).await {
            if let Some(s) = self.session.as_mut() { s.state.payments.retain(|p| p.draft != draft); s.state.wait_unpaid(id); }
            return Err(e);
        }
        self.send(id).await?;
        self.payment(id)
    }
}
