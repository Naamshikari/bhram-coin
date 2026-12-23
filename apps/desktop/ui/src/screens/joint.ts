// One transaction signed on two devices: hand it over as text or as pictures
// that follow each other, look at one that came, sign it.
import { type JointOut, call } from "../api.ts";
import { h, put, s, text } from "../dom.ts";
import { ticker } from "../live.ts";
import { button, copy, dialog, problem, say } from "../ui.ts";
import { said } from "./payments.ts";

/** The pieces one after the other, for a phone that reads them. */
function pictures(o: JointOut): { el: HTMLElement; stop(): void } {
  const box = h("div", { class: "qr" }), line = h("p", { class: "hint" });
  let i = 0;
  const show = (): void => {
    const p = o.parts[i % o.parts.length];
    if (!p) return;
    put(box, s("svg", { viewBox: `-3 -3 ${p.size + 6} ${p.size + 6}`, role: "img", "aria-label": "Picture for a phone", "shape-rendering": "crispEdges" }, s("path", { d: p.dark })));
    text(line, `Picture ${i % o.parts.length + 1} of ${o.parts.length}. Hold a phone in front until it has them all.`);
    i++;
  };
  show();
  const stop = ticker(700, show);
  return { el: h("div", { class: "message" }, box, line), stop };
}

/** Give a waiting transaction to the other device. */
export async function handOver(payment: string): Promise<void> {
  const o = await call("joint_text", { payment }), p = pictures(o);
  dialog("The other key has to sign", (close) => [
    h("p", { class: "lead" }, "Nothing was sent yet. Take this to the device with the other wallet and sign it there."),
    h("p", null, "Copy the text and paste it there under Vault, Sign with this key; or show the pictures to a phone. It is not secret: nobody can change it or use it for anything else. After 24 hours it is void."),
    p.el,
    h("div", { class: "actions" }, button("Copy text", "primary", () => copy(o.text, "Text copied")), button("Done", "quiet", close))], p.stop);
}

/** Take one from the other device, look at it, sign it. */
export function takeOver(): void {
  dialog("Sign with this key", (close) => {
    const bad = problem(), body = h("div", { "aria-live": "polite" });
    const area = h("textarea", { id: "joint-text", rows: "4", spellcheck: "false" });
    const look = button("Look at it", "primary", async () => {
      const given = area.value, j = await call("joint_look", { text: given });
      const sign = button("Sign it", "danger", async () => {
        const o = await call("joint_sign", { text: given });
        if (o.sent) { close(); say("Both keys signed. It is on its way."); return; }
        put(body, h("p", { class: "lead" }, "Signed. Somebody else has to sign as well."), h("div", { class: "actions" }, button("Copy text", "primary", () => copy(o.text, "Text copied")), button("Done", "quiet", close)));
      }, bad, "Signing");
      put(body, h("h3", null, j.says.title), ...said(j.says),
        ...(j.refused ? [h("p", { class: "note" }, `The network would refuse it at this moment: ${j.refused}`)] : []),
        ...(j.expired ? [h("p", { class: "problem" }, "It is void. Make a new one.")] : !j.wanted && !j.complete ? [h("p", { class: "problem" }, "This wallet has nothing to sign here.")] : []),
        h("div", { class: "actions" }, j.expired || (!j.wanted && !j.complete) ? null : sign, button("Cancel", "quiet", close)));
    }, bad, "Checking");
    put(body, h("p", null, "Paste the text that the other device made. You see what it does before you sign."),
      h("div", { class: "field" }, h("label", { for: "joint-text" }, "Text from the other device"), area), h("div", { class: "actions" }, look));
    return [body, bad.el];
  });
}
