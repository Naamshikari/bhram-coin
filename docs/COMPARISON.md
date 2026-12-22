# Two answers to one question, side by side (22 Dec 2026)

`B` = branch `beyond`, docs/INVENTION-ONLINE.md. `R` = docs/ROOT-CAUSE.md. `Now` = the network as it is being built today. Both were written without reading each other. I wrote R, so I am not a neutral judge. Nobody outside has reviewed either. All times are calculations, none is a measured network.
[M] run in a simulator or model, [D] derived, [O] opinion.

## 1. One page for the owner

**Both found the same thing.** Payments do not need a chain, a leader or a lottery. All members remember every spent note. When more than two thirds of all bonds have said "seen, first time", the payment is final. Nobody below one third can stop it or cheat it. That two people arrived there separately is a good sign, not a proof.

**What it gives**

| | Now | New |
|---|---|---|
| Who can stop payments | above 100 members: a quarter of the bonds, with luck, about every 18 days | only a third of all bonds |
| If the chain stops | everything stops | payments go on |
| Time until paid | 1 to 2 s for the block, plus about 1.5 s for a private proof | about 0.4 to 0.7 s typical, about 0.6 to 1.1 s in the worst one of a hundred, as calculated |
| Zones | seven witnesses can lie and empty the reserve | the whole network checks every step; they can delay, not steal |

**What it does not give**
- If a third of all bonds is off or against us, large payments wait. No design can avoid that. Offline and island notes carry small payments.
- It is not faster in *number* of payments yet. A private payment is large, and every member must read it. On ordinary home lines that is a few per second, about as today. Only compressing many proofs into one lifts it, and that part is not finished.
- Someone who signs one note twice at nearly the same moment locks that note. Only his own money is stuck.

**My recommendation: one design made of both.** B's building (roles, privacy, zones, throwing away old records, slow chain in the background) with R's rule for the payment itself and for the change of members. Reason: each design had a hole that the other one closed. By testing B's program harder I found real double payments in it (section 4). With the missing rules added, the same tests ran without a double payment.

**Before any building:** the joined rules must pass a complete machine check. If they fail, we use B's slower two-step vote, which adds about 0.1 to 0.25 s.

**What you decide**
1. **Yes to replacing the daily lottery of 100?** With it, drand, the quantum beacon slot and the quantum-safe lottery work (checklist 5, 6, 7, 40) would no longer have a job. You decided those, so only you can drop them. *I recommend yes.*
2. **A note signed twice by its owner:** locked for ever, or freed after one week of public notice? *I recommend one week.*
3. **Private payments:** proof in two halves (nothing new becomes visible, about 0.65 to 0.9 s), or notes prepared ahead (about 0.4 s, but others see when a note was prepared and roughly how many were used)? *I recommend the halves as standard.*
4. **A third kind of signature, Falcon, for votes?** Smaller and faster than ML-DSA, but one more thing to trust. *I recommend starting with ML-DSA and measuring.*

## 2. Side by side

| | Now | B | R |
|---|---|---|---|
| **Safety below 1/3 of all bonds** | not with a draw: 25% wins a blocking share of 100 seats in 1 of 36 draws. No false payment below 1/3 of the seats | two-round form: yes on paper, after RAI; its program lacked one check (section 4). One-round form (5.15): **no, as written**, at a change of members | yes on paper (Theorem 1), any change of members (one owner per payment); model without fault, not exhausted |
| **Can fewer than 1/3 stop payments?** | yes, through the draw; and any stop of blocks | no | no |
| **Needs a clock, leader or block to pay** | yes | no | no |
| **Final, 100 members** (typical / 1 in 100) | 1 to 2 s target, plus proof | 0.20 / 0.28 s raw votes, 0.39 / 0.59 s sampled | 0.66 / 1.01 s |
| **Final, 1,000** | same, 100 are drawn | 0.30 / 0.38 s raw, 0.40 / 0.59 s sampled | as 10,000 (one level of counters) |
| **Final, 10,000** | same | 0.41 / 0.61 s sampled | 0.66 / 0.99 s |
| Why the numbers differ | | members in data centres; payer reaches all members directly; no relay time | members at home, relays, waiting times and payer's proof included |
| **Two rounds instead of one** | | about +0.09 s in its simulator | +0.23 s: 0.89 / 1.23 s |
| **Private, both proof halves at the tap** | 1.5 s proof + block | 0.66 / 0.90 s, first half sent ahead | 0.92 / 1.24 s on 20 Mbit/s, 0.74 / 1.11 s on 100 Mbit/s |
| **Private, prepared ahead** | no | 0.42 / 0.64 s | same idea ("tickets"), about as public |
| **Cost for a member** | every block | 30 Mbit/s up at 50 collectors; two eras of marks (116 GB at 1,000/s and 7 days) | 8.5 Mbit/s for votes; no pruning rule beyond the seal |
| **Special machines** | none | collectors taking 730 MB/s each at 10,000 members | none: any member counts for his region |
| **Phone, per payment** | block certificate | 330 KB (Falcon), 1.1 MB (ML-DSA) | 0.6 to 0.8 MB |
| **1/3 silent** | stops | large payments wait, resume by themselves | same |
| **1/4 silent** | may stop, by luck | slower, 2 to 4.5 s fallback | 0.92 / 1.66 s |
| **Note signed twice** | first in the block wins | two rounds: solved in 1 to 3 epochs. One round: may lock | may lock; notice of a week proposed |
| **Zones** | 5 of 7 can lie (C1) | every step proven, all members certify | **not treated** |
| **Old records** | kept or pruned per block | eras, with revival | **not treated** |
| **Privacy** | pool | pool, no positions, anchors | pool; same leaks when prepared ahead |
| **Quantum** | hybrid signatures; lottery not safe | stateless hybrid votes | one-time hash keys: risky after a restored disk |
| **Evidence** | tests of real code | simulator, RAI's models for the parent design | proofs, small model checker |
| **Present code that stays** [O] | | most; payments leave blocks, seats and beacons go, pool circuit changes | same |

