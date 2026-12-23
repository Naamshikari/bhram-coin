// Island: a place without internet where seven keepers, named beforehand
// and known to the people there, confirm a payment on the spot.
import { type Handover, type Island, type IslandAct, type IslandNoteView, type IslandSale, type IslandStep, type View, call } from "../api.ts";
import { h, put, show } from "../dom.ts";
import { amount, count, fullDate, short } from "../format.ts";
import { pillars } from "../figures.ts";
import { type Ctx, type Problem, type Screen, amountField, button, copy, dialog, facts, field, head, onEnter, problem, say, tabs, terms, unconnected } from "../ui.ts";
import { message } from "./offline.ts";
import { ask, review } from "./payments.ts";

const KEEPERS = 7, NEEDED = 5;
const act = (a: IslandAct): { do: "island"; act: IslandAct } => ({ do: "island", act: a });
const review2 = async (title: string, a: IslandAct, verb: string, note: string, close: () => void): Promise<void> => {
  const d = await call("prepare", { act: act(a) });
  close(); review(title, d, verb, note);
};

const NOTE: Record<IslandNoteView["state"], string> = { ready: "Ready to pay with", given: "Paid with", closed: "Over" };
function saleLine(s: IslandSale): string {
  switch (s.state) {
    case "open": return "Nobody has paid yet";
    case "waiting": return `Not paid yet: ${count(s.votes)} of ${NEEDED} keepers`;
    case "final": return "Paid. Five keepers signed";
    case "bonded": return "Taken on the payer's bond, not final";
    case "unknown": return "Not safe: five signed, but you never approved this island";
    case "copied": return "Copied note. Hand nothing over";
    case "settling": return `Settling until ${fullDate(s.endsMs ?? 0)}`;
    case "paid": return "In your balance";
    case "closed": return "Closed by the network. Your balance says what came";
  }
}
const bad = (s: IslandSale): boolean => s.state === "copied" || s.state === "unknown";

/** Take any message from another device on the island, and answer it. */
function receive(first = "Paste a message from another device here."): void {
  dialog("Read a message", (close) => {
    const oops = problem(), body = h("div", { class: "exchange", "aria-live": "polite" });
    const read = (lead: string): void => {
      const area = h("textarea", { id: "island-message", rows: "3", spellcheck: "false" });
      put(body, h("p", { class: "lead" }, lead), h("div", { class: "field" }, h("label", { for: "island-message" }, "Message"), area),
        h("div", { class: "actions" }, button("Continue", "primary", async () => step(area.value, await call("island_message", { text: area.value })), oops, "Checking"), button("Done", "quiet", close)));
    };
    const answer = (lead: string, m: Handover | null, next: string): void => {
      put(body, h("p", { class: "lead" }, lead), ...(m ? [h("p", null, "Show them this answer."), message(m)] : []),
        h("div", { class: "actions" }, button("Next message", "primary", () => read(next)), button("Done", "quiet", close)));
    };
    const step = (given: string, x: IslandStep): void => {
      oops.set("");
      switch (x.step) {
        case "asked":
          put(body, h("p", { class: "big" }, amount(x.amount ?? ""), h("span", null, " BHRAM")), h("p", null, "They ask for this amount. Signing is paying: it cannot be undone, and paying two people with one note costs you your bond."),
            h("div", { class: "actions" }, button("Pay", "primary", async () => {
              const m = await call("island_pay", { text: given, note: null });
              put(body, h("p", { class: "lead" }, "Show them this. It is the money."), message(m), h("div", { class: "actions" }, button("Done", "primary", close)));
            }, oops, "Signing"), button("Do not pay", "quiet", close)));
          return;
        case "sale": return answer(x.sale ? `${amount(x.sale.amount)} BHRAM. ${saleLine(x.sale)}.` : "", x.reply, "Take the next answer.");
        case "voted": return answer("Your keeper signed. It will never sign another payment of this note.", x.reply, "Take the next message.");
        case "conflict": return answer("Your keeper has already signed another payment of this note. The answer proves it.", x.reply, "Take the next message.");
        case "noted": return answer("Read. Nothing more to do for it.", x.reply, "Take the next message.");
      }
    };
    read(first);
    return [body, oops.el];
  });
}

