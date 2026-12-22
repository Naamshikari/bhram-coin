# Chronofold online: payments that nobody below a third can stop

Research, branch `beyond`, 22 Dec 2026. Nothing here is built into the ledger. The rule changes wait for the independent theorist (branch `root-cause`) and for the owner. Today's release stays on the present engine.

Marks: [S] sourced, [D] derived here, [M] measured in `crates/chronofold-lab` (a simulator, not a network), [O] opinion.

## 1. One page

Think of a note as a banknote with a serial number that only its owner can read. Spending it means showing a **marker**, a second number that only that note can produce, and that nobody can link back to the note. The danger is the copy: showing the same marker twice, to two shops.

A blockchain stops copies by putting every payment of the world into one line, the chain. Every computer checks every payment in that order. That is safe, but the line is the bottleneck. And whoever can stop the line can stop all payments: today in BHRAM, someone with a quarter of the bonds draws enough of the 100 seats about every 18 days to stop everything.

There is a better way, known since 2019: **money does not need a line**. Only the owner can spend a note, so there is only one question per marker: has it been spent before? Each validator answers it for itself, and signs the first spend of a marker it sees, never a second. When more than two thirds of all bonded weight has signed, the payment is final. Two different spends of one marker can never both collect two thirds: any two groups that big share more than a third, so they share an honest validator, and an honest validator never signs twice.

What this changes:
- **No line to stop.** There is no leader to block, no block to wait for, no drawn committee to capture. To stop payments you need a third of ALL bonds. Mathematics says nobody can do better (section 3).
- **The chain becomes a back office.** Bonds, rewards, programs with shared state and the yearly paperwork still need one order. When that office stops, payments go on.
- **Checking gets cheap** above about a hundred validators. Untrusted helpers bundle many payments and prove all of them at once. Each validator checks one proof per bundle and a 64-byte marker per payment.
- **Changing validators does not pause.** The old group closes its books while the new one already works. The rules for that come from a 2026 paper (RAI) and are credited below.
- **Old markers can be thrown away.** Markers are kept for two "eras". A note that slept longer comes back with a short proof that its marker is in none of the old eras.
- **Small groups cannot steal.** A zone (a side network) must prove every step. Its 7 witnesses can stop it, never rob it, and users can always leave with their money.
- **Final in about 0.4 s worldwide at 10,000 validators** (p99 0.6 s), private payments included: the phone checks about 300 randomly drawn votes instead of 6,667, a method from Algorand's compact certificates (section 5.15; a model, not measured on phones or a network).

Honest limits:
- None of the parts is new. The combination is, as far as we found.
- When the network is cut into pieces, no piece has two thirds, so no piece makes new final payments online; the offline and island notes take over.
- Proving bundles is expensive today: about 4,400 busy cores for every 1,000 payments a second (section 8).
- Everything above was tested in a simulator only.

## 2. Verdict

**Starting hypothesis, tested:**

| Part | Result |
|---|---|
| Money needs no total order | **Kept**: consensus number 1 [S] |
| A note carries its own hash proof | **Changed**: the network verifies each payment once in a batch proof; the receiver checks a certificate |
| Markers split over small, rotated groups | **Dead** under the owner's bound. Any certifying set below all weight falls to a coalition below 1/3 (Theorem A); groups survive only as untrusted provers |
| Only stake, supply and assignment need agreement | **Kept**, plus programs with shared state, unshielding, time-limited rights |
| Epochs fold into one proof | **Kept as a later stage**: today a record of one payment costs 8.3 s CPU [S] |
| Cut-off pieces keep working within a pre-funded limit | **Kept** through the offline and island notes. Online, a piece below 2/3 makes no final payment, by design |

**The candidate that survives:**
1. Certificates of more than 2/3 of all bonded weight for every spend of an owned note, outside blocks, after FastPay and RAI.
2. RAI's epoch handover with p = 0, bond weights, one position per marker, and two changes of ours.
3. Batch validity proofs from untrusted brokers, with a broker-free path always open.
4. Membership anchors that need no order; markers pruned by eras; zones that prove every step.
5. Stateless post-quantum signatures, folded above a few hundred validators.

**Does it beat the best existing systems?**
- **Not on any single axis.** FastPay and Pod are faster (under 100 ms, 2δ) [S]. Sui and Solana run in production [S]. Unicity measured 28,000 proven insertions a second on one CPU [S]. Bitcoin has 17 years under attack.
- **What it does that none of those does, as far as we found:** payments that no coalition below a third of all bonds can stop or reverse, even while the chain stands still, with private notes, post-quantum signatures, zones that cannot steal, and a bounded spent set.
- **This combination has been shown only in a simulator** [O].

## 3. The bound nobody can beat

**Owner's requirements:**
1. Nobody below one third of ALL bonded weight can stop payments, not even for a minute, or break safety.
2. A small group must inherit the whole network's security.

**Results that bound any design:**
- **Partial synchrony** [S: Dwork, Lynch, Stockmeyer 1988]. Consensus is safe and live only while the adversary holds less than 1/3, and nothing guarantees progress before the network settles. FLP 1985: no deterministic consensus at all in a fully asynchronous network.
- **Payments need no consensus** [S: Guerraoui, Kuznetsov, Monti, Pavlovic, Seredinschi, PODC 2019]. Asset transfer with one owner per account has consensus number 1. Byzantine consistent broadcast implements it in a fully asynchronous network while less than 1/3 is bad, and the 3f+1 bound is tight [S: Bracha 1987]. A payment path built this way has no leader, timer or view change to attack.
- **Theorem A** [D]: no certifying set smaller than everyone.
  - Suppose spends of a marker are certified by a set T whose weight W(T) is less than the total W.
  - A coalition of weight a with W(T)/3 ≤ a < W/3 can sit inside T. There it can sign two certificates whose quorums meet only in its own members.
  - So meeting the bound for every a < W/3 needs W(T) = W. Small groups can never be certifiers.
- **Theorem B** [D]: a committee that takes over is unsafe or useless.
  - Let committee A stall because its bad members hold at least 1/3 of A. Any decision of A needs more than 2/3 of A, so it needs some bad votes, and those can arrive late.
  - Case 1: B takes over without more than 2/3 of A's weight. The takeover can finish while A's honest members have not heard of it, which asynchrony allows. A's bad members plus those honest members then finalise another value: two finals.
  - Case 2: the takeover needs more than 2/3 of A. Then the same bad third that stalled A blocks it.
  - Case 3: the takeover needs more than 2/3 of A and B together, with each signer carrying what it already committed. That is agreement of the whole set.
  - The lab replays all three cases: timer = two finals, quorum of A = stalled, quorum of all = safe (section 7).
- **Drawn committees.** For any seat count there is a share below 1/3 that captures it often. Examples: 100 seats at 25% about every 18 days with the leader's extra try, 300 seats at 30% every 4.6 days (chain worker, reproduced in section 7) [D].

**What the candidate meets:**
- Payments: exactly the bound, in full asynchrony.
- Agreement for the back office: the bound under partial synchrony, with all weight voting.

## 4. Structures tried and attacked

