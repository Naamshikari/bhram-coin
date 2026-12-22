import { type View, call } from "../api.ts";
import { h, show, text } from "../dom.ts";
import { amount, count, fullDate } from "../format.ts";
import { type Ctx, type Screen, amountField, button, dialog, facts, head, onEnter, problem, say } from "../ui.ts";

function amountDialog(title: string, lead: string, verb: string, run: (amount: string) => Promise<unknown>): void {
  dialog(title, (close) => {
    const bad = problem(), sum = amountField("Amount");
    const go = button(verb, "primary", async () => {
      await run(sum.input.value); close(); say("Waiting for approval");
    }, bad, "Signing");
    const form = h("div", null, h("p", null, lead), sum.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

export function earn(ctx: Ctx): Screen {
  const v = (): View => ctx.view();
  const staked = h("p", { class: "balance second" });
  const leaving = h("p", { class: "under" });
  const running = h("p", { class: "note" });
  const f = facts([
    ["Earned so far", () => v().earn?.earned ? `${amount(v().earn?.earned ?? "")} BHRAM` : "—"],
    ["Next round ends", () => v().earn?.epochEndsMs ? fullDate(v().earn?.epochEndsMs ?? 0) : "—"],
  ]);
  const out = button("Unstake", "plain", () => amountDialog("Unstake",
    "Unstaked coins return to your balance after the network's waiting time.", "Unstake",
    (a) => call("unstake", { amount: a })));
  return {
    el: h("section", { "aria-label": "Stake and earn" },
      head("Stake and earn", "Set coins aside and keep this computer online. A fifth of each round's new coins is shared among stakers whose computers can prove they hold the network's history."),
      h("h2", { class: "small" }, "Staked"), staked, leaving,
      h("div", { class: "actions" }, button("Stake", "primary", () => amountDialog("Stake",
        "Staked coins cannot be sent until you unstake them. They are never taken away.", "Stake",
        (a) => call("stake", { amount: a }))), out),
      running, f.el,
      h("div", { class: "aside" }, h("div", null, h("h2", null, "Run a validator"),
        h("p", null, "Validators approve payments. It pays more, needs a computer that is always on, and puts a bond at risk.")),
      button("Learn more", "plain", () => ctx.go("validator")))),
    update(x) {
      text(staked, x.earn ? `${amount(x.earn.staked)} BHRAM` : "—");
      text(leaving, x.earn?.leaving ? `${amount(x.earn.leaving.amount)} returning${x.earn.leaving.readyMs ? `, ready ${fullDate(x.earn.leaving.readyMs)}` : ""}` : "");
      show(out, x.earn !== null && x.earn.staked !== "0");
      text(running, x.node.helping && x.node.phase === "synced"
        ? "This computer is online and counted."
        : x.node.helping ? "This computer is not up to date yet, so it is not counted."
          : "You earn only while “Help run the network” is on. It is off.");
      f.update();
    },
  };
}

export function validator(ctx: Ctx): Screen {
  const v = (): View => ctx.view();
  const status = h("p", { class: "note", role: "status" });
  const bad = problem();
  const join = button("Post a bond", "primary", () => {
    const val = v().validator;
    dialog("Post a bond", (close) => {
      const p = problem(), sum = amountField("Bond", val ? `At least ${amount(val.minBond)} BHRAM.` : undefined);
      const sure = h("input", { type: "checkbox", id: "sure" });
      const go = button("Post bond", "danger", async () => {
        if (!sure.checked) throw new Error("Tick the box if you accept the risk.");
        await call("bond", { amount: sum.input.value }); close(); say("Waiting for approval");
      }, p, "Signing");
      return [sum.el, h("div", { class: "tick" }, sure,
        h("label", { for: "sure" }, "I will not run this wallet as a validator on two computers. I know that doing so costs me the bond.")),
      p.el, h("div", { class: "actions" }, go)];
    });
  });
  const leave = button("Stop validating", "plain", async () => { await call("unbond", {}); }, bad, "Signing");
  const days = (): string => {
    const d = v().validator?.unbondDays;
    return d ? `The bond comes back ${count(d)} ${d === 1 ? "day" : "days"} after you stop.` : "The bond comes back only after a waiting time.";
  };
  const wait = h("p");
  return {
    el: h("section", { class: "narrow", "aria-label": "Run a validator" }, head("Run a validator",
      "Validators take turns proposing blocks and approve every payment together."),
    h("dl", { class: "terms" },
      h("div", null, h("dt", null, "The bond"), h("dd", null, h("p", null, "You lock coins as a promise to follow the rules. You cannot spend them while you validate."), wait)),
      h("div", null, h("dt", null, "The risk"), h("dd", null, h("p", null, "If your validator approves two different versions of the same block, the network destroys the bond. This happens by accident when the same wallet runs on two computers. The rest of your balance is never touched."))),
      h("div", null, h("dt", null, "Being online"), h("dd", null, h("p", null, "Your computer must stay on, awake and connected. While it is off you earn nothing, and if a third of all validators are off, nobody's payments are approved."))),
      h("div", null, h("dt", null, "The reward"), h("dd", null, h("p", null, "Validators share 80% of each round's new coins and 40% of fees, by how many approvals they signed. On this test network the coins have no value.")))),
    status, bad.el, h("div", { class: "actions" }, join, leave, button("Back", "quiet", () => ctx.go("earn")))),
    update(x) {
      const val = x.validator;
      text(wait, days());
      show(join, val?.state === "no");
      show(leave, val?.state === "active" || val?.state === "joining");
      text(status, !val ? "The network's validator rules are not known yet. Wait until this computer is up to date."
        : val.state === "active" ? `You are a validator with a bond of ${amount(val.bond)} BHRAM.`
          : val.state === "joining" ? "Your bond is posted. You start with the next round."
            : val.state === "leaving" ? `Your bond of ${amount(val.bond)} BHRAM is returning${val.readyMs ? `, ready ${fullDate(val.readyMs)}` : ""}.` : "");
    },
  };
}
