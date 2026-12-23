// First run, unlock and restore. Nothing is saved until the words have
// been written down and checked, so closing the window loses nothing.
import { call } from "../api.ts";
import { fullDate, short } from "../format.ts";
import { lockSign } from "../warnings.ts";
import { edge, h, put, show, text } from "../dom.ts";
import { type Ctx, type Screen, button, dialog, field, head, onEnter, problem, say } from "../ui.ts";

export function frame(...kids: (Node | null)[]): HTMLElement {
  const ring = edge(320, 120, "");
  ring.set(1);
  ring.el.setAttribute("aria-hidden", "true");
  return h("div", { class: "start" },
    h("div", { class: "coin", "aria-hidden": "true" }, ring.el, h("img", { src: "coin.webp", alt: "" })),
    h("main", { class: "start-body" }, ...kids));
}

const RULE = "Four or more words that have nothing to do with each other are good. It protects the wallet on this computer only and cannot be reset.";

/** While words are on the screen: no picture of the window, and an end after
 * two minutes. The returned function takes the guard away again. */
export function guardWords(end: () => void): () => void {
  void call("words_shown", { on: true }).catch(() => undefined);
  const timer = window.setTimeout(end, 120_000);
  return () => { window.clearTimeout(timer); void call("words_shown", { on: false }).catch(() => undefined); };
}

function passwordPair(): { els: HTMLElement[]; read(): string } {
  const a = field("Password", { type: "password", autocomplete: "new-password" }, RULE);
  const b = field("Password again", { type: "password", autocomplete: "new-password" });
  return {
    els: [a.el, b.el],
    read() {
      if (a.input.value !== b.input.value) throw new Error("The two passwords are different.");
      return a.input.value;
    },
  };
}

export function welcome(ctx: Ctx): Screen {
  const body = h("div");
  const el = frame(body);
  let done = (): void => undefined;

  const step = (title: string, lead: string, n: string, ...kids: Node[]): void => {
    put(body, h("p", { class: "step" }, n), head(title, lead), ...kids);
    body.querySelector<HTMLElement>("h1")?.focus();
    el.scrollTop = 0;
  };

  const first = (): void => {
    put(body, head("Money you hold yourself.",
      "Your coins live on this computer, behind 24 words only you know. No account, no company, nobody to ask."),
    h("div", { class: "actions stack" },
      button("Create a wallet", "primary", words, bad),
      button("I already have a wallet", "plain", restore)),
    bad.el);
  };
  const bad = problem();

  async function words(): Promise<void> {
    const w = await call("wallet_words", {});
    showWords(w.words, w.ask);
  }
  const showWords = (list: string[], ask: number[]): void => {
    done();
    done = guardWords(() => check(list, ask));
    step("Write down these 24 words.",
      "On paper, in this order. They are your wallet: whoever has them has your coins, and nobody can replace them if they are lost.",
      "Step 1 of 3",
      h("ol", { class: "words" }, ...list.map((w) => h("li", null, w))),
      h("div", { class: "actions" },
        button("I have written them down", "primary", () => check(list, ask)),
        button("Cancel", "quiet", async () => { await call("wallet_cancel", {}); done(); first(); })));
  };

  const check = (list: string[], ask: number[]): void => {
    done();
    const p = problem();
    const fields = ask.map((i) => field(`Word ${i + 1}`, { autocapitalize: "none" }));
    const next = button("Continue", "primary", async () => {
      await call("wallet_check", { answers: fields.map((f) => f.input.value) });
      password();
    }, p);
    const form = h("div", { class: "trio" }, ...fields.map((f) => f.el));
    onEnter(form, () => next);
    step("Check your paper.", "Type these three words from what you wrote, not from memory.", "Step 2 of 3",
      form, p.el,
      h("div", { class: "actions" }, next, button("Show the words again", "quiet", () => showWords(list, ask))));
    fields[0]?.input.focus();
  };

  const password = (): void => {
    const p = problem(), pair = passwordPair();
    const go = button("Create wallet", "primary", async () => {
      const typed = pair.read();
      await call("wallet_create", { password: typed });
      ready(typed);
    }, p, "Protecting your wallet");
    const form = h("div", null, ...pair.els);
    onEnter(form, () => go);
    step("Choose a password.", "You type it each time you open BHRAM on this computer.", "Step 3 of 3",
      form, p.el, h("div", { class: "actions" }, go));
    form.querySelector("input")?.focus();
  };

  const ready = (typed: string): void => {
    put(body, head("Your wallet is ready.",
      "Keep the paper somewhere safe and dry. If you want extra safety, split the words into parts so that no single place holds all of them."),
    h("div", { class: "actions stack" },
      button("Open wallet", "primary", () => ctx.reload(typed)),
      button("Make a split backup", "plain", () => splitDialog())));
  };

  const restore = (): void => put(body, ...restoreForm(ctx, first));

  first();
  return { el, leave: () => done() };
}