| # | Structure | Attack that decides | Verdict |
|---|---|---|---|
| 1 | One chain, every validator checks every payment (today) | Throughput fixed by one block budget, 15 private payments a block [S: PRIVATE-POOL.md]. 100 seats drawn above 100 validators: 25% stops it every ~18 days | Kept only as the back office |
| 2 | Drawn committee decides (today above 100, OmniLedger style) | Binomial capture, table in section 7 | **Dead** |
| 3 | Markers certified by small random groups (starting hypothesis) | Theorem A; group of 16 at 25% of bonds: 19% of markers open to a double spend [M] | **Dead** |
| 4 | Groups backed by bonds and insurance | Loss is capped by the group's bond, below the network's | **Dead** by the hard rule |
| 5 | Independent committees taking over within seconds | Theorem B, counterexample replayed [M] | **Dead** |
| 6 | Validity-proven sharded map, BFT core certifies roots (Unicity) | The core is consensus: a stalled core stops payments. It verifies one proof per shard per round. Authorization is outside the circuit, so a bad aggregator can block tokens [S] | **Proofs kept**, core replaced |
| 7 | Client-side validation with a global nullifier log (Shielded CSV, Compact Shielded CSV) | Nullifier index "cannot be pruned"; proof of delivery unsolved; miners not forced to include valid blobs [S] | **Partly kept**: hash markers, receiver-side checks |
| 8 | Evolving nullifiers and oblivious syncing services (Tachyon, Bowe-Miers) | Wallets or services must process every block; dormant wallets depend on them [S] | **Kept as the alternative** pruning |
| 9 | Trusted monotonic counters (monoCash) | Trusted hardware breaks; vendor trust | **Dead online**; it is the chip tier offline |
| 10 | Certificates of all weight, no order (FastPay, Zef, Carbon, Pod, RAI) | Owner equivocation locks a coin; validator changes pause (Sui) or never happen (FastPay); every validator sees every marker | **Kept**: the payment path, with RAI's handover |
| 11 | Markers kept per era, revival by witnesses (Ethereum state-expiry idea applied to markers) | Double revival; archive withholding | **Kept**: double revival impossible (Theorem 5); withholding strands, never steals |

## 5. The protocol

### 5.1 Model
- **Validators** are every bonded validator of the epoch, with weight equal to bond. There is no draw. Every epoch keeps its Byzantine weight below 1/3 (static corruption).
- **Network:** fully asynchronous for payments (messages arrive eventually). Partially synchronous only for the back-office agreement.
- **Cryptography:** hashes do not collide, signatures cannot be forged, the STARK is sound.
- **Validators write before they sign.** A restarted validator whose journal is not trustworthy sits out the epoch.

### 5.2 Objects
- **Note:** commitment `cm = H(owner, value, rho, blinding)`, with `rho = H(input markers, output index)`, which makes every commitment unique (private worker: no break found; the circuit grows to 128 slots, about 2x prover time).
- **Marker:** `mu = PRF(nk, cm)`, one per note, with no leaf position, so a payee knows its marker at once.
- **Payment:** markers of its inputs, output commitments, encrypted outputs, fee, and a spend proof (today's pool circuit, adapted).
- **Batch:** payments, a root with provable positions, and one validity proof from a broker, or the payer's own proof for a batch of one.
- **Votes:** first vote and final vote, each over (epoch, marker, payment, evidence); Ed25519 plus a post-quantum signature.
- **Certificate:** final votes of more than 2/3 of the epoch's bonded weight.
- **Checkpoint S_e:** the agreed close of epoch e: final markers, kept markers, removed locks.
- **Anchor:** a root over certified batch output roots, signed by more than 2/3. Several can coexist, since they attest existence, not uniqueness. A minimum size is required (chain worker), so a sender cannot be handed an anchor holding only its own batch.

### 5.3 Paying
1. The payer proves its spend: membership of each input in a certified anchor, correct markers, balance, fee.
2. It sends the payment to a broker, or straight to every validator (the payment never needs a broker).
3. A validator checks the marker against its live set and its locks, and the batch proof. It writes the lock, then first-votes the first valid payment it sees for that marker in this epoch (RAI R1).
4. Notarization: first votes of more than 2/3. A validator that first-voted the payment and holds the notarization final-votes it (RAI R2).
5. **Final**: final votes of more than 2/3, two round trips, no leader, no block.
6. The receiver holds the certificate and a path from its output to the batch root. The encrypted outputs are stored erasure-coded among validators before they sign, so delivery can be proven; Compact Shielded CSV calls this open [S].
7. The back office later puts batch fee totals into blocks.

**Rule R8 (chain worker):** every spend of an owned note needs its marker certificate first, whatever it pays for (shield, bond, stake, program input, zone entry). A block accepts an owned input only with that certificate, so validity follows from chain and block alone.

### 5.4 Changing validators without a pause (after RAI, p = 0)
RAI [S: Morais, eprint 2026/3288, Section VI-VII] solves exactly this for Nano-style accounts, with proofs and TLA+ models. Taken over, with credit:

| Ours | RAI | Rule |
|---|---|---|
| H1 | R1, R2 | one first vote per marker per epoch; final vote only on a held notarization |
| H2 | R3 | at its local boundary, a validator that has installed S_{e-1} freezes one signed report (finals, notarizations seen, its other first votes), stops voting in e, opens e+1 |
| H3 | R4 | the outgoing committee agrees on S_e from reports of more than 2/3 of the weight by a fixed recipe: keep finals; promote notarized; keep one side of every fork (most reported weight); carry old kept markers |
| H4 | R5 | the next committee installs S_e without voting; it votes only the kept payment at a kept marker |
| H5 | R6, R7 | a payment of e+1 becomes final before S_e is installed only with an exclusion witness in e: more than 2/3 of K_e backed it, so e can contradict nothing |
| H6 | R8 | supports: "in epoch e I backed no rival of this payment" count only toward witnesses |
| H7 | R9 | an early final vote only with the witness in hand |
| H8 | R10 | no early vote at a contested marker or a kept one |

**Our changes, tested only in the simulator, not in TLA+:**
- **p = 0.** RAI's fast path needs N >= 3f + 2p + 1. Any p > 0 lowers the tolerated share below 1/3, against the owner's bound. Cost: two round trips, never one.
- **Bond weights** in place of equal seats. RAI argues this carries over but did not model it [S].
- **One position per marker.** A note is spent once, so RAI's prefix rule and its ancestor checks fall away.
- **Supports on request.** Any frozen member of K_e, also one that is leaving, signs a support when asked. RAI asks only members of both committees, so a payment published after a boundary with more than p changed seats waits for the close. With supports on request, honest weight of K_e (> 2/3) can always give the witness.
- **Newcomers vote early at uncontested markers.** RAI keeps them waiting for termination of forks. For single-use markers that only delays the equivocator's own fork, by at most one epoch [D].

**Long-offline holders:** a final payment is in every later checkpoint (Theorem 2), so its certificate and the checkpoint chain prove it at any later time. A light client still needs the validator sets since its last sync, and keys of departed validators must stay secret until their epoch's locks resolve [S: RAI]. Answer: one key per epoch, registered in the back office and erased after the checkpoint is durable (RAI's proposal). A phone that slept beyond the unbonding window needs a trusted checkpoint (weak subjectivity, section 9).

### 5.5 Mistakes, forks and how long a lock lasts
- **Honest app crash.** The wallet journals the payment before sending, and resends identical bytes; a timeout is pending, never failed (V2 rule). That never locks anything.
- **Journal lost.** The wallet asks validators, privately, whether its marker is locked. Validators keep the payments they locked, so the wallet completes the first payment.
- **A second, different payment was signed anyway.** If one side can still reach 2/3, it finishes. If the votes split, the note is locked until a close keeps one side; it is final within two to three good epochs (Theorem 4c).
- **Worst case for the owner:** epoch length plus about two epochs. In the lab the longest fork took 1 to 2 epochs normally and about 4 with a stalled close [M].
- **Shortening it:** a per-marker unlock by the back office, authorised by the owner (freeze, reports of 2/3, decide). It costs one block and follows the same rule as the epoch close: a validator that reported "no confirmed certificate" for a marker version never signs or acknowledges it afterwards, on disk before the report leaves (chain worker).
- Nobody else waits for a forked note.

