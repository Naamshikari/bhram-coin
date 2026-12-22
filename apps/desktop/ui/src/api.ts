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

export type NodePhase = "off" | "starting" | "looking" | "syncing" | "synced" | "alone" | "failed";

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
}

export interface NetworkView {
  id: string;
  validators: number;
  approvalsNeeded: number;
  epoch: number;
  minted: Micro;
  burned: Micro;
  cap: Micro;
}

export interface EarnView {
  staked: Micro;
  /** Units leaving stake, with the time they can be used. */
  leaving: { amount: Micro; readyMs: number | null } | null;
  /** null = this build of the network does not report it. */
  earned: Micro | null;
  epochEndsMs: number | null;
}

export interface ValidatorView {
  state: "no" | "joining" | "active" | "leaving";
  bond: Micro;
  minBond: Micro;
  /** Waiting time before a bond can be taken back, in days. */
  unbondDays: number | null;
  readyMs: number | null;
}

export interface LockView {
  id: string;
  template: "timelock" | "hashlock" | "multi_key" | "allowance";
  amount: Micro;
  summary: string;
  claimable: boolean;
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
  balance: { spendable: Micro; arriving: Micro } | null;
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
  peers: string[];
  zoom: number;
  lockAfterMinutes: number;
  dataDir: string;
  version: string;
  platform: "windows" | "macos" | "linux";
}

export interface Preview {
  to: string;
  amount: Micro;
  fee: Micro;
  total: Micro;
  left: Micro;
  /** The address is this wallet's own. */
  self: boolean;
}

export interface Commands {
  view: { args: Record<string, never>; result: View };
  settings: { args: Record<string, never>; result: Settings };
  settings_save: {
    args: { change: Partial<Pick<Settings,
      "startAtLogin" | "route" | "proxy" | "peers" | "zoom" | "lockAfterMinutes">> };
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
  wallet_backup: { args: Record<string, never>; result: string | null };
  payment_preview: { args: { to: string; amount: string }; result: Preview };
  payment_send: { args: { to: string; amount: string }; result: Payment };
  receive_code: { args: { amount: string }; result: { uri: string; size: number; dark: string } };
  history: { args: { before: string | null }; result: { items: Payment[]; more: boolean } };
  faucet: { args: Record<string, never>; result: Payment };
  stake: { args: { amount: string }; result: Payment };
  unstake: { args: { amount: string }; result: Payment };
  bond: { args: { amount: string }; result: Payment };
  unbond: { args: Record<string, never>; result: Payment };
  lock_until: { args: { to: string; amount: string; untilMs: number }; result: Payment };
  lock_claim: { args: { id: string }; result: Payment };
  node_help: { args: { on: boolean }; result: null };
  node_retry: { args: Record<string, never>; result: null };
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
