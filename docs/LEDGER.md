# Ledger

What the state holds and which rules change it. Code: `crates/bhram-ledger`,
zones in `crates/bhram-zones`. Everything here is a pure function of the
genesis file and the blocks. Nothing here has been externally audited.

## Money

After every block: issued = notes + bonds + stakes + fees + insurance +
burned + what each module holds, and issued never exceeds 369,000,000 BHRAM.
At every epoch end each part is recounted from its records. A block that
breaks this is refused whole.

- **Emission**: 3.69 % a year of what is not issued yet, per epoch, in
  integers; the remainder is carried. 80 % goes to signed votes, 20 % to
  answered duty challenges. Shares nobody earned are never issued.
- **Fewer than 7 bonded validators**: n of them open n/7 of the pool.
  **This counts bonds, not people. One person with seven keys and seven
  minimum bonds is counted as seven, and no chain can tell.**
- **The first coin needs no faucet**: the genesis file names 1 to 7
  starters who vote without a bond, all with equal weight, and count for
  the n/7. The minimum bond follows what the emission has minted: 0, then
  100 from 100,000, 1,000 from 1,000,000 and 10,000 from 10,000,000 BHRAM.
  At 1,000,000 the starters' privilege ends by itself. Faucet coins do not
  count. Until then a starter's pay first fills its bond, and all starters
  together weigh at least as much as all newcomers together, who bond at
  least 100 from the first day. After a rise, small bonds keep their seat
  for a week.
- **If nobody tops up after a rise**: blocks, votes, fees and everybody's
  payments go on. After the week only the seven largest of the small bonds
  sit, and nothing new is minted until bonds are topped up: n topped-up
  bonds open n/7 again. **Seven small bonds also protect less: one stranger
  with a bond of more than twice the other six together would then decide
  alone.** `Ledger::bond_outlook` tells every validator the coming minimum,
  what it lacks and about when, long before.
- **Price of what stays**: the smallest fee is 0.001 BHRAM. A transaction
  that leaves more bytes of notes than it removes, beyond 146 (two plain
  notes), pays 0.00001 BHRAM for each further byte (`bhram_core::notes_fee`).
  Paying one or two people costs the smallest fee; 50 people at once 0.036; a
  budget with 16 payees about 0.006. Filling every node with 100 GB costs
  685,000 BHRAM by payments and about 250,000 by program runs (calculated),
  more than half of it burned or put into the insurance. Joining notes is never
  charged extra. Programs pay the same price for the notes they make beyond
  four. What the other modules store is priced by their own rules, not by this.
- **The test faucet** gives 10 claims a block and 1 % of the supply cap in
  the life of a network.
- **Fees**: 50 % burned, 10 % insurance, 40 % to the validators that signed.
- **Pay is per validator, not per coin bonded**, as decided. Splitting one
  bond over many validators therefore earns more.
- The insurance pool pays only what a module's rule allows.

## Validators

- Changes take effect at an epoch boundary.
- Evidence is accepted for votes of the last 7 days, and at least of the
  running epoch and the two before it. Leaving takes 7 days and 3 epochs,
  and at least 4 epochs, so there is no moment at which both the bond can
  leave and a proof can still arrive. Somebody offline may see the second
  of two votes only days later. **A wallet that was away longer than 7 days
  must not trust its old validator set.**
- Signing two different votes of one kind, height and round burns the bond
  and bans the validator for good. Nothing else is punished.
- A validator that signs nothing for 24 epochs with blocks loses its seat,
  not its bond, until it bonds again.

## The draw

Up to 100 bonded validators all vote, by bond. Above 100, 100 seats are
drawn once a day, by bond, one vote per seat. A large bond can win several.

Each block's leader shows the one element its leader chain has for that
height (hashes only, see docs/KEYS.md); without it there is no block. The mix
chooses the leaders of the next epoch and, once a day, the seats. The draw
uses the bonds of one epoch earlier. A chain counts from 32 blocks and two
epoch boundaries after its registration, the next one starts where the old
one ends, and whoever did not lead for 65,536 heights catches up first
(`ChainCatchUp`; the node sends it at half of that).

An epoch turns by the time of the parent block. By its own time, the leader
at the boundary could choose, unseen, which draw it likes better.

What it does not solve:

- **The last leader can withhold its block** and so swap its value for the
  next leader's. Each leader in a row at the end that cheats adds a choice.
- **100 seats are weaker than all votes.** By luck a cheater below a third
  can win a third of the seats and stop the chain. Epochs turn only with
  blocks, so it stays stopped until they vote again or people step in.
  Calculated for many equal small bonds, bias included: with 15 % of all
  bonds about once in 1,000 years, 20 % about once in 2 years, 25 % about
  every 17 days. Forging a block would take more than two thirds: below
  one in a billion per draw even at one third of the bonds.