### 5.6 Several inputs, several owners, atomic payments
- **One payment can spend any number of markers.** Each validator signs all of them or none, so the certificate spends them atomically. No cross-group commit exists, because there are no groups.
- **Several owners:**
  - Each owner proves its own inputs, bound to the same payment digest. A final proof, made by one of them, combines the hash-committed values.
  - A co-owner who signs a rival can lock the others' notes.
  - Each input proof therefore expires with its epoch, and an honest co-owner frees its note by the per-marker unlock.

### 5.7 Privacy
- **Markers** are pseudorandom and unlinkable to notes. Amounts and parties stay inside the STARK.
- **Membership** goes through anchors, so the hiding crowd is the anchor, not the batch.
- **Brokers** see timing and network addresses. Send through Tor, Nym or stem routing (privnet), use several brokers, or none; brokers can batch with a minimum size and random delay.
- **Private marker lookup:** the receiver needs none, because it checks a certificate. Only the owner looks up its own markers after a restore. It downloads a whole bucket of the live set, or uses Tor. Revival witnesses come from archives the same way.

### 5.8 What still needs blocks (the back office)
Tendermint/Malachite, all bonded weight voting, raw votes up to a few hundred validators, folded above. Its blocks may be slow, because payments do not wait for them.
- **Stake changes, epochs, emission, fee splits, dormancy.** Dormancy is counted in time: at least 24 hours AND several epochs, so a short cut cannot raise the attacker's share (chain worker).
- **Unshielding.** The turnstile is one shared counter. A consensus-free cap (each honest validator signs at most U per epoch, so certified unshields stay below about 2U to 3U) was checked by both workers. It is griefable: anyone can use up U with his own money. So unshields go through blocks.
- **Rights that close or change hands at a time:** hashlock claim against refund, revocation, recovery handover. Without blocks, block time stops, timelocks never open and claims stay open past T (chain worker). Plain notes, multi_key and timelocks already open use certificates.
- **Programs with shared state** (pools, auctions, lending). One update per object per block. Intents gathered in a block are applied as one batch, with an order-independent rule such as one clearing price, so ordering gives no edge. Cross-object atomicity comes from the block.
- **Zone roots in contended cases** (section 5.9).

When the back office stops (only with at least 1/3 bad, or before the network settles), payments go on under the current set. Stake, rewards, unshields and programs wait.

### 5.9 Zones, and any small group
- **A zone is a program whose every step is proven.** Its next root is a single-writer object. Validators sign the first valid successor of each zone version only after:
  - checking its transition proof (new root from old root and posted data);
  - receiving and checking their erasure-coded share of the block data against the share commitment (a missing share means no signature).
- **Certification:** more than 2/3 of all weight. Exits pay only against certified roots.
- **What the 7 witnesses can do:**
  - Steal? No: no proof exists for a false state.
  - Stop or hide? Users exit from the last certified root with their own data, which was stored before certification. A forced-inclusion queue on main stops censorship.
  - Sign two valid successors? Only that zone locks until the next block picks one, seconds.
- The reserve no longer needs bond cover, only a turnstile cap against a proof bug.

### 5.10 Pruning the spent markers
- **Rule:** a note born in era b is spent normally in eras b and b+1. Validators check its marker against the live sets of the current and previous era.
- **Older notes come back by revival.** One non-membership witness per frozen era from b on, checked against that era's root, kept in the back office.
- **Refresh:** a wallet pays itself before its notes age out, once per era per note.
- **What validators keep:** two eras. **Archives** keep frozen eras, paid by the existing duty challenge. Losing an archive strands dormant notes; it never lets anyone steal.
- Every validator holds the live set, so the era length follows the load: `storage = 2 x payments/s x 2 markers x 48 B x era`.
- **Alternative:** Bowe-Miers evolving nullifiers [S] keep validator state to a short window, at the price of wallets or services working every block.

### 5.11 The supply equation
- **Per batch,** the validity proof shows inputs = outputs + fee for every payment, and the fee total.
- **Per back-office block:**
  `issued = genesis + emission = public notes + bonds + stakes + fees + insurance + burned + pool`
  - fees arrive with lag as certified batches are referenced;
  - the pool balance is shields minus unshields, both on blocks;
  - the block refuses itself if the equation fails.
- **Private value is proven, not counted.** A proof bug could create private value silently, as the Orchard bug could have [S]. The turnstile caps that loss at the pool, and two verifiers (checklist 16) reduce its chance.

### 5.12 Partition
- **A piece with more than 2/3 of the weight** goes on.
- **Every other piece** makes no new final payment online, and no conflict either: a certificate needs 2/3.
- Offline and island notes serve the cut-off pieces (OFFLINE.md, ISLAND.md).
- **On rejoin:** online certificates are facts, island certificates beat bonded claims, bonded losses are capped by the bonds. Nothing online needs merging.
- Bitcoin keeps producing blocks on both sides and later throws one side away: available but unsafe. This design is safe but unavailable below 2/3 online (section 9).

### 5.13 The phone
To check a received payment, a phone verifies:
1. the certificate (raw signatures up to about 100 validators, or one folded proof above);
2. one path to the batch root;
3. the validator-set chain since its last sync: one certificate per epoch change.
Estimates in section 8: about 0.2 to 0.3 s at 100 to 10,000 validators with folding, dominated by download, but folding itself adds 2 s. Faster: streamed raw votes up to about 1,000 validators, sampled certificates above (section 5.15). No phone was measured.

### 5.14 Keys and the restored backup
- **Votes use stateless signatures only.**
  - Ed25519 + ML-DSA-65 raw, up to a few hundred validators.
  - Above that, Ed25519 + a stateless hash-based signature that can be folded (leanMultisig lists leanSPHINCS: 975 in 1.10 s [S]).
- **XMSS is rejected.** A restored backup that reuses an index can leak the power to forge the key (chain worker), which is worse than a double vote.
- **Folding ML-DSA inside a round:** no published measurement found. ML-DSA needs SHAKE and NTTs inside the circuit [D]; open question.
- **Stale lock journal:** a validator restarted from a stale journal sits out the epoch (C3 rule). A double signature on a marker is evidence and costs the bond.

### 5.15 Speed: under 1 s at 10,000 validators
Goal set by the owner: final within 1 s worldwide with 10,000 validators; public payments towards the light-speed floor (mark about 0.21 s); the private part done at the tap in about 0.1 s.

What stood in the way [M, latency model]: at 10,000 validators a certificate holds 6,667 votes. A phone that downloads and checks them all needs 2.2 to 2.4 s (Falcon or ML-DSA hybrid); folding them takes 2 s. The network part (payer to validators to payee) is only about 0.2 s.

**1. One round.** The payee accepts first votes of more than 2/3 (variant `FastFinal`). In the event simulator: p50 137 ms instead of 224 ms, no conflict in any scenario [M]. Price: a marker where two payments met stays locked when no side can be proven final (32 to 38 of 420 forks in the runs [M]); only the cheater's note is locked.

