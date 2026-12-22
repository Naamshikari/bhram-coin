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
  minimum bonds is counted as seven, and no chain can tell.** With none,
  nothing is issued: a network without the test faucet could then never
  issue its first coin. That needs a decision before a real launch.
- **Fees**: 50 % burned, 10 % insurance, 40 % to the validators that signed.
- **Pay is per validator, not per coin bonded**, as decided. Splitting one
  bond over many validators therefore earns more.
- The insurance pool pays only what a module's rule allows.

## Validators

- Minimum bond 1000 BHRAM. Changes take effect at an epoch boundary.
- Leaving takes 4 epochs. Evidence is accepted for the running epoch and the
  two before it, so there is no moment at which both the bond can leave and
  a proof can still arrive.
- Signing two different votes of one kind, height and round burns the bond
  and bans the validator for good. Nothing else is punished.
- A validator that signs nothing for 24 epochs with blocks loses its seat,
  not its bond, until it bonds again.

## The draw

Up to 100 bonded validators all vote, by bond. Above 100, 100 seats are
drawn once a day, by bond, one vote per seat. A large bond can win several.

Each block's leader adds the one value its lottery key has for that height
(a VRF, `schnorrkel`). The mix chooses the leaders of the next epoch and,
once a day, the seats. The draw uses the bonds of one epoch earlier.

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
- The VRF is not quantum-safe. Who breaks it can predict draws. Coins and
  votes stay behind the hybrid signatures.

A value from an outside beacon can be mixed in as well; the source is a genesis
setting and the default is none. The owner approved **drand** (quicknet). The
round that counts is fixed for all time: the first from 12:00 UTC on the day
before the draw. Nodes check its signature against drand's key before stating
it. It is mixed in once leaders with more than two thirds of the weight have
stated it, and only until two epochs before the draw; without it the draw goes
on. **drand is classical (BLS), not quantum-safe, and gives no quantum
randomness.** The internal beacon must be enough alone. CURBy, the quantum
beacon first chosen, seems to have stopped publishing. Rule and signature check
are written; **they wait for a header field and are not connected yet.**

## Duty

Once per epoch a staker shows one kilobyte of one old block. Which one
depends on the block that opened the epoch; the answer is bound to the
stake. **It proves access to the history during that epoch, not a separate
stored copy**: the piece can be fetched from someone else, and one disk can
serve many stakes.

## Modules

`module.rs`. A module owns one bucket and one table. The ledger moves the
money and checks each move against the bucket, so a faulty module can lose
track of its own bucket but not create a coin. Unsigned transactions must
pay from the bucket; proof work and free evidence are limited per block.
Modules, versions and settings are part of the genesis hash.

## Zones

A zone is a chain of its own with 7 to 15 witnesses bonded here. It issues
nothing. Coins are locked in its reserve here and appear there when a quorum
of its witnesses says so; they are burned there and paid here on proof.

- The reserve is at most a third of its witnesses' bonds.
- A payout waits 2 epochs. Two contradicting histories shown in that time
  stop it; after 24 epochs everybody is paid from the last good state.
- A zone that stands still is closed the same way, by showing its last
  header. Somebody has to show it: a watcher is needed.
- **If more than two thirds of a zone's witnesses cheat and nobody shows it
  in time, that zone's reserve is lost.** Nothing outside it is touched.
- Only notes without a script can be claimed from a closed zone.
- Seven witnesses can be one person with seven bonds.

## For light clients and nodes

- A final header and its commit prove the state root. `NoteProof`,
  `ModuleProof` and `BlockProof` prove a note, a module record or any block
  of a closed epoch under it.
- `verify_headers` checks a run of headers against one commit.
