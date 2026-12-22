// What the window may ask of the app, and what it gets back.
// All money logic lives in Rust. Amounts arrive as decimal strings of
// micro units and are only ever formatted here, never added up.

export type Micro = string;

export type PaymentState = "draft" | "pending" | "final" | "refused";
export type PaymentKind =
  | "sent" | "received" | "faucet" | "staked" | "unstaked"
  | "bonded" | "unbonded" | "withdrawn" | "reward" | "locked" | "other";

export interface Payment {
  id: string;
  kind: PaymentKind;
  amount: Micro;
  fee: Micro;
  /** The other side's address, empty when there is none. */
  other: string;
  state: PaymentState;
  timeMs: number | null;
  height: number | null;
  /** Plain reason. Set for refused, sometimes for pending. */
  reason: string | null;
}

export type NodePhase = "off" | "starting" | "looking" | "syncing" | "synced" | "stalled" | "alone" | "failed";

export interface NodeView {
  phase: NodePhase;
  /** "Help run the network" is on. */
  helping: boolean;
  peers: number;
  height: number;
  /** Best height any peer reports. null = nobody to ask. */
  target: number | null;
  diskBytes: number | null;
  lastBlockMs: number | null;
  version: string;
  /** Set when phase is "failed". */
  message: string | null;
  /** What to give someone who wants to connect to this computer. */
  address: string | null;
  /** Through Tor or a proxy: someone else's node is asked instead. */
  remote: boolean;
}

export interface NetworkView {
  id: string;
  validators: number;
  epoch: number;
  minted: Micro;
  burned: Micro;
  cap: Micro;
}

export interface EarnView {
  staked: Micro;
  stakes: { id: string; amount: Micro }[];
  /** Coins on their way back from stake or bond. */
  leaving: { id: string; amount: Micro; readyMs: number | null; ready: boolean }[];
  /** null = the network does not report it. */
  earned: Micro | null;
  epochEndsMs: number | null;
}

export interface ValidatorView {
  state: "no" | "joining" | "active" | "leaving";
  bond: Micro;
  minBond: Micro;
  /** Waiting time before a bond can be taken back. */
  waitMs: number | null;
  readyMs: number | null;
}

export interface LockView {
  id: string;
  template: "timelock" | "hashlock" | "multi_key" | "allowance";
  amount: Micro;
  /** Can be taken by this wallet now. */
  claimable: boolean;
  /** Unlock, refund or next-period time. */
  atMs: number | null;
  /** Hash lock: this wallet gets it back, rather than being paid by it. */
  refund: boolean;
  needed: number;
  members: number;
  /** Allowance: what can be taken in this period. */
  now: Micro;
}

export interface UpdateView {
  /** False until the owner has published an update key. */
  configured: boolean;
  available: string | null;
  installing: boolean;
}

export interface View {
  wallet: { state: "none" | "locked" | "open"; address: string | null };
  /** null until the first full check of this wallet's coins. */
  balance: { spendable: Micro; /** In payments not decided yet, change included. */ held: Micro } | null;
  payments: Payment[];
  node: NodeView;
  network: NetworkView | null;
  earn: EarnView | null;
  validator: ValidatorView | null;
  locks: LockView[];
  update: UpdateView;
  faucet: boolean;
}

export interface Settings {
  startAtLogin: boolean;
  /** "direct" | "tor" (127.0.0.1:9050) | "proxy" */
  route: "direct" | "tor" | "proxy";
  proxy: string;
  /** Web address of the node to ask when the route is not direct. */
  remote: string;
  peers: string[];
  zoom: number;
  lockAfterMinutes: number;
  dataDir: string;
  version: string;
  platform: "windows" | "macos" | "linux";
}

/** What a person can ask for. Amounts are the typed text; "max" = everything. */
export type Act =
  | { do: "send"; to: string; amount: string }
  | { do: "stake"; amount: string }
  | { do: "unstake"; position: string }
  | { do: "withdraw"; position: string }
  | { do: "bond"; amount: string }
  | { do: "unbond" }
  | { do: "lock"; to: string; amount: string; untilMs: number }
  | { do: "claim"; id: string }
  | { do: "cancel"; payment: string };

/** The exact cost. Nothing is signed until this draft is confirmed. */
export interface Preview {
  draft: string;
  to: string;
  amount: Micro;
  fee: Micro;
  total: Micro;
  left: Micro;
  /** The address is this wallet's own. */
  self: boolean;
  /** The same payment is already waiting for approval. */
  again: boolean;
}

export interface Commands {
  view: { args: Record<string, never>; result: View };
  settings: { args: Record<string, never>; result: Settings };
  settings_save: {
    args: { change: Partial<Pick<Settings,
      "startAtLogin" | "route" | "proxy" | "remote" | "peers" | "zoom" | "lockAfterMinutes">> };
    result: Settings;
  };
  wallet_words: { args: Record<string, never>; result: { words: string[]; ask: number[] } };
  wallet_check: { args: { answers: string[] }; result: null };
  wallet_create: { args: { password: string }; result: null };
  wallet_cancel: { args: Record<string, never>; result: null };
  wallet_restore: { args: { words: string; password: string }; result: null };
  wallet_unlock: { args: { password: string }; result: null };
  wallet_lock: { args: Record<string, never>; result: null };
  wallet_reveal: { args: { password: string }; result: string[] };
  wallet_password: { args: { old: string; new: string }; result: null };
  wallet_split: { args: { password: string; need: number; total: number }; result: string[] };
  wallet_join: { args: { parts: string[]; password: string }; result: null };
  /** Asks where to save. null = the person closed the file window. */
  wallet_backup: { args: { password: string }; result: string | null };
  /** Asks for the file. false = the person closed the file window. */
  wallet_import: { args: { password: string }; result: boolean };
  prepare: { args: { act: Act }; result: Preview };
  confirm: { args: { draft: string }; result: Payment };
  receive_code: { args: { amount: string }; result: { uri: string; size: number; dark: string } };
  history: { args: { before: string | null }; result: { items: Payment[]; more: boolean } };
  faucet: { args: Record<string, never>; result: Payment };
  node_help: { args: { on: boolean }; result: null };
  node_retry: { args: Record<string, never>; result: null };
  /** The person is here: do not lock yet. */
  touch: { args: Record<string, never>; result: null };
  open_data_dir: { args: Record<string, never>; result: null };
  update_check: { args: Record<string, never>; result: UpdateView };
  update_install: { args: Record<string, never>; result: null };
}

interface TauriGlobal {
  core: { invoke(cmd: string, args?: object): Promise<unknown> };
  event: { listen(name: string, fn: (e: { payload: unknown }) => void): Promise<() => void> };
}
declare global {
  interface Window { __TAURI__?: TauriGlobal }
}

function bridge(): TauriGlobal {
  const t = window.__TAURI__;
  if (!t) throw new Error("Open this in the BHRAM app.");
  return t;
}

export async function call<K extends keyof Commands>(
  cmd: K, args: Commands[K]["args"],
): Promise<Commands[K]["result"]> {
  try {
    return (await bridge().core.invoke(cmd, args)) as Commands[K]["result"];
  } catch (e) {
    throw new Error(e instanceof Error ? e.message : String(e));
  }
}

export function onView(fn: (v: View) => void): void {
  void bridge().event.listen("view", (e) => fn(e.payload as View));
}
