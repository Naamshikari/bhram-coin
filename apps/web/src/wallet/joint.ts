// One transaction signed on two devices: hand it over as text or as pictures
// that follow each other, look at one that came, sign it.
import { h, put } from "../lib/dom.ts";
import { amount, short } from "../lib/format.ts";
import { call } from "./client.ts";
import { ticker } from "./live.ts";
import { assetName, detail, units } from "./pay.ts";
import { app, now } from "./state.ts";
import { addr, back, copy, form, lede, onLeave, page, pairs, press, qrPicture, rows, says, typed } from "./ui.ts";

/** Give a waiting transaction to the other device. */
export async function handOver(payment: string): Promise<void> { await show(await call("joint_text", payment), "Nothing was sent yet. Take this to the device with the other wallet and sign it there."); }
async function show(text: string, lead: string): Promise<void> {
  const parts = await call("to_parts", text), codes: { size: number; dark: string }[] = [];
  for (const p of parts) codes.push(await call("qr", p));
  const box = h("div", { class: "qr" }), line = h("p", { class: "hint" }), out = says();
  let i = 0;
  const next = (): void => { const n = i++ % codes.length, q = codes[n]; if (!q) return; put(box, qrPicture(q, "Picture for a phone")); line.textContent = codes.length === 1 ? "One picture holds all of it." : `Picture ${n + 1} of ${codes.length}. Hold a phone in front until it has them all.`; };
  page("safe", "The other key has to sign", "", back(() => app.go("safe")), h("div", { class: "narrow" }, lede(lead),
    h("p", null, "Copy the text and paste it there under Vault, Sign with this key; or show the pictures to a phone. It is not secret: nobody can change it or use it for anything else. After 24 hours it is void."),
    h("div", { class: "after" }, box, line), h("div", { class: "acts after" }, press("Copy text", "btn", () => copy("Text", text, out)), press("Done", "quiet", () => app.go("safe"))), out.el));
  next(); onLeave(ticker(700, next));
}

/** Take one from the other device, look at all of it, then sign it. */
export function takeOver(): void {
  const t = typed("Text from the other device", "This page cannot read pictures: it has no camera. Paste the text instead.", {}, true), body = h("div");
  page("safe", "Sign with this key", "You see what it does before you sign.", back(() => app.go("safe")), h("div", { class: "narrow after" }, form("Look at it", [t.row], async () => {
    const given = t.input.value, j = await call("joint_view", given);
    const mine = j.signers.some((x) => x.mine && !x.signed), to = j.vault?.target ?? "", own = to !== "" && to === now.info?.address;
    put(body,
      j.vault ? h("div", { class: "stack after" }, lede(`This empties a vault: all ${amount(j.vault.amount)} BHRAM leave it after 24 hours for`), addr(to), h("p", { class: own ? "hint" : "warn" }, own ? "That is this wallet." : "Compare this address letter by letter with the one you expect. Sign only if you asked for this yourself on the other device."))
        : h("div", { class: "stack after" }, lede(`${j.name}: ${j.call}`), pairs(["Contract", j.contract ? short(j.contract) : "starts a new one"], ...j.values.map((v): [string, string] => [v.name, v.value ?? ""]), ...j.terms.map((v): [string, string] => [v.name, v.value ?? ""]), ...j.state.map((v): [string, string] => [v.name, v.value ?? ""]), ...j.holds.map((v): [string, string] => [v.name, v.value ?? ""])),
          j.promises.length ? h("ul", { class: "claims" }, ...j.promises.map((x) => h("li", null, h("code", null, x)))) : null, h("p", { class: "hint" }, j.can_change ? "Its rules can be replaced after a public waiting time." : "Its rules can never change.")),
      j.gets.length ? h("div", null, h("h2", { class: "form-title" }, "You get at least"), rows(j.gets.map((g) => h("div", { class: "row" }, h("b", null, assetName(g.asset, g.symbol)), h("span", { class: "n" }, units(g.units, g.decimals)))), "")) : null,
      h("p", { class: "hint after" }, "Your wallet gives nothing in this."),
      pairs(["Fee", j.fee === "0" ? "paid by the other wallet" : amount(j.fee)], ["Void after", new Date(j.until_ms).toLocaleString()], ...j.signers.map((x): [string, string] => [x.mine ? "This wallet" : `Other wallet, ${short(x.address)}`, x.signed ? "has signed" : "has not signed"])),
      j.refused_now ? h("p", { class: "warn after" }, `The network would refuse it at this moment: ${j.refused_now}`) : null,
      j.expired ? h("p", { class: "note-bad after" }, "It is void. Make a new one.") : !mine && !j.complete ? h("p", { class: "note-bad after" }, "This wallet has nothing to sign here.")
        : h("div", { class: "after" }, form(j.complete ? "Send it" : "Sign it", [], async () => {
          const text = j.complete ? given : await call("joint_sign", given), done = j.complete || (await call("joint_view", text)).complete;
          if (!done) { await show(text, "Signed. Somebody else has to sign as well."); return; }
          const paid = await call("joint_send", text); now.payments = await call("payments"); detail(paid.id); void app.refresh();
        }, null, press("Do not sign", "quiet", () => app.go("safe")), "Signing…")));
  }, t, null, "Checking…"), body));
}
