// Offline copy of this site.
//  * Every file is stored only if its SHA-256 is the one listed here.
//  * Wallet files come from that checked copy, so a changed file on the host
//    is refused, not run.
//  * A new version never replaces the old one by itself. It waits until the
//    person agrees. The wallet page also asks the host which version is
//    current and says so if this copy is older.
// What this cannot do: protect the very first visit.
const FILES                         = {"/apple-touch-icon.png":"788d0f609079998d3d78834f44572be194694394b744a97760cbff935803523c","/assets/chosen-node-CH4Uzhp2.js":"1ff3a10dd3e77c83335c3f62026c098af220999a32e8e98c05b334da2c8dbe41","/assets/home-CbpAiRNl.js":"12d7d1d2ea7fb094ed574006e587687e4f494408f5186bbbf06be74756a3c8d2","/assets/network-Cv7roNyO.js":"8d4c7029483d27e5333058be45904a2d8db5be30c3ec66fab1dfc436a1ad4ef9","/assets/site-B4otvd_Z.css":"e714376a7fd3aba1237872ee5ed1067d422ad2db01be21ab9aa02de4106ceb17","/assets/site-he5B7Dn4.js":"032e3cf598965952c99b369667b43d37f45c6379ce8bb4e2708498d7df24acc1","/coin-460.webp":"cff42551246636ac319b3ffd1ecb80f518fcb5d7ee4ca15af28786f7532845ad","/coin-96.webp":"55e3f651993075cf93e3d2abd0b9178c2f0e8e32660a3cc8c9038638a2feb5a8","/coin.webp":"09e298897ae7c059f1705c83458d04abb5a874d929affddfac6e49e5e7256f12","/how/":"5e556ca6ff8e010f315be547839a468af4483ff94eb06f65460179559f252be3","/icon-192.png":"307bed2ac1863a5b5f37d8133d78178fbc4d5811e703905bbc5a7c0e6add094d","/icon-512.png":"67d9d5cd21509a9d5de9c6d9c15ed4a85af5344bf6c2ddd9c42b8201e9bf581f","/icon-maskable-512.png":"84d40144416edddb9f8212066d5fb096338434694d92b1a0791bf1071db288a8","/":"90ee6bc2cc09c8ca38007e6880d272f23cb4d750656cf8d6e140e9a8555d1767","/inter.woff2":"a6c64e2a4e13194ede9d6f7a73382e27369826c06bcee10a918113fa7b5e2dd9","/limits/":"fc15295b12d34fb61884ddb51252939d397a48849e5b8b5fc8e7d7448a6c9511","/manifest.webmanifest":"8d90da9e0d5a4ebce57e1675789c581206538902cda4b33dd79b31eba2c13f56","/network/":"ca47353f88247f1b54e49bf61dc6d52903725d22045fce4d15641f518127d086","/run/":"42d3786c64ff27baba375a8f103b034097c764a986091b3b927ffc82993f2f8e","/terms/":"6a99ac6209427f6bc571e1565d7ac647a3f0932228b4cd8c427a64dc1d7eb44b","/wallet/":"126ca03091e2dbdf279ef45bc16eea1fd1617a85a96e24f9751bf70d0882e8bf"}                                     ;
const BUILD = "e7bdbf06529e3b5c"          ;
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
sw.addEventListener("message", (e) => { if (e.data === "use-new-version") void sw.skipWaiting(); });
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