/** Ask to be paid, then collect five keepers. */
function sell(): void {
  dialog("Ask to be paid", (close) => {
    const oops = problem(), body = h("div", { class: "exchange" }), sum = amountField("Amount");
    const go = button("Make a request", "primary", async () => {
      const m = await call("island_sell", { amount: sum.input.value });
      put(body, h("p", { class: "lead" }, "Show this to the payer."), message(m),
        h("div", { class: "actions" }, button("Take their answer", "primary", () => { close(); receive("Take the payer's answer."); }), button("Later", "quiet", close)));
    }, oops);
    put(body, sum.el, h("div", { class: "actions" }, go));
    onEnter(body, () => go);
    return [body, oops.el];
  });
}
function collect(s: IslandSale): void {
  void call("island_round", { sale: s.id }).then((r) => dialog("Ask the keepers", (close) => [
    h("p", null, `Show this to the keepers that have not answered, until ${NEEDED} have. It is paid only then.`), message(r.message),
    h("ul", { class: "plain" }, ...r.seats.map((k) => h("li", null, h("span", null, `Seat ${k.seat + 1}`), h("span", { title: k.keeper }, short(k.keeper))))),
    h("div", { class: "actions" }, button("Take an answer", "primary", () => { close(); receive("Take the keeper's answer."); }), button("Later", "quiet", close))]),
  (e: unknown) => say(e instanceof Error ? e.message : String(e)));
}

