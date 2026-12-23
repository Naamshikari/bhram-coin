# The root cause: who must remember that a note was spent? (22 Dec 2026)

[S] sourced, [D] derived here, [O] opinion, [U] could not be read. Web papers were read through a summarising fetcher; recheck a number before publishing it.
Status: paper work, round 2, with a small model checker (`docs/models/handover.rs`) and two calculation scripts. Nothing is built. Nobody outside has reviewed it. Written without reading branch `beyond`; the comparison is in COMPARISON.md.
Sections 1 to 4 are round 1. Where round 2 found them wrong, section 5 onward counts: one round of votes instead of two, and the mark is the whole 32-byte note number, not 10 bytes.

## 1. One page

Anna has a note. Only one thing can go wrong: she gives it to Ben and also to Cara. Only Anna can do that. What other people do with their own notes has nothing to do with it.

**So nobody has to put all payments in one row.** A row needs somebody who says "you first": a leader, a committee, a draw. We need only this: whoever is asked about the second payment already knows the first.

**How many must remember?** More than two thirds of everybody. Suppose fewer know that Anna paid Ben. A third of all may be crooks, and another third may be slow tonight. Then everybody who knows is lying or silent, and Cara sells to Anna. That is a theorem, no trick gets below it. A hundred people drawn by lot are the hope that asking a few is enough. That hope is today's problem.

**So let everybody remember.** When a payment comes by, every member writes the number of the note into his book, once, and never a second payment of the same note. That is all. Nobody is drawn. Nobody leads.

**A million books?** What goes into the book is tiny: 10 bytes, a phone number. The heavy work, checking that the note is real and Anna's, is done once, by anybody, who attaches a short proof that all others check in a hundredth of a second. More members share more of the heavy work. So more members make it faster, until every home line is full of phone numbers: about 60,000 payments a second, roughly what the whole world pays without cash today.

**How does Ben know that two thirds wrote it down?** He cannot ask a million people, and he should not believe somebody who says "I counted". First somebody seals all the books, so that no answer can be changed. Then Ben throws his own dice and opens about 120 books that the dice picked. If fewer than two thirds had written the note, all 120 agreeing would be less likely than one in a billion billion.
The old lottery used luck to choose who decides. One unlucky draw, and everybody suffered. Here everybody decides. Luck only checks, every buyer has his own dice, and nobody can see or push them.

**Crooks** with less than a third can neither fool Ben nor stop the others. To cheat once, more than a third of everybody would have to write two different things, and each of them loses his deposit.

**When the network is cut in two, or half of it sleeps,** large notes wait until two thirds are back. That is a theorem too. Small money goes on: Anna shows more money than she spends. Even if she does the same in every piece of the network, there is enough for all. It is the same rule as in the village without internet. One rule for the village and the world.

**What is left to agree on?** Who is a member, who earned what, and which old pages can be thrown away. That happens every ten minutes in the background. It may be late. Payments do not wait for it.

## 2. What is needed, and the walls

**The need.** Not "one history". Not even "a note is never accepted twice". Only: *everybody who honestly accepted a note gets its full value, and no value appears from nothing.*

**Single owner, no consensus. [S]** If each piece of money has one owner, preventing double spends has [consensus number 1][cn]: it is as easy as shared memory. The number rises only when several people may spend the same thing. So leaders, blocks, draws and time-outs are not needed for paying.

**Law A, who must remember. [D]** Assume an honest payment must go through although members with a share `b` of the weight stay silent, messages can be late without limit, the payer's device can be copied, and the attacker sees whom a payee contacts and controls a share `b`. If a payment spends the share `φ` of the money the payer has put up for it, and every honest payee must be paid in full, then on acceptance members with **more than `2·b·φ`** of the weight must have heard of the payment.
*Proof.* Suppose `2bφ` is enough. The payer runs `1/φ` payments one after the other. Together at most `2b` of the weight has heard of them. Split these members in two halves of at most `b`: one half is the attacker's and forgets, the other is slow. The next payee sees exactly what he would see from an honest payer with `b` of the weight silent, so he must accept. Now `1/φ + 1` payees are owed `φ` each: more than was put up. ∎
For a whole note `φ = 1`: more than `2b`, and since only `1 - b` may be answering, `b < 1/3`. That is the old bound of [Bracha and Toueg][bt] and of [Byzantine quorum systems][mrw].

