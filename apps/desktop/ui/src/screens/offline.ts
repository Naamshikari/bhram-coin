// Bonded offline cash (docs/OFFLINE.md). Uses the three words of the plan:
// Bonded, Settling, Final. It is never called private or copy-proof.
import { type OfflineNote, call } from "../api.ts";
import { h, put, s, show, text } from "../dom.ts";
import { amount, fullDate, span, when } from "../format.ts";
import { type Ctx, type Screen, UNREVIEWED, amountField, button, copy, dialog, facts, head, notReady, onEnter, problem, say } from "../ui.ts";
import { ask, review } from "./payments.ts";

const STATE: Record<OfflineNote["state"], string> = { bonded: "Bonded", settling: "Settling", final: "Final", copied: "Copied" };

export function code(size: number, dark: string, label: string): HTMLElement {
  return h("div", { class: "qr" }, s("svg", { viewBox: `-3 -3 ${size + 6} ${size + 6}`, role: "img", "aria-label": label, "shape-rendering": "crispEdges" },
    s("path", { d: dark })));
}

async function handOver(n: OfflineNote): Promise<void> {
  const c = await call("handover", { id: n.id });
  dialog("Hand over", (close) => [
    h("p", { class: "big" }, amount(n.worth), h("span", null, " BHRAM")),
    code(c.size, c.dark, "Offline note to scan"),
    h("p", { class: "note" }, "Give it to one person only. If the same note reaches two people, your bond is cut and this wallet is marked for good."),
    h("div", { class: "actions" }, button("Copy as text", "plain", () => copy(c.text, "Note copied")), button("Done", "primary", close)),
  ]);
}

export function offline(ctx: Ctx): Screen {
  const el = h("section", { "aria-label": "Offline cash" },
    head("Offline cash", "Hand coins to someone when neither of you has internet. With internet, send normally: it is safer and final at once."));
  const limits = h("dl", { class: "terms" },
    h("div", null, h("dt", null, "The promise"), h("dd", null, h("p", null, "For each note you lock a bond of several times its amount. If you hand the same note to two people, the bond pays them and this wallet is marked for good."))),
    h("div", null, h("dt", null, "The limit"), h("dd", null, h("p", null, "Any offline note can be copied; the bond only makes it expensive. Someone who hands out six or more copies made on a computer could still gain. From strangers, take only what you can afford to lose."))),
    h("div", null, h("dt", null, "The clock"), h("dd", null, h("p", null, "A note made on a computer lives for 30 minutes. One from a phone with a security chip keeps its full amount for an hour, then falls to nothing at six hours. Once one of you is online it settles for six hours and is then final."), h("p", null, UNREVIEWED))));
  if (!ctx.view().ready.offline) {
    el.append(notReady("Notes cannot be made or accepted yet."), limits);
    return { el };
  }

  const v = (): NonNullable<ReturnType<Ctx["view"]>["offline"]> | null => ctx.view().offline;
  const bad = problem(), list = h("div"), why = h("p", { class: "note", role: "status" });
  bad.el.classList.add("free");
  const make = button("Prepare a note", "primary", () => dialog("Prepare a note", (close) => {
    const oops = problem(), o = v();
    const sum = amountField("Amount", o ? `Up to ${amount(o.limit)} BHRAM. ${o.bondTimes} times as much stays locked as your promise until the note is settled.` : undefined);
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: { do: "offline", amount: sum.input.value } });
      close(); review("Prepare a note", d, "Prepare", "Do this while you are online, just before you need it. It lives for 30 minutes from now.");
    }, oops);
    const form = h("div", null, sum.el, oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  }));
  const take = button("Accept a note", "plain", () => dialog("Accept a note", (close) => {
    const oops = problem();
    const area = h("textarea", { id: "note-in", rows: "4", spellcheck: "false" });
    return [h("div", { class: "field" }, h("label", { for: "note-in" }, "The note"), area,
      h("p", { class: "hint" }, "Paste it, or scan it with your phone. Do not hand anything over before this says it is good.")), oops.el,
    h("div", { class: "actions" }, button("Check and accept", "primary", async () => {
      const n = await call("offline_accept", { text: area.value });
      close(); say(`${amount(n.worth)} BHRAM accepted, bonded`);
    }, oops, "Checking"))];
  }));
  const f = facts([
    ["Free for bonds", () => `${amount(v()?.freeBond ?? "")} BHRAM`],
    ["Last up to date", () => { const o = v(); return o?.lastSyncMs ? when(o.lastSyncMs) : "Never"; }],
  ]);
  let last = "";
  el.append(h("div", { class: "actions first" }, make, take), why, h("h2", null, "Notes"), list, bad.el, h("h2", null, "This computer"), f.el, h("h2", null, "How safe it is"), limits);
  return {
    el,
    update() {
      const o = v();
      show(make, o !== null && o.fromMs === null);
      text(why, !o ? "" : !o.fresh ? "Go online first. This computer has not been up to date for a day, so it could not recognise a known cheat."
        : o.fromMs !== null ? `New wallets wait seven days before they can make notes. You can from ${fullDate(o.fromMs)}. Accepting works now.` : "");
      show(take, o?.fresh === true);
      f.update();
      const key = JSON.stringify([o?.notes, Math.floor(Date.now() / 60_000)]);
      if (key === last) return;
      last = key;
      put(list, o?.notes.length ? h("ul", { class: "locks" }, ...o.notes.map((n) => h("li", null,
        h("div", null, h("strong", null, `${n.mine ? "To hand over" : "Received"}, ${STATE[n.state].toLowerCase()}`), h("p", { class: n.state === "copied" ? "bad" : "" }, line(n))),
        h("span", { class: "sum" }, amount(n.worth)),
        n.mine && n.state === "bonded" ? button("Show", "plain", () => handOver(n), bad) : null,
        n.mine && n.state === "bonded" ? ask("Take back", () => ({ do: "takeback", id: n.id }), "Take back", "Only if nobody has it. Taking back a note someone holds counts as a second copy.", bad) : null)))
        : h("p", { class: "quiet" }, "None. Prepare one before you leave."));
    },
  };
}

function line(n: OfflineNote): string {
  const left = n.untilMs === null ? "" : span(Math.max(60_000, n.untilMs - Date.now()));
  switch (n.state) {
    case "bonded": return n.worth === n.amount ? `Full value now, worth nothing in ${left}` : `Of ${amount(n.amount)}, falling. Worth nothing in ${left}`;
    case "settling": return `Final in ${left} if no copy turns up`;
    case "final": return "Yours for good";
    case "copied": return "The same note was given to someone else. The bond pays you first.";
  }
}