**2. Sampled certificates (adopted from compact certificates; not ours).** Micali, Reyzin, Vlachos, Wahby and Zeldovich (IEEE S&P 2021, eprint 2020/1568) [S]; deployed as Algorand state proofs with Falcon [S]. Here used per payment, on the payee's phone:
- An untrusted **aggregator** near the payee collects the validators' votes. It sends the payee a Merkle root over the votes it holds, their claimed weight w (share of all bonded weight) and a signer bitmap (n bits).
- **Only then** does the payee draw k votes by weight with its own secret randomness and ask for them with their paths. Every drawn vote must be valid.
- **Soundness** [D]: if the valid votes weigh at most 2/3, one draw passes with probability at most (2/3)/w, all k with at most (2/(3w))^k. With k = 128 / log2(1.5 w) that is 2^-128: 219 draws at w = 1, 296 at 0.9, 754 at 0.75. Then the true weight is above 2/3 except with probability 2^-128, and Theorem 1 applies unchanged.
- **Why the root comes first.** If an attacker learned the draws before the votes were fixed, it could deliver its payment first to exactly the drawn validators. The root fixes the votes; the payee's draws come after it. Asking validators directly is unsafe for the same reason.
- **Why interactive.** With draws taken from a hash of the root (Fiat-Shamir), the aggregator can try many roots; Algorand adds 64 bits for this (targets 192 classical, 256 post-quantum) [S]. The payee's secret randomness leaves nothing to grind. The forwardable form stays available for third parties (row below).
- **Liveness is unchanged.** If fewer than 3/4 of the weight has voted for the payment, the payee falls back to the full certificate (streamed or folded, 2 to 2.4 s). Stopping payments still needs 1/3 of all bonds; between 1/4 and 1/3 offline, payments get slower, not stopped.
- **Lying aggregators, tested** [M, `sample.rs`, 10,000 validators with heavy-tailed bonds, true votes just under 2/3, 20,000 trials per row, few bits so failures show]: fake votes on the smallest, largest or random validators were accepted 272, 294 and 319 times against a bound of 312 on the mean (6 bits); at 8 bits 77 against 78. A liar that grinds 16 roots, as Fiat-Shamir allows, was accepted 4,212 times against 5,000 at 6 bits, 271 against 312 at 10 bits: the grinding term is real. Honest certificates passed 20,000 of 20,000 at 128 bits.

**3. Raw votes streamed.** Up to about 1,000 validators the payee checks votes as they arrive instead of after the last one, so the check hides inside the wait.

**4. Pre-proven private notes (proposal, for the private worker to check).** The heavy proof does not depend on the payee, so it is made and sent ahead:
- The wallet keeps its balance in notes of fixed sizes (two of each power of two, re-split in the background), so any amount up to the balance is paid by whole notes and no change is made at the tap.
- Ahead of time, per note, one STARK proves: the note is in a certified anchor, its marker, the owner's authority over a one-time key rk, and m = H1(value, rho, r) for the output with the same value. Validators check it ahead.
- At the tap the payer only: encapsulates (ML-KEM) to the payee's address, derives the one-time address X, signs (marker, X, m, fee) with rk, uploads a few KB. Validators compute the output commitment H2(X, m). Estimated 4 ms on a phone, not measured.
- Leaks, stated: the marker becomes visible when the proof is sent ahead (not linkable to the payee); the number of notes in a payment shows roughly the amount's binary weight unless padded to a fixed count with zero notes; more notes mean more markers to store (section 8).

Results [M, latency model, 400 trials per row, worldwide validators, payee a phone at 3.1 MB/s, 4x slower than a server core]:

| design | 100 validators p50 / p99 | 1,000 | 10,000 |
|---|---|---|---|
| light-speed floor, one round (vacuum, no jitter) | 72 / 110 ms | 68 / 114 ms | 68 / 114 ms |
| public, Ed25519 + Falcon-512, raw votes streamed | **203** / 278 ms | 298 / 376 ms | 2,271 / 2,397 ms |
| public, Ed25519 + Falcon-512, sampled (interactive, 128 bits, root at 90%) | 388 / 589 ms | 398 / 594 ms | **411 / 607 ms** |
| same, root taken at 75% (as with a quarter offline) | 545 / 748 ms | 563 / 756 ms | 594 / 787 ms |
| same, Fiat-Shamir 256 bits (forwardable) | 494 / 581 ms | 509 / 598 ms | 534 / 623 ms |
| public, Ed25519 + ML-DSA-65, sampled (interactive, 128 bits, 90%) | 670 / 871 ms | 680 / 876 ms | 693 / 889 ms |
| private, pre-proven notes, Falcon, sampled | 401 / 623 ms | 407 / 622 ms | **420 / 635 ms** |
| private, pre-proven notes, Falcon, raw votes streamed | 210 / 294 ms | 308 / 383 ms | 2,281 / 2,405 ms |
| private, split proof (150 ms at the tap), Falcon, sampled | 643 / 898 ms | 649 / 882 ms | 662 / 895 ms |

Reading it [D]:
- **1 s at 10,000 validators is reached in the model**, public and private, with Falcon (p99 0.61 to 0.64 s) and with today's ML-DSA-65 (p99 0.89 s). A payee picks per payment whichever path ends first: streamed raw votes up to about 1,000 validators, sampling above.
- **The 0.21 s mark** is beaten only at about 100 validators (203 ms with post-quantum votes) and only barely. The floor is two one-way trips (payer to validators, validators to payee); no design that needs 2/3 of all weight can do with fewer. In fibre those two trips already take about 193 ms here; the vacuum floor is 72 ms. The rest is the network: straighter routes or hollow-core fibre, not the protocol.
- **Private at the tap:** about 4 ms estimated with pre-proven notes, against 150 ms for the split proof; the private payment then lands within 10 to 20 ms of a public one.
- **Costs.** Validators sign per 10 ms window (mean wait 5 ms). An aggregator then takes in n x 730 B per window: 730 MB/s at 10,000 validators (a 10 Gbit/s server; ML-DSA: 3.4 GB/s, several servers). A validator sends one vote per window to each aggregator: 50 aggregators, 3.7 MB/s. The phone downloads about 330 KB (Falcon) or 1.1 MB (ML-DSA) per payment; at 10 MB/s instead of 3.1 the sampled rows drop by about 100 ms (Falcon) and 250 ms (ML-DSA) [D].
- **Not measured:** no phone, no aggregator, no network; Falcon verification on a phone taken as 4x a server core; the pre-proven note circuit does not exist.

## 6. Proofs

Notation: K_e is the committee of epoch e, W_e its weight, Byzantine weight b_e < W_e/3. A quorum is any set of weight > 2W_e/3.

**Lemma 1 (intersection).** Two quorums of K_e share weight > W_e/3 > b_e, hence an honest member.

**Theorem 1 (one payment per marker per epoch).** Two payments P ≠ P' of one marker cannot both be notarized in epoch e. Their first-vote quorums share an honest member, which first-votes once per marker per epoch (H1). Since a final vote needs a held notarization, they cannot both be final in e: a certificate contains more than 1/3 honest final voters.

**Theorem 2 (closure; RAI Theorem 1, here for weights and p = 0).** If P is final in e, every checkpoint S_e built from reports of a quorum has P final.
- P's final voters F and the selected reporters R are quorums, so F ∩ R contains an honest h (Lemma 1).
- h final-voted P before freezing (H2), holding P's notarization, so its frozen report lists P as notarized. The recipe promotes it.
- No rival is listed final or notarized in e (Theorem 1).
- No rival is final in S_{e-1}:
  - honest validators that installed S_{e-1} hold that marker final and do not vote P;
  - honest validators that had not installed it final-vote P only with an exclusion witness in e-1 (H7), which rules out a notarized rival in e-1.