function restoreForm(ctx: Ctx, back: () => void): Node[] {
  const p = problem(), pair = passwordPair();
  const area = h("textarea", { id: "restore-words", rows: "4", spellcheck: "false", autocapitalize: "none", autocomplete: "off" });
  const label = h("label", { for: "restore-words" });
  const seen = h("p", { class: "hint" });
  let parts = false;
  const tally = (): void => {
    const n = area.value.trim().split(/\s+/).filter(Boolean).length;
    text(seen, parts ? "One part on each line." : `${n} of 24 words`);
  };
  const setKind = (p2: boolean): void => {
    parts = p2;
    text(label, parts ? "Your parts" : "Your 24 words");
    text(swap, parts ? "I have 24 words" : "I have split parts");
    tally();
  };
  area.addEventListener("input", tally);
  const swap = h("button", { type: "button", class: "link", onclick: () => { setKind(!parts); area.focus(); } });
  const file = h("button", { type: "button", class: "link", onclick: () => importDialog(ctx) }, "I have a backup file");
  setKind(false);
  const go = button("Restore wallet", "primary", async () => {
    const password = pair.read();
    if (parts) {
      await call("wallet_join", { parts: area.value.split("\n").map((l) => l.trim()).filter(Boolean), password });
    } else {
      await call("wallet_restore", { words: area.value, password });
    }
    area.value = "";
    await ctx.reload(password);
  }, p, "Restoring");
  const form = h("div", null, h("div", { class: "field" }, label, area, seen), h("p", { class: "links" }, swap, file), ...pair.els);
  onEnter(form, () => go);
  queueMicrotask(() => area.focus());
  return [head("Restore your wallet.", "The same words always open the same wallet, on any computer."),
    form, p.el, h("div", { class: "actions" }, go, button("Back", "quiet", back))];
}

function importDialog(ctx: Ctx): void {
  dialog("Open a backup file", (close) => {
    const p = problem();
    const pw = field("Password of the backup", { type: "password", autocomplete: "current-password" });
    const next = field("New password for this computer", { type: "password", autocomplete: "new-password" }, "Leave it empty to keep that of the backup.");
    const go = button("Choose file", "primary", async () => {
      if (await call("wallet_import", { password: pw.input.value, next: next.input.value || null })) { close(); await ctx.reload(next.input.value || pw.input.value); }
    }, p, "Opening");
    onEnter(pw.el, () => go);
    return [h("p", null, "A file you saved from Settings with “Save copy”."), pw.el, next.el, p.el, h("div", { class: "actions" }, go)];
  });
}

export function backupDialog(): void {
  dialog("Encrypted copy", (close) => {
    const p = problem();
    const pw = field("Password", { type: "password", autocomplete: "current-password" });
    const go = button("Save copy", "primary", async () => {
      if (await call("wallet_backup", { password: pw.input.value })) { close(); say("Copy saved"); }
    }, p, "Preparing");
    onEnter(pw.el, () => go);
    return [h("p", null, "The copy holds your wallet and its payment history. It opens only with the password you use today, even if you change it later."),
      pw.el, p.el, h("div", { class: "actions" }, go)];
  });
}

