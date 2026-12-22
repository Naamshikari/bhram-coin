// Offline copy of this site.
//  * Every file is stored only if its SHA-256 is the one listed here.
//  * Wallet files come from that checked copy, so a changed file on the host
//    is refused, not run.
//  * A new version never replaces the old one by itself. It waits until the
//    person agrees. The wallet page also asks the host which version is
//    current and says so if this copy is older.
// What this cannot do: protect the very first visit.
const FILES                         = {"/apple-touch-icon.png":"788d0f609079998d3d78834f44572be194694394b744a97760cbff935803523c","/assets/chosen-node-Dc5e21If.js":"552f3a0e6d1faba558db9725d5c31f0882b22e1537cd5eeb613d6fc5cea2158e","/assets/demo-engine-DzmzaivN.js":"9e4cfe3c2e2609fe868e057369797578cf00b6106e458fbeefbda679ed715ef3","/assets/home-BppjzJKp.js":"9df0fe700030e1daaf5a8088e25be6ddbb0d44cc81065962357b296ad42f05c4","/assets/network-CauMw3oC.js":"c74fa2813e79d08e1c8dce60562559a4b9aefdcdc673c91974a9f5243904a5bd","/assets/ring-CW8kGJr8.js":"d36b83551725778028850211e4714d30ad462c7927e0ff27fdf9ba40e7a819de","/assets/site-CdbZ1DVb.js":"1862384a271abf7bf5592ea559d94ecb0e8cc8d657e89d250faaef7a445374c9","/assets/site-DHKNas9T.css":"f80a4dffbd8b763fed65527dd76e5e176a18785af995bd1fc174832f1aee5f40","/assets/wallet-BRsRvWwy.js":"14dc926e460548614abbcd769185d33eb1e8cfacd27e90d2892f6ba232466d1a","/assets/worker-pOQFyeWR.js":"64fce56ba524158ac0ed270db8f0e109c03dc597f00e958a894648142cf22954","/coin-460.webp":"cff42551246636ac319b3ffd1ecb80f518fcb5d7ee4ca15af28786f7532845ad","/coin-96.webp":"55e3f651993075cf93e3d2abd0b9178c2f0e8e32660a3cc8c9038638a2feb5a8","/coin.webp":"09e298897ae7c059f1705c83458d04abb5a874d929affddfac6e49e5e7256f12","/how/":"c090f1f32996b3cd10bd6b7d4f08be92de2364b8748d77f44a390fdce16bbc71","/icon-192.png":"307bed2ac1863a5b5f37d8133d78178fbc4d5811e703905bbc5a7c0e6add094d","/icon-512.png":"67d9d5cd21509a9d5de9c6d9c15ed4a85af5344bf6c2ddd9c42b8201e9bf581f","/icon-maskable-512.png":"84d40144416edddb9f8212066d5fb096338434694d92b1a0791bf1071db288a8","/":"00291fc4dd20b98f87d79ad04ca52cc0494937ee7d1d505c0c56906a920042eb","/inter.woff2":"a6c64e2a4e13194ede9d6f7a73382e27369826c06bcee10a918113fa7b5e2dd9","/limits/":"e9fef17814fe39ecfe3eb80d9b7ba3be01b39f7fa640e86d27e92cd93693b9d9","/manifest.webmanifest":"8d90da9e0d5a4ebce57e1675789c581206538902cda4b33dd79b31eba2c13f56","/network/":"fb97e005c48a60d115e10fb99e4a360e91551f807bb01c18722fa9ff6091d40f","/run/":"67e46f869824792fcd1cd2f9d1095ca2732f0ac3d81542f6137b6b56742a2d31","/terms/":"4af47c4a5de7263e6e22985d20ea92db5e9e934421c7f884f0264b3a9839180e","/wallet/":"679807b9fd5ba1f584dfa762e9aa7a578bec6c046188f112bd6dfdae86cafcf2"}                                     ;
const BUILD = "e938dc75d30ff8e0"          ;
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
