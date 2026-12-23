use crate::host::{Host, Page};
use async_lock::Mutex;
use bhram_core::hash::from_hex;
use bhram_core::GenesisHash;
use bhram_wallet::bhram::{secret_hash, Bhram};
use bhram_wallet::host::Clock;
use bhram_wallet::model::Protocol;
use bhram_wallet::node::HttpChain;
use bhram_wallet::request::{self, PaymentRequest};
use bhram_wallet::{amount, Action, Id, Secret, WalletError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use zeroize::Zeroizing;

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = include_str!("types.d.ts");

type W = bhram_wallet::Wallet<Page, HttpChain<Page>, Bhram, Page>;
type R<T> = bhram_wallet::Result<T>;
const MAX_JSON: usize = 256 * 1024;

/// A JavaScript `Error` with a stable `code`.
fn fail(e: WalletError) -> JsValue { error(e.code(), &e.to_string()) }
fn error(code: &str, text: &str) -> JsValue {
    let x = js_sys::Error::new(text);
    x.set_name("WalletError");
    let _ = js_sys::Reflect::set(&x, &"code".into(), &code.into());
    x.into()
}
fn out<T: Serialize>(v: &T) -> Result<JsValue, JsValue> {
    let s = serde_json::to_string(v).map_err(|_| fail(WalletError::Internal("answer")))?;
    js_sys::JSON::parse(&s)
}
fn read<T: DeserializeOwned>(v: &JsValue) -> R<T> {
    let bad = WalletError::BadRequest("the page asked for something this wallet does not know");
    let s = js_sys::JSON::stringify(v).ok().and_then(|s| s.as_string()).filter(|s| s.len() <= MAX_JSON).ok_or(bad.clone())?;
    serde_json::from_str(&s).map_err(|_| bad)
}
fn id(s: &str) -> R<Id> { s.parse().map_err(|()| WalletError::BadRequest("not an id")) }
/// Leaves no copy in the wallet's own memory. The page's copy is the
/// browser's business.
fn secret_text(s: &str) -> JsValue { JsValue::from_str(s) }

fn bytes(b: &[u8]) -> JsValue { js_sys::Uint8Array::from(b).into() }
fn with_send(v: JsValue, m: Vec<Vec<u8>>) -> Result<JsValue, JsValue> {
    js_sys::Reflect::set(&v, &"send".into(), &m.iter().map(|b| bytes(b)).collect::<js_sys::Array>())?;
    Ok(v)
}

#[wasm_bindgen(js_name = Wallet)]
pub struct JsWallet { w: Mutex<W>, page: Page, network: String, number: String }

macro_rules! run {
    ($s:ident, |$w:ident| $body:expr) => {{
        let mut guard = $s.w.lock().await;
        let r: R<_> = { let $w = &mut *guard; $body };
        if $s.page.closing.replace(false) { guard.lock(); }
        r.map_err(fail)
    }};
}

impl JsWallet {
    /// For calls that answer at once from what is already in memory.
    fn now<T>(&self, f: impl FnOnce(&W) -> R<T>) -> Result<T, JsValue> {
        let g = self.w.try_lock().ok_or_else(|| error("BUSY", "The wallet is still working on the last request."))?;
        f(&g).map_err(fail)
    }
}

#[derive(Serialize)]
struct Qr { size: usize, dark: String }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JsRequest { to: String, amount: Option<String>, #[serde(default)] note: Option<String> }

#[wasm_bindgen(js_class = Wallet)]
impl JsWallet {
    /// `genesis`: hex hash of the network this page belongs to. It must come
    /// from the page itself, never from a node.
    #[wasm_bindgen(constructor)]
    pub fn new(host: Host, genesis: &str) -> Result<JsWallet, JsValue> {
        let g = from_hex(genesis, 32).ok().and_then(|b| b.try_into().ok()).map(GenesisHash)
            .ok_or_else(|| fail(WalletError::BadRequest("not a genesis hash")))?;
        let page = Page { host: Rc::new(host), closing: Rc::new(Cell::new(false)) };
        let rules = Bhram::new(g);
        let network = bhram_wallet::network::link_name(&g);
        let w = W::new(page.clone(), HttpChain::new(page.clone(), g), rules, page.clone());
        Ok(Self { w: Mutex::new(w), page, network, number: bhram_wallet::network::number(&g) })
    }

    // ---- opening and closing ----
    #[wasm_bindgen(unchecked_return_type = "Presence")]
    pub async fn presence(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.presence().await)?) }
    #[wasm_bindgen(unchecked_return_type = "Info")]
    pub async fn create(&self, password: String) -> Result<JsValue, JsValue> {
        let p = Zeroizing::new(password);
        out(&run!(self, |w| w.create(&p).await)?)
    }
    #[wasm_bindgen(unchecked_return_type = "Info")]
    pub async fn restore(&self, password: String, words: String) -> Result<JsValue, JsValue> {
        let (p, t) = (Zeroizing::new(password), Zeroizing::new(words));
        let s = Secret::from_words(&t).map_err(fail)?;
        out(&run!(self, |w| w.restore(&p, s).await)?)
    }
    /// `shares`: SLIP-39 texts, any order.
    #[wasm_bindgen(unchecked_return_type = "Info")]
    pub async fn restore_shares(&self, password: String, shares: Vec<String>) -> Result<JsValue, JsValue> {
        let (p, t) = (Zeroizing::new(password), Zeroizing::new(shares));
        let s = Secret::from_shares(t.as_slice()).map_err(fail)?;
        out(&run!(self, |w| w.restore(&p, s).await)?)
    }
    #[wasm_bindgen(unchecked_return_type = "Info")]
    pub async fn open(&self, password: String) -> Result<JsValue, JsValue> {
        let p = Zeroizing::new(password);
        out(&run!(self, |w| w.open(&p).await)?)
    }
    /// Always works, also in the middle of a refresh: then nothing more is
    /// sent and the keys are erased as soon as the running step ends.
    pub fn lock(&self) {
        match self.w.try_lock() { Some(mut w) => w.lock(), None => self.page.closing.set(true) }
    }
    #[wasm_bindgen(unchecked_return_type = "Info")]
    pub fn info(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.info())?) }

    // ---- words and backup ----
    #[wasm_bindgen(unchecked_return_type = "string")]
    pub async fn reveal(&self, password: String) -> Result<JsValue, JsValue> {
        let p = Zeroizing::new(password);
        Ok(secret_text(&run!(self, |w| w.reveal(&p).await)?))
    }
    #[wasm_bindgen(unchecked_return_type = "string[]")]
    pub async fn reveal_shares(&self, password: String, needed: u8, total: u8) -> Result<JsValue, JsValue> {
        let p = Zeroizing::new(password);
        let s = run!(self, |w| w.reveal_shares(&p, needed, total).await)?;
        Ok(s.iter().map(|x| secret_text(x)).collect::<js_sys::Array>().into())
    }
    /// Pairs of place (1 to 24) and word.
    pub async fn confirm_backup(&self, #[wasm_bindgen(unchecked_param_type = "[number, string][]")] answers: JsValue) -> Result<(), JsValue> {
        let a: Zeroizing<Vec<(u32, String)>> = Zeroizing::new(read(&answers).map_err(fail)?);
        let a: Vec<(usize, &str)> = a.iter().map(|(i, s)| (*i as usize, s.as_str())).collect();
        run!(self, |w| w.confirm_backup(&a).await)
    }
    pub async fn change_password(&self, old: String, next: String) -> Result<(), JsValue> {
        let (o, n) = (Zeroizing::new(old), Zeroizing::new(next));
        run!(self, |w| w.change_password(&o, &n).await)
    }
    #[wasm_bindgen(unchecked_return_type = "Uint8Array")]
    pub async fn export_backup(&self, password: String, backup_password: String) -> Result<JsValue, JsValue> {
        let (p, b) = (Zeroizing::new(password), Zeroizing::new(backup_password));
        Ok(js_sys::Uint8Array::from(run!(self, |w| w.export_backup(&p, &b).await)?.as_slice()).into())
    }
    #[wasm_bindgen(unchecked_return_type = "ImportReport")]
    pub async fn import_backup(&self, file: Vec<u8>, backup_password: String, new_password: String) -> Result<JsValue, JsValue> {
        let (b, n) = (Zeroizing::new(backup_password), Zeroizing::new(new_password));
        out(&run!(self, |w| w.import_backup(&file, &b, &n).await)?)
    }

    // ---- looking ----
    #[wasm_bindgen(unchecked_return_type = "Balance")]
    pub fn balance(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.balance())?) }
    #[wasm_bindgen(unchecked_return_type = "Payment[]")]
    pub fn payments(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.payments())?) }
    #[wasm_bindgen(unchecked_return_type = "TxFact[]")]
    pub fn history(&self, skip: u32, limit: u32) -> Result<JsValue, JsValue> {
        out(&self.now(|w| w.history(skip as usize, limit as usize))?)
    }
    #[wasm_bindgen(unchecked_return_type = "Position[]")]
    pub fn positions(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.positions())?) }
    /// Notes in a lock, with the lock in readable form.
    #[wasm_bindgen(unchecked_return_type = "LockedNote[]")]
    pub fn locks(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.locks())?) }

    // ---- network ----
    #[wasm_bindgen(unchecked_return_type = "SyncReport")]
    pub async fn sync(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.sync().await)?) }
    /// Forget what was read from the chain and read it again.
    #[wasm_bindgen(unchecked_return_type = "SyncReport")]
    pub async fn resync(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.resync().await)?) }
    pub async fn resend(&self, all: bool) -> Result<u32, JsValue> {
        Ok(u32::try_from(run!(self, |w| w.resend(all).await)?).unwrap_or(u32::MAX))
    }
    pub async fn watch(&self, address: String) -> Result<(), JsValue> { run!(self, |w| w.watch(&address).await) }

    // ---- paying ----
    #[wasm_bindgen(unchecked_return_type = "Preview")]
    pub async fn prepare(&self, #[wasm_bindgen(unchecked_param_type = "Action")] action: JsValue) -> Result<JsValue, JsValue> {
        let a: Action = read(&action).map_err(fail)?;
        out(&run!(self, |w| w.prepare(a).await)?)
    }
    #[wasm_bindgen(unchecked_return_type = "Payment")]
    pub async fn confirm(&self, draft: String) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.confirm(&draft).await)?) }
    /// Begin the wait of a draft whose notices ask for one. Nothing is signed.
    #[wasm_bindgen(unchecked_return_type = "WaitView")]
    pub async fn wait_start(&self, draft: String) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.wait_start(&draft).await)?) }
    /// The same for `shared_start`.
    #[wasm_bindgen(unchecked_return_type = "WaitView")]
    pub async fn shared_wait(&self, note: String, to: String) -> Result<JsValue, JsValue> {
        let n = id(&note).map_err(fail)?;
        out(&run!(self, |w| w.shared_wait(n, &to).await)?)
    }
    /// The stop button.
    pub async fn wait_stop(&self, wait: String) -> Result<(), JsValue> {
        let i = id(&wait).map_err(fail)?;
        run!(self, |w| w.wait_stop(i).await)
    }
    /// After the wait: the same payment, for `confirm`.
    #[wasm_bindgen(unchecked_return_type = "Preview")]
    pub async fn wait_send(&self, wait: String) -> Result<JsValue, JsValue> {
        let i = id(&wait).map_err(fail)?;
        out(&run!(self, |w| w.wait_send(i).await)?)
    }
    #[wasm_bindgen(unchecked_return_type = "Pocket")]
    pub fn pocket(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.pocket())?) }
    /// Stricter at once, looser after 24 hours.
    #[wasm_bindgen(unchecked_return_type = "Pocket")]
    pub async fn set_pocket(&self, #[wasm_bindgen(unchecked_param_type = "PocketRules")] rules: JsValue) -> Result<JsValue, JsValue> {
        let v: bhram_wallet::policy::Values = read(&rules).map_err(fail)?;
        out(&run!(self, |w| w.set_pocket(v).await)?)
    }
    /// What the clipboard held, first and now, while the page was in front.
    pub async fn saw_clipboard(&self, first: String, now: String) -> Result<(), JsValue> {
        run!(self, |w| { w.saw_clipboard(Some(bhram_wallet::policy::Clip { first, now })); Ok(()) })
    }
    pub fn max_sendable(&self) -> Result<String, JsValue> { Ok(self.now(|w| w.max_sendable())?.to_string()) }
    /// The most one private payment can carry.
    pub fn max_private(&self) -> Result<String, JsValue> { Ok(self.now(|w| w.max_private())?.to_string()) }
    /// Free test money, in one step.
    #[wasm_bindgen(unchecked_return_type = "Payment")]
    pub async fn faucet(&self) -> Result<JsValue, JsValue> {
        out(&run!(self, |w| match w.prepare(Action::Faucet { amount: bhram_wallet::bhram::FAUCET_MICRO }).await {
            Ok(p) => w.confirm(&p.draft).await,
            Err(e) => Err(e),
        })?)
    }

    // ---- recovery with the backup key ----
    /// `words`: the 24 words of the wallet to take over. Then `confirm`.
    #[wasm_bindgen(unchecked_return_type = "Preview")]
    pub async fn prepare_recovery(&self, words: String) -> Result<JsValue, JsValue> {
        let t = Zeroizing::new(words);
        let s = Secret::from_words(&t).map_err(fail)?;
        out(&run!(self, |w| w.prepare_recovery(s).await)?)
    }
    /// Wallets this one takes over. For the other side see `Info.taken_over`.
    #[wasm_bindgen(unchecked_return_type = "RecoveryView[]")]
    pub fn recoveries(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.recoveries())?) }
    pub async fn adopt(&self, address: String) -> Result<(), JsValue> { run!(self, |w| w.adopt(&address).await) }

    // ---- multi-key payments ----
    pub async fn shared_start(&self, note: String, to: String) -> Result<String, JsValue> {
        let n = id(&note).map_err(fail)?;
        run!(self, |w| w.shared_start(n, &to).await)
    }
    #[wasm_bindgen(unchecked_return_type = "SharedView")]
    pub fn shared_view(&self, text: &str) -> Result<JsValue, JsValue> { out(&self.now(|w| w.shared_view(text))?) }
    pub async fn shared_approve(&self, text: String) -> Result<String, JsValue> { run!(self, |w| w.shared_approve(&text).await) }
    #[wasm_bindgen(unchecked_return_type = "Payment")]
    pub async fn shared_send(&self, text: String) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.shared_send(&text).await)?) }

    // ---- signed by several wallets ----
    // Prepare and confirm a call with `with` (or a vault's `agree`); that
    // sends nothing. Then:
    /// Text for the other wallet.
    pub fn joint_text(&self, payment: &str) -> Result<String, JsValue> { let i = id(payment).map_err(fail)?; self.now(|w| w.joint_text(i)) }
    /// SHOW ALL OF IT before `joint_sign`.
    #[wasm_bindgen(unchecked_return_type = "JointView")]
    pub async fn joint_view(&self, text: String) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.joint_view(&text).await)?) }
    /// The text with this wallet's signature. Sends nothing.
    pub async fn joint_sign(&self, text: String) -> Result<String, JsValue> { run!(self, |w| w.joint_sign(&text).await) }
    /// Once `complete`, on either device.
    #[wasm_bindgen(unchecked_return_type = "Payment")]
    pub async fn joint_send(&self, text: String) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.joint_send(&text).await)?) }
    /// Too long for one QR code: give each piece to `qr`, show them in turn.
    pub fn to_parts(&self, text: &str) -> Result<Vec<String>, JsValue> { bhram_wallet::joint::to_parts(text).map_err(fail) }
    /// Every piece read so far, in any order. `text` is set at the end.
    #[wasm_bindgen(unchecked_return_type = "Parts")]
    pub fn from_parts(&self, parts: Vec<String>) -> Result<JsValue, JsValue> { out(&bhram_wallet::joint::from_parts(&parts).map_err(fail)?) }

    // ---- vaults ----
    /// As of the last `sync`, alarms first. As owner and as recovery wallet.
    #[wasm_bindgen(unchecked_return_type = "VaultView[]")]
    pub fn vaults(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.vaults())?) }
    /// Whether a recovery wallet lacks coins for fees. Ask before `start`.
    pub async fn vault_recovery_poor(&self, recovery: String) -> Result<bool, JsValue> { run!(self, |w| w.vault_recovery_poor(&recovery).await) }
    /// What a new safe should start with: everything but the fees.
    pub fn first_amount(&self) -> Result<String, JsValue> { Ok(self.now(|w| w.first_amount())?.to_string()) }
    /// The heir: look at the safe with this bhrv1... address.
    pub async fn follow_safe(&self, address: String) -> Result<(), JsValue> { run!(self, |w| w.follow_safe(&address).await) }
    /// 24 new words for recovery, to be written down. Never saved.
    pub async fn second_words(&self) -> Result<String, JsValue> { run!(self, |w| w.second_words().map(|s| s.to_string())) }
    /// `answers`: [[number from 1, word], ...], three or more. Gives the
    /// recovery address and forgets the words.
    pub async fn second_words_written(&self, #[wasm_bindgen(unchecked_param_type = "[number, string][]")] answers: JsValue) -> Result<String, JsValue> {
        let a: Vec<(usize, String)> = read(&answers).map_err(fail)?;
        let a: Vec<(usize, &str)> = a.iter().map(|(n, s)| (*n, s.as_str())).collect();
        run!(self, |w| w.second_words_written(&a))
    }
    /// After a refresh, once the owner has opened the wallet: coins into the
    /// safe, what was asked for out of it, a sign of life.
    #[wasm_bindgen(unchecked_return_type = "Payment[]")]
    pub async fn chores(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.chores().await)?) }
    /// Then `confirm`, as for any payment.
    #[wasm_bindgen(unchecked_return_type = "Preview")]
    pub async fn prepare_vault(&self, #[wasm_bindgen(unchecked_param_type = "VaultAct")] act: JsValue) -> Result<JsValue, JsValue> {
        let a: bhram_wallet::savings::Act = read(&act).map_err(fail)?;
        out(&run!(self, |w| w.prepare_vault(&a).await)?)
    }

    // ---- contracts ----
    #[wasm_bindgen(unchecked_return_type = "ContractView")]
    pub async fn contract(&self, contract: String) -> Result<JsValue, JsValue> {
        let i = id(&contract).map_err(fail)?;
        out(&run!(self, |w| w.contract(i).await)?)
    }
    #[wasm_bindgen(unchecked_return_type = "PackageView")]
    pub async fn package(&self, package: String) -> Result<JsValue, JsValue> {
        let i = id(&package).map_err(fail)?;
        out(&run!(self, |w| w.package(i).await)?)
    }
    #[wasm_bindgen(unchecked_return_type = "PackageView")]
    pub fn read_package(&self, bytes: Vec<u8>) -> Result<JsValue, JsValue> { out(&bhram_wallet::wallet::read_package(bytes).map_err(fail)?) }
    #[wasm_bindgen(unchecked_return_type = "Id[]")]
    pub fn contracts(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.contracts())?) }
    #[wasm_bindgen(unchecked_return_type = "AssetBalance[]")]
    pub fn assets(&self) -> Result<JsValue, JsValue> { out(&self.now(|w| w.assets())?) }
    pub fn parse_units(&self, text: &str, decimals: u8) -> Result<String, JsValue> {
        Ok(bhram_wallet::programs::parse_units(text, decimals).map_err(fail)?.to_string())
    }

    // ---- offline cash ----
    // Messages are bytes for the other device, over whatever connects them.
    // Those that sign something return only after this device saved it.
    /// Asks the chain.
    #[wasm_bindgen(unchecked_return_type = "OfflineAccount")]
    pub async fn offline_account(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.offline_account().await)?) }
    #[wasm_bindgen(unchecked_return_type = "OfflineInfo")]
    pub async fn offline_info(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.offline_info().await)?) }
    /// Receiver: ask for exactly this amount (micro units).
    #[wasm_bindgen(unchecked_return_type = "Uint8Array")]
    pub async fn offline_invite(&self, amount: String) -> Result<JsValue, JsValue> {
        let v = amount.parse::<u64>().map_err(|_| fail(WalletError::BadAmount("micro units expected")))?;
        Ok(bytes(&run!(self, |w| w.offline_invite(v).await)?))
    }
    /// Giver: answer an invitation. Send all of `send`, in order.
    #[wasm_bindgen(unchecked_return_type = "JoinView & { send: Uint8Array[] }")]
    pub async fn offline_join(&self, invite: Vec<u8>) -> Result<JsValue, JsValue> {
        let (v, m) = run!(self, |w| w.offline_join(&invite).await)?;
        with_send(out(&v)?, m)
    }
    /// Either side: a message arrived. `send`: replies, if any.
    #[wasm_bindgen(unchecked_return_type = "OfflineStep & { send: Uint8Array[] }")]
    pub async fn offline_receive(&self, message: Vec<u8>) -> Result<JsValue, JsValue> {
        let (s, m) = run!(self, |w| w.offline_receive(&message).await)?;
        with_send(out(&s)?, m.into_iter().collect())
    }
    #[wasm_bindgen(unchecked_return_type = "Uint8Array")]
    pub async fn offline_answer(&self, yes: bool) -> Result<JsValue, JsValue> { Ok(bytes(&run!(self, |w| w.offline_answer(yes).await)?)) }
    /// Giver: hand it over. Cannot be undone.
    #[wasm_bindgen(unchecked_return_type = "Uint8Array")]
    pub async fn offline_give(&self) -> Result<JsValue, JsValue> { Ok(bytes(&run!(self, |w| w.offline_give().await)?)) }
    pub async fn offline_stop(&self) -> Result<(), JsValue> { run!(self, |w| { w.offline_stop(); Ok(()) }) }

    // ---- island notes ----
    // Seven keepers instead of the internet. Messages are bytes for another
    // device; those that sign return only after this device saved it.
    /// Asks the chain, like all calls up to `island_admit`.
    #[wasm_bindgen(unchecked_return_type = "IslandView")]
    pub async fn island(&self, island: &str) -> Result<JsValue, JsValue> { let i = id(island).map_err(fail)?; out(&run!(self, |w| w.island(i).await)?) }
    /// This device's keeper, or null.
    #[wasm_bindgen(unchecked_return_type = "KeeperView | null")]
    pub async fn island_keeper(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.island_keeper().await)?) }
    /// The key to be named for a seat. Fails with NOT_ALLOWED where the
    /// host has no `mark`.
    pub async fn island_keeper_key(&self, new: bool) -> Result<String, JsValue> { run!(self, |w| w.island_keeper_key(new).await) }
    /// As a keeper: the text a newcomer needs for an empty seat.
    pub async fn island_admit(&self, seat: u8, key: String, owner: String) -> Result<String, JsValue> { run!(self, |w| w.island_admit(seat, &key, &owner).await) }
    #[wasm_bindgen(unchecked_return_type = "Id[]")]
    pub async fn islands(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.islands().await)?) }
    /// The person knows these seven. Only then is a payment there final.
    pub async fn island_approve(&self, island: String, yes: bool) -> Result<(), JsValue> { let i = id(&island).map_err(fail)?; run!(self, |w| w.island_approve(i, yes).await) }
    #[wasm_bindgen(unchecked_return_type = "IslandNote[]")]
    pub async fn island_notes(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.island_notes().await)?) }
    #[wasm_bindgen(unchecked_return_type = "IslandSale[]")]
    pub async fn island_sales(&self) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.island_sales().await)?) }
    /// Till: ask for exactly this amount (micro units). `send` goes to the payer.
    #[wasm_bindgen(unchecked_return_type = "IslandSale & { send: Uint8Array[] }")]
    pub async fn island_sell(&self, amount: String) -> Result<JsValue, JsValue> {
        let v = amount.parse::<u64>().map_err(|_| fail(WalletError::BadAmount("micro units expected")))?;
        let (s, m) = run!(self, |w| w.island_sell(v).await)?;
        with_send(out(&s)?, vec![m])
    }
    /// Payer: what a sale asks for and who is paid. SHOW ALL OF IT first.
    #[wasm_bindgen(unchecked_return_type = "IslandAsk")]
    pub async fn island_look(&self, sale: Vec<u8>) -> Result<JsValue, JsValue> { out(&run!(self, |w| w.island_look(&sale).await)?) }
    /// Payer: SIGNING IS PAYING. `send` goes to the seller.
    #[wasm_bindgen(unchecked_return_type = "{ note: Id; amount: Micro; send: Uint8Array[] }")]
    pub async fn island_pay(&self, sale: Vec<u8>, note: Option<String>) -> Result<JsValue, JsValue> {
        let n = note.as_deref().map(id).transpose().map_err(fail)?;
        let (v, m) = run!(self, |w| w.island_pay(&sale, n).await)?;
        with_send(out(&v)?, vec![m])
    }
    /// Payer: for the keepers, beforehand; later payments are then short.
    #[wasm_bindgen(unchecked_return_type = "Uint8Array")]
    pub async fn island_meet(&self, note: String) -> Result<JsValue, JsValue> { let n = id(&note).map_err(fail)?; Ok(bytes(&run!(self, |w| w.island_meet(n).await)?)) }
    /// Till: keepers who have not voted yet, and what to send them.
    #[wasm_bindgen(unchecked_return_type = "{ seats: SeatView[]; send: Uint8Array[] }")]
    pub async fn island_round(&self, sale: String) -> Result<JsValue, JsValue> {
        let i = id(&sale).map_err(fail)?;
        let r = run!(self, |w| w.island_round(i).await)?;
        with_send(out(&r)?, vec![r.short])
    }
    /// Till: take the payer's bond instead of five keepers.
    #[wasm_bindgen(unchecked_return_type = "IslandSale")]
    pub async fn island_accept(&self, sale: String) -> Result<JsValue, JsValue> { let i = id(&sale).map_err(fail)?; out(&run!(self, |w| w.island_accept(i).await)?) }
    /// Any device: a message arrived. `send`: the reply to whoever sent it.
    #[wasm_bindgen(unchecked_return_type = "IslandStep & { send: Uint8Array[] }")]
    pub async fn island_receive(&self, message: Vec<u8>) -> Result<JsValue, JsValue> {
        let (s, m) = run!(self, |w| w.island_receive(&message).await)?;
        with_send(out(&s)?, m.into_iter().collect())
    }

    // ---- texts ----
    pub fn parse_amount(&self, text: &str) -> Result<String, JsValue> { Ok(amount::parse(text).map_err(fail)?.to_string()) }
    pub fn valid_address(&self, text: &str) -> bool { Bhram::new(GenesisHash([0; 32])).valid_address(text) }
    /// Compare it on both screens before a large private payment.
    pub fn check_number(&self, private_address: &str) -> Result<String, JsValue> { bhram_wallet::pool::check_number(private_address).map_err(fail) }
    pub fn valid_private_address(&self, text: &str) -> bool { bhram_wallet::pool::valid_address(text) }
    pub fn write_request(&self, #[wasm_bindgen(unchecked_param_type = "Request")] r: JsValue) -> Result<String, JsValue> {
        let r: JsRequest = read(&r).map_err(fail)?;
        if !self.valid_address(&r.to) { return Err(fail(WalletError::BadAddress("check it for typing mistakes".into()))); }
        let amount = r.amount.map(|a| a.parse::<u64>().map_err(|_| fail(WalletError::BadAmount("micro units expected")))).transpose()?;
        PaymentRequest { address: r.to, network: self.network.clone(), amount, note: r.note }.to_text().map_err(fail)
    }
    #[wasm_bindgen(unchecked_return_type = "Request")]
    pub fn read_request(&self, text: &str) -> Result<JsValue, JsValue> {
        let r = PaymentRequest::from_text(text, &self.network, |a| self.valid_address(a)).map_err(fail)?;
        out(&JsRequest { to: r.address, amount: r.amount.map(|a| a.to_string()), note: r.note })
    }
    /// `dark`: one character per square, row by row, "1" is dark.
    #[wasm_bindgen(unchecked_return_type = "{ size: number; dark: string }")]
    pub fn qr(&self, text: &str) -> Result<JsValue, JsValue> {
        let q = request::qr(text).map_err(fail)?;
        out(&Qr { size: q.len(), dark: q.iter().flatten().map(|d| if *d { '1' } else { '0' }).collect() })
    }
    /// Hash for a hashlock from its secret (hex).
    pub fn secret_hash(&self, preimage: &str) -> Result<String, JsValue> {
        let b = Zeroizing::new(from_hex(preimage, 1024).map_err(|_| fail(WalletError::BadRequest("the secret is not hex")))?);
        Ok(secret_hash(&b).map_err(fail)?.to_string())
    }
    /// For people: the number made from the first block. Show it.
    #[wasm_bindgen(getter)]
    pub fn network_number(&self) -> String { self.number.clone() }
    #[wasm_bindgen(getter)]
    pub fn network(&self) -> String { self.network.clone() }
    #[wasm_bindgen(getter)]
    pub fn now_ms(&self) -> f64 { self.page.now_ms() as f64 }
}

thread_local!(static CRASH: std::cell::RefCell<Option<js_sys::Function>> = const { std::cell::RefCell::new(None) });

/// `f` is called if the wallet hits an internal fault. After that this
/// instance must not be used; `js/index.js` takes care of it.
#[wasm_bindgen]
pub fn on_crash(f: js_sys::Function) {
    CRASH.with(|c| c.replace(Some(f)));
    std::panic::set_hook(Box::new(|_| CRASH.with(|c| {
        if let Ok(Some(f)) = c.try_borrow().as_deref() { let _ = f.call0(&JsValue::NULL); }
    })));
}

/// Known answers, computed in this browser. Throws if one is wrong.
#[wasm_bindgen]
pub fn self_test() -> Result<Vec<String>, JsValue> {
    Ok(bhram_wallet::selftest::run().map_err(fail)?.into_iter().map(String::from).collect())
}
/// The 2048 words, for checking while typing.
#[wasm_bindgen]
pub fn word_list() -> Vec<String> { bhram_wallet::word_list().iter().map(|w| (*w).into()).collect() }
