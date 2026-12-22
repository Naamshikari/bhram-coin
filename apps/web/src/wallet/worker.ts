// The wallet runs here, away from the page: keys never exist in the
// page's own memory, and heavy password work cannot freeze the screen.
import { BrowserHost } from "./host.ts";
import { WalletError, type Engine } from "./engine.ts";
import { loadEngine } from "./load-engine.ts";

export interface Ask { id: number; cmd: string; args: unknown[] }
export type Answer = { id: number; value: unknown } | { id: number; error: { code: string; message: string } };

const host = new BrowserHost();
let engine: Engine | null = null;
const ready = loadEngine(host).then((e) => { engine = e; return e !== null; });

const own: Record<string, (...a: never[]) => unknown> = {
  ready: () => ready,
  set_node: (url: string | null) => { host.setNode(url); },
  erase: async () => { engine?.lock(); await host.erase(); },
  features: () => ({ faucet: typeof engine?.faucet === "function" }),
};
const ENGINE = new Set(["presence", "create", "restore", "open", "lock", "info", "reveal", "confirm_backup", "change_password", "balance", "payments", "history", "positions", "locks", "watch", "restore_shares", "reveal_shares", "prepare_recovery", "recoveries", "adopt", "max_private", "valid_private_address", "sync", "resend", "prepare", "confirm", "max_sendable", "export_backup", "import_backup", "parse_amount", "valid_address", "write_request", "read_request", "qr", "faucet"]);

// One command at a time, in order.
let line: Promise<unknown> = Promise.resolve();
self.addEventListener("message", (e: MessageEvent<Ask>) => {
  const { id, cmd, args } = e.data;
  // Locking never waits behind a slow request.
  if (cmd === "lock") { engine?.lock(); self.postMessage({ id, value: null } satisfies Answer); return; }
  line = line.then(async () => {
    let out: Answer;
    try {
      await ready;
      let value: unknown;
      if (Object.hasOwn(own, cmd)) value = await own[cmd]!(...(args as never[]));
      else if (ENGINE.has(cmd)) {
        if (!engine) throw new WalletError("NO_ENGINE", "The wallet program is not part of this page yet.");
        value = await (engine as unknown as Record<string, (...a: unknown[]) => unknown>)[cmd]!(...args);
      } else throw new WalletError("INTERNAL", "Unknown command.");
      out = { id, value: value ?? null };
    } catch (err) {
      // Not one of the wallet's own answers: a fault in the program. Never contains arguments.
      if (typeof (err as { code?: unknown } | null)?.code !== "string") console.error("wallet fault in", cmd, err instanceof Error ? err.stack : String(err));
      out = { id, error: { code: typeof (err as { code?: unknown } | null)?.code === "string" ? (err as { code: string }).code : "INTERNAL", message: err instanceof Error ? err.message : String(err) } };
    }
    self.postMessage(out);
  });
});
