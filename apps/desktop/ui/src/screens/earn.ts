import { type Act, type View, call } from "../api.ts";
import { h, put, show, text } from "../dom.ts";
import { amount, fullDate, span, split } from "../format.ts";
import { drums } from "../figures.ts";
import { type Ctx, type Screen, amountField, button, dialog, facts, field, head, onEnter, problem, say } from "../ui.ts";
import { dutyPart } from "./duty.ts";
import { ask, review } from "./payments.ts";
import { bondLine, lockWeights } from "../warnings.ts";

function amountDialog(title: string, lead: string, verb: string, act: (amount: string) => Act, note?: string): void {
  dialog(title, (close) => {
    const bad = problem(), sum = amountField("Amount");
    const go = button("Review", "primary", async () => {
      const d = await call("prepare", { act: act(sum.input.value) });
      close(); review(title, d, verb, note);
    }, bad);
    const form = h("div", null, h("p", null, lead), sum.el, bad.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  });
}

export function earn(ctx: Ctx): Screen {
  const v = (): View => ctx.view();
  const whole = h("span"), part = h("span", { class: "part" }), column = h("div", { class: "column" });
  const mine = h("div");
  const bad = problem(), duty = dutyPart(ctx.view);
  bad.el.classList.add("free");
  let last = "";
  const running = h("p", { class: "under" });
  const f = facts([
    ["Earned so far", () => v().earn?.earned ? `${amount(v().earn?.earned ?? "")} BHRAM` : "—"],
    ["Next round ends", () => v().earn?.epochEndsMs ? fullDate(v().earn?.epochEndsMs ?? 0) : "—"],
  ]);
  return {
    el: h("section", { class: "wide", "aria-label": "Staking" },
      head("Staking", "Set coins aside and keep this computer online. A fifth of each round's new coins is shared among stakers whose computers can prove they hold the network's history.", "earn"),
      h("div", { class: "hero vault" }, h("div", null, h("h2", { class: "small" }, "Staked"),
        h("p", { class: "balance" }, whole, part, h("span", { class: "unit" }, "BHRAM")), running,
      h("div", { class: "actions" }, button("Stake", "primary", () => amountDialog("Stake",
        "Staked coins cannot be sent until you unstake them. They are never taken away.", "Stake",
        (a) => ({ do: "stake", amount: a })))),
      mine, bad.el), column), f.el, duty.el,
      h("div", { class: "aside" }, h("div", null, h("h2", null, "Run a validator"),
        h("p", null, "Validators approve payments. It pays more, needs a computer that is always on, and puts a bond at risk.")),
      button("Learn more", "plain", () => ctx.go("validator")))),
    update(x) {
      const b = x.earn ? split(x.earn.staked) : null;
      text(whole, b ? b.whole : "—"); text(part, b?.part ? `.${b.part}` : "");
      const key = JSON.stringify([x.earn?.stakes, x.earn?.leaving]);
      if (key !== last && x.earn) {
        last = key;
        put(column, drums(x.earn.stakes.map((k) => Number(k.amount)), x.earn.leaving.map((k) => Number(k.amount))));
        put(mine, h("ul", { class: "locks" },
          ...x.earn.stakes.map((k) => h("li", null, h("div", null, h("strong", null, "Staked")), h("span", { class: "sum" }, amount(k.amount)),
            ask("Unstake", () => ({ do: "unstake", position: k.id }), "Unstake", "The coins come back after the network's waiting time and earn nothing until then.", bad))),
          ...x.earn.leaving.map((k) => h("li", null, h("div", null, h("strong", null, "Coming back"),
            h("p", null, k.ready ? "Ready" : k.readyMs ? `Ready ${fullDate(k.readyMs)}` : "Waiting")), h("span", { class: "sum" }, amount(k.amount)),
          k.ready ? ask("Return to balance", () => ({ do: "withdraw", position: k.id }), "Return", "The coins become spendable again.", bad) : null))));
      }
      text(running, x.node.helping && x.node.phase === "synced"
        ? "This computer is online and counted."
        : x.node.helping ? "This computer is not up to date yet, so it is not counted."
          : "You earn only while “Help run the network” is on. It is off.");
      f.update(); duty.set(x);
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
      const least = val && val.state === "no" ? `At least ${amount(val.minBond)} BHRAM.` : "This is added to your bond.";
      const p = problem(), sum = amountField("Bond", val ? least : undefined);
      const sure = h("input", { type: "checkbox", id: "sure" });
      const go = button("Review", "primary", async () => {
        if (!sure.checked) throw new Error("Tick the box if you accept the risk.");
        const d = await call("prepare", { act: { do: "bond", amount: sum.input.value } });
        close(); review("Post a bond", d, "Post bond");
      }, p);
      return [sum.el, h("div", { class: "tick" }, sure,
        h("label", { for: "sure" }, "I will not run this wallet as a validator on two computers. I know that doing so costs me the bond.")),
      p.el, h("div", { class: "actions" }, go)];
    });
  });
  const setup = button("Set up this computer", "primary", () => dialog("Set up this computer", (close) => {
    const p = problem(), pw = field("Password", { type: "password", autocomplete: "current-password" });
    const sure = h("input", { type: "checkbox", id: "only" });
    const go = button("Set up", "primary", async () => {
      if (!sure.checked) throw new Error("Tick the box if this is true.");
      await call("validator_key", { password: pw.input.value });
      close(); say("This computer can vote now. Post a bond to begin.");
    }, p, "Setting up");
    const form = h("div", null, h("p", null, "The node on this computer gets a voting key made from your 24 words. It can vote, and it can lose the bond, but it cannot spend. The node restarts once."),
      pw.el, h("div", { class: "tick" }, sure, h("label", { for: "only" }, "No other computer votes with this wallet.")),
      p.el, h("div", { class: "actions" }, go));
    onEnter(form, () => go);
    return [form];
  }));
  const weights = h("div");
  const vote = button("Vote for the emergency lock", "plain", () => dialog("Vote for the emergency lock", (close) => {
    const at = v().validator?.lockAtMs ?? null, p = problem();
    const word = field("Type LOCK", { autocomplete: "off", autocapitalize: "characters", spellcheck: "false" }), pw = field("Password", { type: "password", autocomplete: "current-password" });
    const go = button("Vote", "danger", async () => {
      if (at === null) throw new Error("This computer cannot vote now.");
      await call("lock_vote", { password: pw.input.value, word: word.input.value, atMs: at });
      close(); say("Your vote is sent. It counts until this round ends.");
    }, p, "Voting");
    const f = h("div", null,
      h("p", null, "This is for one case only: somebody can forge signatures, or soon will. It stops ordinary payments for everybody."),
      h("ul", null,
        h("li", null, "From the lock on only backup keys, made from the 24 words, move money. Payments, stakes, bonds and contracts stand still."),
        h("li", null, "Offline and island payments that were received but not claimed before are lost to those who received them."),
        h("li", null, "Nobody can end it but a new release of BHRAM.")),
      h("p", null, `Your vote names ${at === null ? "no time" : fullDate(at)}. The lock comes only if validators with more than two thirds of the weight vote for that same time in this round, at least 24 hours before it.`),
      ...lockWeights(v().lockWarning).map((t) => h("p", { class: "under" }, t)),
      word.el, pw.el, p.el, h("div", { class: "actions" }, go));
    onEnter(f, () => go);
    return [f];
  }));
  const unvote = button("Take my vote back", "plain", () => dialog("Take my vote back", (close) => {
    const p = problem(), pw = field("Password", { type: "password", autocomplete: "current-password" });
    const go = button("Take it back", "primary", async () => {
      await call("lock_vote", { password: pw.input.value, word: "", atMs: 0 });
      close(); say("Your vote is taken back.");
    }, p, "Sending");
    const f = h("div", null, h("p", null, "You can vote again in the next round."), pw.el, p.el, h("div", { class: "actions" }, go));
    onEnter(f, () => go);
    return [f];
  }));
  const emergency = h("div", null, h("h2", null, "Emergency lock"),
    h("p", { class: "note" }, "If signatures can be forged, validators can lock the network, so that only backup keys move money. A public proof of a forgery does the same without a vote."),
    weights, h("div", { class: "actions" }, vote, unvote));
  const leave = ask("Stop validating", () => ({ do: "unbond" }), "Stop", "You stop with the next round. The bond comes back after the waiting time.", bad);
  const days = (): string => {
    const ms = v().validator?.waitMs;
    return ms ? `It comes back about ${span(ms)} after you stop.` : "It comes back only after a waiting time.";
  };
  const wait = h("p"), need = h("p", { class: "note" });
  return {
    el: h("section", { class: "narrow", "aria-label": "Run a validator" }, head("Run a validator",
      "Validators take turns proposing blocks and approve every payment together.", "validator"),
    h("dl", { class: "terms" },
      h("div", null, h("dt", null, "The bond"), h("dd", null, h("p", null, "You lock coins as a promise to follow the rules. You cannot spend them while you validate."), wait)),
      h("div", null, h("dt", null, "The risk"), h("dd", null, h("p", null, "If your validator approves two different versions of the same block, the network destroys the bond. This happens by accident when the same wallet runs on two computers. The rest of your balance is never touched."))),
      h("div", null, h("dt", null, "Being online"), h("dd", null, h("p", null, "Your computer must stay on, awake and connected. While it is off you earn nothing, and if a third of all validators are off, nobody's payments are approved."))),
      h("div", null, h("dt", null, "The reward"), h("dd", null, h("p", null, "Validators share 80% of each round's new coins and 40% of fees, by how many approvals they signed.")))),
    status, need, bad.el, h("div", { class: "actions" }, setup, join, leave, button("Back", "quiet", () => ctx.go("earn"))), emergency),
    update(x) {
      const val = x.validator;
      text(wait, days());
      show(setup, val !== null && !val.here && val.state !== "leaving");
      const more = val?.need != null && val.bond !== "0" && (val.need.short !== "0" || val.need.nextShort !== "0");
      show(join, val?.here === true && (val.state === "no" || more));
      text(need, val ? bondLine(val) : "");
      show(need, need.textContent !== "");
      const mine = val?.lockVote ?? null, decided = x.lockWarning?.locksMs != null;
      show(emergency, val?.lockAtMs != null);
      put(weights, ...[...lockWeights(x.lockWarning), ...(mine === 0 ? ["You took your vote of this round back."] : mine !== null ? ["You voted in this round."] : [])]
        .map((t) => h("p", { class: "under" }, t)));
      show(vote, mine === null && !decided); show(unvote, mine !== null && mine !== 0 && !decided);
      show(leave, val?.state === "active" || val?.state === "joining");
      text(status, !val ? "The network's validator rules are not known yet. Wait until this computer is up to date."
        : !val.here && (val.state === "active" || val.state === "joining") ? `You have a bond of ${amount(val.bond)} BHRAM, but this computer does not vote for it. Set it up only if no other computer does.`
        : val.state === "active" ? `You are a validator with a bond of ${amount(val.bond)} BHRAM.`
          : val.state === "joining" ? "Your bond is posted. You start with the next round."
            : val.state === "leaving" ? `Your bond of ${amount(val.bond)} BHRAM is returning${val.readyMs ? `, ready ${fullDate(val.readyMs)}` : ""}.` : "");
    },
  };
}
