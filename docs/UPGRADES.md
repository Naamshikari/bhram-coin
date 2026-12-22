# How a running network takes new rules

Design on paper, 22 Dec 2026. Nothing here is built. The owner decides.

Today the rules cannot change: modules and versions are part of the genesis
hash, and a program with others is on another chain. So a stopped private pool
stays stopped for good, although docs/PRIVATE-POOL.md says a higher version
restarts it. **The mechanism itself must be in the program the network starts
with. Added later, it would need the very upgrade it is for.**

## The idea in five lines

1. Anybody publishes a program that knows the present rules and the next ones.
2. Validators say on the chain that they want them. Nobody else has a say
   there, and there is no key of ours, no council, no list of names.
3. More than two thirds of **all** bonded weight, held for a while, sets a date.
4. On that date the rules change in one block, if two thirds are ready then.
5. Whoever has not installed it stops safely, and no program installs itself.

## Step by step

**Name.** A set of rules is named by a hash: over its written specification, the
source tree, the block format number and each module's version and settings.
Votes name this hash, so nobody can swap the content after the vote.

**Vote.** New transaction `RulesVote { rules, kind }`, signed by the validator's
own key, free, one standing vote per validator, changed or withdrawn at any
time. At each epoch's end the ledger adds up the weight behind each hash, over
all bonds and not the day's drawn seats. While the start lasts, starters weigh
as much as all newcomers together, so neither side can do it alone.

**Two lanes.**

| | Repair | Rules |
|---|---|---|
| For | restart of a module that is stopped, with a new version | anything else: block format, fees of modules, new modules |
| Support above 2/3 at every epoch's end for | 3 days | 14 days |
| Then notice | 14 days | 90 days |
| May touch | that module's own bucket and table only | see "What stays" |

The repair lane is open only while that module stands still, so it cannot be
used to hurry a normal change through. One set of rules per lane at a time.

**Date.** When the support has lasted, the ledger writes `rules X from time T`
into its own section of the state root. A wallet or phone gets a short proof of
it, as for the emergency lock, and warns its owner from that day on.

**Ready.** A node that has the new rules installed says so in a second message,
`RulesReady`. The change happens at the first epoch that opens after T, if more
than two thirds of all bonded weight are ready and still want it. If not, it
waits one week and is asked again; after 90 days it lapses and the old rules
simply go on. The network never walks into a change that would stop it.

**The change.** The last block under the old rules is final before the first
new one is built. The new program carries the state over in one step that every
node computes for itself: same notes, bonds, buckets and supply, new format.
The new program keeps the old rules too, so it can check history from block 1.

## Old programs stop, and say why

Two things are fixed for ever, so that a program of any age understands them:

- the record `rules X from T` in the state, which it has checked itself;
- a **frame** at the front of every block, of any later format: format number,
  genesis, height, parent, time, rules hash, and the hash of the rest. The
  block's hash is made from the frame, so the old validators' signatures on the
  first new block can be checked by a program that cannot read the block.

At the change an old node signs nothing more, takes no more blocks, keeps its
data and shows: "The network took rules X at height H, agreed by N % of the
bonds. This program knows only Y. Your coins are unchanged. Install a version
with X, or read below what you can do if you do not want it." It exits with a
code of its own and does not restart in a loop. An old wallet does the same:
it shows balances, and refuses to send. Silence for lack of an update is no
offence; nobody loses a bond for it, only pay and, after 24 epochs, the seat.

## What stays, in every set of rules

1. A note keeps its owner, amount and lock. Only its owner's keys or proofs
   move it. No rule may name a person, a wallet or a note.
2. The cap of 369,000,000 and what is already issued.
3. What was signed stays good: old addresses, backup keys, recoveries, offline
   notes and locked notes are accepted in their old form.
4. Leaving stays possible in the time it takes now.
5. These two pages: threshold, support and notice can only be made stricter.

How it is held: the carry-over compares old and new state note by note and
refuses any difference; a test vector and a second program written from the
specification do the same. **The honest limit: old code cannot force future
code to obey. If two thirds of the bonds and everybody's computers run a
program that steals, it steals on that chain.** What prevents it is that the
content is public for more than three months, its hash is fixed, each owner of
a node decides alone whether to install it, and the old state remains with
everybody who says no.

**Our own installer must not become the admin key.** An app that updates itself
with our signature would hand that power to whoever holds the signature. So:
the app may fetch a release that changes rules, but installs it only after its
owner says yes, shows in plain words what changes, and checks that the hash is
the one voted for. Builds should be reproducible, so others can confirm that the
installer is made from that source.

## Somebody who disagrees

- **More than a third of the bonds**: withhold the vote or readiness, and it does
  not happen. This is also the price: a third can block a good change for ever.
- **Less than a third, validator**: leave. Getting a bond back takes about 7 to
  10 days; the notice is 90 (repair: 14).
- **Anybody with coins**: move, spend or sell them before the date, or do nothing:
  the coins are the same afterwards. Without validators there is no vote for
  coins, by the owner's rule that bonds decide.
- **Stay behind**: the old chain ends at the change, because less than a third
  cannot finalise. People can start a network of their own from the last old
  state. It gets a genesis hash of its own, so a payment or a vote on one
  network means nothing on the other, and nobody can be punished across them.
- What a minority cannot do: stop the others, undo the change, or take a coin.

## Attacks

| Attack | Answer |
|---|---|
| Buy bonds for a day to pass a vote | support is measured for 14 days; bonds stay locked for a week after |
| Vote yes, then do not install, to stop the chain | only `RulesReady` starts the change |
| Lie about being ready | needs over a third of the weight; the same people can stop the chain today |
| Break the pool to get the short lane | that lane reaches only the pool |
| Two programs under one name | the vote is for a hash |
| Few small bonds left after a rise of the minimum | **open:** seven small bonds are cheap to outweigh. The proposal in "Before this" closes it |
| Validators' keys forgeable | under the emergency lock a `RulesVote` counts only with the validator's backup key |

Zones are part of the same release: the main network reads a zone's blocks by
the frame, and a zone whose witnesses do not follow pays everybody back from its
last good state, as it does now when it stands still.

## Before this: bonds after a rise

When the minimum rises to 10,000 and nobody tops up, seven bonds of 1,000 are
left to decide, and no coins are minted. Proposal, with the owner's numbers as
they are: a new minimum counts for newcomers at once, but the old bonds lose
their seat and their share only when at least seven validators, together more
than two thirds of all bonded weight, have reached it, and a week has passed.
And a validator's pay fills its bond up to the next minimum first, as it already
does for starters.

## What the owner decides

1. Validators decide by bond, more than two thirds, no one else? (proposed: yes)
2. Rules: 14 days of support, 90 days of notice? Repair: 3 and 14?
3. The five things that stay: complete?
4. No app ever installs new rules without its owner's yes?
5. The proposal for bonds after a rise?
6. Built before the start? (proposed: yes, it cannot be added later)