What Law A says about our problem:
- A drawn committee is a bet against it. [D] To keep a cheater with 25% of the weight from winning a third of the seats in a million million draws needs 1,449 seats; with 30%, 9,650; at one third, no number is enough. With 100 seats he wins one draw in 36.
- "Every payment needs everybody" and "more members make it faster" fight each other. Three doors stay open: make what everybody hears tiny (Law B), let everybody hear about many payments at once (candidate 9), or spend a small share `φ` of what you show (candidate 13).

**Law B, how small a memory can be. [S]** To recognise spent notes and wrongly refuse at most a share `ε` of the others takes at least [`log2(1/ε)` bits per note][carter], whatever the trick. 20 to 40 bits are the floor; we use 80.

**Law C, a code does not split the memory. [D]** With `n = 3f+1`, a payee hears `2f+1` answers of which `f` may be lies. A code that spreads one fact over `k` members needs `k + 2f ≤ 2f + 1`, so `k = 1`: everybody keeps the whole fact. Pieces help only when all have first agreed on a common root.

**Law D, counting takes time. [D]** If a member can listen to `d` others per step, hearing from two thirds of `n` takes at least `log(2n/3)/log(d)` steps. More members can mean more payments per second, never a faster single payment.

| Known wall | Says | Door we use |
|---|---|---|
| [FLP 1985][flp] | no fixed procedure always reaches agreement when messages can be late and one member may stop | payments are not agreement; only the background seal is, and it may be late |
| One third, [Bracha-Toueg][bt], partial synchrony | no safety and progress with `n ≤ 3f` | none for whole notes. For small money: cover (Law A with `φ < 1`) |
| [CAP][cap] | a cut network cannot be both open everywhere and never wrong | open with more than two thirds; elsewhere open with cover: wrong, but paid |
| [Participation][cappos] | a system that adapts to who is awake cannot also stay final in a split | a sleeping member counts as silent, he is not forgotten |
| [Message floor][dr] | agreement needs about `f²` messages if the attacker can delete messages after they are sent | dice and trees; we assume a sent message cannot be recalled |
| Law D | time grows with `log n` | none |

## 3. Sixteen structures, attacked

| # | Structure | What killed or limited it | Verdict |
|---|---|---|---|
| 1 | Better lottery: more seats, better dice | Still luck, see the seat numbers above | dead |
| 2 | Secret witnesses per note, self-chosen by hidden lots | Bad luck hits one note only, but the thief makes many notes until one is lucky. At 30% this needs over ten thousand signatures per note | dead for whole notes |
| 3 | Avalanche-style polling | [Two undecided parties can delay a decision for very long][ava]; the repaired version stands only about `√n` cheaters | dead |
| 4 | Chips that sign once; quantum one-shot signatures | [A kit under 1,000 dollars][tee] took the attestation keys of Intel and AMD; one broken chip copies without limit. The quantum version is a real cure but needs quantum memory | dead online |
| 5 | The cheat exposes himself (own signed history) | Names the thief after the goods are gone, any number of victims | dead alone; used on members |
| 6 | Shout and wait: "nobody objected" | A jammer or a cut makes silence | dead; useful as an extra belt |
| 7 | **Everybody echoes, dice only check** | See section 4 | **survives, the core** |
| 8 | Shards: each note has its own small group | A small group can be bought or drawn badly | dead |
| 9 | **Share the work, never the vote**: many writers, each proves his whole batch, all members vote on every batch root | A writer can stall his own customers; needs proof folding and 3 to 8 s | survives, for growth |
| 10 | Coded memory without a common root | Law C | dead |
| 11 | A few bonded members guarantee | The guarantor promises one bond to many payees: the double spend again, one floor up | dead alone |
| 12 | The payee is the only witness (note made out to him, channel) | Nothing to attack; money is tied to one partner | survives for regular partners |
| 13 | **Pocket: remember in proportion to the risk** | Needs more money shown than spent | survives, for small money, splits and nights |
| 14 | Everybody checks a random slice and shouts | A cut network does not hear the shout: false money | dead for payments; good where ten minutes are left |
| 15 | Votes with keys revealed later (no signatures) | A late message can be forged | dead |
| 16 | One radio or satellite tells everybody | The transmitter is an owner; jamming | dead as judge, fine as postman |

