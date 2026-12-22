// Bonded offline cash (docs/OFFLINE.md). Two people, no internet: each
// message is a code on one screen, read by the other. Status words are the
// plan's: Bonded, Settling, Final.
import { type Act, type Handover, type OfflineNote, type OfflineStep, type View, call } from "../api.ts";
import { h, put, s, show, text } from "../dom.ts";
import { CLAIM_MS, SETTLE_MS } from "../times.ts";
import { burnt, plate, seal } from "../engrave.ts";
import { amount, fullDate, short, span, split } from "../format.ts";
import { type Ctx, type Problem, type Screen, amountField, button, copy, dialog, facts, head, onEnter, problem, tabs, terms, unconnected } from "../ui.ts";
import { type Stage, handover } from "../handover.ts";
import { ticker } from "../live.ts";
import { ask, review } from "./payments.ts";

const STATE: Record<OfflineNote["state"], string> = { draft: "ready", bonded: "bonded", settling: "settling", final: "final", refused: "refused" };
const ROLE: Record<OfflineNote["role"], string> = { ready: "Yours to give", given: "Given", received: "Received" };

/** One message to the other device: a picture when it fits, always a text. */
export function message(m: Handover): HTMLElement {
  return h("div", { class: "message" },
    m.size ? h("div", { class: "qr" }, s("svg", { viewBox: `-3 -3 ${m.size + 6} ${m.size + 6}`, role: "img", "aria-label": "Message for the other device", "shape-rendering": "crispEdges" },
      s("path", { d: m.dark }))) : null,
    h("div", { class: "actions" }, button("Copy message", "plain", () => copy(m.text, "Message copied"))));
}

/** The whole exchange in one dialog. The app decides every step; this only
 * shows it and carries messages. */
function exchange(side: "receive" | "give", mine: string): void {
  let over = false;
  const picture = handover(side, mine);
  const at = (stage: Stage, x?: OfflineStep): void => picture.set(stage, x?.with, x?.amount);
  dialog(side === "receive" ? "Accept an offline note" : "Give an offline note", (close) => {
    const bad = problem(), body = h("div", { class: "exchange", "aria-live": "polite" });
    const done = (line: string): void => { over = true; put(body, h("p", { class: "lead" }, line), h("div", { class: "actions" }, button("Done", "primary", close))); };
    const next = (lead: string, out: Handover[]): void => {
      const area = h("textarea", { id: "their-message", rows: "3", spellcheck: "false" });
      put(body, ...(lead ? [h("p", { class: "lead" }, lead)] : []), ...out.map(message),
        h("div", { class: "field" }, h("label", { for: "their-message" }, "Their message"), area),
        h("div", { class: "actions" }, button("Continue", "primary", async () => step(await call("offline_message", { text: area.value })), bad, "Checking")));
    };
    const digits = (d: string | null): HTMLElement | null => d ? h("div", null, h("p", null, "Both screens must show the same number:"), h("p", { class: "digits" }, d)) : null;
    const step = (x: OfflineStep): void => {
      bad.set("");
      switch (x.step) {
        case "joined":
          at("met", x);
          put(body, h("p", { class: "big" }, amount(x.amount ?? ""), h("span", null, " BHRAM")), h("p", null, `They ask for this amount. To ${short(x.with ?? "")}`), digits(x.digits), h("div", { class: "actions" },
            button("Same number, go on", "primary", () => next("Show them this, then take their answer.", x.reply)), button("Stop", "quiet", close)));
          return;
        case "connected": at("met", x); return next("Connected. Take their next message.", x.reply);
        case "offered":
          at("met", x);
          put(body, h("p", { class: "big" }, amount(x.amount ?? ""), h("span", null, " BHRAM")), h("p", null, `From ${short(x.with ?? "")}`), digits(x.digits),
            x.warned ? h("p", { class: "problem", role: "alert" }, "This note has already been found twice. Do not take it.") : null,
            h("p", { class: "note" }, `Be online before ${fullDate(x.claimBeforeMs ?? 0)}, or it is worth nothing.`),
            h("div", { class: "actions" },
              x.warned ? null : button("Same number, accept", "primary", async () => { const m = await call("offline_answer", { yes: true }); at("ready"); next("Show them this. They then hand the note over.", [m]); }, bad),
              button("Refuse", x.warned ? "primary" : "quiet", async () => { const m = await call("offline_answer", { yes: false }); at("refused"); put(body, h("p", { class: "lead" }, "Refused. Nothing was taken."), message(m), h("div", { class: "actions" }, button("Done", "primary", close))); }, bad)));
          return;
        case "accepted":
          at("ready", x);
          put(body, h("p", { class: "lead" }, "They are ready to take it."), h("p", null, "Handing over cannot be undone. Give a note to one person only: a second copy costs you the bond and marks this wallet for good."),
            h("div", { class: "actions" }, button("Hand it over", "primary", async () => { const m = await call("offline_give", {}); at("crossing"); next("Show them this. It is the money.", [m]); }, bad), button("Stop", "quiet", close)));
          return;
        case "received":
          over = true; at("done", x);
          put(body, h("p", { class: "lead" }, `${amount(x.amount ?? "")} BHRAM is yours, bonded.`), h("p", null, "Show them this receipt. BHRAM settles the note by itself when you are online."), ...x.reply.map(message),
            h("div", { class: "actions" }, button("Done", "primary", close)));
          return;
        case "delivered": at("done", x); return done("They have it.");
        case "refused": at("refused"); return done("They did not take it. The note is still yours.");
        case "noted": return next("Take their next message.", x.reply);
      }
    };
    if (side === "receive") {
      const sum = amountField("Amount you are owed");
      const go = button("Make a request", "primary", async () => next("Show them this first.", [await call("offline_invite", { amount: sum.input.value })]), bad);
      put(body, sum.el, h("div", { class: "actions" }, go));
      onEnter(body, () => body.querySelector<HTMLButtonElement>(".btn.primary") ?? go);
    } else next("Take the request from their screen.", []);
    return [picture.el, body, bad.el];
  }, () => { if (!over) void call("offline_stop", {}).catch(() => undefined); });
}

