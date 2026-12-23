# Chronofold vote: the one joined design for online payments

22 Dec 2026. Joins branch `beyond` (roles, privacy, zones, eras) with ROOT-CAUSE.md (payment, change of members) and the owner's two decisions: a note signed twice is freed after one week of public notice; private payments use the proof in two halves.
Status: rules on paper, checked by a small model checker (section 9). **No program uses them yet.** The owner said yes to replacing the lottery once the check passes (22 Dec, through the coordinator). Nobody outside has reviewed this. Where this text differs from ROOT-CAUSE.md or COMPARISON.md, this text counts (section 10 lists the differences).
[D] derived here, [M] run by machine, [O] opinion.

## 1. In five sentences
Every member keeps a book of spent notes and signs the first payment he sees for a note, once. When members with more than two thirds of all bonds have signed one payment, it is final; one round, no leader, no block. Every ten minutes the members close the page with a common record, in the background. A note its owner signed twice waits in that record for a week and is then free again. Everything with a shared state (bonds, zones, programs, time limits) goes through blocks, on which all members vote.

## 2. Assumptions
- **A1** In every member list the crooked hold less than one third of the bonds.
- **A2** Hashes do not collide, signatures cannot be forged, the proof system is sound.
- **A3** An honest member writes to disk before he signs. After a lost or restored disk he follows rule M4.
- **A4** Only for the freed note (section 6): within a time `H` after a payee accepted, at least one honest **keeper** (he himself, or a member) has the count on disk, keeps it, reads the records, and gets the count into a block within four days after the first record that shows a quarrel with the payment, or after he got it, whichever is later. With clocks wrong by at most `c`: `4 days + H + 1 day + 4c < 7 days`. A payee who keeps his count himself (`H` = 0) needs clocks wrong by **less than twelve hours**. One who hands it over and goes offline has just under a day for it if clocks are at most 6 hours wrong, and one day and 20 hours at one hour. (Wallet and node warn much earlier.)
- **A5** Only for progress: messages between honest members arrive at some time; blocks need a network that settles.

Without A4 no payment of a note signed once is in danger; only quarrelled notes are.

## 3. Objects
| Object | Content |
|---|---|
| **Note number** | 32 bytes. Public note: its id. Private note: its nullifier |
| **Payment** | note numbers with their version, outputs, fee, network id, **last epoch**, rules hash. Payment id = hash of all this. All notes have **one owner** |
| **Slip** | the payment with the owner's signature (private: the proof in two halves, which binds the payment id) |
| **Version** | 0 at birth; +1 each time the note is freed. A slip names the version it spends |
| **Rivals** | two payments with a note in common, in the same version |
| **Member list** `L_e` | members and bonds of epoch `e`, fixed by record `e-2` |
| **Quorum of `L_e`** | more than 2/3 of its bonds, crooked and silent ones counted in the whole |
| **Packet** | payments collected by one member (packer), one numbered stream each, at most one packet per 20 ms |
| **Vote** | epoch, member, his time, for each stream: packer, number of packets he covers, root of the packets, root of the **exception bits**; signature. It says: "I have echoed every payment up to these heads, except those whose bit is 1." One bit for each place, so exceptions are never full (TRAFFIC.md) |
| **Record** `e` | for each note one of: *nothing* (with version), *spent by P*, *held for a set of payments*. Written into a block |

The record before the first epoch says *nothing, version 0* everywhere.
A record **permits** payment P if for every note of P it says *nothing* or *held for P alone*, in P's version, and the epoch is not after P's last epoch.

## 4. Paying

**Wallet**
- W1. Write the slip to disk, then send it. After a crash send the same bytes again. Never sign a second payment for the same note and version.
- W2. Send it to two packers of the twenty that the record names for this epoch; after one second without a count to any other members. Every member may pack. (Twenty, so that votes name few streams. Packers decide nothing.)
- W3. Money of two owners never moves in one payment. Each owner first pays into a shared contract; a block settles or gives back.

