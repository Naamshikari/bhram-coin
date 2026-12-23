import { type View, call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { amount, split } from "../format.ts";
import { dial } from "../dial.ts";
import { type Ctx, type Screen, button, problem } from "../ui.ts";
import { list } from "./payments.ts";
import { purse } from "./firstsafe.ts";
import { waits } from "./pocket.ts";
import { stopped } from "./rules.ts";

export function home(ctx: Ctx): Screen {
  const whole = h("span"), part = h("span", { class: "part" });
  const unit = h("span", { class: "unit" }, "BHRAM");
  const sum = h("p", { class: "balance" }, whole, part, unit);
  const held = h("p", { class: "under" });
  const face = dial();
  const notice = h("div", { class: "notice", role: "status" });
  const bad = problem();
  const test = button("Get first coins", "plain", async () => { await call("faucet", {}); }, bad, "Asking");
  const nothing = h("div", { class: "empty" },
    h("p", null, "Nothing here yet. Share your address to be paid."), h("div", { class: "actions" }, test), bad.el);
  const pays = list(nothing);
  const halted = stopped(() => ctx.go("node")), waiting = waits(), kept = purse(ctx);
  const all = button("See all", "quiet", () => ctx.go("history"));

  const el = h("section", { class: "wide", "aria-label": "Core" },
    h("div", { class: "hero" },
      h("div", { class: "home-money" }, h("h1", { class: "small", tabindex: "-1" }, "Balance"), sum, held, kept.el,
        h("div", { class: "actions" },
          button("Send", "primary", () => ctx.go("send")),
          button("Receive", "plain", () => ctx.go("receive")))),
      face.el),
    h("div", { class: "home-list" }, notice, halted.el, waiting.el,
        h("div", { class: "title-row" }, h("h2", null, "Recent payments"), all),
        pays.el));

  let noticeKey = "";
  const setNotice = (v: View): void => {
    const p = v.node.phase;
    const key = `${p}|${v.node.message ?? ""}|${v.balance === null}`;
    if (key === noticeKey) return;
    noticeKey = key;
    show(notice, true);
    if (p === "failed") {
      put(notice, h("p", null, v.node.message ?? "BHRAM stopped following the network."),
        button("Try again", "plain", async () => { await call("node_retry", {}); }));
    } else if (p === "alone") {
      put(notice, h("p", null, `${v.node.message ?? "Not connected to anyone."} Your balance is what this computer last checked, and payments wait until it is connected.`),
        button("Fix connection", "plain", () => ctx.go("node")));
    } else if (p === "syncing" || (p === "looking" && v.balance !== null)) {
      put(notice, h("p", null, p === "syncing"
        ? "Checking the network's history. The balance can still change until this is done."
        : `${v.node.message ?? "Looking for other computers."} The balance is from the last time this computer was connected.`));
    } else if (p === "stalled") {
      put(notice, h("p", null, "Too few validators are online to approve payments. Yours will go through when enough of them are back."));
    } else show(notice, false);
  };

  return {
    el,
    leave: () => { face.stop(); waiting.stop(); },
    update(v) {
      const b = v.balance ? split(v.balance.spendable) : null;
      text(whole, b ? b.whole : "Not checked yet");
      sum.classList.toggle("none", !b); sum.classList.toggle("long", (b?.whole.length ?? 0) > 6); show(unit, b !== null);
      text(part, b?.part ? `.${b.part}` : "");
      text(held, v.balance && v.balance.held !== "0" ? `${amount(v.balance.held)} held by payments waiting for approval` : "");
      face.set(v.node);
      setNotice(v); halted.set(v); waiting.set(v); kept.set(v);
      show(test, v.faucet && v.node.phase === "synced");
      pays.set(v.payments.slice(0, 6));
      show(all, v.payments.length > 0);
    },
  };
}