*Bandwidth of private payments, both designs* [D]: 293 KB for the two halves, read and passed on by every member. After votes, that leaves about 3 payments a second on 20 Mbit/s and 28 on 100 Mbit/s. Notes prepared in powers of two need several proofs per payment and are heavier still. Today's limit is 15 private payments per block. **So the new design buys safety and time, not volume, until compression works.** B counts the processor time for this check but not the line.

## 3. Where both agree

No draw; weight is all bonds; one owner per note means no order is needed; agreement only for the background; one round for the payee; votes fixed under a root first, then the payee's own secret dice; private work done before the tap; members check before they sign; the 1/3 wall. The sampled certificate is known work (Algorand).

## 4. Attacks of each on the other

**R against B**

1. **B's program accepts two payments for one note, two-round form.** [M] I ran B's own simulator (a copy, branch untouched) with 60 instead of 8 forked notes per run, placed at the change of epochs. Seed 211: payment 25 is final in epoch 1 and the closing record says so. Members 5, 6 and 7 had first-voted payment 24 early in epoch 2. After they installed the record they still gave 24 their final votes, and 24 reached 27 of 40. *Cause:* `try_final` in `pay.rs` never looks at the record. B's proof of Theorem 2 assumes members do; the rule list H1 to H8 does not say it. *Repair:* one line and one rule. B's 450 clean runs had too few conflicts at the boundary to show it.
2. **B's one-round form is not covered by B's proofs, and fails.** [M] Theorems 1 to 3 speak of final votes; 5.15 removes them and says "Theorem 1 applies unchanged". Seed 259: payment 37 is final in epoch 3 by first votes (33 of 49). The record can only say "two seen, locked". One heavy member leaves, and in epoch 4 payment 36 collects 29 of 42 early first votes. A payee who only counts to two thirds takes it. *Repair:* R's rules C1 to C3: when the last record names a rival, the older list must have signed too, and never for a note already locked one record earlier.
3. **The 0.41 s leaves out relaying.** [D] The model lets the payer's phone reach every member itself with 5 KB (or 125 KB). To 10,000 members that is 50 MB (1.25 GB). With relays, add roughly 50 to 150 ms, more with proofs. Under a second still holds for slips.
4. **Collectors at 730 MB/s** are few and expensive: a new small group. They cannot forge, but whoever knocks out all of them delays everybody. A slower rhythm (50 ms) and ordinary members as regional counters cost about 50 ms and remove them.
5. **Zone proofs need a prover for arbitrary zone steps.** It does not exist here. Section 5 gives the same safety without it.

**B against R**

1. **Several owners in one payment.** [D] R says a stranger can never lock your note. Wrong for a joint payment: my partner signs a rival for *his* note, the votes split, and my note hangs on a payment that cannot finish. *Repair:* the fast path takes only payments whose notes all have one owner. Swaps first move each note into a shared contract, then settle in a block.
2. **R locks for ever what B resolves** in one to three epochs. True, and unavoidable with one round (Theorem 3 of R). It needs two signatures within the same fraction of a second, or a cut network; otherwise the first simply wins.
3. **One-time vote keys** after a restored disk can leak the power to forge. B is right to refuse them. Take stateless signatures; with ML-DSA the votes cost about 20 instead of 8.5 Mbit/s and a phone reads about 1.4 MB. [D]
4. **R has no zones, no pruning, no delivery proof.** B has all three.
5. **R's 4 and 7 member model** says little about large lists, and it was stopped before all orders were tried.

