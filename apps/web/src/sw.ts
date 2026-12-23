// Offline copy of this site.
//  * Every file is stored only if its SHA-256 is the one listed here.
//  * Wallet files come from that checked copy, so a changed file on the host
//    is refused, not run.
//  * A new version never replaces the old one by itself. It waits until the
//    person agrees. The wallet page also asks the host which version is
//    current and says so if this copy is older.
// What this cannot do: protect the very first visit.
const FILES: Record<string, string> = "__FILES__" as unknown as Record<string, string>;
const BUILD = "__BUILD__" as string;
const CACHE = "bhram-" + BUILD;
const sw = self as unknown as ServiceWorkerGlobalScope;

async function checked(path: string): Promise<Response> {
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
  const stored = async (): Promise<Response> => {
    const c = await caches.open(CACHE), hit = await c.match(path);
    if (hit) return hit;
    try { const fresh = await checked(path); await c.put(path, fresh.clone()); return fresh; }
    catch { return new Response("This file on the server does not match the version you use, so it was not opened. Try again later, or use the desktop app.", { status: 502, headers: { "content-type": "text/plain; charset=utf-8" } }); }
  };
  // Reading pages: newest first, stored copy when offline. All else, and the wallet page: the checked copy.
  if (e.request.mode === "navigate" && path !== "/wallet/") e.respondWith(fetch(e.request).catch(stored));
  else e.respondWith(stored());
});
