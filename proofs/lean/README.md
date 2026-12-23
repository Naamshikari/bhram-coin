# The voting rules, the pocket, zones and the money laws, proved in Lean 4

The rules of `docs/CHRONOFOLD-VOTE.md` (root-cause 96ba24f; eras and bits: branch vote, d25ec61 and b38467a) as a step-by-step machine, and what follows from them: for any number of
members, bonds, epochs, notes and payments, and every order of events. Then the pocket (`docs/BETTER.md`, C), zones (rules Z1 to Z4) and the
money laws of `crates/bhram-law` (branch lawkernel, 1ffde87 and the look-up of new keys after it). Only Lean 4.20.0, no Mathlib, no `sorry`, no axiom of our own.
Check it: `./check.sh`, or on Windows `powershell -ExecutionPolicy Bypass -File check.ps1`.
**A proof is only as good as its model.** To review, read `Model`, the first half of `Zone`, `Lawful` in `Law`, and `Act` in `LawHonest`.

## Results
A1: crooked bonds below a third in every member list.

| Name | Says | Needs |
|---|---|---|
| `no_double_payment` | two conflicting payments are never both final | A1 |
| `s6_complete` | if they ever are, evidence G1, G2 or G3 against more than a third of some member list lies on the table, once the record of the earlier epoch is made | nothing about bonds |
| `s6_just`, `no_framing` | who keeps M1 to M3 is never caught by it | nothing about bonds |
| `final_stays` | final stays final through all later records and any change of lists; records name it until its notes are freed | A1 |
| `spent_for_ever` | *spent* never changes and its notes are never freed | nothing about bonds |
| `week_is_safe` | who accepted a payment never sees one of its notes freed | A1, clocks, A4 |
| `one_note_one_payee` | two accepted payments never share a note, also across freeings | the same |
| `no_payment_from_nothing` | every input of a final payment goes back to coins made by blocks | A1 |
| `honest_payment_gets_final` | from every state the awake honest members alone can finish an honest payment, at once, with the records that are there | below |
| `time_to_show` | before a note of an accepted payment is freed, a record showed the quarrel at least a week less two clock errors earlier (acceptance: a week less the payee's day and four errors) | A1 |
| `silence_costs_nothing` | until a record shows a quarrel, every record from his epoch on names the payment; the payee may keep silent | A1 |
| `record_never_blocked` | from every state the awake honest members alone can report and a correct record follows, whatever crooks signed or hid | awake honest members are a quorum of the running list; below |
| `Bits.bits_say_all`, `bits_only_fall` | bits can say every set of echoes in every stream; more echoes never take one back | nothing |
| `Eras.same_answer`, `nothing_old_comes_back` | a record with two trees (E1 to E4) permits exactly what one with all marks permits, if the claims reach far enough; else it says no. Nothing old comes back | claims are true (paths in closed trees) |
| `never_frozen` | a note signed once stays payable by that payment until it runs out | the owner signed no rival |
| `Pocket.pocket_bound` | all small payments together are at most `c (W-b)/(w-b)` | each honest member keeps his own sum at `c` |
| `Pocket.cover_is_enough`, `..._third` | the cover is never overdrawn; the members need not know how many are crooked | the same, `w` above the crooked weight (a third) |
| `Zone.reserve_covers_all` | the reserve covers every balance and every exit not paid yet, though the witnesses are ALL crooked | crooked at most a third in the main list |
| `Zone.only_owners_take`, `silent_owner_keeps` | only signed orders move money, each once; an account is exactly what came in less what its owner sent | the same |
| `Zone.data_is_open` | the data of every booked root was seen by an honest member | the same |
| `Law.supply` | never above 369,000,000, and all places together are what was issued | the block check runs; the start is right |
| `Law.nothing_from_nothing`, `none_within_an_epoch` | only the emission issues, and only when an epoch ends | the same |
| `Law.note_stays`, `module_stays`, `exit_stays` | a note that no allowed transaction spends stays; no module and no exit kind disappears | the same |
| `Law.owner_keeps` | an owner's bonds and stakes never shrink while he withdraws nothing and there is no proof of cheating against his validators | the same; no recovery changes the owner meanwhile |
| `Law.buckets_bound`, `every_coin_has_a_source`, `no_free_note` | what goes into a module arrives; every note made outside transactions comes from new coins, fees, rewards, bonds or a payment on a module's meter | the same |
| `Law.day_rate` | in a day a module loses at most a tenth (or the floor) plus what was burned or insured | the same |
| `Law.honest_blocks_pass` | **no false alarm:** every block that the ledger makes by its own rules passes `check_block`, and so does the next | `Act` lists every movement of money the ledger has |
| `Exec.play_sound` | every test vector is a run of the proved model | nothing |

"Honest payment": the owner signed no rival, the payment has two epochs left before its last one, its inputs are final, and the awake honest members are
a quorum of the lists of epochs `n+1` and `n+2` (`n` the newest record). So crooked and silent together are below a third. The theorem says that nobody can
bring the network into a state from which it does not work. That messages arrive is A5, not a theorem.

## Faults found by the proofs
In the vote rules, all repaired in the text since: S6 punished only G1 (`s6_alone_is_not_enough`); the week was counted from record `h+1` (`paper_week_can_rob`);
A4 allowed clocks to be a day wrong, the proof needs under twelve hours. In `bhram-vote`: M2 asked the newest record in place of record `e-1`,
so an honest member could be caught by G2 (vector `record-e-not-the-newest`).

**In `bhram-vote` b38467a, found here, by reading and by the theorems named; not run as tests:**
1. *Late starters stop the network for ever* (`late_starters_stop_everything`). A member that starts new and sees votes of epoch `n+2` opens it and never reports for `n+1`. Four members, one crooked: one
   honest member on time, his vote and the crook's for epoch 2 are enough to pull the two late ones over; record 1 never has more than two reports. *Repair:* who has a seat in epoch `n+1` and never signed opens that one.
2. *Bits do fill a message* (`Bits.three_packers_fill_a_vote`). Packets with one junk id each make one run of 8 bytes each. Three packers with 2^20 of them make every honest whole vote longer than
   `VoteMsg::MAX_BYTES`. Who has all earlier votes can follow by changes; who missed one cannot read a report again. *Repair:* runs that jump the gaps, raw chunks when shorter, and the packet limit checked in the streams.
3. *A trap in E4* (`Eras.next_record_may_refuse`), before the code: S2 must hold what the record that gave the chance permitted, and not ask the newest record again. Else a final payment is lost at the turn of an era.

**Law kernel.** All repaired in 1ffde87: "sunk" was bound to nothing; burned coins counted twice; money "from the insurance pool to modules" and money paid into
a module need not arrive; bonds were compared only as one sum; any module transaction allowed a punishment.
The other way round, 1ffde87 refused an honest block (`caught_in_the_same_block`): a validator who bonds and is caught cheating in one block. The random test found it, its worker repaired it.

## Assumptions, all of them
- **Vote.** Signatures cannot be forged and ids do not collide; the proof system is sound (`sound`: an owner's slip or private proof exists); all see the same records
  (the agreement on blocks is taken as given); a disk is written before signing. M4: a member with a lost disk stops, his new key is a new member. A key stolen later
  counts as crooked from the start. Records hold only payments whose slip is good.
- **Clocks and A4**, for the freed note only: honest clocks wrong by at most `c`, payee's day `D`. Who was paid has his count in every record made more than `S` after
  he accepted AND after the first record, of his epoch or later, that shows a quarrel with his payment. So he may do nothing at all until he sees a quarrel. `S + D + 4c < W`.
- **P4 needs the payee back.** He may be silent, but not absent: his wallet must read a record within the time `S` after the first one that shows a quarrel, and show the count. `offline_payee_loses` is the shortest story
  (one crook of four, exact clocks): accepted, then offline for the week, money gone. The old P4, which showed the count at once, did not need this. Three records without booking are not needed for safety.
- **The next record** also needs, outside the model: blocks are made and a maker who is honest gets his turn; reports, packets and slips named by honest members reach him; the count of an open parent that an
  honest report rests on can still be booked. "Less than a third crooked" alone is not enough: honest members who are off count with the crooks.
- **"Final" means that a count exists.** A payment that is final but shown to nobody for the week IS freed. The theorem protects whoever accepted it.
- **Pocket.** One pocket with one fixed limit; refilling is not modelled.
- **Zones.** One main list that does not change; a root determines its book (no collisions); deposits are credited and exits paid in order; each order has its own number.
- **Laws.** Sums do not overflow. Test faucet and zones' own modules left out. Taken from the code, not proved: that a transaction is *allowed* (locks, owners, heirs: `spend.rs`),
  that the votes shown against a validator are genuine, and that the lists of changed notes and bonds are complete. A bond's owner is fixed; recoveries are not modelled.
  `honest_blocks_pass` speaks of money. A false alarm from a look-up (as the one above), from the lock rules or from a time or height is outside it, except for the look-up of a validator's key.

## Not in it
Sampled counting, how packets travel, the private proof, the recovery key and the emergency lock, the agreement on blocks, waiting times of bonds.
That an exit can always be *asked for* is not in `check_block`, so no theorem says it. In the model a record writes a payment at all its notes or at none (S2 and S3 say the same). The extra refusals
of the rules (a report with two rivals, 900 records, M7) only take runs away, so the safety theorems hold with them too.

## Test vectors
`lake env lean --run Vectors.lean 300 > ../../crates/bhram-vote/vectors/lean.txt`: 8 written and 300 random runs. `Exec.lean` is the machine as a program, with the proof that each
of its steps is a step of the model. The crate replays them. They cover the echo rule, counts by C1 and C3, records, and the week; not parents, changing lists or signatures.
That ties program and proof together on these runs; it does not prove the program.
