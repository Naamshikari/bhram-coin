import { call } from "../api.ts";
import { h, put, s } from "../dom.ts";
import { seal } from "../engrave.ts";
import { type Ctx, type Screen, amountField, button, copy, head, problem } from "../ui.ts";
import { addressBlock } from "./payments.ts";

export function receive(ctx: Ctx): Screen {
  // Into the vault, if there is one: a thief finds nothing outside of it.
  const safe = ctx.view().pocket?.address ?? null, address = safe ?? ctx.view().wallet.address ?? "";
  const code = h("div", { class: "qr" });
  const bad = problem();
  const want = amountField("Ask for an amount (optional)");
  let uri = "";
  let turn = 0;
  const draw = async (): Promise<void> => {
    const mine = ++turn;
    try {
      const c = await call("receive_code", { amount: want.input.value });
      if (mine !== turn) return;
      bad.set(""); uri = c.uri;
      put(code, s("svg", { viewBox: `-3 -3 ${c.size + 6} ${c.size + 6}`, role: "img",
        "aria-label": "Payment code to scan with a phone", "shape-rendering": "crispEdges" },
      s("path", { d: c.dark })));
    } catch (e) { if (mine === turn) bad.set(e instanceof Error ? e.message : String(e)); }
  };
  let wait = 0;
  want.input.addEventListener("input", () => { window.clearTimeout(wait); wait = window.setTimeout(() => void draw(), 200); });
  void draw();
  return {
    el: h("section", { "aria-label": "Receive" }, head("Receive", "Anyone can pay this address. It is safe to share, but every payment to it is public.", "receive"),
      h("div", { class: "receive" }, code,
        h("div", null, h("div", { class: "own" }, h("div", null, h("h2", { class: "small" }, safe ? "Your vault's address" : "Your address"), addressBlock(address)), h("div", { class: "own-seal" }, seal(address))),
          h("div", { class: "actions" }, button("Copy address", "primary", () => copy(address, "Address copied"))),
          ctx.view().official === false ? h("p", { class: "problem" }, "This copy is NOT on the official BHRAM network. Coins you receive here are worth nothing there.") : null,
          h("p", { class: "hint" }, `On the network ${ctx.view().networkNumber ?? ""}`), want.el, bad.el,
          h("div", { class: "actions" }, button("Copy payment link", "plain", () => copy(uri, "Payment link copied")))))),
    leave: () => window.clearTimeout(wait),
  };
}
