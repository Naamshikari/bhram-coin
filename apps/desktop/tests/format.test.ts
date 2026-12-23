import assert from "node:assert/strict";
import { test } from "node:test";
import type { NodeView } from "../ui/src/api.ts";
import { amount, bytes, groups, nodeLine, progress, short, span, split } from "../ui/src/format.ts";

const node = (p: Partial<NodeView>): NodeView => ({ phase: "synced", helping: true, peers: 3, height: 10, target: 10, diskBytes: 1,
  lastBlockMs: 1, version: "", message: null, address: null, remote: false, visitors: [], hiddenAddresses: [], ...p });

test("amounts are exact at every size", () => {
  for (const [micro, shown] of [["0", "0"], ["1", "0.000001"], ["1000000", "1"], ["12500000", "12.5"], ["1234567890123", "1,234,567.890123"],
    ["369000000000000", "369,000,000"], ["9007199254740993", "9,007,199,254.740993"], ["000", "0"]] as const) assert.equal(amount(micro), shown);
  for (const bad of ["", "-1", "1.5", "NaN", "1e6"]) assert.equal(amount(bad), "—");
  assert.deepEqual(split("5"), { whole: "0", part: "000005" });
});

test("only a finished check is called up to date", () => {
  assert.equal(nodeLine(node({ phase: "syncing", height: 99_999, target: 100_000 })), "Catching up, 99%");
  assert.equal(nodeLine(node({ phase: "syncing", target: null })), "Catching up");
  assert.equal(progress(node({ phase: "alone", target: null })), null);
  assert.equal(nodeLine(node({ phase: "alone", peers: 0 })), "Not connected to anyone");
  assert.equal(nodeLine(node({ peers: 1 })), "Up to date, 1 computer");
  assert.equal(nodeLine(node({ remote: true })), "Up to date, through another node");
});

test("addresses, sizes and times", () => {
  assert.equal(short("bhr1abcdefghijklmnopqrstuvwxyz"), "bhr1abcdefg…tuvwxyz");
  assert.deepEqual(groups("bhr1abcde"), ["bhr1", "abcd", "e"]);
  assert.equal(bytes(1_840_000_000), "1.8 GB");
  assert.equal(bytes(null), "—");
  assert.equal(span(60_000), "1 minute");
  assert.equal(span(24 * 3_600_000), "24 hours");
  assert.equal(span(4 * 86_400_000), "4 days");
});
