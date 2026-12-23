// The seal of a block: one mark for each validator that votes, lit where its
// signature is in the block. Used by the wallet and the network page.
import { svg as s } from "./dom.ts";
import { count } from "./format.ts";
import type { BlockView, Validator } from "./rpc.ts";

const TAU = Math.PI * 2;
export function blockSeal(b: BlockView, voters: Validator[]): SVGElement {
  const signed = b.signers ?? [], n = Math.min(100, Math.max(voters.length, signed.length, 1)), at = (r: number, t: number): string => `${(r * Math.cos(t)).toFixed(2)} ${(r * Math.sin(t)).toFixed(2)}`;
  return s("svg", { class: "block-seal", viewBox: "-32 -32 64 64", "aria-hidden": "true" }, s("circle", { class: "rim", r: 30 }), ...Array.from({ length: n }, (_, i) => {
    const v = voters[i], on = v ? signed.includes(v.id) : i < signed.length, a = (i / n) * TAU - TAU / 4, g = Math.min(0.18, 0.7 / n), cls = `part ${on ? "on" : ""}`;
    return n === 1 ? s("circle", { class: cls, r: 24 }) : s("path", { class: cls, d: `M${at(24, a + g)}A24 24 0 0 1 ${at(24, a + TAU / n - g)}` });
  }), s("circle", { class: "rim", r: 18 }), s("path", { class: "gem", d: "M0 -11 7.5 0 0 11 -7.5 0Z" }));
}
/** "5 of 6 signed". The set is today's: for a block signed by others, only how many. */
export function signedBy(b: BlockView, voters: Validator[]): string {
  if (b.signers === null) return "";
  const known = voters.length > 0 && b.signers.every((id) => voters.some((v) => v.id === id));
  return `${count(b.signers.length)}${known ? ` of ${count(voters.length)}` : ""} signed`;
}
