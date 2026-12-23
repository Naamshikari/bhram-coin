// What the window needs from parts that are written but not joined to the app
// yet: the pocket (safedefault), new rules and traps (lawkernel), coded
// pieces (pieces) and the vote on slips (vote). Each has a name in `Ready`
// that is false until then: its screens stay away and no release can be built.
// When a part is joined, its shape moves to api.ts and its Rust twin to
// view.rs; tests/contract.test.ts fails if only half of that happens.
import type { Handover, Micro, Part, Preview, Says } from "./api.ts";

export interface Coming {
  View: { pocket: PocketView | null; rules: RulesView | null; armed: ArmedView[] };
  SafeView: { heir: HeirView | null };
  StopView: { /** What may still leave this part today. */ room: Micro };
  DutyView: { pieces: PiecesView | null };
  Preview: { /** The most serious first. */ notices: Notice[] };
  Commands: {
    /** Begin the wait of this draft. Nothing is signed. */
    wait_start: { args: { draft: string }; result: null };
    wait_stop: { args: { id: string }; result: null };
    /** The wait is over: the same payment, to be confirmed. */
    wait_send: { args: { id: string }; result: Preview };
    /** `change` empty: take the vote back. `ready`: this program has these
     * rules and its owner said yes to them. */
    rules_vote: { args: { password: string; change: string; ready: boolean }; result: null };
    /** Sign the amount of an "armedpay" draft: written down first, then the
     * message for the shop. No network is needed. */
    armed_promise: { args: { draft: string }; result: Handover };
    /** The same message once more. */
    armed_show: { args: { id: string }; result: Handover };
    /** The shop's whole check, without a network. A good one is kept and
     * collected when there is one. `says` tells what it is worth. */
    armed_check: { args: { id: string; price: string; text: string }; result: { says: Says } };
  };
}
export type ComingAct =
  /** Its `says` must hold the two sentences of docs/SLIPS.md 7.5. */
  | { do: "arm"; to: string; amount: string; lastsMs: number }
  | { do: "armedpay"; id: string; amount: string }
  /** The shop gives all of it back. */
  | { do: "armedrelease"; id: string }
  /** After the end. */
  | { do: "armedback"; id: string }
  /** Lower or slower counts at once, higher or faster after 24 hours. */
  | { do: "pocket"; limit: string; large: string; waitMs: number }
  | { do: "heir"; vault: string; heir: string }
  | { do: "heirmove"; vault: string; step: HeirMove };

/** As `Notice` in bhram-wallet/src/policy.rs. */
export interface Notice {
  code: string;
  /** "confirm": a yes to this very text. "wait": nothing is signed before
   * `untilMs`. "block": not possible. */
  level: "info" | "confirm" | "wait" | "block";
  text: string;
  untilMs: number | null;
}
export interface PocketRules { limit: Micro; large: Micro; waitMs: number }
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
  waits: WaitView[];
}
/** A payment that is not signed yet. */
export interface WaitView {
  id: string;
  to: string;
  amount: Micro;
  why: "stranger" | "over_pocket";
  sinceMs: number;
  untilMs: number;
  /** By the network's clock. */
  over: boolean;
}

/** Money locked for one shop (bhram-slip/src/armed.rs), at either side. */
export interface ArmedView {
  id: string;
  role: "payer" | "shop";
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

export interface RulesView {
  changes: RuleChange[];
  /** The last change throws itself out if the network stands still before. */
  trial: { change: string; endsMs: number } | null;
  /** This computer has a vote. */
  voter: boolean;
  /** One vote a round for each lane: when the next is possible. */
  againMs: number | null;
  traps: { parts: Part[]; /** For the first who proves that one can be broken. */ prize: Micro };
}
export interface RuleChange {
  /** Hash over everything it changes. Votes name it. */
  id: string;
  /** The short way: one stopped part, 3 and 14 days. */
  repair: boolean;
  /** The published description, checked against its hash. null: nobody
   * showed it to this node. */
  text: string | null;
  parts: { part: Part; /** null: new. */ from: number | null; to: number; /** Money may go in. */ open: boolean }[];
  publishedMs: number;
  /** Bonds behind it, those ready for it, and all. */
  wants: Micro;
  ready: Micro;
  all: Micro;
  /** More than two thirds without a break since. */
  sinceMs: number | null;
  supportMs: number;
  noticeMs: number;
  /** Decided: its day. */
  fromMs: number | null;
  /** This program can follow it. */
  known: boolean;
  mine: "none" | "wants" | "ready";
}

/** Old records are cut into 96 columns each round; any 32 give them back. */
export interface PiecesView {
  /** Columns of each round that this stake keeps, 1 to 32. */
  columns: number;
  /** Pieces that belong here, and those that are here. */
  needed: number;
  held: number;
  bytes: number;
  /** Paid for it so far. null: not known completely. */
  earned: Micro | null;
  /** An old proof to check again in this round. */
  check: "none" | "waiting" | "done" | "wrong";
  /** No pay before then, because an answer was wrong. */
  unpaidUntilMs: number | null;
}

/** A payment of the new vote: no block, one round, each vote as it came. */
export type SlipStep = { what: "slip"; members: { who: string; weight: number }[]; needed: number };
