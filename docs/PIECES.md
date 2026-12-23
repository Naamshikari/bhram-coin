# History in pieces, and paid checking

The owner's idea (22 Dec): old records are cut into coded pieces spread over
all members, any third restores all, and random members are asked for random
pieces. Code: `crates/bhram-pieces` (pure), the rule in
`crates/bhram-ledger/src/duty.rs` and `checking.rs`, a node's disk and
neighbours in `crates/bhram-keeper`. Not externally audited. Figures marked [C]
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

- **A module says which of its proofs are history** (`Module::keeps_proof(kind)`,
  default no, yes for a zone's step, kind 51). Such a transaction keeps its raw
  proof in the records, for good, and the proofs lane leaves it out: the main network
  holds only a zone's root, so the step is all a zone can be rebuilt from.
  Zones may send 250 KB a second together: at worst 21 GB a day before cutting and at
  least 24 times that over all members [C]. The fee per payment is what limits it;
  with 1,000 equal members it is about 0.7 GB a day for each.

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
  and about 3 bytes are hashed per byte. Measured on the owner's PC, one thread, a full
  4 MB block: 66 ms to cut, 109 ms to seal, 191 ms both; a block of 2 KB 0.4 ms;
  back from the last 32 columns 186 ms. **A small computer is not measured.** It
  lies on the path of every block (proposing, checking, applying), so full blocks
  one after another would cost a third of the time between blocks on that PC.
  Most of it is SHA3 over three times the bytes. The way out, if needed: each block
  seals the block before it, which a node can cut while it waits.

## 3. The commitment

A column is cut into cells of 256 bytes. Cells make a hash tree per column, 96
column roots one more, and the root with the length is the epoch's **seal** in
the state. Every node works the seal out from the blocks. A false seal is a
false state root, so nobody has to be trusted for it and no proof of right
coding is needed. In the running epoch the state holds only the open cells and
some hashes, under 100 KB a lane.

An answer is one cell with at most 39 hashes per lane, under 4 KB together,
typically about 1 KB per lane [C]. Whoever keeps a column needs only it and the
hashes beside it (six or seven).

## 4. Who keeps what

- **How many**: a stake's share of 8 x 96 columns, rounded up to a power of
  two, at most 32 (`load`). A stake above a 24th of all keeps everything and is
  left out when the shares are worked out (`base`), so the others promise 8
  copies without it: one machine is one copy however rich it is.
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

**When somebody silences chosen members.** Who keeps what is public, so an
attacker can aim. Simulated: he takes out members with a third of all stake,
always the column that is cheapest to wipe out next; of the rest some have
quietly deleted everything. Least number of columns left in 60 runs (150 in the
last rows); 32 are needed:

| Members | nobody lazy | 30% lazy | 50% lazy | 70% lazy |
|---|---|---|---|---|
| 50 equal | 88 | 86 | 74 | 58 |
| 100 equal | 83 | 81 | 76 | 52 |
| 768 equal (worst count) | 49 | 48 | 49 | 46 |
| 1,000 equal | 51 | 50 | 50 | 50 |
| 300, stakes by a Pareto law, exponent 2 | 76 | 32 | 77 | |
| 300, exponent 1.5 (some very large) | 32 | 63 | **15** | |

With 768 equal members 40% silenced leave 43, half leave 34, and at 60% (26 left)
an epoch can be lost. **The weak case is very uneven stake:** if the small ones
together are less than a third and all silenced, everything hangs on whether the
few large ones kept their full copies. Before large stakes were left out of the
count, exponent 1.2 went down to 24 in 60 runs; now it stayed at 32 in 150, that
is, one full copy. No placement by stake cures that one owner has most of it.

**Why no more columns cure that case.** What is left after the attack is made of
honest small stakes and honest large ones. One honest large stake is a whole copy.
Without any, the honest small ones must hold 32 different columns: with a share `x`
of all small stake they hold about 96 (1 - e^(-8x)), so `x` must be above 5%, and
with a margin 8% [C]. Twice the copies would halve that and double everybody's disk.
If the attacker silences all small stakes (they are less than a third together) and
every large one has quietly deleted its share, there is no data left, whatever the
placement. Three things stand against it: a deleter answers no question and is paid
nothing; a node drops blocks only after neighbours proved 64 columns (section 8); and
whoever keeps all blocks can always hand out all columns.

**Placing anew** needs no message: when members leave, the shares of the others
grow, their loads double, and they have one epoch to fetch.

**An honest member does not fail because others withhold.** Who has its columns
answers from its own disk and needs nobody. Only who is new, or whose load has just
doubled, must fetch; it needs one honest keeper of the column or any 32 columns.
If it gets neither, it loses that epoch's pay and nothing else: the storage duty
never punishes.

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

1. The seed draws some raw proofs of the last days, the **papers**: one for each
   64 members, at most 256. Each stake gets one paper and, in half of the cases,
   one byte of it to damage. Only epochs count whose blocks every node still has
   (the seven days of evidence, less two epochs).
2. The member runs the whole check on that, without a cache, and claims a hash
   over every value the check computed until it accepted or refused. The claim
   goes with its storage answer.
3. The next seed picks one paper in 32, at least one and at most eight. Any node
   shows it (`ShowProof`, free, the same bytes whoever builds it), and every node
   repeats the checks of all members that had it, eight in a block. A false claim
   costs 96 epochs of duty pay. A lie saves less than one epoch's pay and costs
   three on average. A paper nobody shows costs nobody anything.
4. If a damaged proof is accepted or a sound one refused, that is an **alarm**
   about the verifier, not about the member (`Ledger::alarms`). It stops nothing
   by itself yet.

**The cap.** Members share papers, so what is shown does not grow with them:

| Members | Papers | Shown an hour | Checks repeated an hour |
|---|---|---|---|
| 1,000 | 16 | 1, 160 KB | about 64 |
| 10,000 | 157 | 5, 0.8 MB | about 320 |
| 100,000 | 256 | 8, 1.3 MB | about 3,100 |

[C] for epochs of an hour. Eight checks in a block are about 0.2 s at 25 ms each.
With heartbeat blocks only, 480 checks fit an hour; what is left over when the next
epoch opens is dropped, so above 15,000 members an idle network finds fewer liars.

**Where the claim comes from.** From the second verifier alone (`bhram-verify2`,
PRIVATE-SPEC 7.7): the first one shows no values on the way. **The claim proves
work, not truth.** Whether a proof is accepted is still decided by both verifiers.
It works for any module that names its statements (`Module::statement`, `trace`)
and sleeps while none does. Today none does.

**A correction to invention E.** FRONTIER.md says a planted fault can be seen
only by checking. It cannot be so: the draw is public, so everybody can work out
which items are damaged, and a lazy member would know the right yes or no
without work. A secret planter would have to be trusted. So the claim is not the
verdict but the values on the way, different for every member.

**Nothing to copy.** The hash begins with a key made of the seed and the member's
id. An outside reviewer asked for this, and the first version lacked it: everybody
who drew the same undamaged proof had the same hash, so one could give it to all,
or keep it from the day of the payment. Now a copier needs every value of the
check, not one hash. Members run by one person can still share that work.

**Does skipping pay?** Skipping pays if the check costs more than a lie loses. A
lie is found with certainty when picked, so the rate of planted faults does not
enter; the loss is 96/32 = 3 epochs of duty pay.

- Cost [C]: 17 to 25 ms on a computer (FOLD-CHOICE.md, another proof system than
  today's pool). Taken ten times slower for the cheapest board, 0.25 s at 10 W are
  0.7 millionths of a kWh; at 0.30 dollars per kWh 0.0000002 dollars, and 160 KB
  of download.
- Loss [C]: in the first year with a full pool about 310 BHRAM an hour go to the
  duty. With 100 million staked, the smallest stake of 10 BHRAM gets 0.000031 an
  hour, so a lie costs it 0.000093 BHRAM.
- So checking is the better choice for the smallest stake while a BHRAM is worth
  more than about 0.002 dollars, and for a stake of 1,000 above 0.00002. Below
  that, and in the first epochs with a small pool, it is not, and only goodwill
  makes people check. Download is left out, it costs many people nothing extra.
  Emission falls with the years and the border rises with it.

An alarm is only as good as the proof format is strict: if any byte of a proof
may change without harm, a planted fault there raises a false alarm and would
stop a sound module. Before an alarm may stop anything, a test must show that
every single changed byte of a real proof is refused.

## 8. A node's disk

`bhram-keeper`, one file `pieces.redb` beside the blocks, apart from how blocks are
agreed on.

- After an epoch closes the node cuts it once and keeps the columns of the stakes
  that named its duty key; without any, four columns of its own order.
- It offers three questions to its neighbours: what do you keep of this epoch, prove
  this cell in these columns, give me this part (1 MB) of a column. Whoever does not
  keep a column passes the question on to its own neighbours, once and no further.
  At most 1 GB leaves in ten minutes.
- **Blocks are dropped only if** the owner asked for it (`keep_blocks`), they are
  older than the time of evidence, the node's own columns are there, and at least
  three neighbours have shown together 64 different columns, by cells they could not
  guess. Otherwise they stay.
- A dropped block is put together again when its own user asks for it.
- **By default every node keeps all blocks.** A new node can only join by running
  all blocks with their raw proofs, and those are gone from pieces after 30 days.
  Until a node can start from a proven state, some must keep everything. With a
  copy of the state taken over from others that would end; it is not built.

**Who answers.** The stake's owner names a duty key once (`DutyKey`). The key can
answer and nothing else: not move the stake, not change where the pay goes. The node
derives its own from its own secret and sends the answers by itself, free of charge.

## Repair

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
| **Withholding** | Whoever keeps 32 columns of an epoch among them can restore it, so an attacker must stop 65 of 96 columns, each with about 8 keepers. With a third of the stake it failed in every run with even stakes (section 4). It gains no pay (section 6). It can annoy: a refused cell costs somebody the pay of one epoch. |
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

1. Starting a node from a proven state, so that not even a few must keep all blocks.
2. Time to cut and seal a full block on a small computer:
   `cargo run --release -p bhram-pieces --example measure` (section 2 has the PC's).
3. Paid checking sleeps until the private pool names its statements and calls
   the trace of `bhram-verify2`, which is built. Tested on 23 Dec for one proof: every
   single bit of it changed, one at a time, and each was refused, so a planted fault
   there raises no false alarm.
4. An alarm stops nothing yet; that belongs to the module's stop rule (law kernel).
5. `BodyProof` in bhram-core has no user left once this is merged; its removal
   changes the published test vectors.