export function unlock(ctx: Ctx): Screen {
  const body = h("div");
  const el = frame(body);
  const warn = h("p", { class: "problem", role: "alert" });
  const locked = (): void => {
    const p = problem();
    const pw = field("Password", { type: "password", autocomplete: "current-password" });
    const go = button("Unlock", "primary", async () => {
      try { await call("wallet_unlock", { password: pw.input.value }); }
      catch (e) { pw.input.select(); throw e; }
      const typed = pw.input.value;
      pw.input.value = "";
      await ctx.reload(typed);
    }, p, "Unlocking");
    onEnter(pw.el, () => go);
    put(body, head("Welcome back."), warn, pw.el, p.el,
      h("div", { class: "actions" }, go, button("Use my 24 words instead", "quiet", () => {
        put(body, ...restoreForm(ctx, locked),
          h("p", { class: "note" }, "The locked wallet stays on this computer, set aside with today's date. You can go back to it from the first screen while BHRAM is locked."));
      })));
    for (const o of ctx.view().wallet.others) body.append(h("div", { class: "row" }, h("div", null, h("strong", { title: o.address }, short(o.address)), h("p", { class: "hint" }, `Set aside ${fullDate(o.atMs)}. What it was paid without internet runs out if it is not opened in time.`)),
      button("Use this one", "plain", async () => { await call("wallet_switch", { name: o.name }); await ctx.reload(); }, p)));
    queueMicrotask(() => pw.input.focus());
  };
  locked();
  return { el, update(v) { text(warn, lockSign(v)); show(warn, v.lockWarning !== null); } };
}

/** Split the words into parts. Used after creating and from Settings. */
export function splitDialog(): void {
  let done = (): void => undefined;
  dialog("Split backup", (close) => {
    const p = problem();
    const pw = field("Password", { type: "password", autocomplete: "current-password" });
    const choice = h("select", { id: "split-kind" },
      h("option", { value: "2-3" }, "3 parts, any 2 bring it back"),
      h("option", { value: "3-5" }, "5 parts, any 3 bring it back"));
    const out = h("div");
    const go = button("Make parts", "primary", async () => {
      const [need, total] = choice.value.split("-").map(Number) as [number, number];
      const parts = await call("wallet_split", { password: pw.input.value, need, total });
      pw.input.value = "";
      show(form, false);
      done = guardWords(close);
      put(out, h("p", null, `Write each part on its own paper and keep them in different places. Any ${need} of them bring the wallet back; ${need - 1 === 1 ? "one alone reveals" : `${need - 1} together reveal`} nothing.`),
        h("ol", { class: "parts" }, ...parts.map((x, i) => h("li", null, h("strong", null, `Part ${i + 1}`), h("p", null, x)))),
        h("div", { class: "actions" }, button("Done", "primary", close)));
    }, p, "Splitting");
    const form = h("div", null,
      h("p", null, "Your 24 words, cut into parts. A thief with one part has nothing, and losing one part loses nothing."),
      h("div", { class: "field" }, h("label", { for: "split-kind" }, "How many"), choice), pw.el, p.el,
      h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form, out];
  }, () => done());
}

export function revealDialog(): void {
  let done = (): void => undefined;
  dialog("Your 24 words", (close) => {
    const p = problem();
    const pw = field("Password", { type: "password", autocomplete: "current-password" });
    const out = h("div");
    const go = button("Show words", "primary", async () => {
      const words = await call("wallet_reveal", { password: pw.input.value });
      pw.input.value = "";
      show(form, false);
      put(out, h("ol", { class: "words" }, ...words.map((w) => h("li", null, w))),
        h("p", { class: "note" }, "This closes by itself after two minutes."),
        h("div", { class: "actions" }, button("Done", "primary", close)));
      done = guardWords(close);
    }, p, "Checking");
    const form = h("div", null, h("p", null, "Make sure nobody can see your screen. Never type these words into a website or send them to anyone."),
      pw.el, p.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form, out];
  }, () => done());
}

export function passwordDialog(): void {
  dialog("Change password", (close) => {
    const p = problem(), pair = passwordPair();
    const old = field("Current password", { type: "password", autocomplete: "current-password" });
    const go = button("Change password", "primary", async () => {
      await call("wallet_password", { old: old.input.value, new: pair.read() });
      put(form, h("p", { class: "lead" }, "The password is changed."), h("p", null, "Copies you saved before still open with the old one. If somebody else knew it, that is not enough: they may have such a copy. Then make a new wallet with new words and send your coins there."),
        h("div", { class: "actions" }, button("Done", "primary", close)));
    }, p, "Changing");
    const form = h("div", null, old.el, ...pair.els, p.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

