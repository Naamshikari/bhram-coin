# History in pieces, and paid checking

The owner's idea (22 Dec): old records are cut into coded pieces spread over
all members, any third restores all, and random members are asked for random
pieces. Code: `crates/bhram-pieces` (pure), the rule in
`crates/bhram-ledger/src/duty.rs`. Not externally audited. Figures marked [C]
are calculated, none is measured on a network yet.

Forged coins are refused elsewhere: every node checks every proof and the
supply. Pieces are for something else: nobody has to store all of history,
and still nobody can make it disappear.

## 1. What is cut

Two lanes, each cut by itself, one run per epoch:

| Lane | Content | Kept |
|---|---|---|
| records | per block: the header of the block before it, the parent commit, all transactions with raw proofs replaced by their hashes | for good |
| proofs | per block with any: its raw module proofs behind the block's height | 30 days (`PROOFS_KEPT_MS`) |

- A header holds the state root and the state root covers the pieces, so a
  block cannot bring its own header. It brings the one before.
- Not cut: the state (every node has it, and a snapshot proves itself) and the
  loose vote signatures. One certificate of an epoch proves all hashes before
  it, but **a full signature set that every node drops is gone**.
- After 30 days a raw proof is gone unless somebody keeps it freely. Its hash
  and the fact that every node checked it stay. The epoch proof of the
  compression tree is meant to replace it; that tree is not built yet.

## 2. The code

Reed-Solomon over the field of 256 elements, own implementation, about 100
lines without tables to trust and without unsafe code: 32 data columns, 64
added ones. Any 32 of the 96 restore everything; the size grows threefold. One
formula (Lagrange) cuts, restores and repairs. A crate such as
`reed-solomon-simd` (MIT/BSD) is faster, but brings unsafe code into a
consensus rule; it can stand beside ours in tests.

- Bytes are laid row by row: column `j` has every 32nd byte. Each item starts
  with its length, so 32 columns restore an epoch without any index.
- Cost: each byte is touched for 64 added columns, by adding and doubling only,
  and about 3 bytes are hashed per byte. **The time for a full 4 MB block is
  not measured.** It lies on the path of every block and must be, before this
  is switched on. If it is too slow, a fast transform replaces `combine`; the
  columns stay the same.

## 3. The commitment

A column is cut into cells of 256 bytes. Cells make a hash tree per column, 96
column roots one more, and the root with the length is the epoch's **seal** in
the state. Every node works the seal out from the blocks. A false seal is a
false state root, so nobody has to be trusted for it and no proof of right
coding is needed. In the running epoch the state holds only the open cells and
some hashes, under 100 KB a lane.

An answer is one cell with at most 39 hashes per lane, under 4 KB together,
typically about 1 KB per lane [C]. Whoever keeps a column needs only it and the
seven hashes beside it.

## 4. Who keeps what

- **How many**: a stake's share of 8 x 96 columns, rounded up to a power of
  two, at most 32 (`load`). So all members together keep at least 8 copies as
  long as no stake is above a 24th; above that a stake simply has everything.
- **Which**: the first ones of the member's own random order for that epoch
  (`columns_of`). The order comes from the stake's id and the hashes of the
  epoch's blocks, known only when it is over.
- **Coming and going** moves nobody else's columns. Only when a member's share
  halves or doubles does its number change, and the earlier columns stay. The
  questions follow one epoch later, which is the time to fetch.
- **By stake, not by head**: thousand small stakes keep no more, and can take
  away no more, than one stake of the same size. Splitting gains nothing.

| Members with equal stakes | Each keeps of an epoch [C] |
|---|---|
| up to 24 | everything (32 columns) |
| 100 | 8 columns, a quarter of the original size |
| 1,000 | 1 column, a 32nd |

More members than 768 do not make it less than one column each; they make more
copies.

**When members vanish at once** [C, 8 copies, equal stakes, honest keepers]: the
chance that one epoch cannot be restored is about 10^-88 if half are gone,
10^-23 if 80% are gone, 6 in a million if 90% are gone (over a year of hourly
epochs: 5% that at least one is lost), and about one in two if 95% are gone.

## 5. The question

Once an epoch each stake is asked for one cell in each lane, drawn from all
cells of the lane, in one of its columns of that epoch. By bytes and not by
blocks: before, leaving out the few largest blocks saved most of the disk and
cost hardly any pay. Both answers or no pay for that epoch. A member that
dropped a part `f` of its pieces loses about `f` to `2f` of its pay.

**Randomness.** The seed is the beacon after the leader of the opening block
added its value. It was that block's hash before; a leader could then build
hundreds of variants of its block and publish the one that suited it. Now all
its variants ask the same (tested). What is left: it can withhold its block,
which costs it the block, and each further leader in a row that takes part adds
one more try. If the joined vote replaces the beacon, one function changes
(`open_duty`).

**What somebody gains who can bend the seed completely:** his own duty pay
without keeping the pieces, his share by stake and no more. He cannot forge
coins, change history, take pay from others or make pieces disappear that others
keep. That is why no lottery has to be trusted here.

## 6. Pay