- By induction over epochs, nothing final is ever rolled back.

**Theorem 3 (early finality is consistent; RAI Lemma 8).** If P becomes final in e+1 before S_e is installed, it has an exclusion witness in e.
- So no rival was notarized in e, and S_e finalises no rival.
- If S_e keeps a rival R, R cannot be notarized in e+1: P's honest first voters in e+1 form more than 1/3 and never first-vote R in e+1.
- In e+2, S_{e+1} holds P final (Theorem 2 for e+1), and honest validators refuse R.

**Theorem 4 (no pause). Assume more than 2/3 honest weight in K_{e-1} and K_e, and every message arriving eventually.**
- (a) An honest owner's payment P, sent while validators are in e, becomes final without any agreement, leader or timer.
  - Every honest member first-votes P: no rival exists, so the marker is not contested.
  - P is notarized by honest weight alone.
  - If S_{e-1} is installed, final votes follow at once.
  - If not, the frozen honest members of K_{e-1} never backed a rival in e-1, so asked, they sign supports. Their weight exceeds 2/3 of K_{e-1}, which forms the witness and releases the final votes.
  - None of this waits for the close.
- (b) The close completes after the network settles, because the back office is ordinary BFT with all weight voting.
- (c) A forked marker is final on one side within three good epochs, or two once a checkpoint keeps a side (RAI Theorem 3 with p = 0 < f). The lab saw at most about 2 epochs normally and about 4 when a close was stalled [M].

*Limit of (a):* RAI's newcomer rule (H8) would make newcomers wait for S_{e-1}, and if their weight exceeds the honest slack, P waits for the close. Our change lets newcomers vote early at uncontested markers. That serves (a) and costs only fork termination (one epoch); it is not model-checked.

**Theorem 5 (eras).** Let a note be born in era b. Its marker can be inserted only in eras ≥ b. A normal spend in era e needs b ≥ e-1 and checks the live sets of e-1 and e. A revival checks every frozen era from b to e-2, and the live sets. Together these cover every era where the marker could already be, so a marker is accepted at most once.

**Theorem 6 (zones).**
- **No theft:** a root counts on main only with a sound transition proof from the previous certified root, so every exit is a balance of a valid zone state.
- **No double exit:** two different successors of one zone version cannot both be certified (Lemma 1).
- **Leaving is always possible:** each certified root's data was stored before certification.

**Theorem A, Theorem B:** section 3.

## 7. The experiment: `crates/chronofold-lab`

The smallest experiment that could kill the candidate is a run in which:
- two payments of one marker are both final;
- a stalled close stops payments;
- a fork never resolves;
- the pruning rule accepts a marker twice.

**What it is.** A seeded discrete-event simulation, with no cryptography.
- 9 validators in the universe, 7 members per epoch, random bonds of 1 to 10, of which 2 are Byzantine (weight below 1/3 in every committee).
- 4-second epochs with clock skew. With probability 0.5 per epoch a seat changes hands.
- 120 honest payments, 8 owners forking at once (each half of the validators sees one side), 6 forking a second time an epoch later.
- Byzantine members vote for everything in every nearby epoch and hide all notarizations in their reports. The agreement leader is adversarial: it picks every Byzantine report first, then just enough honest ones to pass 2/3.

Variants:
- `Ours`: the protocol of section 5.4.
- `Rai`: RAI p = 0 as published.
- `Pause`: no voting in e+1 before S_e is installed, as Sui and Lutris do.
- `ReleaseUnconfirmed`: a handover that drops everything not reported final and forgets it. **Unsafe on purpose: the harness must catch it.**

Run: `cargo run --release -p chronofold-lab --bin lab -- 30` (results below). Tests: `cargo test --release -p chronofold-lab` (7 tests).

Results, 30 seeds per cell [M]:

| variant | scenario | runs with a conflict | honest final | p50 | p95 | max | longest wait | finals during closes | forks resolved | fork epochs max | close p50 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Ours | seat changes | 0 of 30 | 3600 of 3600 | 224 ms | 283 ms | 2122 ms | 900 ms | 909 | 420 of 420 | 1.8 | 813 ms |
| Rai | seat changes | 0 of 30 | 3600 of 3600 | 224 ms | 293 ms | 1440 ms | 635 ms | 919 | 420 of 420 | 1.2 | 815 ms |
| Pause | seat changes | 0 of 30 | 3600 of 3600 | 228 ms | 749 ms | 3237 ms | 1265 ms | 748 | 420 of 420 | 1.3 | 821 ms |
| ReleaseUnconfirmed | seat changes | 1 of 30 | 3600 of 3600 | 224 ms | 286 ms | 1800 ms | 771 ms | 1001 | 420 of 420 | 3.9 | 814 ms |
|  | first conflict: seed 28: t=13213 marker 125: 129 and 128 both final | | | | | | | | | | |
| Ours | no seat changes | 0 of 30 | 3600 of 3600 | 223 ms | 283 ms | 2292 ms | 903 ms | 1045 | 420 of 420 | 1.4 | 830 ms |
| Rai | no seat changes | 0 of 30 | 3600 of 3600 | 224 ms | 288 ms | 2790 ms | 2760 ms | 1017 | 420 of 420 | 1.4 | 825 ms |
| Pause | no seat changes | 0 of 30 | 3600 of 3600 | 229 ms | 756 ms | 3476 ms | 3312 ms | 627 | 420 of 420 | 1.6 | 824 ms |
| ReleaseUnconfirmed | no seat changes | 0 of 30 | 3600 of 3600 | 222 ms | 280 ms | 871 ms | 444 ms | 984 | 420 of 420 | 2.2 | 821 ms |
| Ours | close of epoch 2 stalled 12 s | 0 of 30 | 3600 of 3600 | 228 ms | 287 ms | 2708 ms | 572 ms | 2207 | 420 of 420 | 4.4 | 836 ms |
| Rai | close of epoch 2 stalled 12 s | 0 of 30 | 3600 of 3600 | 231 ms | 456 ms | 3066 ms | 1051 ms | 2170 | 420 of 420 | 4.4 | 843 ms |
| Pause | close of epoch 2 stalled 12 s | 0 of 30 | 3600 of 3600 | 2213 ms | 13327 ms | 16735 ms | 11990 ms | 1754 | 420 of 420 | 4.7 | 844 ms |
| ReleaseUnconfirmed | close of epoch 2 stalled 12 s | 0 of 30 | 3600 of 3600 | 229 ms | 290 ms | 2485 ms | 1243 ms | 2233 | 420 of 420 | 5.8 | 831 ms |
| Ours | slow network (20% of messages 30x) | 0 of 30 | 3600 of 3600 | 278 ms | 1507 ms | 4446 ms | 1632 ms | 2236 | 420 of 420 | 3.3 | 3630 ms |
| Rai | slow network (20% of messages 30x) | 0 of 30 | 3600 of 3600 | 281 ms | 2216 ms | 5657 ms | 2286 ms | 2285 | 420 of 420 | 2.2 | 3655 ms |
| Pause | slow network (20% of messages 30x) | 0 of 30 | 3600 of 3600 | 413 ms | 4522 ms | 12255 ms | 8473 ms | 2199 | 420 of 420 | 2.7 | 3704 ms |
| ReleaseUnconfirmed | slow network (20% of messages 30x) | 1 of 30 | 3600 of 3600 | 284 ms | 1950 ms | 5716 ms | 2604 ms | 2378 | 420 of 420 | 5.0 | 3765 ms |
|  | first conflict: seed 21: validator 3 holds 133 and 132 final at marker 127 | | | | | | | | | | |
| Ours | latent certificates: forks at boundaries, Byzantine final votes held 2 s | 0 of 30 | 3600 of 3600 | 264 ms | 830 ms | 2141 ms | 1806 ms | 1026 | 1140 of 1140 | 1.3 | 817 ms |
| Rai | latent certificates: forks at boundaries, Byzantine final votes held 2 s | 0 of 30 | 3600 of 3600 | 264 ms | 992 ms | 2474 ms | 2083 ms | 930 | 1140 of 1140 | 1.4 | 814 ms |
| Pause | latent certificates: forks at boundaries, Byzantine final votes held 2 s | 0 of 30 | 3600 of 3600 | 269 ms | 1219 ms | 2504 ms | 1993 ms | 707 | 1140 of 1140 | 1.4 | 822 ms |
| ReleaseUnconfirmed | latent certificates: forks at boundaries, Byzantine final votes held 2 s | 4 of 30 | 3600 of 3600 | 261 ms | 818 ms | 2158 ms | 1057 ms | 936 | 1140 of 1140 | 7.0 | 827 ms |
|  | first conflict: seed 4: validator 6 holds 124 and 125 final at marker 123 | | | | | | | | | | |