[cn]: https://arxiv.org/abs/1906.05574
[bt]: https://ecommons.cornell.edu/entities/publication/330fe433-1594-4e4d-bbf3-6ccfb779999c
[mrw]: https://arxiv.org/pdf/cs/9908011
[carter]: https://www.cs.huji.ac.il/~segev/papers/ApproximateMembership.pdf
[flp]: https://groups.csail.mit.edu/tds/papers/Lynch/jacm85.pdf
[cap]: https://arxiv.org/pdf/2010.13711
[cappos]: https://ar5iv.labs.arxiv.org/html/2006.10698
[dr]: https://arxiv.org/abs/1805.03391
[ava]: https://arxiv.org/pdf/2401.02811
[tee]: https://www.bleepingcomputer.com/news/security/teefail-attack-breaks-confidential-computing-on-intel-amd-nvidia-cpus/amp/

## 4. The survivor: everybody echoes, dice only check

Round 1 sketch; the exact protocol follows in round 2.

1. A payer sends his payment to any member (the packer). The packer makes a packet: payments, their marks (10 bytes each), one root, a proof that all of them are valid.
2. Every member who holds the marks and his own piece of the packet **echoes** it: once per note and epoch, for good. A note he already echoed for another payment is named as an exception.
3. Echoes with more than two thirds of all weight make the packet **certified**. Nobody else can get those notes.
4. Members who saw that count **confirm** it. Confirmations with more than two thirds make it **final**: no later clean-up can forget it.
5. Counting: votes are collected in groups, a root is fixed first, then dice pick which votes are opened. Readers check about 250 opened votes (dice made from the root) or about 120 (their own secret dice), for 10,000 members as for a million.
6. Every ten minutes all members close the epoch in the background: old marks go into one root, stake changes and pay are settled. If that is late, payments go on.

# Round 2

## 5. The exact protocol

**Assumptions.** (B1) In every member list the crooked hold less than one third of the weight. (B2) Signatures cannot be forged, hashes do not collide. (B3) An honest member writes to disk before he signs and never signs again from an old copy of his disk; a member who lost his book stays silent for two epochs. (B4) For progress only: messages between honest members arrive at some time. No clock, leader, draw or time limit is used for the safety of a payment.

