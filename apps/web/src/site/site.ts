// Every page: the menu on small screens, and the offline copy.
import { ownScript } from "../lib/dom.ts";

const button = document.querySelector<HTMLButtonElement>(".menu");
const links = document.getElementById("links");
if (button && links) {
  const set = (open: boolean): void => { button.setAttribute("aria-expanded", String(open)); links.classList.toggle("open", open); };
  button.addEventListener("click", () => set(button.getAttribute("aria-expanded") !== "true"));
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && links.classList.contains("open")) { set(false); button.focus(); } });
}

/** Tell the person when a newer version waits. Never swap it in silently. */
export async function watchUpdates(onReady: (apply: () => void) => void): Promise<void> {
  if (!("serviceWorker" in navigator) || import.meta.env.DEV) return;
  try {
    const reg = await navigator.serviceWorker.register(ownScript("/sw.js") as string, { updateViaCache: "none" });
    const offer = (): void => {
      const next = reg.waiting;
      if (next && navigator.serviceWorker.controller) onReady(() => {
        navigator.serviceWorker.addEventListener("controllerchange", () => location.reload(), { once: true });
        next.postMessage("use-new-version");
      });
    };
    offer();
    reg.addEventListener("updatefound", () => reg.installing?.addEventListener("statechange", offer));
    document.addEventListener("visibilitychange", () => { if (!document.hidden) void reg.update().catch(() => {}); });
  } catch { /* no offline copy; the page itself works */ }
}
if (!document.body.classList.contains("in-wallet")) void watchUpdates(() => {}); // pages come from the network first; only the wallet needs to ask
