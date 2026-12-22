// Between the wallet and the network: join one, or begin one. Shown until
// this copy belongs to a network; a wallet folder belongs to one only.
import { call } from "../api.ts";
import { h, put } from "../dom.ts";
import { type Ctx, type Problem, type Screen, button, field, head, onEnter, problem } from "../ui.ts";
import { frame } from "./start.ts";

/** `known` is the password typed a moment ago while making the wallet. */
export function join(ctx: Ctx, known?: string): Screen {
  const body = h("div");
  const ask = (): { el: HTMLElement | null; read(): string } => {
    if (known !== undefined) return { el: null, read: () => known };
    const f = field("Your password", { type: "password", autocomplete: "current-password" });
    return { el: f.el, read: () => f.input.value };
  };
  const show = (title: string, lead: string, bad: Problem, ...kids: (Node | null)[]): void => {
    put(body, head(title, lead), ...kids, bad.el);
    body.querySelector<HTMLElement>("textarea, input, h1")?.focus();
  };

  const first = (): void => {
    const bad = problem(), said = ctx.view().node.message;
    show("Choose your network.",
      "Every BHRAM network grows from one first block. Join one with an invitation, or begin your own on this computer.", bad,
      h("div", { class: "actions stack" },
        button("I have an invitation", "primary", enter),
        button("Start a new network", "plain", begin),
        button("Lock wallet", "quiet", async () => { await call("wallet_lock", {}); await ctx.reload(); }, bad)));
    if (said) bad.set(said);
  };

  const enter = (): void => {
    const bad = problem(), pw = ask();
    const area = h("textarea", { id: "invitation", rows: "4", spellcheck: "false", autocapitalize: "none", autocomplete: "off" });
    const go = button("Join network", "primary", async () => {
      if (!area.value.trim()) throw new Error("Paste the invitation first.");
      await call("network_join", { invitation: area.value, password: pw.read() });
      await ctx.reload();
    }, bad, "Joining");
    const file = button("Open invitation file", "plain", async () => {
      if (await call("network_choose", { password: pw.read() })) await ctx.reload();
    }, bad, "Opening");
    const form = h("div", null, h("div", { class: "field" }, h("label", { for: "invitation" }, "Invitation"), area), pw.el);
    onEnter(form, () => go);
    show("Join a network.", "Ask someone who is already in for an invitation. They find it in BHRAM under Network.", bad,
      form,
      h("div", { class: "actions" }, go, file, button("Back", "quiet", first)));
  };

  const begin = (): void => {
    const bad = problem(), pw = ask();
    const go = button("Start network", "primary", async () => {
      await call("network_start", { password: pw.read() });
      await ctx.reload();
    }, bad, "Making the first block");
    const form = h("div", null, pw.el);
    onEnter(form, () => go);
    show("Start a new network.",
      "This computer becomes its first validator and approves every payment, so leave it switched on. BHRAM keeps running when you close the window. Invite others under Network; seven validators share the work so that no single computer is needed.",
      bad, form, h("div", { class: "actions" }, go, button("Back", "quiet", first)));
  };

  first();
  return { el: frame(body) };
}
