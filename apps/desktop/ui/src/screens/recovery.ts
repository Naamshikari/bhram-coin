// Recovery with the backup key that every set of 24 words also contains.
import { type RecoveryView, type Takeover, type View, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { amount, fullDate, short, span } from "../format.ts";
import { pillars } from "../figures.ts";
import { type Ctx, type Screen, button, dialog, head, problem, terms, unconnected } from "../ui.ts";
import { ask, review } from "./payments.ts";

const left = (t: Takeover): string => span(Math.max(60_000, (t.endsMs ?? 0) - Date.now()));
const day = (t: Takeover): string => (t.endsMs === null ? "" : fullDate(t.endsMs));

/** For the frame around every screen. Empty when all is well. */
export function alarm(v: View): string {
  const t = v.recovery?.against;
  if (!t || t.state === "nothing") return "";
  return t.state === "waiting" ? `Someone is taking this wallet over. It passes to them in ${left(t)} unless you stop it.`
    : "This wallet was handed over with its backup key and can no longer spend.";
}

function start(): void {
  dialog("Recover a wallet", (close) => {
    const bad = problem();
    const area = h("textarea", { id: "lost-words", rows: "4", spellcheck: "false", autocapitalize: "none", autocomplete: "off" });
    const go = button("Review", "primary", async () => {
      const d = await call("recovery_prepare", { words: area.value });
      area.value = "";
      close();
      review("Recover a wallet", d, "Start the seven days",
        `Everything of ${short(d.to)} passes to the wallet that is open now, seven days from now. Until then its owner can stop it. The fee is paid from the recovered wallet.`);
    }, bad, "Looking for it");
    return [
      h("p", null, "Use this when the main key of a wallet may be in someone else's hands. If you only changed computers, restore that wallet with its words instead; that is instant."),
      h("div", { class: "field" }, h("label", { for: "lost-words" }, "The 24 words of the wallet to recover"), area,
        h("p", { class: "hint" }, "They are used once and never saved on this computer.")),
      bad.el, h("div", { class: "actions" }, go)];
  });
}

/** One pillar for each day of the wait; lit once the day is over. */
function days(waitMs: number, endsMs: number): SVGElement {
  const day = 86_400_000, all = Math.max(1, Math.round(waitMs / day)), over = Math.max(0, Math.min(all, Math.floor((waitMs - (endsMs - Date.now())) / day)));
  return pillars(all, over, 0, `${over} of ${all} days are over`);
}

export function recovery(ctx: Ctx): Screen {
  const on = ctx.view().ready.recovery;
  const state = h("div", { class: "statement", role: "status" }), takes = h("div"), bad = problem();
  bad.el.classList.add("free");
  let last = "?";
  const mine = (r: RecoveryView): (Node | null)[] => {
    const t = r.against;
    if (t?.state === "waiting") return [t.endsMs === null ? null : days(r.waitMs, t.endsMs), h("p", { class: "lead" }, "Someone is recovering this wallet."),
      h("p", { class: "quiet" }, `It passes to ${short(t.to ?? "")} on ${day(t)}, in ${left(t)}. If this is not you, stop it now and then move your coins to a new wallet: whoever did this has your 24 words.`),
      h("div", { class: "actions" }, ask("Stop it", () => ({ do: "stoprecovery" }), "Stop it", "The recovery ends as soon as the network approves this.", bad))];
    if (t?.state === "done") return [h("p", { class: "lead" }, "This wallet has a new owner."),
      h("p", { class: "quiet" }, `It passed to ${short(t.to ?? "")} on ${day(t)}. Open that wallet to use the coins.`)];
    return [h("p", { class: "lead" }, "Your backup key is in place."),
      h("p", { class: "quiet" }, r.unsure ? `BHRAM could not check just now whether someone is recovering this wallet: ${r.unsure}` : "Nobody is recovering this wallet.")];
  };
  const other = (t: Takeover): HTMLElement => h("li", null,
    h("div", null, h("strong", { title: t.address }, short(t.address)),
      h("p", null, t.state === "waiting" ? `Passes to you in ${left(t)}, ${day(t)}`
        : t.state === "done" ? "Yours" : "Not on the network: waiting for approval, or stopped by its owner")),
    h("span", { class: "sum" }, t.left === "0" ? "" : amount(t.left)),
    t.state === "done" && t.left !== "0"
      ? ask("Bring coins here", () => ({ do: "collect", from: t.address }), "Bring here", "They join the balance of this wallet.", bad) : null);
  const draw = (r: RecoveryView | null): void => {
    put(state, ...(r ? mine(r) : [h("p", { class: "quiet" }, "Waiting for the network.")]));
    put(takes, r?.takes.length ? h("h2", null, "Wallets you recover") : null,
      r?.takes.length ? h("ul", { class: "locks" }, ...r.takes.map(other)) : null);
  };
  return {
    el: h("section", { "aria-label": "Recovery" },
      head("Recovery", "If your main key is lost or stolen, a second key of a different kind takes the wallet back.", "recovery"),
      ...(on ? [state, takes, bad.el, h("div", { class: "actions" }, button("Recover a wallet", "plain", start))] : [unconnected()]),
      h("h2", null, "How it works"), terms(
        ["Two keys", "Your 24 words make both. The backup key rests on nothing but a hash function, the best understood part of cryptography, and is used only here."],
        ["Seven days", "A recovery takes a week. During that time the owner of the main key can stop it, so a stolen backup key alone takes nothing in silence."],
        ["Without the words", "Nobody can recover the wallet: not us, not the validators. Keep them, or a split backup, in a safe place."]),
      h("div", { class: "actions" }, button("Back to settings", "quiet", () => ctx.go("settings")))),
    update(v) {
      // Once a minute as well, for the time that is left.
      const k = JSON.stringify([v.recovery, Math.floor(Date.now() / 60_000)]);
      if (on && k !== last) { last = k; draw(v.recovery); }
    },
  };
}