function islandFacts(i: Island): HTMLElement {
  const f = facts([
    ["Number", () => short(i.id)],
    ["Keepers in place", () => `${count(i.seats.filter((s) => s.taken).length)} of ${KEEPERS}`],
    ["Bond of each keeper", () => `${amount(i.bond)} BHRAM`],
    ["Notes on it now", () => `${amount(i.locked)} of ${amount(i.cap)} BHRAM`],
    ["For the keepers", () => (i.feePpm ? `${i.feePpm / 10_000}% of a note` : "Nothing")],
  ]);
  f.update();
  return f.el;
}
function look(i: Island): void {
  const oops = problem();
  dialog(i.approved ? "Island" : "Do you know these seven?", (close) => [
    h("p", null, i.approved ? "You approved this island. A payment here is final for you when five keepers have signed."
      : "One person can hold all seven seats and then sign anything. Approve an island only if you know who the keepers are."),
    islandFacts(i), h("h3", null, "Keepers"),
    h("ul", { class: "plain" }, ...i.seats.map((s) => h("li", null, h("span", null, `Seat ${s.seat + 1}${s.taken ? "" : ", empty"}`), h("span", { title: s.keeper }, short(s.keeper))))),
    oops.el, h("div", { class: "actions" },
      i.approved ? button("Prepare a note for it", "primary", () => { close(); prepare(i); }) : null,
      button(i.approved ? "Take approval back" : "I know them, approve", i.approved ? "quiet" : "primary", async () => { await call("island_approve", { number: i.id, yes: !i.approved }); close(); say(i.approved ? "No longer approved" : "Island approved"); }, oops),
      button("Copy number", "quiet", () => copy(i.id, "Island number copied")))]);
}
function prepare(i: Island): void {
  dialog("Prepare an island note", (close) => {
    const oops = problem(), sum = amountField("Amount");
    const life = h("select", { id: "island-life" }, ...[["60", "1 hour"], ["360", "6 hours"], ["720", "12 hours"], ["1440", "1 day"], ["4320", "3 days"]].map(([v, t]) => h("option", { value: v }, t)));
    const back = field("Also with fewer keepers", { type: "checkbox", class: "tick" }, "Puts up five times the amount as a bond, so the note can also be paid when fewer than five keepers are there.");
    const go = button("Review", "primary", () => review2("Prepare an island note", { do: "lock", island: i.id, amount: sum.input.value, fallback: back.input.checked, minutes: Number(life.value) }, "Prepare",
      "Do this while you are online. What nobody claims comes back to you when its time is over.", close), oops);
    const form = h("div", null, sum.el, h("div", { class: "field" }, h("label", { for: "island-life" }, "Can be paid for"), life), back.el, oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}
function find(): void {
  dialog("Find an island", (close) => {
    const oops = problem(), n = field("Island number", { placeholder: "64 letters and digits" }, "Any keeper can tell you.");
    const go = button("Look", "primary", async () => { const i = await call("island_look", { number: n.input.value }); close(); look(i); }, oops, "Looking for it");
    const form = h("div", null, n.el, oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}
function found(): void {
  dialog("Open an island", (close) => {
    const oops = problem(), keys = h("textarea", { id: "keepers", rows: "5", spellcheck: "false" });
    const bond = amountField("Bond of each keeper"), cap = amountField("All notes together", "At most three times one bond."), fee = field("For the keepers, in percent", { inputmode: "decimal", placeholder: "0" });
    const go = button("Review", "primary", () => review2("Open an island", { do: "open", keepers: keys.value, bond: bond.input.value, cap: cap.input.value, fee: fee.input.value }, "Open",
      "Each keeper then takes a seat from their own device. The island works once all seven are there.", close), oops);
    const form = h("div", null, h("div", { class: "field" }, h("label", { for: "keepers" }, "Seven keeper keys"), keys, h("p", { class: "hint" }, "Each keeper finds theirs under Keeper, on their own device.")),
      h("div", { class: "pair" }, bond.el, cap.el), fee.el, oops.el, h("div", { class: "actions" }, go));
    return [form];
  });
}
function join(): void {
  dialog("Take a seat", (close) => {
    const oops = problem(), i = field("Island number", { placeholder: "64 letters and digits" }), seat = field("Seat", { inputmode: "numeric", placeholder: "1 to 7" });
    const yes = h("textarea", { id: "approvals", rows: "3", spellcheck: "false" });
    const go = button("Review", "primary", () => {
      const n = Number(seat.input.value);
      if (!Number.isInteger(n) || n < 1 || n > KEEPERS) throw new Error("Seats are numbered 1 to 7.");
      return review2("Take a seat", { do: "join", island: i.input.value, seat: n - 1, approvals: yes.value }, "Take the seat", "This puts up your bond. You lose it if this computer ever signs two payments of one note, so keep only one copy of it.", close);
    }, oops);
    const form = h("div", null, i.el, seat.el, h("div", { class: "field" }, h("label", { for: "approvals" }, "Approvals of sitting keepers"), yes, h("p", { class: "hint" }, "Only when you replace someone: five of them, with spaces between.")), oops.el, h("div", { class: "actions" }, go));
    return [form];
  });
}
function admit(): void {
  dialog("Admit a new keeper", (close) => {
    const oops = problem(), seat = field("Empty seat", { inputmode: "numeric", placeholder: "1 to 7" }), key = field("Their keeper key"), owner = field("Their address", { placeholder: "bhr1…", class: "address-in" });
    const go = button("Approve them", "primary", async () => {
      const t = await call("island_admit", { seat: Number(seat.input.value) - 1, key: key.input.value, owner: owner.input.value });
      await copy(t, "Approval copied"); close();
    }, oops);
    const form = h("div", null, h("p", null, "Do this only for someone you know. The approval is copied; send it to them."), seat.el, key.el, owner.el, oops.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

export function island(ctx: Ctx): Screen {
  const oops = problem(), body = h("div");
  oops.el.classList.add("free");
  const el = h("section", { class: "wide", "aria-label": "Island" },
    head("Offline", "On an island, seven keepers on the spot confirm each payment. No internet, and no copy gets through.", "offline"),
    tabs("Ways to pay offline", [["offline", "Two people"], ["island", "Island"]], "island", ctx.go));
  const receiveButton = button("Read a message", "plain", () => receive()), sellButton = button("Ask to be paid", "primary", sell);
  if (ctx.view().ready.island) el.append(h("div", { class: "actions first" }, sellButton, receiveButton), oops.el, body);
  else el.append(unconnected());
  el.append(h("h2", null, "How it works"), terms(
    ["Keepers", "Seven known computers or phones at one place, such as a market or a ship. Each puts up a bond, signs a note once and never again."],
    ["Five of seven", "Five signatures make a payment final on the island. Up to two keepers may fail or cheat without harm. Three who sign two payments of one note lose their bonds."],
    ["Your part", "You decide which islands you trust. Five signatures from an island you never approved are shown as not safe, because one person could hold every seat."],
    ["Back online", "BHRAM shows what you received to the network by itself. Be online before the time next to it is over."]));
  let last = "?";
  const row = (title: string, line: string, sum: string, alarm: boolean, ...buttons: (HTMLElement | null)[]): HTMLElement =>
    h("li", null, h("div", null, h("strong", null, title), h("p", { class: alarm ? "bad" : "" }, line)), h("span", { class: "sum" }, sum), buttons.some(Boolean) ? h("div", { class: "actions" }, ...buttons) : null);
  const sales = (v: NonNullable<View["island"]>, bads: Problem): HTMLElement => h("ul", { class: "locks" }, ...v.sales.map((s) => row(
    "You asked for", `${saleLine(s)}${s.claimBeforeMs && (s.state === "final" || s.state === "bonded") ? `. Be online before ${fullDate(s.claimBeforeMs)}` : ""}`, amount(s.amount), bad(s),
    s.state === "waiting" ? button("Ask keepers", "plain", () => collect(s)) : null,
    s.state === "waiting" && s.bondUntilMs !== null && s.bondUntilMs > Date.now() ? button("Take the bond instead", "quiet", async () => { await call("island_accept", { sale: s.id }); say("Taken on the payer's bond"); }, bads) : null,
    s.copyProof ? ask("Report the copy", () => act({ do: "report", sale: s.id }), "Report", "The network takes the cheater's bond and pays those who were cheated from it.", bads) : null)));
  return {
    el,
    update(x) {
      const v = x.island;
      if (!x.ready.island) return;
      show(sellButton, v !== null);
      const key = JSON.stringify(v);
      if (key === last) return;
      last = key;
      if (!v) { put(body, h("p", { class: "quiet" }, "Waiting for the network.")); return; }
      const k = v.keeper, home = v.islands.find((i) => i.id === k?.island);
      put(body,
        ...(v.sales.length ? [h("h2", null, "Payments to you"), sales(v, oops)] : []),
        h("h2", null, "Notes to pay with"), v.notes.length ? h("ul", { class: "locks" }, ...v.notes.map((n) => row(NOTE[n.state],
          n.state === "ready" ? `Until ${fullDate(n.usableUntilMs)}. What nobody claims is back on ${fullDate(n.backMs)}` : n.state === "given" ? `Signed away. If nobody claims it, it is back on ${fullDate(n.backMs)}` : "Taken, or back in your balance", amount(n.amount), false,
          n.state === "ready" ? button("Show to keepers", "quiet", async () => { const m = await call("island_meet", { note: n.id }); dialog("Show to the keepers", (close) => [h("p", null, "Once the keepers know this note, paying with it needs only a short message."), message(m), h("div", { class: "actions" }, button("Done", "primary", close))]); }, oops) : null)))
          : h("p", { class: "quiet" }, "None. Open an island you approved to prepare one."),
        h("h2", null, "Islands you trust"), v.islands.length ? h("ul", { class: "locks" }, ...v.islands.map((i) => row(`Island ${short(i.id)}`,
          `${i.open ? "Open" : `Waiting for keepers, ${count(i.seats.filter((s) => s.taken).length)} of ${KEEPERS} are there`}${i.approved ? "" : ", not approved by you"}`, amount(i.cap), false, button("Open", "plain", () => look(i)))))
          : h("p", { class: "quiet" }, "None yet."),
        h("div", { class: "actions" }, button("Find an island", "plain", find), button("Open a new island", "quiet", found)),
        h("h2", null, "Keeper"),
        ...(k ? [home ? pillars(KEEPERS, home.seats.filter((s) => s.taken).length, NEEDED, `${home.seats.filter((s) => s.taken).length} of ${KEEPERS} keepers in place`) : null,
          h("p", { class: k.slashed ? "problem" : "lead" }, k.slashed ? "This keeper signed two payments of one note and lost its bond." : k.seat === null ? "This computer has a keeper key and no seat yet." : `This computer keeps seat ${k.seat + 1}.`),
          h("p", { class: "quiet" }, `${count(k.notes)} payments signed, ${(k.usedPermille / 10).toFixed(1)}% of its record used.${k.earned && k.earned !== "0" ? ` ${amount(k.earned)} BHRAM earned.` : ""}${k.freeMs ? ` The bond is free on ${fullDate(k.freeMs)}.` : ""}`),
          h("div", { class: "actions" }, button("Copy keeper key", "plain", () => copy(k.key, "Keeper key copied")),
            k.seat === null ? button("Take a seat", "primary", join) : button("Admit someone", "plain", admit),
            k.seat !== null && !k.freeMs ? ask("Leave the seat", () => act({ do: "leave" }), "Leave", "The bond comes back after its waiting time.", oops) : null,
            k.freeMs || (k.earned && k.earned !== "0") ? ask("Take out", () => act({ do: "collect" }), "Take out", "What was earned, and the bond once it is free.", oops) : null)]
          : ctx.settings().platform === "macos" ? [h("p", { class: "quiet" }, "A Mac cannot be a keeper. A keeper has to count its signatures where no backup can turn the count back, and a Mac has no such place. Paying and being paid on an island work here like everywhere else.")]
          : [h("p", { class: "quiet" }, "Is this computer going to stand at the place itself? Then it can be one of the seven. It needs a security chip (TPM 2.0), and cannot be a virtual machine."),
            h("div", { class: "actions" }, button("Make a keeper key", "plain", async () => { await copy(await call("island_key", { fresh: false }), "Keeper key copied"); }, oops))]).filter((n) => n !== null));
    },
  };
}
