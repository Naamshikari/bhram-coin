# Who needs which votes: the traffic of the joined design

23 Dec 2026. Arithmetic (`models/traffic.py`), no measured network. **The old figure of about 680 payments a second on 20 Mbit/s (ROOT-CAUSE.md, BETTER.md A) was too high:** it left out what payees download, what block votes cost, and that today's wallet signatures are 5 times larger than the slips it assumed. As the rules stood before today it would even have been 4.6 a second at 100 members and 0.5 at 1,000.

## The root
One vote covers all payments of all streams. But the text treated a count as something that belongs to one payment, and sent it around once per payment. And every vote went to everybody, though almost nobody needs it.

| Who | Needs | Gets now |
|---|---|---|
| **Payee** | votes of more than two thirds, once, for his payment | fetches them himself: all votes up to 100 members, 139 opened by secret dice above. A shop fetches the votes of a moment once for all its payments |
| **Member** | nothing in order to echo. Only for a payment that spends an unsettled payment (M5), and to know that a new epoch has begun | one **certificate** every 5 s (10 s above 1,000 members): all votes up to 100 members, above that opened by public dice. It proves every payment up to its heads |
| **Counter** | the votes of his region of 32 | each member sends his votes to three counters of his region, at most 5 a second, only when there is something new |
| **Block maker** | the reports, once an epoch | everybody gets these |
| **Keepers, from the payee** (P4) | the count of his payment, on disk, at three members or more, in case he goes offline | the 32-byte id first. Who lacks votes asks for them; one missing vote covers thousands of payments. The table below does not count this |

## Payments a second
A fifth of the line stays free. The line counts both ways; the figure is for a member who is counter at the time. Five votes a second, 20 streams.

| | Line | 100 members | 1,000 | 10,000 |
|---|---|---|---|---|
| **Private, first version** (every member reads every proof) | 20 Mbit/s | 2.4 | 1.9 | 2.1 |
| | 50 | 10 | 9 | 10 |
| | 100 | 22 | 22 | 22 |
| **Private, later** (slip only, proofs folded) | 20 | **184** | **290** | **423** |
| | 50 | 770 | 1,460 | 1,960 |
| | 100 | 1,750 | 3,420 | 4,520 |
| **Public, today's signatures** (Ed25519 + ML-DSA-87 with the key, about 7.6 KB) | 20 | 69 | 67 | 79 |
| | 50 | 290 | 340 | 370 |
| | 100 | 660 | 790 | 840 |

- Fixed cost before the first payment: 1.9 Mbit/s with 7 members, 8.4 with 100, 10.1 with 1,000, 9.4 with 10,000. On a 20 Mbit/s line half is gone. Half of that is duty as a counter, which rotates.
- One payment costs a member, at 100 members: slip 15 kbit, and 26 kbit for his share in serving the payee. At 1,000 and more the slip is nearly everything.
- A public payment could be as light as a private slip if public notes also had one-time keys. That is a change of the note, not decided.
- Five votes a second instead of the twenty of ROOT-CAUSE.md section 8: about 0.1 s more, so roughly 0.75 s in place of 0.66 s for the typical payment. Twenty votes a second would put 22 Mbit/s on a counter.
- A payee loads 0.32 MB at 100 members, 0.67 MB above. Sending only the Ed25519 half first would cut that to a third and give up protection against quantum computers for the minutes until the record. **Not taken.**
- At 10,000 members a block takes about ten minutes, one per record.
- Processor, disk and the fold are not in this table; the fold limits "later" as BETTER.md A says.

## Exceptions that can never be full
Until now a vote listed the payments it does not echo, and the list was bounded. Owners who sign about 2,000 notes twice per packer filled the share of honest packers and stopped their streams. Now **one bit for each place in a stream**: 1 means "not echoed". Nothing is ever full, and heads never have to wait for it.
- Places are packet number x 256 + position. Bits lie in chunks of 2,048 (256 bytes) under a root of their own; a chunk that is missing is all 0. The leaf of a stream in a vote: packer, number of packets, root of the packets, root of the bits.
- A bit may go from 1 to 0, never back. A vote travels with the changes since the last one; who missed one asks for the whole set, written as runs.
- To open a vote for a payment: its place and path, the chunk and its path. Shorter than the two neighbours in a sorted list.
- An attacker still costs everybody about three bytes per rival note and member, and he needs a real note for each, locked for a week.
- Not taken: closing the epoch early when a stream is full. It is safe, but it lets an attacker set the pace of epochs, and with it how soon payments run out.

## Records that are not copied (point 5)
- `plan` should return only the changes and share the rest: a persistent tree for the marks, never a clone of all of them.
- **The payee needs to be shown that a record says *nothing* about his note** (C1). So the marks need a sparse tree by note number, whose root is updated along the path of each changed note only: some 30 hashes per mark, instead of reading all marks.
- One such tree per era. Closed eras never change; their roots are constants. The record's id is the hash of the previous id, the open era's root, the root of the held notes, the lists and the rules.
- Held notes are few and stand in a small tree of their own, so quarrels and the week are found without a walk through all marks.

## Is it still safe?
- Bits and regions change how a vote is written and carried, not what it says. Lemma 1 and Theorem 1 do not see them.
- Members who do not get all votes: no safety rule uses another member's votes, except M5 and the counts in blocks, and both take only a real count.
- *(Later on 23 Dec: P4 now asks for at least three keepers, each note has its own week, and both are proved in Lean, d0eb3bec. CHRONOFOLD-VOTE.md sections 2, 4 and 6 count; what follows is the first argument, for a payee who keeps his count himself.)*
- **P4 changes the time when a count is shown.** *Claim:* a payee who shows his count as soon as a record shows a quarrel with his payment never loses it. *Proof.* The payment was final in epoch `e`, the quarrel stands since record `h`, so `e <= h+1` (section 6). He sees it in record `max(e, h)`, at the latest `h+1`, or at his acceptance if that is later. Every honest reporter for `h+2` had record `h+1` before, so record `h+1` was made before the time in record `h+2` plus one clock error. The freeing comes a week after that time, less one error. So a week less two clock errors, six days, are left after the record; and after an acceptance that comes later still at least four days, as in Theorem 3. Both are more than the four days of A4. ∎
- In the checker a payee may be silent up to the freeing itself, so this rule is inside what was tried (`payee_shows`). In Lean one line of the model changes; the statement stands in the vote text under A4. **Not yet proved there.** The line in `Model.lean`, `Made`, now `s.accepted p e a → a + N.S < F → e ≤ k + 1 → shown p`, becomes: `s.accepted p e a → a + N.S < F → (∃ j, e ≤ j ∧ j ≤ k ∧ (the record j shows a quarrel that touches p) ∧ s.made j + N.S < F) → shown p`. It asks less of the payee, so `week_is_safe` must be proved again; the step needed is `s.made (h+1) ≤ s.clock (h+2) + c`, which the repair of the week already uses.
