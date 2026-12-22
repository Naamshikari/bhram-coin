// Offline copy of this site.
//  * Every file is stored only if its SHA-256 is the one listed here.
//  * Wallet files come from that checked copy, so a changed file on the host
//    is refused, not run.
//  * A new version never replaces the old one by itself. It waits until the
//    person agrees. The wallet page also asks the host which version is
//    current and says so if this copy is older.
// What this cannot do: protect the very first visit.
const FILES                         = {"/apple-touch-icon.png":"788d0f609079998d3d78834f44572be194694394b744a97760cbff935803523c","/assets/chosen-node-CaPiwqWC.js":"66073efa8975a994b8d3aa74872c6caedd8f41e59f4691603bef553c45a3636f","/assets/demo-engine-DNoHL4Xc.js":"7db2dcbaa03b9c449054e1d7a3bba8538cbfca99ce2e6266afa84e09332ad18b","/assets/home-1DsuwGnJ.js":"251873f181b7ace3ed3ed3a6f9e62f744516d824bda4f89d647603ad0407921d","/assets/network-CKF3G_Lz.js":"d4baad1694890a64cedcb0d45b9056e8c3ab0cd07bcbf5d0dadd52606e6dfa8b","/assets/ring-MVKS4G1B.js":"2c84c04dcb2da00c8a0c4c0826f35d2ded79cafd3ba9c1e95a67f88aa9ba9b5c","/assets/site-BfUZ-Nab.js":"3c5d282249e98f1fb6af45fa7ffba5c8f1fe79bdfc925bd037b9103349f8809f","/assets/site-DVFIbY3w.css":"941f4295bd36d4590429d7926babcd2b673c6e8776feeeab1d5b131808c52e2e","/assets/wallet-CroI_vVU.js":"2ff5d5d298403bf0a72ac78fde2473c87cf7ce8c799a4922f7b4e3cec28187ed","/assets/worker-D6BTxfhv.js":"792871c3586cbca81783826a8c05b9c56b0cf19f20fc9948470f1d749bccb4b9","/coin-460.webp":"cff42551246636ac319b3ffd1ecb80f518fcb5d7ee4ca15af28786f7532845ad","/coin-96.webp":"55e3f651993075cf93e3d2abd0b9178c2f0e8e32660a3cc8c9038638a2feb5a8","/coin.webp":"09e298897ae7c059f1705c83458d04abb5a874d929affddfac6e49e5e7256f12","/how/":"d129c93392d9a6e5ccfa44415242f048c6815da067b417f57d09997ecec57d67","/icon-192.png":"307bed2ac1863a5b5f37d8133d78178fbc4d5811e703905bbc5a7c0e6add094d","/icon-512.png":"67d9d5cd21509a9d5de9c6d9c15ed4a85af5344bf6c2ddd9c42b8201e9bf581f","/icon-maskable-512.png":"84d40144416edddb9f8212066d5fb096338434694d92b1a0791bf1071db288a8","/":"b18ee4794ea8554bcb46f4ca95d0e21e03dcdc4b20f04841c22eafd2b56d2d05","/inter.woff2":"a6c64e2a4e13194ede9d6f7a73382e27369826c06bcee10a918113fa7b5e2dd9","/limits/":"ab8e70eb0f0e133689abca6dcba0e047dd8a3a3e56c9d3111dd7862a887a52c6","/manifest.webmanifest":"8d90da9e0d5a4ebce57e1675789c581206538902cda4b33dd79b31eba2c13f56","/network/":"a352648705abf9a1c86530f57ee1dbbd37ab27c9b466775da24fc302c67631e9","/run/":"2eb6dac9f8a07f35bba88c93a5d5ff04d9b39beb9b4b2656885114342b6f7707","/terms/":"4c7b6a135c18aff5caafeb40abc627dd8f29bc62c45ca0f049c04c7b69a77122","/wallet/":"11ee1336c99c3df9a5e9079ae4b7784d89f015a86848791dcf63aa7e658f1dff"}                                     ;
const BUILD = "cf01bfdf295ed67d"          ;
const CACHE = "bhram-" + BUILD;
const sw = self                                       ;

async function checked(path        )                    {
  const res = await fetch(path, { cache: "no-store", credentials: "omit" });
  if (!res.ok) throw new Error(path + ": " + res.status);
  const bytes = await res.arrayBuffer();
  const got = [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))].map((b) => b.toString(16).padStart(2, "0")).join("");
  if (got !== FILES[path]) throw new Error(path + ": the file does not match this version");
  return new Response(bytes, { headers: res.headers });
}
sw.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then(async (c) => { for (const p of Object.keys(FILES)) await c.put(p, await checked(p)); }));
});
sw.addEventListener("activate", (e) => {
  e.waitUntil(caches.keys().then((ks) => Promise.all(ks.filter((k) => k.startsWith("bhram-") && k !== CACHE).map((k) => caches.delete(k)))));
});
sw.addEventListener("message", (e) => {
  if (e.data === "use-new-version") void sw.skipWaiting();
  else if (e.data === "which-version") e.ports[0]?.postMessage(BUILD);
});
sw.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== sw.location.origin || !(url.pathname in FILES)) return;
  const path = url.pathname;
  const stored = async ()                    => {
    const c = await caches.open(CACHE), hit = await c.match(path);
    if (hit) return hit;
    try { const fresh = await checked(path); await c.put(path, fresh.clone()); return fresh; }
    catch { return new Response("This file on the server does not match the version you use, so it was not opened. Try again later, or use the desktop app.", { status: 502, headers: { "content-type": "text/plain; charset=utf-8" } }); }
  };
  // Reading pages: newest first, stored copy when offline. All else, and the wallet page: the checked copy.
  if (e.request.mode === "navigate" && path !== "/wallet/") e.respondWith(fetch(e.request).catch(stored));
  else e.respondWith(stored());
});