20% of the epoch pool, as decided, by stake. **One change, which needs the
owner's yes:** a stake is paid its share of all stake on duty, and what silent
stakes would have had is never issued. Before, the others got it. Then refusing
somebody a piece, or keeping his answer out of a block, raised one's own pay.

## 7. Paid checking with planted faults

Written and tested as rules in `bhram_pieces::check`, with a stand-in for the
proof system. **Not yet wired into the ledger**, see section 11.

1. The seed draws for each stake one raw proof of the last 30 days and, in half
   of the cases, one byte of it to damage.
2. The member runs the whole check on that, without a cache and with the verifier
   it does not use day to day, and claims a hash over every value the check
   computed until it accepted or refused.
3. The next seed picks one claim in sixteen. Its maker shows the proof (its hash
   is on the chain), every node repeats the check. A false claim, or none, costs
   48 epochs of duty pay. A lie saves less than one epoch's pay and costs three
   on average.
4. If a damaged proof is accepted or a sound one refused, that is an **alarm**
   about the verifier, not about the member. It goes to the module's stop rule.

**A correction to invention E.** FRONTIER.md says a planted fault can be seen
only by checking. It cannot be so: the draw is public, so everybody can work out
which items are damaged, and a lazy member would know the right yes or no
without work. A secret planter would have to be trusted. So the claim is not the
verdict but the values on the way, different for every member.

An alarm is only as good as the proof format is strict: if any byte of a proof
may change without harm, a planted fault there raises a false alarm and would
stop a sound module. Before an alarm may stop anything, a test must show that
every single changed byte of a real proof is refused.

## 8. Repair

- A member that lacks a column asks its other keepers and checks it against the
  seal. Cost: one column.
- If no keeper answers, it takes any 32 columns, checks each, and computes the
  missing one. Cost: 32 columns of download.
- False columns are found one by one, so they cannot spoil a restoration.
- The chain never needs to know: the pay is the reason to repair.

## 9. Attacks

| Attack | What happens |
|---|---|
| **One disk for many stakes** | Works, and nothing on a chain can tell. It earns nothing more, since pay and load both go by stake. The harm: copies counted as eight may be fewer real ones. Whoever holds a part `a` of all stake can fake at most that part. |
| **Fetching on demand** | Works. A cell is 256 bytes and there is a whole epoch to fetch it. If everybody did it, nobody would have it, nobody could answer and nobody would be paid, so some must keep it; who, the rule cannot say. Honest nodes should hand out whole columns and not single cells that are being asked for right now; that makes it dearer, not impossible. Real proof of separate copies needs slow sealing as in Filecoin: heavy hardware, against "everybody can take part". Not taken. |
| **Withholding** | Whoever keeps 32 columns of an epoch among them can restore it, so an attacker must stop 65 of 96 columns, each with about 8 keepers. Below 80% of the stake that is hopeless [C]. It gains no pay (section 6). It can annoy: a refused cell costs somebody the pay of one epoch. |
| **Choosing a stake's id to get certain columns** | For one past epoch possible, for all of them not. It takes nothing from the honest keepers. |
| **Copying an answer from the mempool** | Useful only to a stake with the same question. |
| **Keeping answers out of blocks** | Needs the leaders of a whole epoch. Gains nothing any more. |
| **Leaving out large blocks** | Drawn by bytes, so it costs what it saves. |
| **Filling history with waste** | Fees and the block limit. Each byte costs the network 24 or more [C]. |
| **Few members** | Up to 24 equal members each keep everything, as today. Pieces only begin to save with more. |

## 10. Phones and privacy

- A phone keeps no pieces and does no duty. It checks its money with the newest
  header and a proof from the state, as before. For an old payment it asks for
  the block, or for one cell, and checks it against the epoch's seal; a node that
  does not have the block fetches 32 columns.
- **Pieces hide nothing and add nothing.** They hold what the blocks hold: a
  public payment is as public as before, a private one is a proof, markers and
  sealed notes. The first 32 columns even carry the plain bytes, every 32nd one.
  Whoever wants to read history can collect it. Secrecy comes from the private
  pool, never from splitting.
- An answer shows which columns a stake keeps; anybody could work that out.
- Asking a stranger for one old block shows interest in it. The app should ask
  its own node, or through Tor or Nym, or for a whole column.

## 11. Open

1. **A node must cut and keep columns on disk** (bhram-store), offer them over
   the network, repair, and then drop old blocks. Today it keeps all blocks and
   cuts the asked epoch again for each answer. Until this is built the pieces
   save no disk.
2. Time to cut and seal a full block, on a small computer.
3. The checking claims in the ledger: a claim beside the duty answer, a payload
   that shows the picked proof, a tree over each epoch's proofs, the penalty,
   and `Examiner` in both verifiers with one agreed list of values. One
   question first: a shown proof is about 160 KB, so one claim in sixteen of
   10,000 stakes would put about 100 MB an hour on the chain [C]. The number
   repeated must be capped, and a cap makes each lie safer.
4. `BodyProof` in bhram-core has no user left once this is merged; its removal
   changes the published test vectors.
5. Owner's yes on: silent shares are not issued; raw proofs for 30 days; the 48
   epochs.