function amountFor(title: string, lead: string, hint: string | undefined, verb: string, act: (a: string) => Act, note: string): void {
  dialog(title, (close) => {
    const bad = problem(), sum = amountField("Amount", hint);
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: act(sum.input.value) });
      close(); review(title, d, verb, note);
    }, bad);
    const form = h("div", null, h("p", null, lead), sum.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

export function offline(ctx: Ctx): Screen {
  const el = h("section", { class: "wide", "aria-label": "Offline" },
    head("Offline", "Pay when neither of you has internet. With internet, send normally: it is final at once.", "offline"),
    tabs("Ways to pay offline", [["offline", "Two people"], ["island", "Island"]], "offline", ctx.go));
  const v = (): View["offline"] => ctx.view().offline;
  const list = h("div"), bad = problem(), body = h("div");
  bad.el.classList.add("free");
  if (ctx.view().ready.offline) el.append(body, bad.el);
  else el.append(unconnected());
  el.append(h("h2", null, "How safe it is"), terms(
    ["The promise", "Every note is backed by a bond of several times its amount. If someone hands the same note to two people, the bond pays them and that wallet is marked for good."],
    ["The limit", "A note can be copied; the bond makes it expensive. Someone who hands out six or more copies made on a computer could still gain. From strangers, take only what you can afford to lose."],
    ["The clock", "A note made on a computer lives for 30 minutes. One from a phone with a security chip keeps its full amount for an hour, then falls to nothing at six hours. Once one of you is online it settles for six hours and is then final."],
    ["What is seen", "Offline notes can be linked to the wallets they passed through. For privacy, use private payments."]));
  let stage = "", last = "", burning: (() => void)[] = [];
  // Paper burns all the time, so its edge moves by itself between two updates.
  const stop = ticker(1000, () => burning.forEach((f) => f()));
  const why = h("p", { class: "note", role: "status" });
  const give = button("Give", "primary", () => exchange("give", ctx.view().wallet.address ?? ""));
  const take = button("Accept", "plain", () => exchange("receive", ctx.view().wallet.address ?? ""));
  const make = button("Prepare a note", "plain", () => { const o = v(); amountFor("Prepare a note", "Do this while you are online, just before you need it.", o ? `Up to ${amount(o.limit)} BHRAM. ${o.bondTimes} times as much of your deposit backs it until it is settled.` : undefined,
    "Prepare", (a) => ({ do: "note", amount: a }), o ? `The note lives for ${span(o.lifeMs)} from now.` : ""); });
  const f = facts([
    ["Deposit not in use", () => `${amount(v()?.free ?? "")} BHRAM`],
    ["Can accept notes until", () => { const o = v(); return !o ? "—" : o.freshUntilMs > Date.now() ? fullDate(o.freshUntilMs) : "Go online first"; }],
  ]);
  const more = (): HTMLElement => h("div", { class: "actions" },
    button("Add to deposit", "plain", () => amountFor("Add to deposit", "A larger deposit backs more notes at once.", undefined, "Add", (a) => ({ do: "deposit", amount: a }), "It stays yours and can be taken out when it backs nothing.")),
    button("Take out", "quiet", () => amountFor("Take out deposit", "Only what backs no note can leave.", undefined, "Take out", (a) => ({ do: "undeposit", amount: a }), "")));
  return {
    el, leave: stop,
    update(x) {
      const o = x.offline;
      if (!x.ready.offline) return;
      const now = !o ? "none" : o.flagged ? "flagged" : !o.opened ? "closed" : !o.registered ? "device" : "open";
      if (now !== stage) {
        stage = now; last = "";
        if (now === "none") put(body, h("p", { class: "quiet" }, "Waiting for the network. Your notes appear when this computer is up to date."));
        else if (now === "flagged") put(body, h("div", { class: "notice" }, h("p", null, "This wallet handed out a copy of a note. It cannot make offline notes any more.")), list);
        else if (now === "closed") put(body, h("p", { class: "quiet" }, "To give a note, first put down a deposit. It backs your notes, stays yours, and you can take it out. New wallets wait seven days after that. Accepting works without a deposit."),
          h("div", { class: "actions" }, button("Put down a deposit", "primary", () => amountFor("Put down a deposit", "It backs the notes you make: five times a note's amount on a computer.", undefined, "Put down", (a) => ({ do: "deposit", amount: a }), "Your seven days start when this is final.")), take), h("h2", null, "Notes"), list);
        else if (now === "device") put(body, h("p", { class: "quiet" }, "Your deposit is in place. Allow this computer to make notes from it."),
          h("div", { class: "actions" }, ask("Allow this computer", () => ({ do: "register" }), "Allow", "Only this computer gets a key for offline notes. Your 24 words stay where they are.", bad), take), h("h2", null, "Notes"), list);
        else put(body, h("div", { class: "actions first" }, give, take, make), why, h("h2", null, "Notes"), list, h("h2", null, "Deposit"), f.el, more());
      }
      if (!o) return;
      const early = o.fromMs > Date.now(), fresh = o.freshUntilMs > Date.now(), ready = o.notes.some((n) => n.role === "ready" && n.state === "draft" && n.usableUntilMs > Date.now());
      show(give, ready); show(make, !early); show(take, fresh); show(why, early || !fresh);
      text(why, !fresh ? "Go online first. This computer has not been up to date for a day, so it could not recognise a known cheat."
        : early ? `You can prepare notes from ${fullDate(o.fromMs)}. New deposits wait seven days.` : "");
      f.update();
      const key = JSON.stringify([o.notes, Math.floor(Date.now() / 60_000)]);
      if (key === last) return;
      last = key; burning = [];
      put(list, o.notes.length ? h("ul", { class: "notes" }, ...o.notes.map((n) => note(n, o.lifeMs, x.wallet.address ?? "", bad, burning)))
        : h("p", { class: "quiet" }, "None."));
    },
  };
}

/** How much of a note is there: what is left of its time, or, while it
 * settles, how far it has become final. 1 = whole. */
function whole(n: OfflineNote, lifeMs: number, now: number): number {
  const part = (t: number): number => Math.min(1, Math.max(0, t));
  if (n.state === "final") return 1;
  if (n.state === "refused") return 0;
  if (n.state === "settling") return n.settlesMs ? part(1 - (n.settlesMs - now) / SETTLE_MS) : 1;
  if (n.role === "ready") return part((n.usableUntilMs - now) / Math.max(1, lifeMs));
  return n.role === "received" ? part((n.claimBeforeMs - now) / CLAIM_MS) : 1;
}

/** One note as an object. It burns from the right while its time runs out;
 * a settling note is engraved outward from the giver's seal until it is final. A note that
 * was given twice shows its copy behind it. */
function note(n: OfflineNote, lifeMs: number, mine: string, bad: Problem, burning: (() => void)[]): HTMLElement {
  const sum = split(n.amount);
  const live = plate(530, 176, n.id + n.amount, 0.8, "live"), gone = plate(530, 176, n.id + n.amount, 0.8, "gone");
  const settling = n.state === "settling" && !n.contested, embers = h("span", { class: "embers", "aria-hidden": "true" }), words = h("p", { class: n.contested ? "bad" : "" });
  // The seal burns with the paper it is printed on.
  const ash = h("span", { class: "ash", "aria-hidden": "true" });
  let at = -1;
  const burn = (): void => {
    const part = whole(n, lifeMs, Date.now());
    text(words, line(n));
    // A hundredth of a percent is less than a pixel.
    if (Math.abs(part - at) < 0.0001) return;
    at = part;
    const fire = burnt(settling ? 1 : part, n.id);
    // Settling spreads out from the giver's seal until it reaches the far corner.
    live.style.clipPath = settling ? `circle(${(14 + 70 * part).toFixed(2)}% at 81% 50%)` : fire.keep;
    ash.style.clipPath = fire.lost;
    put(embers, fire.edge);
  };
  burn(); burning.push(burn);
  const kind = n.contested ? "copied" : n.state === "settling" ? "settling" : n.state;
  return h("li", { class: `bill cash ${kind}` },
    n.contested ? h("span", { class: "copy", "aria-hidden": "true" }) : null, h("span", { class: "paper", "aria-hidden": "true" }), gone, live,
    h("div", { class: "bill-sum" },
      h("p", { class: "big" }, sum.whole, sum.part ? h("span", { class: "part" }, `.${sum.part}`) : null)),
    h("div", { class: "bill-seal" }, seal(n.role === "ready" ? mine : n.with ?? mine)), ash, embers,
    h("div", { class: "bill-words" }, h("div", null, h("strong", null, `${ROLE[n.role]}, ${STATE[n.state]}`), words),
      n.role === "ready" && n.state === "draft" ? ask("Take back", () => ({ do: "settle", id: n.id }), "Take back", "The coins return after the six hours every note waits.", bad) : null));
}

function line(n: OfflineNote): string {
  const until = (t: number): string => span(Math.max(60_000, t - Date.now()));
  // Under an hour every second counts, so it is shown.
  const left = (t: number): string => { const q = Math.max(0, Math.ceil((t - Date.now()) / 1000)); return q < 3600 ? `${Math.floor(q / 60)}:${String(q % 60).padStart(2, "0")}` : until(t); };
  if (n.contested) return "The same note was given to someone else. The bond pays the people it was given to.";
  switch (n.state) {
    case "draft": return n.usableUntilMs > Date.now() ? `Can be given for ${left(n.usableUntilMs)}` : "Too old to give. Take it back.";
    case "bonded": return n.role === "given" ? `To ${short(n.with ?? "")}` : `Be online within ${until(n.claimBeforeMs)} to keep it`;
    case "settling": return n.settlesMs ? `Final in ${until(n.settlesMs)} if no copy turns up` : "Waiting six hours for a copy to turn up";
    case "final": return n.role === "given" ? `To ${short(n.with ?? "")}` : "In your balance";
    case "refused": return "Worth nothing";
  }
}