**Member, epoch `e`**
- M1. Check the slip (signature or proof, input exists). Then **echo**: note -> payment in the book of epoch `e`, on disk, then into the next vote. One payment per note, version and epoch, never changed.
- M2. If his book of epoch `e-1` has a rival, he echoes only when he has record `e-1` and it permits the payment.
- M3. After his report for epoch `e` he signs nothing more for `e`.
- M4. **Lost or restored disk:** the vote key is given up. He makes a new one and enters it with his bond key in a block; it counts like a new member, from the list two epochs later. Until then he is silent, and makes no report. The vote key is never in a backup. A chip counter (TPM), where present, shows that the disk is the newest one and saves him the wait.
- M5. A payment that spends an output of P is echoed only with P's valid count in hand, or when a record says *spent by P*.
- M6. Whoever leaves goes on echoing for one more epoch.
- M7. *Courtesy, not needed for safety:* he refuses what his newest record does not permit, and works at most two records behind. This saves wasted votes and memory.

**Payee**
- P1. He needs votes of a quorum of `L_e` that cover the payment, all of one epoch `e`, and one of:
  - **C1**: record `e-1` permits it.
  - **C3**: record `e-2` permits it, and the same votes are also a quorum of `L_{e-1}`. (He may simply not have record `e-1` yet.)
  If he has record `e-1` and it does not permit the payment, he refuses. For the first epoch the empty record serves.
- P2. A count that meets P1 is **valid**. A valid count is final.
- P3. He accepts no vote whose time is more than one day from his own clock. Votes are signed afresh all the time, so this costs nothing.
- P4. His wallet hands the count to **at least three members who store it on disk** and say so; it draws them at random itself and never takes a hint from the payer. It sends the id first; only a member who lacks votes asks for the count. Until enough have answered, the wallet does not say that he may go offline. Three are the least: with 33 crooks among 100 members all three are crooked once in 30 times, five once in 317, ten once in 187,000 (table in docs/VOTE-ENGINE.md). Payee and keepers read every record until one says *spent*. **As soon as a record shows a quarrel with the payment, they put the count into a block**, and also if it is still only held after three records. Normally nobody has to: the reports are the count.