A value from an outside beacon can be mixed in as well; the source is a genesis
setting and the default is none. The owner approved **drand** (quicknet). The
round that counts is fixed for all time: the first from 12:00 UTC on the day
before the draw. Nodes check its signature against drand's key before stating
it. It is mixed in once leaders with more than two thirds of the weight have
stated it, and only until two epochs before the draw; without it the draw goes
on. A genesis file with epochs too long for that is refused. **drand is
classical (BLS), not quantum-safe, and gives no quantum randomness.** The
internal beacon must be enough alone. CURBy, the quantum beacon first chosen,
seems to have stopped publishing. The value stands in the block header;
fetching it is the node's work (`TxSource::outside`).

## Duty

History is cut into 96 coded columns an epoch, any 32 of which restore it, and
every staker keeps some, by stake. Once per epoch it shows one cell of 256 bytes
of the records and one of the raw proofs of the last 30 days. Which ones comes
from the beacon. **It proves access to them during that epoch, not a separate
stored copy**: a cell can be fetched from someone else, and one disk can serve
many stakes. A stake is paid its share of all stake on duty; what silent ones
would have had is not issued. Everything else: docs/PIECES.md.

## Signatures and starts

- Signatures are outside the transaction id. A transaction with one that
  nothing in it needs is refused, so nobody can make another's payment longer.
  A module asks with `Cx::signed_by` or `Cx::signed` for each one it relies on.
- A leader chain's number is at least the minute the network started, counted
  since 1970, and that of a starter's first chain is exactly it. Cards
  (`bhram-node keys card --start <minute>`) are made for one start, because a
  chain made for an earlier one has shown its values already.
- Validators' notices and proofs of a fault are free and go before payments in
  every honest pool, one of a sort and validator at a time.

## Modules

`module.rs`. A module owns one bucket and one table. The ledger moves the
money and checks each move against the bucket, so a faulty module can lose
track of its own bucket but not create a coin. Unsigned transactions must
pay from the bucket; proof work and free evidence are limited per block. A
proof may stand beside the signers, outside the transaction id, only for kinds
whose module asks for one (`takes_proof`).
Modules, versions and settings are part of the genesis hash.

`Cx::send_to` pays from one module's bucket into another's, which records the
money (`receive`) or refuses; refused, nothing has changed. A module takes
nothing unless it says so, and a module still at work cannot be paid. Module
work that ends in a refusal pays no fee, so a proposer stops trying such
transactions once it has wasted one block's worth of proof work on them.

## Emergency lock

`emergency.rs`; why and what for: docs/KEYS.md. It comes when somebody opens
an Ed25519 and an ML-DSA-87 canary (next block), or when more than two thirds
of all bonded weight name the same time, one to 30 days ahead, within one
epoch. From then on only `Recover`, `BackupTransfer`, `CanaryClaim`, the
leader chain messages and module transactions that name themselves safe
(`survives_lock`, default no; needs no inputs and no signers) are accepted.
Waiting recoveries hold at once. No transaction ends the lock.

- The first to open each of the 16 canaries gets a quarter of the insurance pool.
- `LockProof` shows a wallet with only a header when it locks, or that it does not.
- **Blocks are still signed with the validators' normal keys.** Who can forge
  those can still forge blocks. The lock protects notes against spending with
  forged wallet keys in a chain whose validators are honest, not the chain itself.
- Locked notes, bonds, stakes, zones and offline cash do not move under the lock.

## Zones

A zone is a chain of its own with 7 to 15 witnesses bonded here. It issues
nothing. Coins are locked in its reserve here and appear there when a quorum
of its witnesses says so; they are burned there and paid here on proof.

- The reserve is at most a third of its witnesses' bonds.
- A payout waits 2 epochs. Two contradicting histories shown in that time
  stop it; after 24 epochs everybody is paid from the last good state.
- A zone that stands still is closed the same way, by showing its last
  header. Somebody has to show it: a watcher is needed.
- **If more than two thirds of a zone's witnesses sign one false history,
  that zone's reserve is lost and they keep their bonds.** Only two
  contradicting histories, or two votes, can be shown and punished; a false
  block cannot. Nothing outside the zone is touched. Zones are therefore not
  secured by the main network's stake yet (design check, C1).
- Only notes without a script can be claimed from a closed zone.
- Seven witnesses can be one person with seven bonds.

## For light clients and nodes

- Every table of the state is a binary hash tree over the bits of its keys
  (`table.rs`), in which copies share what they have in common. One change
  re-hashes one way from the top down, about 25 hashes among ten million
  records, so the cost of a block does not grow with the state. (The recount at
  the end of an epoch still walks every record.)
- A final header and its commit prove the state root. `NoteProof`,
  `ModuleProof` and `BlockProof` prove a note, a module record or any block
  of a closed epoch under it.
- `RecoveryProof` proves what is known about a recovery of one address, or
  that there is none: the address's own bits lead to the only place where it
  could stand. A node cannot leave out a waiting one, whatever else is there.
- `verify_headers` checks a run of headers against one commit.
