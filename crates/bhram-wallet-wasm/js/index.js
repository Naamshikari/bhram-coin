// Starts the Rust wallet and makes sure that a crash inside it ends as an
// ordinary error with a code, never as a call that hangs or half works.
import init, { Wallet, on_crash, self_test, word_list } from "../pkg/bhram_wallet_wasm.js";

function crashed() {
  const e = new Error("The wallet stopped because of an internal fault. Reload the page. Nothing was lost: what was signed is saved.");
  e.name = "WalletError";
  e.code = "INTERNAL";
  return e;
}

/**
 * @param host storage, network and clock
 * @param genesis hex hash of the network, from the page, never from a node
 * @param wasm optional: bytes, URL or Response of the .wasm file
 */
export async function openWallet(host, genesis, wasm) {
  await init(wasm === undefined ? undefined : { module_or_path: wasm });
  let dead = false;
  const waiting = new Set();
  const die = () => { dead = true; for (const no of waiting) no(crashed()); waiting.clear(); };
  on_crash(die);
  // Known answers first: a browser that computes wrongly must not sign.
  self_test();
  const w = new Wallet(host, genesis);

  const guard = (f) => (...args) => {
    if (dead) throw crashed();
    let r;
    try { r = f.apply(w, args); } catch (e) {
      if (dead || e instanceof WebAssembly.RuntimeError || e instanceof RangeError) { die(); throw crashed(); }
      throw e;
    }
    if (!(r instanceof Promise)) return r;
    return new Promise((ok, no) => {
      waiting.add(no);
      r.then(ok, (e) => {
        if (e instanceof WebAssembly.RuntimeError || e instanceof RangeError) { die(); no(crashed()); } else no(e);
      }).finally(() => waiting.delete(no));
    });
  };
  const out = { network: w.network, network_number: w.network_number };
  for (const k of Object.getOwnPropertyNames(Wallet.prototype)) {
    if (["constructor", "free", "__destroy_into_raw", "network", "network_number", "now_ms"].includes(k)) continue;
    if (typeof w[k] === "function") out[k] = guard(w[k]);
  }
  return Object.freeze(out);
}
export { word_list };