Columns:
- "longest wait": the longest stretch with an honest payment waiting and none becoming final.
- "finals during closes": honest payments that became final between an epoch's first freeze and the last install of its checkpoint.

**What the runs show** [M]:
- **No conflict in 450 runs** of `Ours`, `Rai` and `Pause` together.
- **The harness catches the unsafe handover:** `ReleaseUnconfirmed` had conflicts in 6 of 150 runs, 4 of them in the latent-certificate cell. There, Byzantine members held back their final votes and completed a certificate after the reports froze, RAI's latent-final case [S].
- **A stalled close of 12 s** stops `Pause` (longest wait 12.0 s, p95 13.3 s). `Ours` keeps its normal latency (p95 287 ms, longest wait 572 ms); `Rai` reaches p95 456 ms.
- **`Ours` and `Rai` are close in these small committees.** `Ours` is ahead on the slow network (p95 1.5 s against 2.2 s) and in the cell without seat changes (longest wait 0.9 s against 2.8 s). Some payments there were first-voted partly before and partly after the install, so only supports on request completed their witness.
- **Every fork resolved** (420 of 420, 1,140 of 1,140): at most 1.8 epochs normally, 3.3 on the slow network, 4.4 behind a stalled close.

Failures and limits of the experiment:
- The first version could not catch the unsafe handover: with 3 seeds nothing failed, because no certificate was latent. Only Byzantine votes held back for 2 s and forks placed at boundaries made it fail reliably. **A harness that finds nothing proves little**; this one shows it can find the known fault.
- Small committees (7 of 9) and one seat change per epoch at most. Large churn, a stake-weighted adversary close to 1/3, and the close's own agreement protocol (an oracle here) are not modelled.
- No signatures, proofs, disks or restarts. RAI's TLA+ models and RsNano prototype cover parts of this for equal weights [S]; our two changes have no model check.
- The cost numbers in section 8 are arithmetic on cited measurements, not runs.

Other cells, from the same binary:
- **Drawn committees:** the binomial reproduces the chain worker's table: 100 seats at 25%: 36 days per draw, 18.4 with one extra try. Monte Carlo over 200,000 draws gives P(stop) = 0.0274 against 0.0276 [M].
- **Markers certified by small groups:**
  - a group of 16 at 25% of all bonds can sign two spends of 19% of markers;
  - a group of 64 at 20% still leaves 0.5% open [M].
- **Takeover:** a timer takeover produces two final values at one height; a quorum-of-A takeover stalls; only agreement of all weight is safe [M].
- **Eras** (40 eras, 400 new notes per era, 10% dormant owners, 200 double-spend attempts per era, 10 seeds):
  - the two-era window accepted 0 of 80,000 double spends;
  - validators held at most 9,657 markers while 1,275,877 were made;
  - 26,483 revivals needed on average 10.6 witnesses, at most 38;
  - the deliberately broken one-era window accepted 8,421 double spends [M].

## 8. Numbers for 7, 100, 1,000 and 10,000 validators

Inputs, all from outside this machine:
- **Signatures:** Ed25519 64 B; ML-DSA-65 3,309 B (FIPS 204). Verification assumed at 0.05 and 0.15 ms per server core (typical published figures; not measured here). Phone 4x slower, 10 Mbit/s, round trip 0.25 s.
- **Folding:** leanMultisig, M4 Max with 12 performance cores, 48 GB, Keccak as a placeholder hash, not production ready. leanSPHINCS folds 975 signatures in 1.10 s into 330.5 KiB, verified in 7.7 ms; a 2-to-1 merge takes 0.31 s, 216.9 KiB, 9.2 ms; peak memory 8.6 GiB [S].
- **BHRAM fold**, private worker, Ryzen 5 4600H, 4 threads, provisional [S]:
  - record of 1 payment: 8.3 s CPU, 1.2 GB, 506 KB, checked in 10.3 ms;
  - record of 2 payments: 12.7 s CPU, 2.4 GB, 536 KB, 11.8 ms;
  - raw pool proof: 158 KB, checked in 17 to 60 ms.

| validators | signers | raw certificate | raw votes per batch, each validator | raw checks per batch, one core | fold leaves | fold time | folded size | payment latency raw / folded | phone check raw / folded |
|---|---|---|---|---|---|---|---|---|---|
| 7 | 5 | 17 KB | 0.05 MB | 3 ms | 1 | 0.01 s | 330 KiB | 0.50 s / 0.51 s | 0.02 s / 0.30 s |
| 100 | 67 | 226 KB | 0.67 MB | 40 ms | 1 | 0.08 s | 330 KiB | 0.54 s / 0.65 s | 0.23 s / 0.30 s |
| 1,000 | 667 | 2,250 KB | 6.75 MB | 400 ms | 1 | 0.75 s | 330 KiB | 0.90 s / 2.01 s | 2.33 s / 0.30 s |
| 10,000 | 6,667 | 22,488 KB | 67.5 MB | 4,000 ms | 7 | 2.03 s | 217 KiB | 4.50 s / 4.56 s | 23.3 s / 0.21 s |

**Reading it** [D]:
- **Raw signatures suit 7 to a few hundred validators.** At 1,000, votes are 6.75 MB per batch for every validator, against the block limit of 4 MB (chain worker). At 10,000, folding is required.
- **A folding leaf needs a 12-core, 9 GB machine**, so aggregators are servers, not phones.
- **RAI measured** 372 ms median and 451 ms p95 across six regions with its fast path, and 538 to 549 ms median with p = 0 [S]. That matches the raw column for 7.

**Validity checks, the real cost** [D from S]:
- **Every validator checking every raw proof:** 17 to 60 busy cores per validator for each 1,000 payments a second.
- **Proving folds instead:** about 4.4 s CPU more per payment, so about 4,400 cores in the whole network per 1,000 payments a second, plus 12 ms per record per validator.
- **The crossover lies at about 73 to 259 validators.** Below it, validators should check raw proofs themselves and no broker is needed. Above it, brokers pay off, but only once the tree of records exists (not built). Wider records double memory per doubling (private worker).
- **Throughput is hardware, not a block budget.** It is set by the slowest of the top two thirds of the weight (raw checks), or by the network's proving cores (folds). Today's "15 private payments a block" is a ledger parameter.

Live markers kept by every validator (two eras, 48 B per marker, 2 markers per payment) [D]:

