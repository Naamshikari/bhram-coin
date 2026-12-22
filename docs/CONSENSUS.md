# Consensus

How the witnesses agree on one next block. Code: `crates/bhram-consensus`
(engine), `crates/bhram-ledger/src/validators.rs` (sets and quorum),
`crates/bhram-sim` (simulator).

## What is ours and what is not

The voting rules are Tendermint, run by the state machine of Malachite,
`arc-malachitebft-core-consensus` and `-core-types`, pinned to exactly
0.9.0 (Apache-2.0). **Its authors state that it has not been externally
audited. Neither has our code around it.**

From Malachite we use the state machine only: when to vote, for what, when
a round ends, when a block is decided. If that is wrong, two different
blocks could become final, or the network could stop.

Ours: signatures, the write-ahead log, timers, messages, sync, block
validity, evidence. No Malachite networking, log or signing code is used.

## Rules

- 1 to 100 validators vote, weighted by bond, or by seats after a draw. A decision needs
  floor(2n/3) + 1 of the weight. `tests/quorum.rs` checks that Malachite
  and the ledger mean the same number.
- The leader of round 0 is drawn by weight from the epoch's random seed (see
  docs/LEDGER.md) and the height; later rounds draw among those not tried
  yet. Leaders are known in advance for the rest of an epoch only.
- Final blocks do not get undone. Below one third of cheating weight, two
  final blocks at one height cannot happen if the protocol and this code
  are right. With one third or more offline or refusing, the chain stops
  until enough return.
- A new block's time may be at most 2 s ahead of a validator's clock and
  10 s behind it, times the round number plus one. Blocks are at least
  1 s apart. An empty block is valid only 60 s after its parent. Validators
  need a roughly correct clock.

## The log

Everything that influences a vote is written and synced before the vote is
sent, so a restarted node repeats its old votes. A torn last record is cut
off: it was never acted on. Damage in the middle, or a missing log on a
chain that has blocks, makes the node behave like an old backup.

## Starting, and old backups

A starting validator signs nothing until a quorum has answered what it
last saw of it, and it has caught up. If the others know a vote that its
log lacks, it stays silent for three more heights.

What this does not cover:

- A cheater can withhold what it saw. An honest peer that saw the vote
  reveals it; a vote that reached only cheaters stays unknown.
- A validator whose weight alone is a quorum has nobody to ask. Restoring
  its backup can fork the chain. The same holds if every validator loses
  its log at the same moment.
- **Never run one validator key on two machines.** That is a double vote
  and costs the bond.

## For the node (`nodes`)

- Give `Engine` only messages that `Msg::from_bytes` accepted.
- `Fatal` means stop the process, not retry.
- `WalStore::sync` and `BlockStore::save` must be durable when they return.
- **Evidence transactions are free but cost two hybrid signature checks
  each. Limit them per peer**, before checking. The block limit (4) does
  not protect the pool.
- Proposals, votes and probes also cost signature checks: limit them per
  peer as well.

## The simulator

`bhram-sim [first seed] [how many]` runs the real engine, ledger and
signatures with a simulated clock, network and disk. Each seed picks 1 to
10 validators, loss up to 30 %, delays up to 4 s, reordering, partitions,
crashes in the middle of disk writes, disks set back to old copies,
validators joining, and cheaters below one third: absent ones, liars, and
twins (one key running twice). It fails on two final blocks at one height,
an honest double vote, different states, an honest validator punished, a
stopped node, or no progress after the network heals.

Faults it found in our code, both fixed:

- Seed 55: a cheater's malformed block, once logged, stopped an honest
  node at its next restart.
- Seed 66: a restarted validator that synced a block while still asking
  its peers took itself for an old backup. Several at once stopped the
  network.

Seed 164 was a fault of the simulator: it delivered a block that cannot be
written as bytes.

Checks of the simulator itself: ignoring stale backups fails at seed 25,
writing no log at seed 6, never syncing it at seed 1. With two of four
validators cheating it does find a fork.

Not covered: more than 10 founding validators, real networks and disks,
signature forgery, long runs of days.

Sweep results: see the end of this file.
