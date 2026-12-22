// Recovery with the backup key that every set of 24 words also contains.
import { type View } from "../api.ts";
import { h, put } from "../dom.ts";
import { fullDate, short, span } from "../format.ts";
import { pillars } from "../figures.ts";
import { type Ctx, type Screen, button, head, terms, unconnected } from "../ui.ts";

/** One pillar for each day of the wait; lit once the day is over. */
function days(waitMs: number, endsMs: number): SVGElement {
  const day = 86_400_000, all = Math.max(1, Math.round(waitMs / day)), over = Math.max(0, Math.min(all, Math.floor((waitMs - (endsMs - Date.now())) / day)));
  return pillars(all, over, 0, `${over} of ${all} days are over`);
}

export function recovery(ctx: Ctx): Screen {
  const state = h("div", { class: "statement", role: "status" });
  let last = "?";
  const draw = (r: View["recovery"]): void => put(state, ...(!r ? [h("p", { class: "quiet" }, "Waiting for the network.")]
    : !r.running ? [h("p", { class: "lead" }, "Your backup key is in place."), h("p", { class: "quiet" }, "Nothing is being recovered.")]
      : [days(r.waitMs, r.running.endsMs), h("p", { class: "lead" }, r.running.mine ? "You are recovering this wallet." : "Someone is recovering this wallet."),
        h("p", { class: "quiet" }, `The coins move to ${short(r.running.to)} on ${fullDate(r.running.endsMs)}, in ${span(Math.max(60_000, r.running.endsMs - Date.now()))}. ${r.running.mine ? "" : "If this is not you, stop it now."}`)]));
  return {
    el: h("section", { "aria-label": "Recovery" },
      head("Recovery", "If your main key is lost or stolen, a second key of a different kind takes the wallet back.", "recovery"),
      ...(ctx.view().ready.recovery ? [state] : [unconnected()]),
      h("h2", null, "How it works"), terms(
        ["Two keys", "Your 24 words make both. The backup key rests on nothing but a hash function, the best understood part of cryptography, and is used only here."],
        ["Seven days", "A recovery takes a week. During that time the owner of the main key can stop it, so a stolen backup key alone takes nothing in silence."],
        ["Without the words", "Nobody can recover the wallet: not us, not the validators. Keep them, or a split backup, in a safe place."]),
      h("div", { class: "actions" }, button("Back to settings", "quiet", () => ctx.go("settings")))),
    update(v) {
      const k = JSON.stringify(v.recovery);
      if (k !== last) { last = k; draw(v.recovery); }
    },
  };
}
