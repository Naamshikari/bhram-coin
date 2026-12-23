// Between the wallet and the network: join one, or begin one. Shown until
// this copy belongs to a network; a wallet folder belongs to one only.
import { type NetworkLook, call } from "../api.ts";
import { h, put } from "../dom.ts";
import { fullDate } from "../format.ts";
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
    const seen = async (invitation: string | null): Promise<void> => {
      const n = await call("network_look", { invitation });
      if (n) confirm(n, pw);
    };
    const go = button("Look at it", "primary", async () => {
      if (!area.value.trim()) throw new Error("Paste the invitation first.");
      await seen(area.value);
    }, bad, "Reading");
    const form = h("div", null, h("div", { class: "field" }, h("label", { for: "invitation" }, "Invitation"), area));
    onEnter(form, () => go);
    show("Join a network.", "Ask someone who is already in for an invitation. They find it in BHRAM under Nodes.", bad,
      form,
      h("div", { class: "actions" }, go, button("Open invitation file", "plain", () => seen(null), bad, "Opening"), button("Back", "quiet", first)));
  };

  /** Anybody can start a network and hand out its coins to themselves, so
   * which one it is comes before the yes. */
  const confirm = (n: NetworkLook, pw: ReturnType<typeof ask>): void => {
    const bad = problem();
    const go = button("Join network", n.official === false ? "danger" : "primary", async () => {
      await call("network_join", { invitation: n.invitation, password: pw.read() });
      await ctx.reload();
    }, bad, "Joining");
    const form = h("div", null, pw.el);
    onEnter(form, () => go);
    show(n.official ? "This is the official BHRAM network." : "Is this the network you mean?", "Coins of one network are worth nothing on another, and this copy of BHRAM can join only one.", bad,
      h("dl", { class: "says" }, h("div", { class: "number" }, h("dt", null, "Network number"), h("dd", null, n.number)),
        h("div", null, h("dt", null, "Began"), h("dd", null, fullDate(n.beganMs))),
        h("div", null, h("dt", null, "Founded by"), h("dd", null, n.founders === 1 ? "one validator, who may own all of its first coins" : `${n.founders} validators`))),
      n.official ? null : h("p", { class: n.official === false ? "problem" : "note warn" }, n.official === false ? "This is NOT the official BHRAM network. Join only if you know who runs it and why."
        : "There is no official network yet. Compare all of the number with the person who invited you, by voice or in person."),
      form, h("div", { class: "actions" }, go, button("Back", "quiet", enter)));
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
      "This computer becomes its first validator and approves every payment, so leave it switched on. BHRAM keeps running when you close the window. Invite others under Nodes; seven validators share the work so that no single computer is needed.",
      bad, form, h("div", { class: "actions" }, go, button("Back", "quiet", first)));
  };

  first();
  return { el: frame(body) };
}
