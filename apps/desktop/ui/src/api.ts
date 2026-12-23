// What the window may ask of the app, and what it gets back.
// All money logic lives in Rust. Amounts arrive as decimal strings of
// micro units and are only ever formatted here, never added up.

import type { Coming } from "./coming.ts";
import type { Pulse, Step } from "./live.ts";

export type Micro = string;

export type PaymentState = "draft" | "pending" | "final" | "refused";
export type PaymentKind =
  | "sent" | "received" | "faucet" | "staked" | "unstaked"
  | "bonded" | "unbonded" | "withdrawn" | "reward" | "payout" | "locked"
  | "hidden" | "senthidden" | "gothidden" | "recovery" | "recoverystopped" | "collected" | "revealed" | "deposit" | "note"
  | "published" | "contract" | "asset" | "island" | "other";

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
  /** Not sent: another wallet has to sign it before this time. */
  jointUntilMs: number | null;
}

export type NodePhase = "off" | "starting" | "looking" | "syncing" | "synced" | "stalled" | "alone" | "nonet" | "failed";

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
  /** Which ways others may come by. */
  visitors: string[];
  /** Way and address, once Tor or Nym is ready. */
  hiddenAddresses: [string, string][];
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
  /** This computer has the voting key of this wallet. */
  here: boolean;
  /** null: not bonded, or the node does not say. */
  need: NeedView | null;
  /** What this computer voted for in this round about the emergency lock; 0
   * if it took that back. */
  lockVote: number | null;
  /** The time a vote from here would name now. null: it cannot vote. */
  lockAtMs: number | null;
}
/** The bond against the network's minimum. Dates of its next rise are
 * forecasts. */
export interface NeedView {
  minimum: Micro;
  /** Missing now. */
  short: Micro;
  /** A bond that met the minimum before its rise counts until then. */
  countsUntilMs: number | null;
  nextMinimum: Micro | null;
  nextShort: Micro;
  earliestMs: number | null;
  aboutMs: number | null;
  due: "now" | "soon" | null;
}