| payments/s | era 1 day | era 7 days | era 30 days |
|---|---|---|---|
| 10 | 0.2 GB | 1.2 GB | 5.0 GB |
| 1,000 | 16.6 GB | 116 GB | 498 GB |
| 10,000 | 166 GB | 1.16 TB | 4.98 TB |
| 100,000 | 1.66 TB | 11.6 TB | 49.8 TB |

So eras of about 7 days fit up to roughly 1,000 payments a second on one server. Beyond that, either validators shard internally (FastPay style) or the Bowe-Miers window takes over.

## 9. Attacks: what works on Bitcoin, what happens here, where Bitcoin stays stronger

Costs for BHRAM assume a main network where bonds have value. **On today's test network every attack is cheap, because coins have no value.**

| Attack | Bitcoin | Here | Stronger |
|---|---|---|---|
| Majority of power | 909 EH/s; renting 51% at least about 1.2M CAD per hour as a theoretical floor (little hash power is for rent); buying it about 10.4B CAD of ASICs, more than world production, 9 GW [S: d-central, Jul 2026]. Gives reorgs, double spends, censorship | **Stop:** 1/3 of all bonds, recoverable only by a new release. **Reversal of a final payment:** more than 1/3 must sign twice, and the evidence burns their bonds. **Theft or new coins:** impossible even with 2/3, since every payment carries a proof | Bitcoin: the cost is external energy and hardware, not stake bought from holders |
| Reorganisation, deep or shallow | Probabilistic; 6 blocks ~60 min customary [S] | None below 1/3; above, accountable equivocation | Here |
| Unconfirmed double spend (race, Finney) | Works against 0-conf | Not final before the certificate, about 0.5 s | Here |
| Selfish mining, timestamp games | Known | No mining; the back office's leader choice (C5) touches no payment | Here |
| Quantum break of keys | 6.26M BTC (31.2%) behind visible public keys [S: Glassnode, Oct 2026] | Wallets Ed25519 + ML-DSA-87 with an SLH-DSA backup; private notes on BLAKE3 and STARKs only; votes hybrid | Here, as designed; unaudited |
| Public payments | All public | Private notes; still visible: network addresses (Tor, Nym), timing to brokers, the pool total | Here |
| Lost keys | Lost | 24 words, backup key, 7-day recovery for public notes; private notes only by the words | Here, partly |
| Eclipse | A node fed only by an attacker | A phone checks certificates against the validator set, so an eclipse delays it but cannot fake finality | Here, for synced clients |
| Long-range attack with old keys | Impossible (proof of work) | Old validator keys could sign a false past for a client offline beyond unbonding. Defences: per-epoch keys erased, a trusted checkpoint, sync within the unbonding window | **Bitcoin** |
| Censorship by producers | Possible, rare | Below 1/3 cannot censor a payment; 1/3 can stop all | Here |
| Inflation bug | CVE-2018-17144 found and fixed; transparent supply lets anyone recount | Private value is proven, not counted; a circuit bug is silent (Orchard) | **Bitcoin** |
| Network cut | Both sides go on; one side's payments are later lost | The side with 2/3 goes on; the others stop online, offline notes take over, nothing is lost online | Bitcoin for availability, here for safety |
| Bribing validators or miners | Bribe for a reorg | Bribe 1/3 to fork: accountable, bonds burned | Here, if bonds are large |
| Software monoculture | Many years, several implementations | One new, unaudited implementation | **Bitcoin** |
| Spam, forks as load | Fees | Fees; forks cost reports and votes (RAI) | Even |

**Where Bitcoin stays stronger:**
- age, and years under real attack;
- spread of miners and nodes;
- an objective history with no weak subjectivity;
- a public supply anyone can recount;
- no reliance on proof-system soundness;
- availability during network cuts;
- several implementations;
- social consensus that has held for 17 years.