**How he counts.** Up to about 1,000 members: the votes themselves, as they arrive. Above that, by sampling, in this order:
1. A counter builds a **sum tree** over the list `L_e`. Slot `i` belongs to member `i` of the list and to nobody else. Its weight is his bond if the counter holds his vote for the payment, else 0. Every inner node is the hash of its two children and their sums. The counter sends the root with its total: the claimed share `w` of all bonds. The slot is read from the path, so no vote can be counted twice.
2. **Only then** the payee throws secret dice: `k = 60 / log2(1.5 w)` points on the line from 0 to `w`, each hit in proportion to weight (164 openings at `w` = 0.86, 571 at 0.717).
3. For each point the counter opens the leaf: path and sums, list entry with bond, the vote with its signature and time, stream head, path to the payment, and that its exception bit is 0. **All must be good.** If the true weight is at most two thirds, a point is good with a chance of at most `(2/3)/w`, so all are good with a chance of at most 2^-60.
4. For C3 the same in `L_{e-1}`.
For passing on: dice made from the root, 128 bits in place of 60.
**The root comes before the dice, always.** Asking drawn members directly is unsafe: the payer sees who is asked and sends the payment quickly to just those.
**Near two thirds** `k` grows without bound. Below `w` = 0.70 (853 openings) the payee does not sample. He shows *pending* and takes the next count; votes keep coming in, and `w` rises. If it stays there, he either loads and checks all votes (about 34 MB at 10,000 members, sensible for a shop's computer, not for a phone) or waits for the record: when it says *spent*, a path of 1 to 2 KB is enough. This costs time, never safety.
**Who gets votes.** Up to 7 members: everybody. Above: the record puts members into regions of 32 with three counters each; a member sends his votes to his three, at most five a second, only when there is something new. Everybody gets a certificate every 5 s (10 s above 1,000 members): all votes up to 100 members, public dice above. It proves all payments up to its heads, serves M5, and shows that a later epoch has begun. The payee fetches his votes from the counters.

**A silent packer** cannot hold a payment back. The echo belongs to the payment, not to the packet. The wallet uses two packers at once, and after one second without a count sends the same bytes to two others. Any member may put a slip he knows into his own stream. In the same way anybody who holds a valid count may show it to members or in a block, not only the payee.

## 5. Closing an epoch
- S1. A member reports for `e` when his ten minutes are over and he has record `e-1`: his last stream heads, his exceptions, his time. With that he opens `e+1`. Nobody waits for record `e`. He also reports early when he sees votes of a later epoch from more than a third of `L_e`. Who slept goes on after the newest record, never signs anything for the epochs he skipped, and his own book of the last epoch still binds him. If record `e-1` is late, epoch `e` gets longer and payments go on.
- S2. A block takes reports of a quorum of `L_e`. Every payment echoed in any of these reports is *held* for its notes, together with what was held before. Not held is a payment that neither record `e-1` nor `e-2` permits, or whose last epoch is over: it cannot have a count from `e`. So nobody can stretch a quarrel for ever by naming new rivals. A report that names two rivals, or a payment on a payment whose parent is neither *spent* nor shown with its count in the block, is refused as a whole. If the reports themselves are a valid count by C1, no other is needed (never by C3 here: one rule, one record). An input exists if it was made by this record at the latest. The block holds the root of the reports and who sent them; nobody votes for it without holding them all. A shown valid count of any epoch up to `e` turns it into *spent*, with all its notes, and brings its parent's *spent* with it. *Spent* never changes.
- S3. **Strike.** A payment of which another payment has *spent* a note can never finish. It is struck from all its other notes at once. A note that was *freed* strikes nothing (section 6).
- S4. The record also carries the time (weighted middle of the report times), bond changes for list `e+2`, new vote keys, and the root of all marks.
- S5. Books older than one epoch are deleted, except held notes.
- S6. **Evidence that costs the bond**, open to anybody and valid as long as the bond is held:
  - **G1** two votes of one member for the same epoch that echo rivals;
  - **G2** a vote of epoch `e` for `x` and a vote of epoch `e+1` for a rival `y` of the same version, by one member, while record `e` does not permit `y`. (Shown together with record `e`; before that record is made there is no such evidence.)
  - **G3** a vote of epoch `e` that echoes `x` and a report of the same member for `e` that does not (in the same stream: its bit is 1 again, or the head ends before `x`, or the head names other packets there).
  - **G4** a packer signed two streams of one epoch that do not go on from each other. (An honest packer has his packets on disk before he signs, A3, and gets a new key after a lost disk, M4.)

  Whoever keeps A3, M1 to M4 can never be caught by these. If two rivals are ever both final, more than a third of some member list is guilty by G1, G2 or G3. For G1 to G3 both are proved in Lean; G4 is not in Lean.

## 6. The note signed twice: free after a week
- A held note is **stuck** in record `r` when no payment held for it can be echoed on the word of `r`: it is held for two or more; or for one that ran out, whose owner is barred (payments by the backup key are not), or that is blocked on another of its notes (held there for a rival too, or freed). A record *shows a quarrel* with a payment when one of its notes is stuck. All notes of one payment have one owner (W3), so no stranger is caught in it.
- Nothing that spends a stuck note gets a valid count any more, except from votes already under way in the next epoch (C3).
- **Each note has its own clock.** `h` is the first record of the unbroken row of records in which the note is stuck. **Its week is counted from the time written in record `h+2`.** (Not `h+1`: a record can be made days after the time written in it, when the last reports come late. Who reports for `h+2` had record `h+1` in hand.) Nothing that happens to other notes or payments moves it.
- During the week anybody can show a valid count in a block; then that payment is *spent*, and its rivals are struck (S3).
- The first record whose time is at least seven days after that of record `h+2`, and whose number is at least `h + 2 + 900`, frees **this** note: *nothing, version + 1*. A payment held for it is dead, but keeps its place on its other notes until their own weeks are over. If it were struck there, two valid counts could stand for one note and version. Most of these notes became stuck in the same record and are freed in the same one.

*Why each note alone:* the earlier rule was "if the quarrel changes, `h` is new". With it a payer with one crooked member could put off the week for ever by a chain of fresh notes. Now every payment is settled at the latest one week and two records after the later of `h` and its own last epoch.

Price, said plainly: **a payee who was paid from such a note and then keeps his count to himself for the whole week loses that payment.** P4 prevents it, also when he is offline, as long as one of his keepers is honest.

**Every payment runs out.** Default: 24 hours of epochs. A payment that was final before is not touched. An honest payment normally finishes in the first second; one that was lost on the way dies by itself, and its note comes back after the week. A wallet restored from its 24 words asks the members (a quorum, all of one epoch, through Tor) which of its notes are held or spent, and finishes that payment instead of making a second one.

## 7. What stands around it
- **Blocks:** all bonds vote (Tendermint/Malachite; slower with many members, about a minute at 10,000 [D]). For: records, bonds, emission, unshielding, programs with shared state, time limits, zone roots. A block accepts an owned note only with a valid count, and then writes *spent* itself.
- **Private payments:** pool of today with unique notes and anchors from `beyond`; proof in two halves (docs/TAP-PROOF.md, branch `private`). First half made while idle, second at the tap. The circuit forces one owner per payment. The version must be part of the payment id.
- **Zones:** Z1 a member re-computes each step from the posted data and signs the new root only then. Z2 he may sign several true successors; there is no one-signature rule here. Z3 a block books one signed successor of the last booked root. Z4 exits pay from booked roots only; deposits count only when *spent*. The witnesses can delay, not steal.
- **Eras** (from `beyond` 5.10): marks are kept for two eras of about seven days; older notes come back with a proof that they are in no older era. A held note stays until it is settled.
- **Below two thirds of the bonds:** no new final online payment. Offline and island notes serve.

**Two keys for one owner.** *Recovery* with the backup key, and the *emergency lock*, are marks in a record; such a record permits nothing signed by the ordinary key. For a block in epoch `r` the mark is in record `r`; the last possible count by the old key is from `r+1` (C3), and record `r+1` names it. Notes that say *nothing* there go to the recovery at once, held ones when they are freed. For the emergency lock members report at once, so the record comes within about a block. This part is argued here, not machine-checked.

**Actions paid with an owned note** (bond, shield, contract): one payment whose id covers the action. The block that books it as spent also carries out the action, or keeps its value in a bucket until it does. If the action is no longer possible, the value less the fee returns as a new note.

**S7, the late packer** (branch `slips`, docs/SLIPS.md; not machine-checked). A slip does not show its fee, so a packer answers for the proof of every slip he was first to pack. Slips still without a proof may fill only his share of the room, by his bond; above it members drop his packets and the wallet sends through others. When a quorum has said "no proof here" and record `e + grace` is made, that record takes a fixed amount from his bond for each such slip. *Not checked yet* is not enough: slow members must not cost an honest packer money.

**Bonds: start, pay, exit** (three requirements from the attack on the present ledger, docs/reviews/ATTACK-LEDGER.md on branch `audit`, L2, L5, L8)
- *Exit.* A member who asks to leave in epoch `r` is last in list `L_{r+1}`; his weight can be used once more in epoch `r+2` (M6, C3). His money stays punishable until record `r+2` is made **and** seven days have passed after that record, however long those epochs last. The wait is never counted from the request. There is no draw and no frozen day any more, so no other use of the weight exists.
- *Pay.* What a member earns for an epoch depends only on his own bond and on whether his report was seen. A report left out of record `e` can be added in any block until record `e+3`. What nobody claims is not issued and not shared among the others. So leaving somebody out earns nothing, and one honest block maker in that time is enough. Decided by the owner, 22 Dec.
- *Start.* **The starters alone hold a quorum** (decided by the owner, 22 Dec): each weighs `max(floor(2 * others / n) + 1, 100, largest bond)`, with `n` starters and `others` the weight of all newcomers together. So silent newcomers cannot stop the network. Two limits, said openly: during the start the starters alone answer for safety; and with exactly this weight one silent starter together with silent newcomers still stops it. No rule repairs silence of a third without a block (Theorem B in INVENTION-ONLINE.md).

## 7b. The law kernel
The owner chose a fixed core that checks the money laws on every block, with new rules arriving as data (docs/research/FRONTIER.md, invention A). It meets this design in seven places.
1. **The vote belongs to the kernel.** M1 to M6, C1, C3, P3, the record rules S1 to S3 and the week decide what is final; no rule set may change them. What a *correct* payment is (locks, pool proof, fees) belongs to the rules. Stage 1's crate is therefore written as kernel code: small, no dependencies beyond hashes and signatures.
2. **The laws are checked twice.** Payments no longer stand in blocks, so "every block" is not enough. Each member checks inputs = outputs + fee before he echoes; the block with the record checks the sum over everything that became *spent*, and refuses itself if the supply equation fails.
3. **Rules change with a record,** like the member list: record `e-2` names the rules of epoch `e`. A payment names the rules it was made under. If it is held, it may still finish under those; otherwise a change of rules would leave honest notes stuck.
4. **Automatic return to the old rules: not as written.** FRONTIER counts epochs without a final block. Here an epoch ends only with a record in a block, so when blocks stop, epochs stop and the counter never runs. Counting by each member's own clock is worse: some return while a slow block of the new rules still becomes final, and there are two histories (the same argument as Theorem B in INVENTION-ONLINE.md). *Repair:* the agreement on blocks is itself kernel code and does not need the rules. When the block of the new rules fails, members agree on an **empty kernel block**. After a fixed number of empty blocks in a row the kernel returns to the old rules, at the same height for everybody. If a third is silent, there are no empty blocks either, and nothing returns; correct, because the rules are not the cause.
5. **What was paid under the new rules stays paid.** So notes need one form that all rule sets share (kernel form); a rule set adds kinds of locks, never a new kind of note.
6. **Exit law:** "a note can always move under its old lock" is a payment kind of the kernel, voted like any other. For locks with two possible spenders it goes through a block.
7. **Everything runs out** (FRONTIER, W5): see section 6. A lapse by height in a block does not fit votes: a payment could lapse between two votes and hold its note for ever.

## 8. Proofs
"Final" means that a valid count exists. Everything here needs A1 to A3 only, unless said.

**Lemma 1.** Two rivals have no quorum in the same list and epoch. Two quorums share more than a third, so an honest member; M1 forbids it. ∎

**Theorem 1.** (a) Two rivals are never both final. (b) If `x` is final in `e`, every record `j >= e` says *spent by x* or *held* with `x`, until the note is freed.
*Proof*, by induction over epochs. (a) Let `y` be valid in `e` and `x` in `k <= e`. `k = e`: Lemma 1. `k < e` with C1: record `e-1` names `x` by (b), so it does not permit `y`. `k <= e-2` with C3: the same with record `e-2`. `k = e-1` with C3: a quorum of `L_{e-1}` echoed `x` in `e-1` and a quorum of `L_{e-1}` echoed `y` in `e`; an honest member did both. By M2 he had record `e-1` and it permitted `y`; by (b) it names `x`. Contradiction. (b) Quorum of echoes and quorum of reports of `L_e` share an honest member. By M3 he echoed first, and record `e-1` or `e-2` permitted `x` (C1, C3), so the record holds `x`. Later records keep it; *spent by y* needs a valid count of `y`; a strike needs a final rival. Both excluded by (a). ∎
M4 keeps this true: a member who forgot is one who takes no more steps; his new key belongs to no list in which the old one still binds.

**Theorem 2. Nobody below a third can stop an honest owner.** His payment has no rival, so M2 never binds. In the newest epoch `e` that anyone has opened, record `e-2` exists and permits it (at most *held for x alone*). Honest members of `L_e` and of `L_{e-1}` (M6) echo it; each group alone is a quorum: C3. No record, block, leader or clock was needed. ∎

**Lemma 2 (fresh votes).** If a payee accepts under P3 a count of epoch `e`, record `e` is not yet made or is younger than a day plus the clock errors.
*Proof.* Let `W` be all bonds, `b < W/3` crooked. Honest echoers and honest reporters in record `e` each weigh more than `2W/3 - b`; together more than `4W/3 - 2b`, and all honest are `W - b`. They overlap in more than `W/3 - b > 0`. A member in the overlap signed a fresh vote before his report (M3), and the record came after the report. ∎

**Theorem 3 (freeing is safe, with A4).** Whoever accepted a payment and has an honest keeper never sees one of its notes freed. Let `p` spend note `n`, stuck in all records from `h` until it is freed. A valid count of `p` stands on a record that permits `p` for each of its notes (C1, C3), and no record from `h` on permits anything for `n`. So the count is from epoch `h+1` or before, and by Lemma 2 it was accepted at most a day and two clock errors after record `h+1` was made. Every honest reporter for `h+2` had record `h+1` before he reported, so the time in record `h+2` is not earlier than that, but for one clock error. The freeing comes seven days later by record time, again with one error. Take off `H` for handing the count over; more than four days remain to show it. The proof never asks that other notes are quiet. ∎

**Proved in Lean** (branch `lean`, d0eb3bec): Theorem 1, Lemma 2, Theorem 3 with keepers and a clock for each note, that no payment holds a note longer than its last epoch and one week, and that an accepted payment never shares a note with another, for any number of members, epochs, notes and payments. Also there: that an honest payment can always finish, and more (list in its README). Not in Lean: sampling, blocks, bonds, G4. The proofs found three faults in the earlier text: S6 punished too little, the week was counted from `h+1`, and A4 allowed a day.

**A payment that ran out** is one case of *stuck*: no echo and no count exists after its last epoch, so from then on no record permits it, and Theorem 3 applies as it stands. ∎

## 9. What the machine checked
`docs/models/joined.rs`. It tries **every order** of echoes, reports, records, crooked lies and hidden counts, inside small bounds. Results in the table below; method and limits after it.

| Case, all rules on | Members | Epochs | States | Result |
|---|---|---|---|---|
| Honest owner: nobody can stop him, in every state, without a new record | 4 | 5 | 117,796 | no fault, all orders |
| the same, one member replaced / a new one every epoch / unequal weights | 4 | 5 | 5,865,006 / 54,515,458 / 253,651 | no fault, all orders |
| the same with 7 members, 2 crooked | 7 | 4 | 3,331,665 | no fault, all orders |
| One note signed twice, same list / one replaced / one replaced every epoch / unequal weights | 4 | 3 | 23,392 / 499,248 / 2,559,155 / 58,964 | no fault, all orders |
| **One note signed twice, 7 members, 2 crooked** | 7 | 3 | 2,955,553 | no fault, all orders |
| the same, one member replaced | 7 | 2 | 902,136 | no fault, all orders |
| One note signed twice, freed after the week, spent again; same list / unequal weights | 4 | 5 | 899,134 / 1,803,801 | no fault, all orders |
| Payment on a payment, the first signed twice; same list / one replaced / unequal weights | 4 | 3 | 1,003,295 / 66,790,574 / 1,978,629 | no fault, all orders |
| the same with the week | 4 | 4 | 20,460,083 | no fault, all orders |
| Honest payment on a payment, same list / one replaced / unequal | 4 | 3 | 370,370 / 16,907,408 / 812,649 | no fault, all orders |
| One owner, two notes, three payments; same list / unequal weights | 4 | 3 | 5,946,864 / 13,934,764 | no fault, all orders |
| One owner, two notes, two payments, freed after the week; same / unequal | 4 | 5 | 1,761,895 / 3,570,768 | no fault, all orders |
| A payment that ran out, freed, note spent again; same / unequal / one replaced | 4 | 5 | 3,167 / 4,898 / 176,795 | no fault, all orders |
| A lost disk, one note signed twice, with the week | 4 | 5 | 56,902,964 | no fault, all orders |
| 284 cases: every table of weights 0 or 1 for three honest identities in three epochs (people come, go and come back), four kinds of payment each | 2 to 4 | 3 | 118,588,583 together | no fault, all orders |
| Zone steps | 4 | 2 steps | 820 | nothing stolen, nobody trapped or stuck |
| *Not finished:* two notes, three payments, with the week, same / unequal | 4 | 4 | stopped at 58,000,000 each | no fault so far, **not all orders** |
| *Not finished:* two notes, three payments, one replaced; payment on a payment, one replaced every epoch | 4 | 3 | stopped at 58,000,000 each | no fault so far, **not all orders** |
| *Not finished:* honest owner, 7 members, one replaced | 7 | 4 | stopped at 58,000,000 | no fault so far, **not all orders** |
| *Not finished:* a lost disk together with a replaced member | 4 | 4 | stopped by time | no fault so far, **not all orders** |

**One rule broken at a time. All 17 were caught,** each with a story of at most a dozen steps: C3 with one list; payee does not look into the record; own book ignored; echo after the report; record forgets what it saw; "seen alone counts as paid"; disk restored and votes on; disk restored and silent for the running epoch only; paid but silent for the week; votes of any age; week starts at once; only the quarrelled note freed; beaten payment not struck; built on a payment without its count; leaving member stops at once; two owners in one payment; crooks above a third. For zones all 3: signing unchecked, signing without the data, one signature per step.
The good ends really occur in the search (a freed note is paid again, a payment on a payment becomes final, and so on).
**One mistake of the checker was found and repaired on the way:** it forgot a report made *before* a disk was lost and so called the two-epoch rule unsafe. The table is from after the repair. Two rules changed later: S2 leaves out payments without a chance, and the week starts at record `h+2` (after the Lean proof). The rows in which a note is freed again are from after both. The others were run again after the first, except the payment on a payment with one member replaced; the state counts printed for them are from before it and slightly higher. The row "with the week" for a payment on a payment, and the unfinished rows, used the older start `h+1`.

**The checker still has the rule before the last one:** it frees all notes of a quarrel together. So its rows with two notes and a freeing, and the planted fault "only the quarrelled note freed", speak of that older rule. There a payment blocked by a freed note was not stuck itself, so its other note waited for ever; in the present rule it is stuck and gets its own week. The present rule is covered by the Lean proof and by the random networks of `bhram-vote`, not by this checker.

**Bounds.** 4 members, 7 in three rows, of which the crooked hold the largest whole share below a third; 3 to 5 epochs; at most 2 notes and 3 payments; one lost disk per run. Members of equal weight count as the same, and `x` and `y` may change places.
**What it does not check:** the program (there is none), the agreement on blocks (taken as given), signatures, sampled counting, packets and streams, eras, real time (the day and the week are events in the right order), larger numbers. A new freed note in turn signed twice is covered only by the proof, not by the machine.

## 10. What changed against the earlier papers, and why
1. **C2 is gone.** It let a quarrelled note finish in the next epoch. With the week chosen, it only served people who sign twice, and it was the hardest rule to argue.
2. **The payee's day (P3).** Without it a crook can hide a count for a week and then use it after the freeing. Found by thinking, confirmed by the checker.
3. **The week starts two records after the quarrel.** At once is wrong (checker: votes of the next epoch still count). One record later is wrong too (Lean: a record's time can be old).
4. **Every note has its own week.** The first rules left the second note of a two-note payment waiting for ever (shown by the checker). The first repair freed all notes of a quarrel together and started the week again when the quarrel changed; that let a payer put it off for ever. Now such a note counts as stuck itself and is freed by its own week.
5. **A lost disk means a new key.** "Silent for the running epoch and the next one" (old B3) is also safe in the checker, but the member must know the true epoch; a new key does not need that. Silent for the running epoch only is **not** enough: double payment.
6. **Members need not read records** for safety (M7).
7. **Versions**, so that old slips cannot be thrown at a freed note.

## 11. Constants
Epoch 10 minutes. At most five votes a second and member, only when there is something new. Packet every 20 ms. Payee's day 24 h. Week 7 x 24 h from the time in record `h+2`, and at least 900 records (at the normal pace 1,008 come in a week; if blocks stand still, the week gets longer). Era 7 days. Payee's dice 60 bits, public dice 128 bits. Signatures of votes: Ed25519 with ML-DSA-65 to start; see BETTER.md for lighter ones.

## 12. Before code
The gate of stage 1 (COMPARISON.md, section 6) is the table in section 9. Next (the owner has said yes): stage 2, public notes on seven computers. The checker's faults should become tests of the real program there.
