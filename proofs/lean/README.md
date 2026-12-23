# The voting rules, the pocket, zones and the money laws, proved in Lean 4

The rules of `docs/CHRONOFOLD-VOTE.md` (root-cause 9bad9eb) as a step-by-step machine, and what follows from them: for any number of
members, bonds, epochs, notes and payments, and every order of events. Then the pocket (`docs/BETTER.md`, C), zones (rules Z1 to Z4) and the
money laws of `crates/bhram-law` (branch lawkernel, 92e0e58). Only Lean 4.20.0, no Mathlib, no `sorry`, no axiom of our own.
Check it: `./check.sh`, or on Windows `powershell -ExecutionPolicy Bypass -File check.ps1`.
**A proof is only as good as its model.** To review, read `Model`, the first half of `Zone`, and `Lawful` in `Law`.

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
| `never_frozen` | a note signed once stays payable by that payment until it runs out | the owner signed no rival |
| `Pocket.pocket_bound` | all small payments together are at most `c (W-b)/(w-b)` | each honest member keeps his own sum at `c` |
| `Pocket.cover_is_enough`, `..._third` | the cover is never overdrawn; the members need not know how many are crooked | the same, `w` above the crooked weight (a third) |
| `Zone.reserve_covers_all` | the reserve covers every balance and every exit not paid yet, though the witnesses are ALL crooked | crooked at most a third in the main list |
| `Zone.only_owners_take`, `silent_owner_keeps` | only signed orders move money, each once; an account is exactly what came in less what its owner sent | the same |
| `Zone.data_is_open` | the data of every booked root was seen by an honest member | the same |
| `Law.supply` | never above 369,000,000, and all places together are what was issued | the block check runs; the start is right |
| `Law.nothing_from_nothing`, `none_within_an_epoch` | only the emission issues, and only when an epoch ends | the same |
| `Law.note_stays`, `module_stays` | a note that no allowed transaction spends stays; no module disappears | the same |
| `Law.exit_stays` | an exit kind of a module is never taken away | the same |
| `Law.bonds_have_a_cause` | all bonds and stakes together shrink only by what was withdrawn and what was burned for cheating; coins burned of fees or by modules do not count | the same |
| `Law.sunk_is_named` | what a module calls "sunk" is named in the block as burned or insured by modules | the same |
| `Law.day_rate` | in a day a module loses at most a tenth (or the floor) plus "sunk" | the same |
| `Law.every_coin_has_a_source`, `bound_refuses_both` | every note made outside transactions comes from new coins, fees, rewards, bonds or waiting payments | **also `BucketsBound`, which `check_block` does not check yet** |
| `Exec.play_sound` | every test vector is a run of the proved model | nothing |

"Honest payment": the owner signed no rival, the payment has two epochs left before its last one, its inputs are final, and the awake honest members are
a quorum of the lists of epochs `n+1` and `n+2` (`n` the newest record). So crooked and silent together are below a third. The theorem says that nobody can
bring the network into a state from which it does not work. That messages arrive is A5, not a theorem.

## Faults found by the proofs
In the vote rules, all repaired in the text since: S6 punished only G1 (`s6_alone_is_not_enough`); the week was counted from record `h+1` (`paper_week_can_rob`);
A4 allowed clocks to be a day wrong, the proof needs under twelve hours. In `bhram-vote`: M2 asked the newest record in place of record `e-1`,
so an honest member could be caught by G2 (vector `record-e-not-the-newest`).

**Law kernel.** Two gaps found in f498472 were closed in 92e0e58 ("sunk" is bound; every burned coin has one cause). **Still open in 92e0e58**, each shown by a block that it lets pass:
1. `to_modules_is_not_checked`: the same theft under other names. The module's money is "insured" and the pool gives it "to modules", but no bucket gets it; it becomes a note.
2. `deposit_need_not_arrive`: somebody pays into a module, the bucket stays as it was, and somebody else gets the note.
*Repair for both, one line* (`BucketsBound`): over all modules, buckets after + burned + insured + given out by module transactions + waiting payments made =
buckets before + taken in by module transactions + `to_modules`.

Read in the code, not modelled: (3) bonds are only added up, so a block that moves one owner's bond to another passes; (4) a punishment needs only that ANY module
transaction or evidence is in the block, not that it names the punished. All of these need a fault in the ledger's own core first. The kernel is there for that case.

## Assumptions, all of them
- **Vote.** Signatures cannot be forged and ids do not collide; the proof system is sound (`sound`: an owner's slip or private proof exists); all see the same records
  (the agreement on blocks is taken as given); a disk is written before signing. M4: a member with a lost disk stops, his new key is a new member. A key stolen later
  counts as crooked from the start. Records hold only payments whose slip is good.
- **Clocks and A4**, for the freed note only: honest clocks wrong by at most `c`, payee's day `D`, who was paid gets his count into every record made more than `S`
  after he accepted; `S + D + 4c < W`.
- **"Final" means that a count exists.** A payment that is final but shown to nobody for the week IS freed. The theorem protects whoever accepted it.
- **Pocket.** One pocket with one fixed limit; refilling is not modelled.
- **Zones.** One main list that does not change; a root determines its book (no collisions); deposits are credited and exits paid in order; each order has its own number.
- **Laws.** Sums do not overflow. Test faucet and zones' own modules left out. Whether a transaction is *allowed* (locks, owners, heirs) is taken from `spend.rs`, not proved.

## Not in it
Sampled counting, packets and streams, the private proof, eras, the recovery key and the emergency lock, the agreement on blocks, exit and pay of bonds.
That an exit can always be *asked for* is not in `check_block`, so no theorem says it. In the model a record writes a payment at all its notes or at none (S2 and S3 say the same). The extra refusals
of the rules (a report with two rivals, 900 records, M7) only take runs away, so the safety theorems hold with them too.

## Test vectors
`lake env lean --run Vectors.lean 300 > ../../crates/bhram-vote/vectors/lean.txt`: 8 written and 300 random runs. `Exec.lean` is the machine as a program, with the proof that each
of its steps is a step of the model. The crate replays them. They cover the echo rule, counts by C1 and C3, records, and the week; not parents, changing lists or signatures.
That ties program and proof together on these runs; it does not prove the program.