**Attacks specific to this design:**
- **A third of all bonds stops payments,** with no automatic recovery.
- **The broker/fold path:** a soundness bug in the batch proof would let invalid spends through. Two verifiers and the turnstile cap the loss.
- **Leaked keys of departed validators** (RAI's caveat).
- **Agreement on the close** needs partial synchrony. A stalled close stops fork resolution and validator changes, not payments.
- **Validator storage of live markers** grows with load.

## 10. Comparison

| | Final in | What can stop payments | Who checks each payment | Private | Post-quantum | Spent state | Status |
|---|---|---|---|---|---|---|---|
| Bitcoin | ~60 min (6 blocks) [S] | 51% of hash power | every full node | no | no (31% of BTC exposed) | UTXO set, live | 17 years |
| Solana | ~150 ms target, Alpenglow vote layer live 21 Oct [S] | 1/3 of stake (consensus) | every validator | no | no | accounts | production |
| Sui | ~0.40 to 0.65 s (Mysticeti v2) [S] | 1/3 of stake; pauses at epoch change; owned-object locks open | every validator | no | no | objects | production |
| Zcash | 25 s blocks (NU7) [S] | 51% of hash power | every full node | yes, optional | not fully | nullifiers forever | production |
| Unicity | seconds (BFT core) [S] | the BFT core's committee stalling | aggregators prove, core checks one proof per shard per round | spent IDs unlinkable, receivers see history | ownership by secp256k1 in the implementation | tree grows | proof layer reported live |
| RAI | 372 ms median, 6 regions [S] | 1/3 of seats (fast path p lowers it) | every committee member | no | no | account chains | paper, prototype, TLA+ |
| BHRAM today | 1 to 2 s target | 25% of bonds every ~18 days (draw) above 100 validators; any block stop | every validator, 15 private payments a block | pool | designed so | nullifiers forever | test network |
| **Candidate** | ~0.2 s (≤ 100, streamed) to ~0.4 s p50, 0.6 s p99 (10,000, sampled) [M, model]; 2 to 4.5 s on the folded fallback | **1/3 of all bonds; a stopped chain does not stop payments** | every validator checks markers; proofs checked once per batch | yes, by default in the pool | designed so (stateless signatures, STARKs) | two eras | simulator only |

## 11. What goes beyond each source, or does not

| Source | What it has that we take | What we add | Where it is stronger |
|---|---|---|---|
| FastPay [S: arXiv 2003.11506] | certificates of 2f+1, no order; sharding inside each authority | bond weights, validator changes, forks resolved, privacy, PQ, batch proofs | <100 ms, 80,000 tx/s measured with 20 authorities |
| Carbon [S: arXiv 2209.09580] | reconfiguration and payments by reliable broadcast | stake-weighted handover that never strands a coin (Carbon's garbage collection can) | about 1M tx/s measured; needs no synchrony even for reconfiguration |
| Pod [S: arXiv 2501.14931] | one round trip, replicas never talk | double-spend handling, forks, privacy | 2δ latency, accountability |
| monoCash [S: TDSC 2024] | channel-free payments by trusted counters | no trusted hardware online | 30,000 tx/s on 3,000 nodes |
| Unicity [S: arXiv 2606.02181, 2608.05316, 2606.02192] | untrusted provers, STARK of an append-only map, per-round proofs folded | no consensus on the payment path, authorization inside the proof, pruning, privacy, PQ, zones | running proof layer; 28,000 to 36,000 proven insertions/s per CPU; formal append-only proof |
| Compact Shielded CSV [S: arXiv 2609.32015] | hash-only markers, post-quantum, receiver checks | delivery proven by stored ciphertexts, pruning, no global chain for payments | Lean proofs of no double spend and no inflation; 96 B on chain for a one-input payment |
| Tachyon, Bowe-Miers [S: blog; eprint 2025/2031, abstract only] | validators prune; owners prove non-spending | an era rule with no per-block wallet work | far smaller validator state |
| RAI [S: eprint 2026/3288] | the whole handover and fork recipe (section 5.4) | bond weights, p = 0, one position per marker, supports on request, newcomers early, privacy, proofs, zones | TLA+ models, a prototype across six regions; our changes are unchecked |
| Sui Lutris, Mysticeti [S] | owned objects finalised without consensus | no pause at the epoch boundary (from RAI) | production scale |
| Handel, leanMultisig [S] | aggregation of thousands of signatures | stateless PQ votes folded per batch | Handel: 4,000 BLS in <900 ms over 2,000 instances (not PQ) |

**Not found:** a running system that combines payments without a chain, all bonded weight, private post-quantum notes, zones with validity proofs and pruned markers. **Not read:** Zef's full paper; Bowe-Miers' full paper (robots refused); DECaMeL (offline, for the offline worker).

## 12. Code: stays, changes, goes

**Stays:**
- `bhram-core`: types, encoding, keys, addresses.
- `bhram-script`, `bhram-private` (the circuit), `bhram-fold` (becomes central).
- `bhram-ledger` and `bhram-consensus` as the back office.
- `bhram-offline`, `bhram-island`, `bhram-selfname`, `bhram-sim`.

**Changes:**
- **Ledger:**
  - payments leave blocks (new message types: first and final votes, supports, reports, checkpoints);
  - R8;
  - the epoch closes when its time is up AND a block carries reports of more than 2/3 of the old weight (chain worker);
  - `MAX_VALIDATORS` raised, bounded by the minimum bond;
  - dormancy in time;
  - a payment-equivocation evidence kind;
  - the epoch and positions inside every signed message.
- **Pool:**
  - `rho` in notes, marker without position, anchors (128-slot circuit, about 2x prover time: private worker);
  - unshield through blocks;
  - the Compact feed hashed per anchor.
- **Zones:** transition proofs and single-writer roots; the cover rule (reserve at most 1/3 of witness bonds) is no longer needed against theft.
- **Votes:** stateless signatures, folding above a few hundred validators. That needs an engine change for folding inside a round (chain worker: Malachite takes single signed votes).

**Goes:**
- the daily draw of 100 seats (root of C4);
- zone trust in witnesses (C1);
- the position-based nullifier;
- the per-block proof budget as a throughput limit.

## 13. Stages
0. **Measure** on GitHub runners or the owner's machine, never here:
   - the tree of fold records;
   - stateless signature folding with BLAKE3;
   - ML-DSA raw at 100 to 300 validators;
   - Falcon-512 and ML-DSA-65 verification on a mid-range phone, and the sampled check end to end (aggregator in one region, validators in nine).
1. **Port RAI's TLA+ models** to bond weights, p = 0 and single markers. Model-check our two changes. Stop if either fails.
2. **Public notes by certificates** with up to about 100 validators and raw signatures; the back office unchanged; R8.
2b. **Sampled certificates and streamed votes** for payees (section 5.15): a client-side change; validators only sign per 10 ms window. The full certificate stays the fallback.
3. **Private notes:** rho, anchors, unshield in blocks. Validators check raw proofs (below the crossover).
4. **Zones** with transition proofs.
5. **Eras and archives** paid by duty.
6. **Folding:** batch records via the tree, then folded votes, then no draw above 100.
7. **Asynchronous back office** (DAG BFT with a threshold coin), to remove leader-DoS delays there too.

## 14. Open questions and owner decisions
1. **Owner:**
   - Falcon-512 (FN-DSA) beside Ed25519 in payment votes? It makes sampled checks about 0.28 s faster than ML-DSA-65; ML-DSA-65 also stays under 1 s (p99 0.89 s, model).
   - Pre-proven private notes in fixed sizes (section 5.15): accept the stated leaks, or pad to a fixed number of notes?
   - Which operations may wait for blocks? Proposed: unshield, bonds, programs with shared state, time-limited rights.
   - May a stateless hash signature stand in for ML-DSA in votes above a few hundred validators?
   - Epoch length (forks and changes resolve per epoch; proposal 10 minutes) and era length (proposal 7 days).
2. Our two changes to RAI need a model check (stage 1).
3. Folding of stateless PQ signatures with BLAKE3 inside a round at 10,000 validators: unmeasured; leanMultisig uses Keccak.
4. The fold tree and its strength under the 2020 bound (107.9 bits by the 2026 calculator, 79.7 by unique decoding: private worker).
5. Can the close's agreement be asynchronous without hurting the bound?
6. Archive incentives for frozen eras; anchor minimum size and expiry by epochs.
7. Stable prices (open in the checklist): untouched here.

## Sources
- Micali, Reyzin, Vlachos, Wahby, Zeldovich, [Compact Certificates of Collective Knowledge](https://eprint.iacr.org/2020/1568), IEEE S&P 2021; [Algorand state proof specification](https://specs.algorand.co/crypto/crypto-state-proofs) (targets 192 classical, 256 post-quantum; at most 480 and 640 reveals).
- Morais, "Validator Changes and Equivocation Tolerance for Payments" (RAI), eprint 2026/3288, read from the owner's copy.
- [FastPay](https://arxiv.org/abs/2003.11506), read via [ar5iv](https://ar5iv.labs.arxiv.org/html/2003.11506).
- [Carbon](https://ar5iv.labs.arxiv.org/html/2209.09580).
- [Pod](https://ar5iv.labs.arxiv.org/html/2501.14931).
- [monoCash, Duke Scholars](https://scholars.duke.edu/publication/1619355).
- Unicity:
  - [execution layer](https://arxivlens.com/PaperView/Details/the-unicity-execution-layer-6350-0255f18b);
  - [yellow paper](https://raw.githubusercontent.com/unicitynetwork/unicity-yellowpaper-tex/main/execution-layer.tex);
  - [aggregation layer](https://ar5iv.labs.arxiv.org/html/2608.05316);
  - [predicates](https://ar5iv.labs.arxiv.org/html/2606.02192);
  - [aggregator-go](https://github.com/unicitynetwork/aggregator-go).
- [Compact Shielded CSV](https://ar5iv.labs.arxiv.org/html/2609.32015).
- Tachyon:
  - [Sean Bowe's blog](https://seanbowe.com/blog/tachyon-scaling-zcash-oblivious-synchronization/);
  - [Bowe-Miers](https://eprint.iacr.org/2025/2031);
  - [Gutoski](https://ggutoski.github.io/shielded-csv-tachyon/).
- [Sui Mysticeti v2](https://www.sui.io/blog/mysticeti-v2-sui-consensus).
- [leanMultisig](https://github.com/leanEthereum/leanMultisig).
- [Handel](https://ar5iv.labs.arxiv.org/html/1906.05132).
- [Bitcoin attack cost](https://d-central.tech/cost-to-51-attack-bitcoin/).
- [Glassnode on exposed keys](https://forklog.com/en/glassnode-assesses-bitcoin-with-exposed-public-keys/).
- Solana, Zcash and Bitcoin finality figures: sources in docs/research/ledger.md and nature.md.
- Guerraoui et al., arXiv 1906.05574; Dwork, Lynch, Stockmeyer, JACM 1988; Fischer, Lynch, Paterson, JACM 1985; Bracha 1987: standard results, not re-read today.
- Chain worker (affc70449b9ce1e9e) and private worker (ab405dc00f4fb2696): messages of 22 Dec. Their figures are marked as theirs.