**What the repairs do** [M], same simulator, runs with a double payment. Boundary: 60 forked notes a run, two settings, 1,000 runs each. Stress: 300 forked notes packed at the boundaries, a seat changes every epoch, 500 runs.

| Rules | Boundary | Stress |
|---|---|---|
| B, two rounds, as written (`Ours`) | 1 of 2,000 | 5 of 500 |
| the same, repaired (`OursFixed`) | 0 of 2,000 | 0 of 500 |
| B, one round, as programmed (`FastFinal`) | 0 of 2,000 (1 of 300 in an earlier run) | 0 of 500 |
| B, one round, as the document describes it (`FastDoc`) | 17 of 2,000 | 37 of 500 |
| the same with R's rules C1 to C3 (`FastFixed`) | 0 of 2,000 | 0 of 500 |

The two seeds traced above, 211 and 259, also run clean with the repairs. The change is `docs/models/beyond-boundary.patch`, to be applied to branch `beyond`; run `lab 500 stress`. For the two-round and the `FastFinal` rows the fault is so rare that zero is weak evidence by itself; there the traced cause counts more than the count.

`FastDoc` differs from `FastFinal` by B's rule that newcomers vote early (5.4), which the program does not use in the one-round form. No conflict in this many runs is not a proof.

## 5. The recommended design

1. **Roles and frame from B:** payments outside blocks; bonds, new members, emission, unshielding, programs with shared state in blocks with all bonds voting. At 10,000 members such a block takes on the order of a minute, not a second. [D]
2. **A payment:** single owner; one echo; count of more than 2/3 of all bonds; final when valid under C1 to C3. Members also refuse what the newest record forbids.
3. **Payee:** raw votes up to about 1,000 members, above that sampled with his own secret dice; public dice (128 bit and more) for passing on.
4. **Counters:** any member, by region, 50 ms rhythm; shorter where the network is small.
5. **Epoch close:** R's record (nothing, SPENT, HELD), agreed in a block. HELD notes: release after one week of notice, if you choose so.
6. **Private:** proof in two halves; prepared notes as an option that says what it shows. Unique notes and anchors from B.
7. **Zones:** every member **re-checks each zone step himself** from the posted data and signs the new root only then. An honest signature behind every root gives the same safety as a proof, with no new prover. Roots go through blocks, so two rival roots cannot lock a zone. Proofs replace re-checking when zones grow too big for it.
8. **Eras** from B for old records.
9. **Fallback:** two rounds with B's repaired rules, if the machine check of 2 and 5 fails.

## 6. Build plan

Each stage ends with something that runs; nothing is switched over before its gate.

| Stage | Work | Gate |
|---|---|---|
| 0 | Your four decisions | your yes |
| 1 | Joined rules in TLA+ or an exhaustive checker: weights, changing lists, a payment on a payment, HELD release, 3 epochs, 4 and 7 members | no fault with every order tried; each rule shown necessary. Else fallback |
| 2 | Payment votes, counts and records in ledger, consensus and node; public notes; up to 100 members, raw votes; the lottery stays until the gate | seven computers: stop the chain, payments go on; kill two, still paid; forks at the boundary for a day, no double payment |
| 3 | Remove draw, drand, beacons; all bonds vote on blocks | 25% attacker cannot stop anything in the simulator |
| 4 | Zones re-checked by all | the five-of-seven attack (C1) fails |
| 5 | Pool: unique notes, anchors, proof in two halves; second verifier follows | both verifiers agree; private payment timed on a real phone |
| 6 | Regional counters and sampled certificates | 1,000 and 10,000 simulated members over real distances; the second measured |
| 7 | Eras and archives | no old note spent twice; disk stays level |
| 8 | Compression of proofs | payments a second rise on the same lines |
| 9 | Attack teams on the whole | findings fixed, attacks repeated |

**Risks, largest first.** The pool circuit change (5) and compression (8) are the hard parts and may fail or take long. The rules at the change of members have now broken in both designs' early versions, so stage 1 is not a formality. Large member lists are untested. Phones are unmeasured.

**Complexity** [O]. Two rounds are simpler to argue and have a published parent with models. One round needs R's extra rules and the HELD state. If the last 0.1 to 0.25 s do not matter to you, two rounds is the safer choice.
