# The root cause: who must remember that a note was spent? (22 Dec 2026)

[S] sourced, [D] derived here, [O] opinion, [U] could not be read. Web papers were read through a summarising fetcher; recheck a number before publishing it.
Status: paper work, round 1. Nothing is built. Nobody outside has reviewed it. Written without reading branch `beyond`; the comparison comes last.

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
