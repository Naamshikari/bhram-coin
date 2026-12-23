# The law kernel

How BHRAM takes new rules without anybody pushing an update, and what no rule
can do. Code: `crates/bhram-law` (the laws), `crates/bhram-ledger/src/rules.rs`
(votes, stops, traps, the way back). It replaces the paper design of
docs/UPGRADES.md where the two differ. Not reviewed by anybody outside.

## The laws

`bhram_law::check_block` runs on every block, for whoever builds it and whoever
checks it, before the state root. It gets the books before and after, the notes
that went and came (by comparing the two states, not from a list the rules
kept) and the transactions. A breach refuses the block, whatever was voted.

1. **Nothing from nothing.** Notes, bonds, stakes, fees, insurance, burned and
   buckets add up to what was issued. Only the emission issues, at most 3.69 % a
   year of the rest, at an epoch's end. (Test networks: also the faucet.)
   Every burned coin has exactly one cause: fees, cheating, or a module. Fees and
   the insurance pool are accounted for the same way.
2. **No coin leaves its owner without his rule.** Every note that went was
   spent by a transaction that its lock, its owner or his heir allows. The four
   locks are judged by code written a second time, without the script gate.
   Bonds and stakes are compared owner by owner. They shrink only for their owner,
   or for a validator whose two votes against each other the kernel has checked
   itself, signatures included.
3. **Final stays final.** The block stands on the last final one, height and time
   go forward, no other note changed.
4. **Never above 369,000,000.**
5. **A module pays only what it holds, at its rate.** What goes in arrives in a
   bucket; what goes out is on the day's meter. No module disappears, and
   the list of kinds by which money can be asked back never gets shorter. (In a
   change's first 30 days the list of the rules before counts.)

Six gaps in the first versions of these laws were found by the Lean proof and its
author (branch lean): money called burned or insured that was not, the same by way
of the insurance pool, a deposit that never arrived, burned fees that excused a
missing bond, a bond moved to another owner, and a bond burned without a proof
against its holder. Each is a test now. The proof covers a model of these laws,
not this code.

## What new rules are

A `RuleChange` is data in a transaction (1 BHRAM), named by its hash. Per module
it says: version, settings, whether money may still go in; plus the hash of a
description in plain words and of the source. It has no field for a note, an
owner, the supply, a law, a threshold or an exit.

- **Settings only**: every program can follow. Nothing is installed.
- **A new version**: the program must have it. **Module code itself is not on the
  chain yet; its hash is.** So for new code people still install, and each app
  must ask its owner first. Code as data needs modules written for the VM.

| | Normal | Repair of one stopped module |
|---|---|---|
| More than 2/3 of bonded weight, at every epoch's end | 14 days | 3 days |
| Then notice | 90 days | 14 days |

On the day more than two thirds must also have said *ready*. If not, it is asked
again every week and given up after 90 days. One vote a validator, lane and
epoch. A wallet with only a header gets a proof of what is coming (`RulesProof`).
A program without the new rules stops with `OtherRules` and changes nothing.

## New rules throw themselves out

- **Before they begin**, if they drop an exit, move money, delete a record (a
  spent mark that is gone would let a coin be spent twice) or cannot read the old
  records.
- **In the first 30 days**, if a changed module fails at its own work or its
  records stop matching its bucket.
- **In the first 30 days**, after 36 kernel blocks in a row. A block ten minutes
  or more after its parent must be a **kernel block**: no transactions, no module
  at work, so new rules cannot keep it from being made. Everybody returns at the
  same height. Blocks are counted and not clocks or epochs: by clocks some would
  return while others still finish a slow block. If a third is silent there are
  no such blocks and nothing returns; the rules are not the cause then.

Nothing that was final is undone; only what comes next follows the old rules.
A module whose old version cannot read the newer records stands still with its
money until it is repaired, and a stop that a repair had ended is back. The same change is not accepted twice (the last 16
are remembered), and support for another normal change counts only from 30 days
later. A repair may come sooner.

## Exits

Public notes, bonds and stakes are moved by the ledger's own kinds, which no
rule names. Every module names its exit kinds; later versions may not drop one,
and they work when the module is closed or stands still.

**Rate:** a tenth a day (UTC) of what the module had plus what came in, but at
least 1,000 BHRAM. An exit above it is accepted at once and paid later, in
order, in parts if need be. An exit that also spends notes or makes locked ones
has to try again the next day. Both numbers are ours to propose, the owner's to
decide.

## Stops and traps

A module stands still, in the same block, when its trap is opened, its own work
fails, its records do not match, or it says so (the pool, when its two verifiers
disagree). Nothing goes in, exits go on, the network goes on.

**A trap** is a statement that the module's rules make impossible. Whoever shows
a proof of it gets a quarter of the insurance pool. The proof names him, so a
copy is worth nothing to anybody else.

| Module | What counts as a proof | Who can check it |
|---|---|---|
| Private pool | a proof, accepted by both verifiers, that takes 0.000001 BHRAM out of an empty tree with nothing paid in | every node |
| Offline, islands, zones, programs | no trap yet. Proof of cheating by a person exists there; proof that the module itself is broken would need a statement like the pool's | |

The pool's trap does not open for a fault that needs a real note (two nullifiers
for one note), nor if only one verifier is wrong: that is a dispute, which stops
the pool without a prize. **After a dispute the pool lets nothing out either:** a
proof may then lie, and an exit is how false money leaves. The kernel allows
exits but does not force a module to honour them. So "exit no rule can close"
holds for public notes, bonds and stakes, and in a module only as far as the
module can still judge its own exits.