export interface LockAsk { atMs: number; votes: number; weight: Micro }
/** Signs of the emergency lock. What is not claimed when it comes is lost. */
export interface LockWarning {
  /** Only somebody else's node says so. */
  hearsay: boolean;
  /** Decided. */
  locksMs: number | null;
  /** Votes of this round by time, the heaviest first. */
  asks: LockAsk[];
  /** Of all validators. More than two thirds, for one time, decide. */
  total: Micro;
  /** Test keys somebody signed with, though nobody should be able to. */
  opened: number;
  connected: boolean;
  /** null while the wallet is locked. */
  unclaimed: number | null;
  /** Coins that can be taken out of the offline deposit. */
  deposit: Micro;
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

/** Parts that reach the network from this build. A release cannot be built
 * while one is false (packaging/build.ts), so nobody meets a dead screen. */
export interface Ready {
  private: boolean;
  offline: boolean;
  island: boolean;
  zones: boolean;
  budgets: boolean;
  safe: boolean;
  programs: boolean;
  recovery: boolean;
  nym: boolean;
  /** Pocket, waits and heirs. */
  pocket: boolean;
  /** New rules by vote, and traps. */
  rules: boolean;
  /** Old records in coded pieces. */
  pieces: boolean;
  /** Final by one round of votes, without a block. */
  slips: boolean;
  /** Money locked for one shop. */
  armed: boolean;
}

/** A part of the network that holds money of its own. */
export type Part = "private" | "offline" | "zones" | "contracts" | "island";
/** Such a part stands still, on every computer alike. */
export interface StopView extends Partial<Coming["StopView"]> {
  part: Part;
  /** Its trap was opened, its work failed, its books did not add up, or it
   * asked for it itself. */
  why: "trap" | "failed" | "count" | "itself";
  height: number;
}

/** The staker's duty: keep old records and show them when asked. */
export interface DutyView {
  /** Stakes that were asked in this round, and those that answered. */
  asked: number;
  answered: number;
  /** Not answered yet, and this computer will. */
  able: number;
  /** Stakes that no node answers for: they earn nothing. */
  silent: string[];
  /** Stakes that another node answers for, or one that is gone. */
  elsewhere: string[];
  /** null until the node has looked. */
  pieces: PiecesView | null;
}
/** Old records are cut into 96 columns each round; any 32 give them back. */
export interface PiecesView {
  /** Columns of each round that this node keeps for the largest of the stakes
   * it answers for. 0: it answers for none. */
  columns: number;
  /** Pieces that belong here, and those that are here. */
  needed: number;
  held: number;
  bytes: number;
}

export interface PrivateView {
  balance: Micro;
  /** About 2,500 letters: it carries a key that withstands quantum computers. */
  address: string;
  /** Why private coins could not be checked, if they could not. */
  problem: string | null;
  /** The network has stopped the pool: its two checks disagreed. */
  stopped: boolean;
}

export interface OfflineNote {
  id: string;
  amount: Micro;
  /** "ready": made here, not given. "given" and "received" speak for themselves. */
  role: "ready" | "given" | "received";
  state: "draft" | "bonded" | "settling" | "final" | "refused";
  with: string | null;
  usableUntilMs: number;
  claimBeforeMs: number;
  settlesMs: number | null;
  contested: boolean;
}

export interface OfflineView {
  /** The deposit exists. Its first payment starts the seven days. */
  opened: boolean;
  registered: boolean;
  free: Micro;
  limit: Micro;
  bondTimes: number;
  lifeMs: number;
  fromMs: number;
  /** Notes can be accepted until then; afterwards go online first. */
  freshUntilMs: number;
  flagged: boolean;
  notes: OfflineNote[];
}

/** What a message from the other device led to. */
export interface OfflineStep {
  step: "connected" | "offered" | "accepted" | "refused" | "received" | "delivered" | "joined" | "noted";
  amount: Micro | null;
  with: string | null;
  /** Both screens must show the same six digits. */
  digits: string | null;
  claimBeforeMs: number | null;
  /** The giver's own devices already found this note twice. */
  warned: boolean;
  /** Messages for the other device, in order. */
  reply: Handover[];
}

export interface Seat { seat: number; keeper: string; taken: boolean }
/** Seven named keepers at a place without internet, as the chain has them. */
export interface Island {
  id: string;
  bond: Micro;
  cap: Micro;
  locked: Micro;
  feePpm: number;
  seats: Seat[];
  /** All seven are there. */
  open: boolean;
  /** The person said that these seven are known. */
  approved: boolean;
}
export interface IslandNoteView {
  id: string;
  island: string;
  amount: Micro;
  bond: Micro;
  state: "ready" | "given" | "closed";
  bondedUntilMs: number;
  usableUntilMs: number;
  /** What nobody claimed is back then. */
  backMs: number;
}
export interface IslandSale {
  /** The payer's screen shows the same six digits. */
  digits: string;
  id: string;
  amount: Micro;
  /** "waiting" is not paid; "unknown": five keepers of an island never approved here. */
  state: "open" | "waiting" | "final" | "bonded" | "unknown" | "copied" | "settling" | "paid" | "closed";
  votes: number;
  island: string | null;
  atMs: number;
  claimBeforeMs: number | null;
  bondUntilMs: number | null;
  endsMs: number | null;
  copyProof: boolean;
}
export interface KeeperView {
  key: string;
  island: string | null;
  seat: number | null;
  /** Payments it signed. */
  notes: number;
  usedPermille: number;
  bond: Micro | null;
  earned: Micro | null;
  slashed: boolean;
  freeMs: number | null;
}
export interface IslandSide {
  islands: Island[];
  notes: IslandNoteView[];
  sales: IslandSale[];
  keeper: KeeperView | null;
}
export interface IslandRound {
  seats: Seat[];
  message: Handover;
}
export interface IslandStep {
  step: "asked" | "sale" | "voted" | "conflict" | "noted";
  amount: Micro | null;
  /** Who asks to be paid, and the digits on their screen. */
  to: string | null;
  digits: string | null;
  sale: IslandSale | null;
  reply: Handover | null;
}

/** A vault as the owner's or the recovery wallet sees it. */
export interface SafeView {
  id: string;
  amount: Micro;
  owner: string;
  recovery: string;
  isOwner: boolean;
  isRecovery: boolean;
  /** Of the wallet with this address, whose rights are here now. */
  inherited: string | null;
  /** Who asked: "owner" a day, "recovery" 7 or 30 days, "both" a day.
   * "dispute": one key said no to the other. "closed": it paid everything out. */
  stage: "quiet" | "owner" | "recovery" | "both" | "dispute" | "closed";
  leaving: SafeLeaving | null;
  /** Coins are leaving, and this wallet can say no. */
  alarm: boolean;
  /** Only what is here is offered. */
  can: SafeMove[];
  /** How long the running wait is in all. */
  waitMs: number;
  /** The one with a daily pocket, which every wallet starts with. */
  daily: boolean;
  /** Only that one can have an heir. */
  heir: HeirView | null;
  /** The recovery wallet has no coins for fees and can do nothing. */
  recoveryEmpty: boolean;
}
/** As `Notice` in bhram-wallet/src/policy.rs. */
export interface Notice {
  code: string;
  /** "confirm": a yes to this very text. "wait": nothing is signed before
   * `untilMs`. "block": not possible. */
  level: "info" | "confirm" | "wait" | "block";
  text: string;
  untilMs: number | null;
}
export interface PocketRules {
  /** Leaves in any 24 hours without a wait. */
  limit: Micro;
  /** More than this to somebody never paid before is large. */
  large: Micro;
  waitMs: number;
}
export interface PocketView {
  rules: PocketRules;
  /** A looser setting that is still waiting. */
  next: (PocketRules & { fromMs: number }) | null;
  /** Left of the pocket in these 24 hours. */
  left: Micro;
  /** The most that somebody with this device and its key can take now. */
  reach: Micro;
  /** For paying without internet. It counts as pocket. */
  offline: Micro;
  /** Ordinary money above the pocket that belongs in the vault. */
  spare: Micro | null;
  /** Of the vault, `bhrv1…`: to be paid straight into it. */
  address: string | null;
  /** The vault that holds the limit. null: only this app holds the rules. */
  vault: string | null;
  /** What would go into a first vault now. 0: not worth one yet. */
  first: Micro;
  waits: WaitView[];
}
/** A payment that is not signed yet. */
export interface WaitView {
  id: string;
  to: string;
  amount: Micro;
  why: "stranger" | "over_pocket" | "new_vault";
  sinceMs: number;
  untilMs: number;
  /** By the network's clock. */
  over: boolean;
}

/** Money locked for one shop (bhram-slip/src/armed.rs), at either side. */
export interface ArmedView {
  id: string;
  /** This wallet is the shop. */
  shop: boolean;
  /** The address of the other side. */
  other: string;
  /** In the pot. */
  amount: Micro;
  /** Smallest step of a price. */
  grain: Micro;
  endMs: number;
  /** An hour before the end: the shop still has to reach a block. */
  takeUntilMs: number;
  state: "arming" | "ready" | "promised" | "over";
  /** What was shown. Fixed with the first message. */
  price: Micro | null;
  /** Found on the chain after a restore: never sign on it. */
  forgotten: boolean;
  can: ("pay" | "show" | "take" | "release" | "back")[];
}

export type HeirMove = "alive" | "inherit" | "finishinherit";
export interface HeirView {
  /** Empty: nobody. */
  address: string;
  /** This wallet is the heir. */
  mine: boolean;
  /** Last signature of either key at this vault. */
  seenMs: number;
  /** From then on the heir may ask, if nobody signs before. */
  asksFromMs: number;
  /** The heir has asked, and gets everything then. */
  readyMs: number | null;
  /** Only what is here is offered. */
  can: ("name" | HeirMove)[];
}

export interface SafeLeaving {
  amount: Micro;
  to: string;
  toMe: boolean;
  readyMs: number;
  /** The wait is over by the network's clock. A no still counts. */
  over: boolean;
  /** This device's payment list has the request. */
  askedHere: boolean;
  /** The receiver's vault takes no coins any more. Nothing leaves by itself:
   * take it back, or let it go to that person's own address. */
  shut: boolean;
}
export type SafeMove = "putin" | "ask" | SafeStep;
export type SafeStep = "takeback" | "rescue" | "refusefetch" | "refuse" | "fetch" | "agree" | "finish";

/** A transaction that needs another wallet's signature, to hand over. */
export interface JointOut {
  text: string;
  /** The same as pictures, to show in turn. */
  parts: { size: number; dark: string }[];
  /** Set when nobody was missing any more and it was sent. */
  sent: Payment | null;
}
/** What such a transaction does, worked out from its bytes and the chain. */
export interface JointView {
  says: Says;
  /** Every signature is there; it can be sent. */
  complete: boolean;
  /** This wallet's signature is missing. */
  wanted: boolean;
  expired: boolean;
  /** Why the network would refuse it at this moment. */
  refused: string | null;
}

/** One thing a contract can be asked to do. */
export interface ProgramAction { name: string; /** Name and type of each value, as in BHRAM Script. */ needs: [string, string][]; fee: Micro }

/** A contract, proven against the chain. Its texts are its author's. */
export interface ProgramView {
  id: string;
  code: string;
  name: string;
  holds: [string, string][];
  /** Its fixed terms and its public state. */
  rows: [string, string][];
  /** Checked by the network at every call. */
  promises: string[];
  canChange: boolean;
  /** Announced new code. */
  next: { code: string; fromMs: number } | null;
  actions: ProgramAction[];
}
export interface CodeView {
  id: string;
  name: string;
  bytes: number;
  promises: string[];
  canChange: boolean;
  create: ProgramAction;
  actions: ProgramAction[];
  /** Assets its starter chooses. */
  openAssets: string[];
  publishFee: Micro;
}
/** An asset that a contract made. Names can be copied; the number cannot. */
export interface AssetView {
  id: string;
  symbol: string;
  amount: string;
  issuer: string | null;
}
/** What a call does at worst: the network refuses anything worse. */

/** One wallet passing to another with its backup key. */
export interface Takeover {
  address: string;
  to: string | null;
  /** "nothing": not on the network yet, or stopped. */
  state: "nothing" | "waiting" | "done";
  endsMs: number | null;
  /** Coins of the recovered wallet that are not brought here yet. */
  left: Micro;
}

export interface RecoveryView {
  waitMs: number;
  /** Somebody takes this wallet over. Must be impossible to miss. */
  against: Takeover | null;
  /** Wallets this one takes over. */
  takes: Takeover[];
  /** Why it could not be checked, if it could not. */
  unsure: string | null;
}

export interface BudgetView {
  id: string;
  /** Given by the person, kept on this computer. May be empty. */
  name: string;
  to: string;
  limit: Micro;
  /** What it can still spend in this period. */
  left: Micro;
  /** Everything still set aside. */
  total: Micro;
  periodMs: number;
  renewsMs: number;
  endsMs: number | null;
  ended: boolean;
  /** How many addresses it may pay. 0 = anyone. */
  payees: number;
}

export interface ZoneView {
  id: string;
  name: string;
  balance: Micro;
  reserve: Micro;
  issued: Micro;
  validators: number;
  open: boolean;
}

export interface UpdateView {
  /** False until the owner has published an update key. */
  configured: boolean;
  /** The publisher's public key, to check a download by hand. */
  key: string | null;
  available: string | null;
  /** The publisher's own words about it. */
  notes: string | null;
  installing: boolean;
}

export interface OtherWallet {
  name: string;
  address: string;
  atMs: number;
}
/** A network that an invitation leads to, before anybody joins it. */
export interface NetworkLook {
  number: string;
  official: boolean | null;
  beganMs: number;
  /** Different owners among its first validators. */
  founders: number;
  invitation: string;
}
export interface View extends Partial<Coming["View"]> {
  wallet: { state: "none" | "locked" | "open"; address: string | null; /** Set aside on this computer; only while locked. */ others: OtherWallet[] };
  /** null until the first full check of this wallet's coins. */
  balance: { spendable: Micro; /** In payments not decided yet, change included. */ held: Micro } | null;
  payments: Payment[];
  node: NodeView;
  network: NetworkView | null;
  earn: EarnView | null;
  validator: ValidatorView | null;
  locks: LockView[];
  ready: Ready;
  hidden: PrivateView | null;
  offline: OfflineView | null;
  island: IslandSide | null;
  safes: SafeView[];
  programs: ProgramView[];
  /** Code published by this wallet: number and name. */
  codes: [string, string][];
  assets: AssetView[];
  recovery: RecoveryView | null;
  budgets: BudgetView[];
  zones: ZoneView[];
  lockWarning: LockWarning | null;
  pocket: PocketView | null;
  armed: ArmedView[];
  stops: StopView[];
  duty: DutyView | null;
  update: UpdateView;
  faucet: boolean;
  /** Made from the network's first block; no two networks have the same. */
  networkNumber: string | null;
  /** null: this release knows of no official network. */
  official: boolean | null;
}

export interface Settings {
  startAtLogin: boolean;
  route: "direct" | "tor" | "nym" | "proxy";
  proxy: string;
  /** The node to ask when the route is not direct: its onion or Nym address, or for a proxy its web address. */
  remote: string;
  /** On the normal route: also send openly what was given to Tor or Nym before. */
  openWaiting: boolean;
  visitors: ("tor" | "nym")[];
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
  /** Let this node answer for a stake, or nobody. It gets no other right. */
  | { do: "duty"; position: string; on: boolean }
  | { do: "withdraw"; position: string }
  | { do: "bond"; amount: string }
  | { do: "unbond" }
  | { do: "lock"; to: string; amount: string; untilMs: number }
  | { do: "claim"; id: string }
  | { do: "cancel"; payment: string }
  | { do: "hide"; amount: string }
  | { do: "sendhidden"; to: string; amount: string }
  | { do: "reveal"; amount: string }
  | { do: "deposit"; amount: string }
  | { do: "undeposit"; amount: string }
  | { do: "register" }
  | { do: "note"; amount: string }
  | { do: "settle"; id: string }
  | { do: "safein"; vault: string; amount: string; recovery: string }
  | { do: "safeout"; vault: string; amount: string; to: string }
  | { do: "safemove"; vault: string; step: SafeStep; to: string }
  | { do: "budget"; name: string; to: string; limit: string; total: string; periodMs: number; endsMs: number | null; only: string }
  | { do: "stopbudget"; id: string }
  | { do: "collect"; from: string }
  | { do: "stoprecovery" }
  | { do: "program"; act: ProgramAct }
  | { do: "island"; act: IslandAct }
  /** The vault: everything here but the fees goes in. `heir` empty: nobody. */
  | { do: "safestart"; recovery: string; limit: string; heir: string }
  | { do: "safefeed"; vault: string }
  | { do: "heir"; vault: string; heir: string }
  | { do: "heirmove"; vault: string; step: HeirMove }
  | { do: "arm"; to: string; amount: string; lastsMs: number }
  /** The shop gives all of it back. */
  | { do: "armedrelease"; id: string }
  /** After the end. */
  | { do: "armedback"; id: string }
  | { do: "zone"; from: string; to: string; amount: string };

export type IslandAct =
  | { do: "open"; keepers: string; bond: string; cap: string; fee: string }
  | { do: "join"; island: string; seat: number; approvals: string }
  | { do: "leave" }
  | { do: "collect" }
  | { do: "lock"; island: string; amount: string; fallback: boolean; minutes: number }
  | { do: "report"; sale: string };

/** `values` as typed. The app adds what BHRAM Script needs around them. */
export type ProgramAct =
  | { do: "publish"; code: string }
  | { do: "start"; code: string; assets: string[]; values: string[]; budget: string }
  | { do: "call"; program: string; name: string; values: string[]; budget: string; slipBps: number }
  | { do: "announce"; program: string; code: string }
  | { do: "unannounce"; program: string }
  | { do: "activate"; program: string }
  | { do: "sendasset"; asset: string; amount: string; to: string };

/** One message for the other device. No picture when it is too long for one. */
export interface Handover { text: string; size: number; dark: string }

/** What the wallet says before anything is signed. Print all of it, add nothing. */
export interface Says {
  title: string;
  lines: { label: string; value: string; kind: "text" | "amount" | "address" | "number" | "date" }[];
  warnings: string[];
}
/** Nothing is signed until this draft is confirmed. */
export interface Preview {
  draft: string;
  amount: Micro;
  total: Micro;
  left: Micro;
  says: Says;
  /** The most serious first. With "wait" or "block" nothing is signed. */
  notices: Notice[];
}

type ComingCommands = Coming["Commands"];
export interface Commands extends ComingCommands {
  view: { args: Record<string, never>; result: View };
  settings: { args: Record<string, never>; result: Settings };
  settings_save: {
    args: { change: Partial<Pick<Settings,
      "startAtLogin" | "route" | "proxy" | "remote" | "openWaiting" | "visitors" | "peers" | "zoom" | "lockAfterMinutes">> };
    result: Settings;
  };
  wallet_words: { args: Record<string, never>; result: { words: string[]; ask: number[] } };
  wallet_check: { args: { answers: string[] }; result: null };
  wallet_create: { args: { password: string }; result: null };
  wallet_cancel: { args: Record<string, never>; result: null };
  wallet_restore: { args: { words: string; password: string }; result: null };
  wallet_unlock: { args: { password: string }; result: null };
  /** While words are on the screen, no other program can take a picture of it. */
  words_shown: { args: { on: boolean }; result: null };
  wallet_switch: { args: { name: string }; result: null };
  wallet_lock: { args: Record<string, never>; result: null };
  wallet_reveal: { args: { password: string }; result: string[] };
  wallet_password: { args: { old: string; new: string }; result: null };
  wallet_split: { args: { password: string; need: number; total: number }; result: string[] };
  wallet_join: { args: { parts: string[]; password: string }; result: null };
  /** Asks where to save. null = the person closed the file window. */
  wallet_backup: { args: { password: string }; result: string | null };
  /** Asks for the file. false = the person closed the file window. */
  wallet_import: { args: { password: string; next: string | null }; result: boolean };
  prepare: { args: { act: Act }; result: Preview };
  /** Taking over the wallet of these words. Confirmed like any payment. */
  recovery_prepare: { args: { words: string }; result: Preview };
  confirm: { args: { draft: string }; result: Payment };
  offline_invite: { args: { amount: string }; result: Handover };
  offline_message: { args: { text: string }; result: OfflineStep };
  offline_answer: { args: { yes: boolean }; result: Handover };
  offline_give: { args: Record<string, never>; result: Handover };
  offline_stop: { args: Record<string, never>; result: null };
  validator_key: { args: { password: string }; result: null };
  /** For the other device: a payment that waits for its signature. */
  joint_text: { args: { payment: string }; result: JointOut };
  joint_look: { args: { text: string }; result: JointView };
  /** Sign it; if nobody is missing then, it is sent. */
  joint_sign: { args: { text: string }; result: JointOut };
  /** Vote for the emergency lock; `atMs` 0 takes the vote back. */
  lock_vote: { args: { password: string; word: string; atMs: number }; result: null };
  receive_code: { args: { amount: string }; result: { uri: string; size: number; dark: string } };
  history: { args: { before: string | null }; result: { items: Payment[]; more: boolean } };
  faucet: { args: Record<string, never>; result: Payment };
  island_look: { args: { number: string }; result: Island };
  island_approve: { args: { number: string; yes: boolean }; result: null };
  island_key: { args: { fresh: boolean }; result: string };
  island_admit: { args: { seat: number; key: string; owner: string }; result: string };
  island_sell: { args: { amount: string }; result: { digits: string; request: Handover } };
  /** Signing is paying. */
  island_pay: { args: { text: string; note: string | null }; result: Handover };
  island_meet: { args: { note: string }; result: Handover };
  island_round: { args: { sale: string }; result: IslandRound };
  island_accept: { args: { sale: string }; result: null };
  island_message: { args: { text: string }; result: IslandStep };
  program_look: { args: { number: string }; result: ProgramView };
  code_look: { args: { number: string }; result: CodeView };
  /** A ready contract by name, or a file. null = the person closed the file window. */
  code_open: { args: { ready: string | null }; result: CodeView | null };
  live_steps: { args: { payment: string }; result: Step[] };
  live_pulse: { args: Record<string, never>; result: Pulse[] };
  node_help: { args: { on: boolean }; result: null };
  /** Begin a new network with this computer as its first validator. */
  network_start: { args: { password: string }; result: null };
  network_join: { args: { invitation: string; password: string }; result: null };
  /** Asks for the invitation file. false = closed without choosing. */
  /** Without a text a file is chosen; null: none was. */
  network_look: { args: { invitation: string | null }; result: NetworkLook | null };
  network_invite: { args: Record<string, never>; result: string };
  /** Asks where to save. null = closed without choosing. */
  network_invite_save: { args: Record<string, never>; result: string | null };
  /** Show locked coins at someone else's address that are meant for you. */
  watch: { args: { address: string }; result: null };
  node_retry: { args: Record<string, never>; result: null };
  /** The person is here: do not lock yet. */
  touch: { args: Record<string, never>; result: null };
  open_data_dir: { args: Record<string, never>; result: null };
  /** The rules change at once where they get stricter, else after 24 hours. A
   * limit that a vault holds has to be signed: the preview for it, else null. */
  pocket_set: { args: { limit: string; large: string; waitMs: number }; result: Preview | null };
  /** Begin the wait of this draft. Nothing is signed. */
  wait_start: { args: { draft: string }; result: null };
  wait_stop: { args: { id: string }; result: null };
  /** The wait is over: the same payment, to be confirmed. */
  wait_send: { args: { id: string }; result: Preview };
  /** 24 new words for the recovery wallet, never saved, and which three of
   * them are asked for. */
  safe_words: { args: Record<string, never>; result: { words: string[]; ask: number[] } };
  /** The recovery address, once those three are right. */
  safe_words_check: { args: { answers: string[] }; result: string };
  /** Watch the vault that this wallet is the heir of. */
  safe_follow: { args: { address: string }; result: null };
  /** What the payer reads before the price is signed. */
  armed_ask: { args: { id: string; price: string }; result: Says };
  /** Sign the price: written down first, then the message for the shop. */
  armed_promise: { args: { id: string; price: string }; result: Handover };
  armed_show: { args: { id: string }; result: Handover };
  /** The shop's whole check, without a network. */
  armed_check: { args: { id: string; price: string; text: string }; result: Says };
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
