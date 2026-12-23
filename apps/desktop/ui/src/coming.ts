// What the window needs from parts that are written but not joined to the app
// yet: new rules and traps (lawkernel), coded pieces (pieces) and the vote on
// slips (vote). Each has a name in `Ready`
// that is false until then: its screens stay away and no release can be built.
// When a part is joined, its shape moves to api.ts and its Rust twin to
// view.rs; tests/contract.test.ts fails if only half of that happens.
import type { Micro, Part } from "./api.ts";

export interface Coming {
  View: { rules: RulesView | null };
  StopView: { /** What may still leave this part today. */ room: Micro };
  DutyView: { pieces: PiecesView | null };
  Commands: {
    /** `change` empty: take the vote back. `ready`: this program has these
     * rules and its owner said yes to them. */
    rules_vote: { args: { password: string; change: string; ready: boolean }; result: null };
  };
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
