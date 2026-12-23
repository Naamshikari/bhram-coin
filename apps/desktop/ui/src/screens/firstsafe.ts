// The first start of the vault: a pocket for the day, and everything else
// behind a second set of 24 words that never stay on this computer.
import { type View, call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { amount } from "../format.ts";
import { type Ctx, amountField, button, dialog, field, onEnter, problem, say } from "../ui.ts";
import { addressBlock, review } from "./payments.ts";
import { guardWords } from "./start.ts";

const LIMIT = "50";

/** `done` is called once it is on its way to the network. */
export function startSafe(done: () => void): void {
  let limit = LIMIT, closed = false, unguard = (): void => undefined;
  dialog("Start your vault", (close) => {
    const body = h("div", { "aria-live": "polite" }), step = (n: number, title: string, ...kids: (Node | null)[]): void => {
      unguard(); unguard = () => undefined;
      put(body, h("p", { class: "step" }, `Step ${n} of 4`), h("h3", { class: "lead", tabindex: "-1" }, title), ...kids);
      (body.querySelector<HTMLElement>("input") ?? body.querySelector<HTMLElement>("h3"))?.focus({ preventScroll: true });
    };
    const go = (...b: (HTMLElement | null)[]): HTMLElement => h("div", { class: "actions" }, ...b);

    const day = (): void => {
      const bad = problem(), sum = amountField("Your pocket", "It leaves at once, whenever you pay. Everything above it waits 24 hours, and you can stop it.");
      sum.input.value = limit;
      const next = button("Continue", "primary", () => { if (!/^\d+([.,]\d{1,6})?$/.test(sum.input.value.trim())) { bad.set("Type an amount, for example 50."); return; } limit = sum.input.value.trim(); second(); });
      onEnter(sum.el, () => next);
      step(1, "How much do you spend on a normal day?", sum.el, bad.el, go(next, button("Not now", "quiet", close)));
    };
    const second = (): void => step(2, "Who can bring everything back?",
      h("p", null, "The vault needs a second key, kept away from this computer. It can say no to a thief who has this one. It can never be changed later."),
      h("ul", { class: "locks choices" },
        h("li", null, h("div", null, h("strong", null, "Paper"), h("p", null, "24 new words, written down and kept in another place.")), button("Make the words", "primary", words, wrong)),
        h("li", null, h("div", null, h("strong", null, "My other device, or a person I trust"), h("p", null, "The address of a wallet there.")), button("Use an address", "plain", address))),
      wrong.el, go(button("Back", "quiet", day)));
    const wrong = problem();

    const words = async (): Promise<void> => { const w = await call("safe_words", {}); paper(w.words, w.ask); };
    const paper = (list: string[], asked: number[]): void => {
      step(3, "Write down these 24 words.", h("p", null, "They are not the words of this wallet. Keep them apart from those. BHRAM shows them now and never again."),
        h("ol", { class: "words" }, ...list.map((w) => h("li", null, w))), go(button("I have written them down", "primary", () => check(list, asked)), button("Back", "quiet", second)));
      unguard = guardWords(() => { if (!closed) check(list, asked); });
    };
    const check = (list: string[], asked: number[]): void => {
      const bad = problem(), all = asked.map((i) => field(`Word ${i + 1}`, { autocapitalize: "none" }));
      const next = button("Continue", "primary", async () => heir(await call("safe_words_check", { answers: all.map((f) => f.input.value) })), bad);
      const form = h("div", { class: "trio" }, ...all.map((f) => f.el));
      onEnter(form, () => next);
      step(3, "Check your paper.", h("p", null, "Type these three words from what you wrote."), form, bad.el, go(next, button("Show the words again", "quiet", () => paper(list, asked))));
    };
    const address = (): void => {
      const bad = problem(), to = field("Recovery address", { placeholder: "bhr1…", class: "address-in" }, "Ask for it in person, or read it from your own other device.");
      const next = button("Continue", "primary", () => { if (!to.input.value.trim()) { bad.set("Type an address first."); return; } heir(to.input.value.trim()); });
      onEnter(to.el, () => next);
      step(3, "Where is the second key?", to.el, bad.el, go(next, button("Back", "quiet", second)));
    };
    const heir = (recovery: string): void => {
      const bad = problem(), who = field("Your heir", { placeholder: "Nobody", class: "address-in" }, "If you sign nothing for a whole year, this address can ask for the vault and gets it 30 days later. You can name or change it at any time.");
      const next = button("Review", "primary", async () => {
        const d = await call("prepare", { act: { do: "safestart", recovery, limit, heir: who.input.value.trim() } });
        close(); review(d, "Start the vault", () => { say("Your vault is on its way"); done(); });
      }, bad);
      onEnter(who.el, () => next);
      step(4, "Who gets it if you fall silent?", h("p", null, "Your recovery address"), addressBlock(recovery), who.el, bad.el, go(next));
    };
    day();
    return [body];
  }, () => { closed = true; unguard(); });
}

/** On Core: how the coins are divided, or that they are not yet. */
export function purse(ctx: Ctx): { el: HTMLElement; set(v: View): void } {
  const parts = h("p", { class: "under" }), reach = h("p", { class: "note" }), start = h("div", { class: "notice" }), el = h("div", null, parts, reach);
  let shown = "";
  return { el: h("div", null, el, start), set(v) {
    const p = v.pocket, s = p?.vault ? v.safes.find((x) => x.id === p.vault) : undefined;
    show(el, p !== null && s !== undefined);
    text(parts, p && s ? `${amount(p.left)} BHRAM left in your pocket today. ${amount(s.amount)} in the vault.` : "");
    text(reach, p && s ? `Somebody with this computer and its key can take at most ${amount(p.reach)} BHRAM now.` : "");
    const key = p && !p.vault && v.ready.safe ? (p.first === "0" ? "soon" : p.first) : "";
    show(start, key !== "" && key !== "soon");
    if (key === shown) return;
    shown = key;
    put(start, h("p", null, "Your vault is not started. Until then a thief who has this computer and its key can take everything."), button("Start your vault", "plain", () => startSafe(() => ctx.go("safe"))));
  } };
}
