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

A disk can be an old copy, and the node cannot see that. Votes it sent after
the copy was made may be known to nobody who answers now. So it does not ask
what others remember of it, but where they stand. Nobody enters a round or a
height before a quorum has signed in the one before, and everybody writes
that down first. So one honest answer from a quorum is at most one step behind
the furthest place this validator can have reached, and it signs nothing new
up to one round past that place.

It waits for the answers of all others, or until the chain is two heights
further. Only when the chain stands still for 20 seconds, perhaps for want of
this very vote, does a quorum's answer do, and never if the node knows that
its disk is old. A waiting node says where it stands (`Here`), which counts for
moving to the next round but never for a block, so any number can start at
once.

Rounds a node runs after because others claim to stand there are limited to 32
in ten seconds. With more than a third of the weight cheaters can claim round
four billion; a node that followed at once would hang and fill its disk.

What this does not cover:

- An honest operator's double vote is ruled out by this argument only while
  less than a third of the weight cheats and one honest validator in every
  quorum has an intact log.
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

## Two open problems

Nothing below is built except where it says so. Costs are design estimates.
On 22 Dec 2026 the owner turned down a stop of hours as an answer to C4 and
asked for a real solution to C1 as well. The requirement now, with the online
invention (branch `beyond`): nobody below a third of all bonds can stop
payments, and small groups inherit the security of all. Until there is a
design, only step A of C1 may be built. The options are kept for their numbers.

### C1: what stands behind a zone's reserve

Today 5 of 7 witnesses of a zone can sign one false zone block, take the
reserve and keep their bonds: only a contradiction can be shown, not a lie.

- **A. Bonds stay.** Witnesses cannot take their bonds out while their zone
  holds a reserve, and a payout waits 24 hours, counted in time. Cheap, and
  needed in every variant; the coordinator allowed it on 22 Dec. The theft
  above still works.
- **B. A plus a court.** Anyone can challenge a zone block, with a deposit.
  The witnesses must hand over that block and the state before it. Main
  validators run it again and vote: above two thirds of the main stake, the
  signers lose their bonds and the payout is void. Withheld data counts as
  guilty; without a verdict nothing is paid. Costs nothing in normal
  operation. Needs a limit on a zone's state, network work in the node, and
  one watcher per zone.
- **C. The main chain runs the block itself**, from Merkle proofs. One
  honest watcher is enough. Needs a second, stateless ledger: much code and
  much to review.
- **D. A STARK proof for every period of a zone.** The strongest, no court.
  It would have to prove ML-DSA signatures inside the circuit; research, no
  estimate.

Recommended: B, with A as its first step, D later. B is the smallest one
that meets decision 10a.

### C4: a stopped draw above 100 validators

With more than 100 bonded validators, 100 seats are drawn once a day. Who
draws 34 of them can stop the chain, and it stays stopped, because the next
draw needs a next block. Up to 100 validators there is no draw and this does
not arise.

Average time until it happens, by the share of all bonds one cheater holds.
Binomial, many equal small bonds, one draw a day, one extra try per draw. The
last column is the size of the signatures under one block.

| Seats | 20 % | 25 % | 30 % | Signatures |
|---|---|---|---|---|
| 100 | 1.9 years | 18 days | 2.6 days | 223 KB |
| 200 | 257 years | 115 days | 3.4 days | 446 KB |
| 300 | 32,000 years | 1.8 years | 4.6 days | 669 KB |

1. **More seats only.** Rarer, still for good, and nearly useless at 30 %.
2. **A rescue draw.** After 6 hours without a block, more than two thirds of
   all bonded weight sign what they last saw. Any block seen as possibly
   final is kept, seats are drawn again, silent seats sit out. Stopped for
   good becomes stopped for hours. It assumes that messages of honest
   validators arrive within those 6 hours; if not, two histories are
   possible. A BFT specialist should check it.
3. **Both**, with 200 seats.

Recommended: 2, and 200 seats only if measured bandwidth allows.
