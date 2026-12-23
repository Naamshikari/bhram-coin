# The voting rules, proved in Lean 4

The rules of `docs/CHRONOFOLD-VOTE.md` (root-cause 21f3ca2) as a step-by-step machine, and what follows from them. For any number of
members, bonds, epochs, notes and payments, and every order of events. Only Lean 4.20.0, no Mathlib, no `sorry`, no axiom of our own.
Check it: `./check.sh`, or on Windows `powershell -ExecutionPolicy Bypass -File check.ps1`.

| File | Content |
|---|---|
| `Weight` | bonds, quorums, two quorums share more than a third |
| `Model` | slips, versions, votes, reports, records, counts, the week, crooked members. **Read this one:** a proof is only as good as its model |
| `Safety` | Theorem 1 from the records alone |
| `Honest` | from the steps to the history; nobody can be framed |
| `Week` | Lemma 2 and Theorem 3, with clocks |
| `Main` | the results |
| `Examples` | two runs, step by step, in which rules of the paper fall short |

## Results (`Main`, `Examples`)
| Name | Says | Needs |
|---|---|---|
| `no_double_payment` | two conflicting payments are never both final | A1 |
| `two_final_proves_guilt` | if they are, more than a third of some member list is provably guilty (G1, G2 or G3 below) | nothing about bonds |
| `no_framing` | who keeps the rules is never provably guilty | nothing about bonds |
| `final_stays` | final stays final through all later records and any change of lists; records name it until its notes are freed | A1 |
| `spent_for_ever` | *spent* never changes and its notes are never freed | nothing about bonds |
| `week_is_safe` | who accepted a payment never sees one of its notes freed, **if the week is counted from record h+2** | A1, clocks, A4 |
| `week_is_safe_by_pace` | the same with the paper's count (from h+1), if that many records really take longer than S + D + 2c | A1, A4, the pace |
| `one_note_one_payee` | two accepted payments never share a note, also across freeings | as `week_is_safe` |
| `no_payment_from_nothing` | every input of a final payment goes back to coins made by blocks, and an honest member checked the payment | A1 |
| `s6_alone_is_not_enough` | rule S6 as written can miss a real double payment completely | (a run) |
| `paper_week_can_rob` | the week counted from h+1, without the 900 records, can take the note from an honest payee | (a run) |

## Two faults and one gap found in the rules
1. **S6 punishes too little.** Crooks above a third echo `x` in epoch 1, leave it out of their *reports*, and echo rival `y` in epoch 2.
   Both become final, and nobody signed rivals in one epoch. Three kinds of evidence must cost the bond:
   **G1** rivals in one epoch (S6 today); **G2** rivals in epochs `e` and `e+1` while record `e` does not permit the second;
   **G3** a report that leaves out a payment that the same member echoed in that epoch.
2. **The week starts one record too early.** A record's time is the middle of the report times, and the record can be *made* much later
   (one third of the reports comes late). Example: the time written says hour 0, the record is made at hour 120, a payee accepts at 120, the note is free at
   168: 48 hours to show the count, not the four days promised. The rule "at least 900 records" hides this as long as an epoch
   really takes ten minutes; that is a second assumption. *Repair:* count from the time in record `h+2`. Reporters for `h+2` had record `h+1`
   in hand, so its time cannot be old. Cost: one epoch.
3. **Gap, not a shown fault: the clocks.** Record times are wrong by a clock error too, at both ends of the week, so the proof needs
   `S + D + 4c < W`. With 4 days, 1 day and 7 days that is `c` under twelve hours; A4 allows "less than a day". Either A4 says twelve hours, or the week
   is nine days. (We have no run that robs somebody with clocks between twelve and 24 hours wrong; the proof just does not reach there.)

## Assumptions, all of them
- **A1** crooked bonds below a third in every member list. A key stolen later counts as crooked from the start.
- **Built into the model:** signatures cannot be forged and ids do not collide (a vote of an honest member appears only when he signs); the proof
  system is sound (`sound`); all see the same records (the agreement on blocks is taken as given); a disk is written before signing. M4: a
  member with a lost disk stops, his new key is a new member.
- **Clocks and A4**, for the freed note only: honest clocks wrong by at most `c`, payee's day `D`, who was paid gets his count into every record
  made more than `S` after he accepted; `S + D + 4c < W`. See gap 3.
- "Final" means that a count *exists*. A payment that is final but shown to nobody for the week IS freed; that is the price the paper names.
  The theorem protects whoever *accepted* it.

## Not in it
Progress (Theorem 2), sampled counting, packets and streams, the private proof itself, zones, the recovery key and the emergency lock, the agreement on
blocks, bonds as money (exit, pay, start), and that any program does what the model says.
In the model a record writes a payment at all its notes or at none (S2 and S3 say the same). The extra refusals of the paper (a report with two rivals,
a week of at least 900 records, M7) are not in the model; they only take possible runs away, so the safety theorems hold with them too. `paper_week_can_rob` does not.
G2 speaks of the record that is there: while record `e` is not made yet, nobody outside can show that evidence.