## Attacks

| Attack | Answer |
|---|---|
| Vote with bonds bought for a day | 14 days of support, and more than two thirds of all weight |
| Say ready and then stand still | a third can stop any network; when it is back, blocks go on |
| Stop the network on purpose to undo a good change | needs a third, who can stop it anyway; the change can be published anew with another text |
| A leader writes a time ten minutes ahead to make a kernel block | the others compare it with their clocks and do not vote for it, and 36 in a row are needed |
| Change written before a repair, carried out after it | it names the rule it replaces and no longer fits |
| Break a module to get the short lane | the lane changes that module only |
| Fill the eight places for proposals | one without votes makes room for a new one |
| Steal quietly instead of claiming | at most a day's rate a day, twice around midnight, and never more than the bucket |
| Copy somebody's trap claim | it is made for his name |
| More than two thirds bring one lawful but slow set after another | 104 days between two at the soonest, 30 more after each that threw itself out. No more than that: see below |
| Validators leave out a claim on a trap | it stays with everybody who has seen it and the next leader takes it. **Leaving it out cannot be proved**: nobody can show what a leader had received. It lasts only while every leader takes part |
| Flood with false trap claims | four free ones a block, and refused ones are never in a block |

## What it cannot do

- **Bind a program that leaves it out.** If two thirds of the bonds and everybody
  else run a program without this kernel, it does not protect them.
- **See that an exit was refused.** The kernel sees the exits a module has and
  what blocks do. A request that a module or a leader turned down leaves no trace
  in a block, so no check of blocks can prove that asking always works.
- **See inside the pool.** There the law is only: never more out than in.
- **Be wrong without harm.** A law that refuses an honest block stops the network
  at that block. One such case was found by a random run (a validator that bonds
  and is caught cheating in the same block) and is repaired. Random histories of
  the ledger and of modules, rules and traps look for more.
- **Repair itself.** A fault in this kernel, in `bhram-core`'s signatures and
  hashes or in the ledger's core needs a new program, installed by people.
- **Limit the steps of a slow module.** Modules are native code today, and native
  code has no steps to count. What is limited: 300 units of proof work a block
  (as the module states them), the block's size, and 36 kernel blocks.
  A module that makes blocks slow but not impossible passes. A hard limit per
  transaction and block comes with modules written for the VM, which counts.
- **Make a finder honest.** Claiming pays more than stealing only if
  `insurance / 4 > day's rate x days until the theft is seen`. With 1,000,000 in
  a module the rate is 100,000 a day, so the insurance pool must hold 400,000 for
  each unseen day. A young network has nothing like it. A theft in the pool may
  stay unseen until the bucket is empty: then the prize must beat the whole
  bucket. Paying more would need owners' money, which law 2 forbids; a rate
  small enough would hold honest people. So a trap is a help, not a guarantee.
- **Tell good rules from bad ones.** Lawful and foolish is possible. The notice
  and the exits are the answer.
- **Change rules under the emergency lock.** Votes are signed with keys that are
  then worthless, so they are refused. Backup keys for validators' votes are not
  built.

## Bonds after a rise

A new minimum counts for newcomers at once. The old one ends for the others a
week after at least seven validators with more than two thirds of all bonds have
reached the new one. Until a bond has the present minimum, new coins earned go
into it first. So nobody loses a seat because nobody topped up, and new coins
do not stop.
