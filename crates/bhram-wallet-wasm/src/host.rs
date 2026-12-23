//! What the page provides. Every answer from JavaScript is checked for its
//! type; anything unexpected is a storage error or "no answer".
use bhram_wallet::host::{digest, Clock, Expect, Node, Reply, Slot, Storage, StorageError, Swap, Unreachable};
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "Host")]
    pub type Host;
    #[wasm_bindgen(method, catch)]
    fn load(this: &Host, slot: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn swap(this: &Host, slot: &str, expect: &JsValue, bytes: Uint8Array, digest: &Function) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn mark(this: &Host) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn set_mark(this: &Host, n: f64) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn get(this: &Host, path: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn post(this: &Host, path: &str, json: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn now(this: &Host) -> Result<JsValue, JsValue>;
}

/// `closing`: the person pressed lock. Nothing new goes to the network.
#[derive(Clone)]
pub struct Page { pub host: Rc<Host>, pub closing: Rc<Cell<bool>> }

async fn wait(v: Result<JsValue, JsValue>) -> Result<JsValue, JsValue> { JsFuture::from(Promise::resolve(&v?)).await }

fn why(e: JsValue) -> StorageError {
    let t = Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string())
        .or_else(|| e.as_string()).unwrap_or_else(|| "the page could not save".into());
    StorageError(t.chars().filter(|c| !c.is_control()).take(300).collect())
}
fn name(s: Slot) -> &'static str { match s { Slot::Wallet => "wallet", Slot::Guard => "guard", Slot::Phone => "phone", Slot::Island => "island", Slot::Keeper => "keeper" } }
fn set(o: &Object, k: &str, v: &JsValue) -> Result<(), StorageError> { Reflect::set(o, &k.into(), v).map(|_| ()).map_err(why) }

impl Storage for Page {
    async fn load(&self, slot: Slot) -> Result<Option<Vec<u8>>, StorageError> {
        let v = wait(self.host.load(name(slot))).await.map_err(why)?;
        if v.is_null() || v.is_undefined() { return Ok(None); }
        let b: Uint8Array = v.dyn_into().map_err(|_| StorageError("the page returned something else than bytes".into()))?;
        if b.length() as usize > bhram_wallet::vault::MAX_FILE_BYTES { return Err(StorageError("file too large".into())); }
        Ok(Some(b.to_vec()))
    }

    async fn swap(&self, slot: Slot, expect: Expect, new: &[u8]) -> Result<Swap, StorageError> {
        let e = Object::new();
        set(&e, "kind", &match expect { Expect::Anything => "anything", Expect::Nothing => "nothing", Expect::Digest(_) => "digest" }.into())?;
        if let Expect::Digest(d) = expect { set(&e, "digest", &Uint8Array::from(d.as_slice()))?; }
        let hash = Closure::<dyn Fn(Uint8Array) -> Uint8Array>::new(|b: Uint8Array|
            Uint8Array::from(digest(&b.to_vec()).as_slice()));
        let f: &Function = hash.as_ref().unchecked_ref();
        let r = wait(self.host.swap(name(slot), &e, Uint8Array::from(new), f)).await.map_err(why)?;
        match r.as_string().as_deref() {
            Some("done") => Ok(Swap::Done),
            Some("conflict") => Ok(Swap::Conflict),
            // Not knowing whether it was saved is not success.
            _ => Err(StorageError("the page did not say whether it saved".into())),
        }
    }

    async fn mark(&self) -> Result<Option<u64>, StorageError> {
        // A browser has no such place; an app around the page may.
        if !Reflect::has(self.host.as_ref(), &"mark".into()).map_err(why)? { return Ok(None); }
        let v = wait(self.host.mark()).await.map_err(why)?;
        if v.is_null() || v.is_undefined() { return Ok(None); }
        let n = v.as_f64().filter(|n| *n >= 0.0 && *n <= 9_007_199_254_740_991.0 && n.fract() == 0.0);
        n.map(|n| Some(n as u64)).ok_or_else(|| StorageError("the page's counter is not a number".into()))
    }
    async fn set_mark(&self, n: u64) -> Result<(), StorageError> {
        match wait(self.host.set_mark(n as f64)).await.map_err(why)?.as_string().as_deref() {
            Some("done") => Ok(()),
            _ => Err(StorageError("the page did not say whether it saved the counter".into())),
        }
    }
}

fn reply(v: Result<JsValue, JsValue>) -> Option<Reply> {
    let v = v.ok().filter(|v| v.is_object())?;
    let status = Reflect::get(&v, &"status".into()).ok()?.as_f64().filter(|s| (100.0..600.0).contains(s))?;
    let body: Uint8Array = Reflect::get(&v, &"body".into()).ok()?.dyn_into().ok()?;
    Some(Reply { status: status as u16, body: body.to_vec() })
}

impl Page {
    fn open(&self) -> Result<(), Unreachable> { if self.closing.get() { Err(Unreachable) } else { Ok(()) } }
}

impl Node for Page {
    async fn get(&self, path: &str) -> Result<Reply, Unreachable> {
        self.open()?;
        reply(wait(self.host.get(path)).await).ok_or(Unreachable)
    }
    async fn post(&self, path: &str, json: &str) -> Result<Reply, Unreachable> {
        self.open()?;
        reply(wait(self.host.post(path, json)).await).ok_or(Unreachable)
    }
}

impl Clock for Page {
    fn now_ms(&self) -> u64 {
        // The conversion clamps; not-a-number becomes 0.
        self.host.now().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as u64
    }
}