**Words.** *Weight*: a member's share of the locked bonds. *Epoch* `e`: about ten minutes, with one member list `L_e`. *Quorum of `L_e`*: more than 2/3 of its weight. *Slip*: `(note number, payment id, signature by the note's own one-time key)`. *Rivals*: two slips with the same note number and different payment ids. *Seal* `e`: the agreed closing record of epoch `e`; for each note it says nothing, SPENT(z), or HELD(set of payments seen).

**Paying**
0. All notes in one payment have one owner. (Added after the comparison: with two owners, one can sign a rival for his note and leave the other's note hanging. Swaps go through a shared contract and a block.)
1. The wallet writes the slips to disk, then sends them to two members (packers). After a crash it sends the same slips again, never new ones.
2. Each packer keeps one numbered stream of packets. A packet leaves every 20 ms, in coded pieces.
3. **Echo.** A member who has the packet and has checked it writes `note -> payment` in his book for the current epoch. Every 50 ms he signs one vote: the vector of stream heads he has, plus the root of his exceptions (slips he refuses). A vote therefore covers every payment in every stream.
   - E1: one payment per note and epoch, never changed.
   - E2: an older own echo still binds him, until a later seal says nothing about that note.
   - E3: after his report for epoch `e` (below) he echoes nothing more in `e`.
   - E4: a payment that spends a note made in the last epoch is echoed only by a member who has the proof that the note's own payment is final.
4. **Count.** Any member can be a counter. He puts the votes under one root and shows opened votes ("pages"). Let `s` be the newest seal the payee knows. A count of quorum weight in epoch `e` is **valid** if one of these holds:
   - C1: `s` is seal `e-1`, and it says nothing about the note or HELD(this payment only).
   - C2: `s` is seal `e-1`, it says HELD with a rival, seal `e-2` says nothing about the note, and the echoes of epoch `e` are a quorum of `L_{e-1}` as well as of `L_e`.
   - C3: `s` is only seal `e-2`, it says nothing or HELD(this payment only), and the echoes are a quorum of both lists.
   A member who leaves goes on echoing for one more epoch, so that C2 and C3 can be met.
5. **A valid count is final.** One round.

**Closing an epoch, in the background**
6. Each member reports: every payment he echoed in `e` for which he has seen no valid count. The rest is a root.
7. All members agree on one set of reports of quorum weight (any ordinary agreement by all; the proposer changes in turn). The seal follows from that set by a fixed rule: an older SPENT stays; a payment shown with a valid count of epoch `e`, or of `e-1` if seal `e-1` holds it, becomes SPENT; every other payment seen or held becomes HELD.
8. Epoch `e+1` opens at a member when he has reported for `e` and has seal `e-1`. If a seal is late, the open epoch simply gets longer. Payments go on.
9. Bonds, new members, leaving members, pay and punishments change only in a seal, and take effect one epoch later.
10. Books older than one epoch are thrown away, except for notes that the seal holds.

## 6. Proofs

"Final" means: a valid count exists. All statements need B1 to B3 only.

**Lemma 1. Two rivals cannot both have a quorum of the same list in the same epoch.** Two quorums share more than 1/3 of the weight, so at least one honest member, who echoed both. E1 forbids it. ∎

**Theorem 1.** (a) Two rivals are never both final. (b) If `x` is final in epoch `e`, every seal `j >= e` says SPENT(x) or HELD with `x` in it.
*Proof,* by induction over epochs; assume both for all epochs before `e`.
(a) Let `y` be valid in `e` and a rival `x` valid in `k <= e`. `k = e` is Lemma 1. Let `k < e`.
- C1: by (b) seal `e-1` names `x`. C1 wants a seal that does not. Contradiction.
- C2: by (b) and "seal `e-2` says nothing", `x` was not final before `e-1`, so `k = e-1`. A quorum of `L_{e-1}` echoed `x` in `e-1`, a quorum of `L_{e-1}` echoed `y` in `e`: an honest member did both. By E2 a seal from `e-1` on must have said nothing about the note; by (b) none did. Contradiction.
- C3: if `k <= e-2`, seal `e-2` names `x`, contradiction as in C1. If `k = e-1`, as in C2.
(b) Seal `e` itself: more than 2/3 echoed `x`, more than 2/3 reported, so an honest member did both, and by E3 in that order. He reports `x`, or he has its count and shows it. So the seal holds or spends `x`. Later seals keep what is held, and turn it into SPENT(y) only on a valid count for `y`, which (a) excludes. ∎

**Theorem 2, nobody below one third can stop an honest payer.** If the payer signs one payment per note, honest members never have a reason to refuse it. With honest weight above 2/3 that is reachable, the count comes after one spread and one vote. The crooked can only be silent, lie to a counter, or be a dead packer or counter; each costs a second try, none needs an election. If an epoch closes in between, the seal holds only this payment, and C1 lets it finish. ∎

**Theorem 3, why a note signed twice may stay held.** With one round and crooks up to one third, no rule can always release a note whose owner signed two payments.
*Proof.* `n = 3f+1`. World 1: `x` was echoed by `f` crooks and `f+1` honest members and is final. The close hears `2f+1` members: one honest `x`-echoer, `f` honest `y`-echoers, `f` crooks who say `y`. World 2: only that one honest member echoed `x`. The close sees the same. Releasing is wrong in world 1, so it can never be done. ∎ This is the known price of one-round agreement; [published bounds][fastb] need at least `5f - 1` members for one round with recovery.

**What was tried by machine.** `handover.rs` plays one note with two rival payments through three epochs, crooks signing everything for everybody. It is a model of the rules, not of any code.

| Case, first count final | Tried | Result |
|---|---|---|
| 4 members, 1 crooked, breadth first | 12,000,001 states, then stopped | no fault so far; **not exhausted** |
| 4 members, 1 crooked, one replaced, breadth first | 12,000,002 states, then stopped | no fault so far; **not exhausted** |
| 4 members, 1 crooked, one replaced per epoch | 608,437 random runs, 577,693 with a final payment | no fault |
| 7 members, 2 crooked | 278,979 random runs | no fault |
| 7 members, 2 crooked, one replaced per epoch | 323,254 random runs | no fault |
| each rule switched off in turn (held, second quorum only for a new hold, payee looks, books kept, both lists) | random runs | a fault every time, in at most 67 runs |
| 7 members, 3 crooked (above one third) | random runs, two-round form | fault at once, as it must |

The model found five faults in earlier versions of these rules; the text above is the repaired version. "Epoch `e+1` opens only with seal `e-1`" was not shown to be needed by the model; it is kept because C3 is stated with it and because it bounds memory. Payments built on payments (E4) were tried only in the older two-round form.

**When the bound is broken.** Two final rivals show more than 1/3 of the weight with two signatures for one note. Anyone can prove it, and these bonds are taken. That names the thieves; it does not by itself repay the victim.

[fastb]: https://arxiv.org/abs/2102.12825

## 7. The five questions

**1. A crooked member shows two different books to two payees. What binds him?**
Nothing binds him, and nothing has to. A payee does not open a member's book; he opens *signed echoes for his own payment*. A crook who echoes both rivals is counted in both. Lemma 1 already counts every crook on both sides and still finds an honest member in the overlap. The counterexample hits the round 1 sketch only: there "dice open 120 books" sounded as if each book needed one root. Two roots by one *counter* are harmless too: each root is judged by dice made from that root. Two signed echoes for rivals are proof of a crime, valid for ever.

**2. Silence and new dice.**
A drawn place that is not opened counts as "no". Silence can only lower a count, so it can delay and never deceive. With 95% honest weight answering, 258 places are drawn and 233 must say yes.
- *Can the payee throw again?* Yes, and he harms only himself. A payer who plays payee learns nothing: each payee's dice are his own and are thrown after the root is fixed.
- *Can a counter refuse until good dice come?* Yes. Each refusal is one more try at 2^-60.
- *Over a year:* 2^40 live tries (34,841 a second, against payees who all answer) give one false acceptance with chance 2^-20, about one in a million. At more cost: 80 bits.
- *Public dice* (made from the root, needed for question 3) can be ground on the thief's own computer. So they are set to 128 bits: after 2^80 roots tried, chance 2^-48. Secret dice at 60 bits are only for the payee himself, never for passing on.

**3. How is a third party convinced?** Not by the payee's word. Three ways:
- *Members:* they receive the same votes and count themselves. The next payment on top needs no proof carried along.
- *Anybody else, at once:* the certificate with public dice. 366 pages, 591 KB, if 85% was counted; 487 pages, 786 KB, at 80%. This is large. A folded proof would shrink it, but takes seconds and is not built.
- *Anybody else, after the seal:* a path into the seal, about 1 to 2 KB. The epoch close itself accepts a payment only with members' own counts or such a certificate.
- *Private pool:* the note number is the nullifier; the seal carries the root of all nullifiers and of all new commitments. Notes from the open epoch are named by packet root, which tells an observer that the money is under ten minutes old. A wallet that minds waits for the seal.

**4. Signed twice after a crash, or each half of a cut network saw another first payment.**
- *Crash:* wallet rule 1 (write, then send, then resend the same) removes it. Two devices with the same 24 words can still do it.
- *Is a final payment ever lost at the close?* No, Theorem 1(b).
- *Who unlocks?* If one of the two reaches a quorum, it wins and the note is SPENT. If neither does (for instance 48 to 47), the note is HELD and **stays held for ever**, by Theorem 3. Only its owner's own money is stuck, never anyone else's; a stranger cannot cause it, because only the owner's key signs slips.
- *Ways to soften it, the owner's choice.* (i) Keep it so. (ii) Add a second round only for held notes: the owner signs "I choose `x`", the seal announces it, and if within a notice time of, say, one week nobody shows a count for `y`, the seal releases the note to `x`. This makes safety of *contested* notes depend on the payee, or one honest member with the count, being heard within a week. I recommend (ii), clearly labelled. (iii) Two rounds for everything: always recoverable at the close, but about 230 ms slower.
- *Cut network:* a side without 2/3 finalises no whole notes. Rivals begun on both sides end as above after healing.

**5. The sum for one member, 10,000 members, two notes per payment** (`round2_numbers.py`; each figure is both down and up, Mbit/s).

| | slips | votes | pages | data | **sum** |
|---|---|---|---|---|---|
| 1,000/s, quantum-safe slip signatures | 14.3 | 8.5 | 1.8 | 0 | **24.7** |
| 25,000/s, quantum-safe | 358.6 | 8.5 | 1.8 | 0.2 | **369** |
| 25,000/s, Ed25519 (not quantum-safe) | 60.5 | 8.5 | 1.8 | 0.2 | **71** |
| 25,000/s, slips folded into one proof first | 9.7 | 8.5 | 1.8 | 0.2 | **20.2** |

*(23 Dec: this table leaves out what payees load, block votes and today's larger signatures; TRAFFIC.md has the honest figures.)*

**So the 25,000/s on 20 Mbit/s claimed in round 1 is wrong for one-second payments.** With quantum-safe slips a 20 Mbit/s line carries about 680/s, a 100 Mbit/s line about 6,000/s. 25,000/s on 20 Mbit/s needs the slips folded before the vote: that costs seconds, about 2,000 strong PCs, and a prover that does not exist. Processor: 600 votes and 100 pages a second are 9% of four cores (0.5 ms per hash signature assumed, not measured); slips at 2,500/s add 62%, at 25,000/s 625%, too much. Marks: 1.9 GB in memory for 20 minutes at 25,000/s, 138 GB a day on disk if kept.
*Private payments with full proofs are far heavier:* 293 KB each (docs/TAP-PROOF.md on branch `private`) that every member must read. With the same 1.35 for passing on, and after votes and pages, that is about 3/s on 20 Mbit/s and 28/s on 100 Mbit/s. More members do not help: an echo is only worth something from a member who checked. Only folding, or proofs finished before the tap (section 8), lifts this.

## 8. The second

**The floor.** Light in glass fibre, straight lines, members spread over the world like people and business: one round to 2/3 takes 102 ms in the median, 149 ms at the 99th percentile; two rounds 143 and 185 ms. A payee in Sydney: 149 ms. Nothing gets below that with worldwide weight.

**The parts, two-round form** (`round2_second.py`, ms, median): payer's proof 79, phone to packer 19, wait for the packet 10, spread 96, check and write 4, wait to vote 50, votes travel 187, count 30, pages back to members 35, wait to confirm 52, confirmations 165, count 30, to the phone and check 170. Sum about 956. The whole second round is what one-round finality removes.

**Result, one-round form,** 20 votes a second, worldwide payer and members, simulated with measured cloud delays and assumed home lines:

| | median | 99% | under 1 s |
|---|---|---|---|
| 100 members | 656 ms | 1,008 ms | 98.9% |
| **10,000 members at home, 5% silent** | **658 ms** | **985 ms** | **99.2%** |
| 1,000,000 members | 666 ms | 1,053 ms | 98.3% |
| 20% silent | 779 ms | 1,277 ms | 92.3% |
| 25% silent | 918 ms | 1,662 ms | 67% |
| 30% silent | 1,377 ms | 3,043 ms | 4% |
| slow phone (proof 200 ms, 15 Mbit/s) | 1,099 ms | 2,199 ms | 34% |
| private, both proofs shown at the tap, members with 20 Mbit/s | 923 ms | 1,238 ms | 77% |
| the same, members with 100 Mbit/s | 735 ms | 1,110 ms | 97% |

The simulation leaves out overload, loss bursts, Tor and real phones. Verdict: a second at the median is reachable without weakening safety, at every size. At the 99th percentile it is a borderline result for slips and is **not** met for full private proofs. Over Tor it is not met.

**Everything before the tap, the ticket. [D, not reviewed]** While idle, the wallet turns its money into *tickets*: a normal private payment to itself whose outputs carry a one-time signing key and a hidden value, in amounts like cash. These proofs may take seconds and can be folded. At the tap the wallet only signs slips "ticket `t` goes to `D`", where `D` hides the payee's address, and tells the payee the hidden value. No proof at the tap, 624 bytes per ticket, 2 to 6 tickets per payment. The payee later spends `(ticket, D)` as a note of his own; the payer cannot follow it.
*Price in privacy:* everyone sees when a spent ticket was made, and how many tickets a payment used. Amount, payer and payee stay hidden. Today's pool leaks neither. It needs a changed circuit and its own review.

## 9. What an attacker can do

| Crooked weight | Double a payment | Stop payments | Nuisance |
|---|---|---|---|
| 10% | no | no | 1 packer in 10 is dead: the wallet asks two, both dead 1 in 100 |
| 25% | no | no, but if another 9% sleeps, large notes wait | all three counters of a region crooked 1 in 64: next vote goes elsewhere |
| just under 1/3 | no | only by joining those who sleep: every honest member is needed | the certificate grows to thousands of pages |
| above 1/3 | yes, provable, bonds lost | yes, as long as he likes | |

**One third silent, or a cut.** Whole notes wait; no design with worldwide safety avoids it (section 2). They finish by themselves when the weight is back, with no restart. Small money goes on by cover: whoever locks `D` notes behind `D` possible pieces can be believed in each piece (Law A). It joins the offline rule on branch `beyond-offline`: the village's echo and the world's echo are the same act with a different circle. A paid village note enters the ledger as a slip; if a rival is already there, the cover pays.

**Quantum.** Votes and slips are hash signatures in the sums above; seals are hashes. Using a one-time vote key twice after a restored disk can leak the power to forge, so the comparison recommends stateless vote signatures, which are larger.

**Randomness from every payer plus a delay nobody can shorten?** Not worth having here. No draw decides anything. The payee's dice need only his own device; public dice come from the root and are safe by their number of bits; the seal's proposer changes in turn. Known delay functions are also not established against quantum computers.

**Weak points, honestly.**
1. Agreement is not gone, it is moved to the seal. If the seal stays away for a day, payments run, but books grow, and no bond can move.
2. All-member votes cost 8.5 Mbit/s even when nobody pays. A slower rhythm at night cures the cost and not the delay.
3. A member who has not seen a count can only wait for it. If crooks echo to the payee alone, his node must pass the proof on (step 6 then writes it down).
4. The payee's phone reads 0.4 to 0.8 MB per payment unless it trusts its own member.
5. A held note is lost to a careless owner unless choice (ii) is taken.
6. Weight means bonds. Who buys a third of all bonds can stop everything; no protocol changes that.
7. No code, no outside review.

## 10. What is known and what may be new

Known: payments without agreement (consensus number 1, FastPay, Astro, Sui's fast path); quorum intersection; votes on stream heads (Narwhal, Mysticeti); certificates by random opening (Algorand's compact certificates). A combination made here: every member votes, one round, secret dice for the payee and public dice for others, and rules C1 to C3 that carry one-round finality across changing member lists. The rules C1 to C3 and the ticket were derived here; I have not found them elsewhere, which proves nothing.
