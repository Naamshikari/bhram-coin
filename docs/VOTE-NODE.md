# The node on the joined vote

22 Dec 2026, branch `votenode`. How `bhram-node` runs the rules of CHRONOFOLD-VOTE.md (branch `root-cause`), with the engine crate `bhram-vote` (branch `vote`). Stages 2 and 3 of BUILD-PLAN.md.
**Status: a plan. What is built stands in section 13 and nowhere else.** [D] derived here, not measured. Section 12: what the theorist answered.

## 1. In five sentences
A payment stays the transaction it is today; it only names the version of each note and its last epoch. Members write it into their book on disk, then sign a vote that covers thousands of payments at once. A payee's node counts these votes; more than two thirds of all bonds, and the payment is final, without a block. Every ten minutes one block carries the record of the epoch: what was spent, what is held, who votes later. Everything with a shared state (bonds, contracts, zones, rules) stands in blocks as before, but now all bonds vote on them and not a drawn hundred.

## 2. What replaces what
| Today | New | Where |
|---|---|---|
| A transfer waits in the pool for a block | echo, vote, count | `bhram-node/src/vote/` (new); `pool.rs` keeps block matters only |
| Seats drawn daily | every bond in the member list | `bhram-ledger`: one list per vote epoch |
| Final = in a block | final = a valid count exists; the block books it later | API, wallet, events |
| `valid_until` = block height | **last epoch**, never 0 for a voted payment | `Tx` |
| Of two waiting payments for one note each node keeps its first | both can be *held*; free after the week | record |
| Double block vote costs the bond | also two votes of one epoch that echo rivals | second form of `Payload::Evidence` |
| Restored disk: asks the others and goes on | the same for block votes; for payment votes a **new vote key** (`RotateKey`, signed by the bond's owner) | M4 |

**Deleted when the gate of section 11 is passed, in the commit that makes the new path the only one:** `bhram-ledger/src/seats.rs`, `outside.rs`, the draw in `closing.rs`, `DRAW_MS`, `Ledger::{drawn, drawn_day, tally}`; `bhram-consensus/src/drand.rs`; `Genesis::outside`, `BlockHeader::outside`, `OutsideValue`, `TxSource::outside`; `tests/lottery.rs`; ordinary transfers in `pool.rs`, `build_block` and the simulator; their words in LEDGER.md, CONSENSUS.md and the app. No switch between old and new.

**What stays, said plainly:** the block rounds (Malachite, `bhram-consensus`) are needed for section 6. "The old round voting goes completely" is true for payments: none waits for a round any more. Leader chains stay too: they choose block leaders and give offline cash its random numbers.

## 3. The payment
`Tx` of `bhram-core` with three new fields: `last_epoch` (a voted payment has it in place of `valid_until`), `versions` (of its input notes; usually empty) and `rules`. The id stays the transaction hash and covers them. So note ids, wallet, script gate, law kernel, offline cash and the store's index need no second numbering. `bhram-vote` gets the id and four fields: rules, last epoch, notes with versions, parents.

A **slip message** is the `Tx` and, for each parent that no record names as spent, its id and output index (and its count, if asked). A note id is a hash of parent and index, so the hint cannot lie and needs no signature.

A transaction is **voted** if every note it spends is a plain note of one owner. It goes to a **block** alone if it spends nothing (evidence, settling) or a note with a lock that two may open. Private payments stay in blocks until the pool's new note is there (stage 5). A recovery with the backup key spends plain notes, so it is voted like any other.

A voted transaction may also have an action: bond, stake, shield, pay a contract. It goes into the next block with its count, and that block carries the action out in the same step. If the action has become impossible, the value less the fee comes back to the owner as a note of the same transaction. **The wallet says "final" of the money, not of the action.**

## 4. Messages
Each is bounded before it is read and checked before it is passed on.

| Kind | Content | Size |
|---|---|---|
| `Slip` (today `Tx`, `StemTx`) | slip message; the quiet first leg stays | about 7.5 KB public, 150 to 290 KB private |
| `Vote` | vote, signature, stream heads and exceptions that changed since the vote it names, the sender's own new packets | 3.6 KB + 68 B per changed stream + 32 B per payment packed |
| `Have`, `Want` | ids of slips, votes, reports I hold or lack; for the neighbour only | 32 B each |
| `Report` | the last vote of an epoch with complete lists | 3.6 KB + lists |
| `Count` | a finished count; on request, and from a payee to several members (P4) | 4 to 5 KB per member |
| `Block` | as today (`Consensus`) | |
| `Body` | a record's body in pieces of 256 KB with their path | section 6 |

**Packets travel with their packer's next vote.** A signature of 3.4 KB for a few ids every 20 ms would alone be 17 MB/s at 100 members.

**Votes go eagerly to few.** At once to at most three neighbours; the others get a `Have` and ask if nothing comes within 100 ms. Who delivers second becomes a `Have` neighbour. After a few votes each vote takes a tree through the network: a node receives it once and sends it on about once.

### How often a member votes
20 Mbit/s are 2.5 MB/s each way. Votes may take a fifth, 0.5 MB/s: `pause = max(50 ms, members x 3.6 KB / 0.5 MB/s)`, and no vote when nothing is new. [D]

| Members | Pause | Payment final |
|---|---|---|
| 7 | 50 ms | 0.2 to 0.4 s |
| 30 | 0.22 s | 0.4 to 0.6 s |
| 100 | 0.72 s | about 1 s |
| 1,000 | 7 s | **too slow this way** |

CHRONOFOLD-VOTE.md section 11 says "every 50 ms". On 20 Mbit/s that holds for few members only.

### What counts from now on: docs/TRAFFIC.md (branch `root-cause`, 23 Dec)
The table above and the tree of eager votes are the plan of 22 Dec. Built today is the first line only.
| Rule | Built? |
|---|---|
| Up to 7 members: every vote to everybody | yes |
| Above 7: regions of 32 with three counters; a vote goes to those three, at most 5 a second | no |
| Every 5 s a certificate for all: the newest votes up to 100 members, opened by public dice above | no |
| A payee fetches the votes for his payment from the counters | no |
| P4: the payee's node puts its count into a block when a record does not say *spent* | yes, already after the first such record |
| P4 towards others: send the 32-byte id only, votes on request | no; nothing is sent today |
| Packers: twenty named by the record, two at once, others after a second | two at once and others each second, drawn by the payment's id |
| Exceptions as bits, votes with changes only, "send me the whole vote" | yes |
| Refuse new payments above the measured limit | a fixed 6 MB per member and epoch, about 40 a second |

**So a network of more than seven members works, but with more traffic than planned.**

### Above 100 members: region counters
Members do not need each other's votes; only payees do.
1. The beacon of the record deals the members into regions of 100. Each sends his vote to three counters of his region, every 200 to 400 ms. A counter takes in 7 to 14 Mbit/s: at 200 ms most of a 20 Mbit/s line, so counters should have more.
2. The region roots go into one top root, with a bitmap "covers P" for each payment asked for. **Root and bitmap are fixed first.**
3. Then the payee throws his own secret dice: about 140 openings at 90 % of the weight, all must be good, 60 bits. About 0.7 MB, 0.3 s of his line, the same at 1,000 and at 10,000 members. For handing on: public dice from the root, 128 bits.

*Refused by the theorist, never build it:* asking randomly drawn members directly. The payer sees whom the payee asks and shows the payment to just those.

Members still read every slip: 7.5 KB, with repeats 10 KB. Half a line of 20 Mbit/s carries **about 120 public payments a second**. Reports of 10,000 members are 36 MB in ten minutes, 0.5 Mbit/s. A block with two rounds takes half a minute to a minute; only the matters of section 7 wait for it.

This part is stage 7 of BUILD-PLAN.md. Until it is built the network takes 100 members, and a bond beyond that is refused, not drawn by lot. **With more than 100 bonds this is a step back from the lottery, so stage 7 must be ready before that.**

## 5. Disk: what is written before what is sent
One file, the **book** `book-<key>.log`, beside the block log, records as in `bhram-consensus/src/wal.rs`: length, check sum, chained. A torn end is cut off; damage in the middle stops voting. The engine makes a wrong order impossible: `take()` gives what to write, and only `written()` gives what to send.

| Before | must be synced |
|---|---|
| a vote | every echo it covers, **and the whole slip**: whoever echoed must be able to hand it over at the close |
| a packet | its content and number |
| a report | "nothing more for `e`" |
| opening `e+1` | the same, and record `e-1` in the block store |
| a wallet's slip | the slip (W1) |
| "final" shown to anyone | the count, kept until a record says *spent* (P4) |

One sync carries all echoes since the last vote, at most 20 a second. A full disk stops voting, not reading. The book of an epoch goes when record `e+1` is final, except slips still held (S5). Reports are kept seven days as evidence.

**An old disk is noticed** at the start: neighbours are asked for the newest vote they know under this key. If one is newer than the book, or the book is missing though the key stands in a list, the key is given up for good, the owner is told, and `RotateKey` with the bond key enters a new one. A disk that is old and unknown to all who answer stays undetected: backups leave the book out, and the owner is told never to restore it.

## 6. Record and block
A block may close one epoch. It then carries a **record note**: `epoch | bitmap of members | root of their reports | counts shown | hash of the body`. The **body** is what follows from it: transactions that became *spent* (without signatures, about 250 B each), changed *held* sets, struck, freed, list for `e+2`. It does not travel in the block.

- **The record also ends the ledger's epoch.** There is one kind of epoch, and only a record closes it: pay, silence, new keys, duty. No clock does.
- Counts of a block's own transactions and counts of parents for the record are two lists: a payment is booked once.
- The leader collects reports until he has a quorum and ten seconds have passed, or all are in. `plan()` names reports he must leave out: rivals in one report, a child without its final parent (or he adds the parent's count). A report that covers a missing or wrong slip is left out too.
- What a slip is judged by follows from record `e-1` alone: rules, fee, last epoch. "The note exists" means *created by this record at the latest*, not *still unspent*. Parents first.
- Whoever votes for the block holds all named reports and their slips, runs `plan()` himself and compares the hash. If he lacks some he asks; no vote until then.
- **The reports are the count (C1 only):** covered by reports of a quorum and permitted by record `e-1` means *spent*, without anybody showing anything.
- Applying: spent notes leave the ledger, new ones enter, fees go to the fee bucket, supply is checked over the whole body, actions are carried out, then the block's own transactions.
- The root of all marks becomes a section of the state root.
- Followers and latecomers fetch the body, check its hash and apply it; the quorum under the block has judged the reports.

Between count and record money is final but not in the ledger. The node keeps such payments in an **overlay**: balance = ledger + overlay, rebuilt from the counts on disk.

First version: up to 16 MB per body (about 60,000 payments in ten minutes) can be stored and sent. **The limit:** a member votes for at most 6 MB of payments in an epoch; the rest waits for the next. A record books what a quorum echoed, so an honest third at least, and is therefore below 12 MB [D]. That is about 40 payments a second.

**Blocks stand still:** a member reports for `e` only with record `e-1` in hand, so epoch `e` stays open and payments go on. Then payments do not run out either; the theorist confirms this as intended.

## 6b. Bonds
- **Start** (owner, 22 Dec): starters alone are a quorum, also with `off = floor((n-1)/3)` of them silent: each weighs more than `2 x others / (n - 3 off)`, at least 100 BHRAM and at least the largest starter bond. With seven: two may be off, and together they weigh more than 14 times all newcomers. CHRONOFOLD-VOTE.md names a weaker weight, enough only while all starters are on.
- **Pay:** each member of the list has an equal part for its report. Unclaimed parts are never issued. A report left out can be shown in any block for three epochs (`LateReport`). A fee cannot stay unissued, so its unclaimed part is burned, and a late report does not get it back.
- **Exit:** asked for in epoch `r`, the money can leave after record `r+2` and seven days more.
- **A seat once lost** is not had again with the same vote key: whoever was silent for a day of epochs enters a new key first.
- More than 100 members: the bond is refused, and the refusal says why. **Before 80 members are reached** the region counters of section 4 have to be built and tested: 1 one vote format is there already (heads as a root); 2 sum tree over the list and its openings, in `bhram-vote`; 3 counters drawn by the record's beacon, and the message that asks them; 4 payee's dice after the root; 5 counts by sample in blocks (128 bits); 6 limits `MAX_VALIDATORS`, `RecordNote`, `Commit` to 10,000 and block votes measured. Nothing of it is built.

## 7. Order for everything else
| What | Ordered by | Counts from |
|---|---|---|
| Contracts, hashlocks, allowances, multi-key | block | that block |
| Private payment | votes; note number = nullifier | count |
| Into the pool | vote with an action | record's block |
| Out of the pool | vote for the nullifiers, then block (one shared counter) | record's block |
| New anchors | record | record |
| Zones | block; every member computes the step himself (docs/ZONES2.md); no zone has a chain of its own any more | block |
| Bond, unbond, vote key | block | list two records later |
| Duty stake, islands, offline locks | vote with an action | record's block |
| Evidence | block | next list; the bond is gone at once |
| Recovery with the backup key | block in epoch `r`; record `r` marks the owner and permits nothing by the old key | record `r+1` hands over notes that say *nothing*; held ones follow when they are freed, never left out |
| Emergency lock | block; its record permits only backup-signed slips; members report at once so that this takes a block's time | all ordinary payments still held count as run out |
| New rules (law kernel) | block; named by record `e-2` | epoch `e` |

Both marks (recovery, lock) belong to "the record permits P", so payees see them.

## 8. A new network
Record 0 is empty; `L_1` and `L_2` are the validators of the genesis file with equal weight. Epoch 1 knows only C1 with record 0; C3 starts in epoch 2. Epoch 1 opens at the genesis time. Test coins of the faucet are block transactions. `NETWORK_ID` rises: old transactions have no version, an old chain cannot be carried on. The genesis file loses `outside`. It states the length of an epoch (real: 600,000 ms); day and week follow in the fixed ratio of 144 and 1,008 epochs, so a test runs the same rules faster. The week is also at least 900 records.

## 9. Joining and catching up
1. Blocks, list by list from the genesis file; or a saved state whose root a final block names.
2. The body of each record.
3. The open epoch and the one before, by `Have` and `Want`. Until then the node says "not up to date" and accepts nothing.
4. A new member echoes from the first epoch in which he stands in the list. He was not in the list before, so his book for that epoch is empty and M2 is met.
5. More than two records behind: silent until caught up (M7).

## 10. API for wallets
| Call | Change |
|---|---|
| `GET /v1/status` | + `vote_epoch`, `record`, `members`, share of the bonds that answers |
| `POST /v1/tx`, `GET /v1/tx/{id}` | + `votes: {weight, total}`, `recorded`, `action`. States `pending`, `final`, `held` (a rival exists), `refused`, `lapsed` |
| `GET` and `POST /v1/count` | fetch a count; hand one in (P4) |
| `GET /v1/address/{a}/notes` | each note + `version`, `state` (`free`, `held`, `paid` = a count but no record yet), `parent`, `free_at` |
| `POST /v1/notes/state` | many note numbers at once: what book and record say. For a wallet restored from words, which asks several nodes |
| `GET /v1/events` | + echo, votes, final by count, quarrel, record |
| `GET /v1/validators` | all members with weight; seats go |

A wallet takes `version` from the note, sets last epoch = present + 144, writes, sends, waits for `final`. A light wallet does not believe `final`: it checks the count with `bhram-vote` against lists that follow from the genesis file.

### What the wallet does with it (built 23 Dec)

- A payment of ordinary notes names its last vote epoch (four hours ahead, a day if another wallet signs too) and the version of each note. Locked, private and free transactions wait for a block and name the last one, as before.
- A payment that a record booked stands in no block. `/v1/block/{height}/booked/{tx}` gives it with a path to the hash in the block (`BookedProof`), so the wallet still believes no node.
- "It can no longer happen" is proven, not believed: `/v1/note/{id}/mark` shows that the record of a later epoch leaves the note to nobody (`NoteMark`), and the note is still in the state after it. Only then its money is free again.
- A payment cannot be cancelled once a node has it: a second payment of the same notes can hold both for a week (rule W1). One that no node took, or that still waits for a signature here, can.
- An action that had become impossible is shown as `came_back`, with the note that brought the value back.
- **Final is what the wallet has counted.** `/v1/address/{a}/incoming` names payments, `/v1/count/{tx}` gives one with its signatures, the votes, the voters' keys, and two things under the state root of the newest block: a new section of the state with the members of the next two epochs, the bars and the id of the newest record, and what that record says about each spent note. The wallet checks the block, every signature and P1 to P3 (`PaidProof::verify`), then shows Final. A node that says "final" without votes changes nothing. Payer and payee do the same; the desktop app looks every 400 ms.
- What came that way can be paid on at once, and what was paid is gone at once. The history has it with height 0 until a block or record does.
- P4: the wallet keeps payment and votes. If the record of that epoch is made without it, every look hands them in (`POST /v1/count`) until it is booked; the node passes them on and a leader puts the payment into a block. **A wallet that stays closed for the whole week of a quarrel does not do this.**
- Only for what merely pays. A stake, a contract call, money into the private pool is final with its block, because only that shows whether it did what it says.
- Who paid: proven when the spent note was in the block that the votes were checked against. If it was itself just received, or the payment was booked while this wallet was away, the name comes from the signatures the node still has (4,096 payments, in memory) and is marked `with_claimed`: a node could have put others there. If it has none, nobody is named.
- For more than 100 members the votes are too many to load; counting by dice is not built.

## 11. Gate before the old path is deleted
Several engines in one process, simulated clock and disk, real signatures:
1 pay, final, no block made. 2 two of seven off. 3 three off: nothing final, nothing lost, final after they return. 4 no blocks for three epochs, payments go on. 5 one note signed twice: at most one final, held, free after a shortened week, spent in version 1. 6 crash between writing and sending. 7 old disk: no second vote. 8 members change each epoch while a cheater signs twice at each boundary. 9 ten payments in a chain within one epoch. 10 bond with a fresh note. 11 supply after each record. 12 a latecomer reaches the same state root. 13 recovery and lock against running votes.
Then seven programs with real links (`bhram devnet --check`), then the owner's PC.

## 12. Answers of the theorist, 22 Dec
Reports as counts: yes, C1 only. Reports outside the block: yes, if nobody votes without holding them. Wrong slips, voted action, recovery, lock, start: yes, with the conditions written above. Drawn members asked directly: **unsafe**. Region counters: right, root before dice. Later, after the Lean proof: evidence also for a rival in the next epoch and for a report that leaves out an echo; the week starts with record `h+2`; clocks may be wrong by 12 hours at most, so the node should warn far earlier (**not built**).

## 12a. New private notes (stage 5), agreed with branch `slips` on 23 Dec, not built
- Module kind 36. Its number in the vote is the slip's id, not `tx.hash()`: the module gives it by a pure function `vote_form`, and the node asks `Ledger::payment_id` everywhere.
- Two steps. **Count:** the note numbers are spent and **no money moves**, because a slip cannot show that its notes exist. A missing or false proof is no error here, since nothing can be given back. **Right proof:** the outputs enter the tree and only then the fee leaves the pool. Anybody may bring it, also later.
- So rubbish slips cost no fee. What stops them is the share of each packer; that has to be built first.
- They go through blocks with count and raw proof, never through a record's body.

## 12b. The 13 points of ATTACK-NETWORK.md
| # | Payments by votes |
|---|---|
| 1 Disk before sending | Built: `Out::write`, then `Out::written`. A **missing** book must count as an old disk: the node's part, open |
| 2 Bounded log | Built in part: old epochs can be forgotten; inside an epoch the log grows with payments, each of which paid a fee. The node must cut the file, open |
| 3 No space: voting stops, not the node | Node, open |
| 4 Nothing new after a start until sure | Built in part: the driver asks for its own votes, waits two seconds, and gives the key up if they say more than its book. If all who know are silent, it does not notice; so the node passes `Disk::Restored` unless it is sure |
| 5 Last guard before the key | Built: a vote that takes back an earlier one is not sent, and the key is given up. It knows only votes since the start |
| 6 Cheap checks first | Built for votes and counts |
| 7 Limits per sender | Built: four rivals per note unless a member packed them, one parked vote per member. Open: payments that wait for an unknown note share one list of 4,096, so one sender can push others out |
| 8 Speed of following | Members follow only more than a third of the weight, an honest one among them |
| 9 A bundle counts as a whole | Built: packets are proved by the root in the vote |
| 10 Verdict only for the same bytes | Block part, comes with `harden`; open |
| 11 No message ends the program | Built for false record bodies (refused while decoding). Tests of their own: open |
| 12 Runs of final blocks | Kept, with bodies; tested |
| 13 Reasons shown to the owner | Node, open |

## 13. Built so far (consensus tests ran on 23 Dec: 21 passed; ledger and core type-checked)
| Part | File |
|---|---|
| Fields, record note, evidence, late report; outside beacon gone | `bhram-core/src/{tx,block,params}.rs` |
| Counts, records, booking, pay, start, exit; draw gone | `bhram-ledger/src/{paid,closing,state,transactions}.rs` |
| Driver: payments, votes, packets, counts, reports, what a block rests on | `bhram-consensus/src/votes.rs` |
| Record bodies with blocks and in the block log; drand gone | `bhram-consensus/src/{app,engine,wire,wal}.rs` |
| Vote engines for the tests of all crates | `bhram-ledger/src/testkit.rs` |
| Several nodes in one process | `bhram-consensus/tests/votes.rs` |

| The node program: vote book, voting thread, pool, API, own wallet; blocks stored with bodies | `bhram-node/src/{ballots,core,app,shared,api,bonding}.rs` (compiles, not run) |

| Wallet: dating, versions, proofs of booked and of lapsed payments | `bhram-wallet/src/{wallet,node,bhram}.rs`, `bhram-ledger/src/light.rs` (compiles, not run) |
| Simulator: every node runs the driver beside the engine, its book on the simulated disk | `bhram-sim/src/{world,disk}.rs` (compiles, not run) |

Not built: sending only what changed in a vote; `Have`; region counters.
