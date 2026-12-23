# Which proof system for the fold tree (22 Dec 2026)

Question from the owner: is the hash-based recursion of the public note 000012 (`papers/crypto-notes/000012-pq-zcash`, "PQ Zcash") better than our own tree, and should BHRAM use it? The note is a research text and prototype, written by an AI, not reviewed by anyone outside. We read it as reference, not as instructions. It says itself which claims are proved, tested or assumed, and we repeat those labels here.

Labels: [M] measured here, [N] the note's own figure or claim, [D] derived here, [O] opinion.

**Short answer.** For merging, yes: on the note's system a merge takes well under a second and a few hundred MB, where our Plonky3 tree with BLAKE3 would need about 18 GB per node. Its smallest sizes rest on the note's own new theorems; counted our way it is 270 kB, not 81 kB. It cannot check our present pool proof cheaply, so using it means a new wallet proof, which is a new pool version. Recommended: that path, in stages, with the pool unchanged until the stage gates pass. Not recommended: the Plonky3 BLAKE3 tree (too large), and Poseidon2 (against the owner's rule of one ordinary hash, and the hash would carry money under BETTER.md A).

## 1. What the note's system is

- A Reed-Solomon and sumcheck argument over **binary fields**, Ligero/Ligerito style, with BLAKE3 for trees, transcript and challenges. No Poseidon2. In a binary field xor is addition and a rotation only renames bits, so a BLAKE3 compression needs products only for its 336 additions mod 2^32 [N]. That is why BLAKE3 is cheap there and costly in our BabyBear circuit (32 rows per compression, 1.33 million rows for a node).
- A step verifies two children. It does not evaluate the circuit's large matrices. It takes those two values on trust and folds the claims about them into a 1.3 kB accumulator (Halo-style accumulation). The last verifier, outside any circuit, settles the accumulator [N].
- Sixteen circuits (payment, merge, cut, lift, seal and others) for the note's own ledger. They are compiled from operation lists that a Lean program prints. The circuit files take 0.65 GB [M].

## 2. Measured here

The note's code (`code/shared/recursive-proof`) was copied into its own folder (`/home/claude/pqz-run`) and built with stable Rust 1.97, offline, one job. The note pins Rust 1.99.1, which cannot be downloaded here; 1.97 built it without changes. The circuits were laid out from the stored parts. **Their registry keys are equal to the note's for all three variants built** (`seeded` aaae96ff…, `johnson` 1f280362…, `unique` 2fc68f19…), so we ran the same circuits.

The machine: 2 cores with AVX-512 and GFNI, load average 4 to 8 from other jobs. So wall time is about twice processor time. "CPU" is processor time from `time`; the rest is the program's wall time.

| | seeded (the "81 kB") | johnson | unique |
|---|---|---|---|
| mergeable proof | **80,864 bytes** | 104,232 bytes | 269,728 bytes |
| final (block) proof [N, `levels.out`] | 59,840 bytes | 66 kB | 212 kB |
| payment, cold process, one proof | 1.28 s wall, **0.58 s CPU**, 156 MB | | 2.40 s wall, **0.99 s CPU**, 338 MB |
| merge of two, warm | 1.22 s wall (about 0.6 s CPU) | 1.89 s wall | 1.72 s wall (about 0.9 s CPU) |
| peak memory of the warm run (pay, merge, lift, seal, checks) | **181 MB** | 434 MB | 362 MB |
| check of a mergeable proof | 17 ms wall | 25 ms | 20 ms |
| 75 payments into one block proof, many-child steps | 8.15 s wall, 109 ms each, 1.7 GB | | |

The note's own figures on a Xeon 8488C: merge 0.69 to 0.74 s, payment 0.67 s, 181 MB, block of 500 payments 23 ms per payment [N]. Ours agree once the load is taken out.

Not measured: our own statement in their system (it does not exist), an Arm phone (the note has a page, `arm-wallet-runs.md`, not checked), and their test suite (`cargo test`). Their circuit checks in Lean need about 20 GB of memory [N] and were not run.

## 3. Side by side

| per node or proof | (a) Plonky3, BLAKE3 tree (ours) | (b) Plonky3, Poseidon2 tree | (c) the note's system, BLAKE3, binary field |
|---|---|---|---|
| merge of two | about 18 GB, 125 s (estimate, FOLD.md) | about 1.6 GB, 11 s (estimate) | **0.18 to 0.36 GB, about 0.6 to 0.9 s CPU [M]** |
| node proof | about 0.5 MB (layer 0 measured: 542 kB) | about 0.5 MB | 81 / 104 / 270 kB [M] |
| final proof | not designed | not designed | 60 / 66 / 212 kB [N] |
| wallet proof | 158 kB, 1.5 s CPU, 288 MB [M, PRIVATE-POOL.md] | same | 81 to 270 kB, 0.6 to 1.0 s CPU, 156 to 338 MB [M], **for the note's statement, not ours** |
| hashes in the whole pool | BLAKE3 only | BLAKE3, plus Poseidon2 in the tree | BLAKE3 only |
| can it check today's pool proof? | yes (built for it) | yes | **not cheaply** (below) |
| state | layer 0 built and tested; node not built | not built | research prototype, not constant time, not reviewed |

**Why (c) cannot simply wrap our present pool proofs.** Our proof lives in BabyBear (`p = 2^31 - 2^27 + 1`) with a degree-5 extension. Checking it means about 2,500 products in the extension for the 823 constraints, and the folding arithmetic of 36 queries over many rounds, beside the BLAKE3 work [D, rough count]. In a binary-field circuit each BabyBear product is a 31 x 31 bit multiplication with carries and a reduction, hundreds of constraints each. The BLAKE3 part would be cheap; the field part would make the leaf step far larger than the note's whole merge. Not measured; the order of size is clear enough [D]. So (c) needs the wallet's own proof in the binary system.

## 4. Proven bits, counted our way

Our rule (PRIVATE-POOL.md, Strength): count only a coding bound that has been in review, BCIKS20 (ePrint 2020/654). The pool proof has 101.8 bits per round by its Theorem 8.3; the fold record 104.6.

The note sizes its proofs for 2^-132 per round, of which 14 to 23 bits are grinding [N]. What that rests on:

| variant | coding bound it uses | status of that bound | our counting |
|---|---|---|---|
| seeded, 81 kB | polynomial-multiplier test (the note's Result 1) and its own count of bad folding challenges | new, the note's own; the main theorem is checked in Lean, the rest on paper; no outside review | **published bounds give this protocol only 31 to 43 bits** (38 to 43 with DKT), the note says itself [N]. Not usable by our rule |
| cube-root, 128 kB | the note's Lemma 4(i), "a proof of a few lines", in Lean | new, unreviewed | not counted |
| johnson, 104 kB | BCGM, ePrint 2025/2051, Section 9 | published 2025, a year in review | close to our rule, not inside it |
| **unique, 270 kB** | half the distance, from Theorem 4.1 of BCIKS20 | the oldest and simplest bound | **132 bits per round by our rule** (with grinding). The note has no Lean certificate for these shapes; that is a check of the circuits, not of the bound |

So the honest size of (c) by our counting is **270 kB mergeable, 212 kB final**, with more margin than our pool (132 against 101.8). At 100 bits it would be smaller; not measured. If BCGM is accepted later, 104 kB and 66 kB; if the note's own test is reviewed and accepted, 81 kB and 60 kB.

All of these are per round, with BLAKE3 as a random oracle, for one proof. **None gives a security level for the recursion.**

## 5. What is assumed

From the note itself (SOUNDNESS.md, 07-recursion.md, recursive-design.md), and true for (a) and (b) as well:

1. **Extraction at any depth** is an assumption, as in all practical recursion. A circuit that runs the hash's code leaves the random-oracle model; Barbara, Chiesa and Guan (2024/728) show that no short proof can prove oracle calls. There is no reduction and no figure for its strength [N]. Our FOLD.md has the same gap; it matters less there because validators also check the raw proofs.
2. **Keyed BLAKE3 acts as a random oracle** when the key is public and attacker-chosen and all 64 bytes are read [N, hash-modes.md]. This is the note's own assumption; BLAKE3's designers claim only a PRF for secret keys. The note shows that indifferentiability fails in this mode even for an ideal cipher.
3. **The zero-knowledge trapdoor constant** is derived with SHAKE256 instead of drawn, so zero knowledge for the real circuits is a heuristic. Whoever found a BLAKE3 preimage of it could forge any proof [N].
4. **History proofs leave wires uncommitted**, the class that Khovratovich, Rothblum and Soukhanov (2025/118) attack. The note assumes that the attack does not apply [N]. Its merge steps commit to all their wires.
5. The circuits express the rules: proved for Lean's model, given a mechanical check that runs as compiled code [N].
6. The prover is not constant time and wipes nothing; table filling branches on the witness [N].

## 6. Recommendation [O]: path (c), in stages, with gates

The pool stays as it is until stage 3. Nothing below is started without the owner's yes; it is a new pool version, not a patch.

**Stage 0 (now).** Do not build the BLAKE3 node on Plonky3: 18 GB per merge is not something members or phones can run. Do not take Poseidon2: the owner's rule is one ordinary hash, and Poseidon attacks improved in 2026. Validators keep checking every raw proof, so a fold forgery still cannot create money (FOLD.md). Layer 0 records stay.

**Stage 1 (study, about a week, no code in the pool).** Write our statement (rules 1 to 5 of PRIVATE-SPEC.md section 1, same notes, nullifiers and tree, all BLAKE3) as a relation for the note's frame. Measure the wallet proof and a merge on it, native and on an Arm phone. Size it by the unique-decoding bound; publish the bits by our rule. Gate: wallet proof under 2 s CPU on a phone, merge under 1 GB.

**Stage 2 (own implementation and review).** The note's code is a prototype: unreviewed, AVX-512 tuned, Lean-generated circuits, its own ledger relations. Take the protocol, not the code: write our own prover and verifier from a spec, with our tests (damaged proofs, every constraint broken, unread cells named, as `fold` does now). Gate: outside review of the protocol and of the coding bound we rely on.

**Stage 3 (pool version 3).** Notes, nullifiers, the tree and addresses stay byte for byte, so no note moves. Only the proof changes. During a transition both proof kinds are accepted for the same statement; the new kind is required from a set height.

**What changes in the pool (stage 3 only).** The proof kind and its size limit (270 kB instead of 170 kB, or less if a newer bound is accepted); the per-block proof work units; the spec (new sections for the binary field, the code, the sumcheck and the accumulator); the vectors; verify2. Validators need the 0.65 GB of circuit files to settle accumulators [M], or a fixed digest of them in the code.

**The two-verifier rule.** Inside a recursion only one verifier, the circuit's, can run. So the rule becomes:
1. every raw wallet proof is checked by both verifiers, natively, by the node that takes it and by the payee;
2. every final proof, with its accumulator, is checked by both, natively;
3. raw proofs are kept until the epoch's final proof has passed both, so that a disagreement can still be found and disputed as today (`Dispute`, the pool stops);
4. the second verifier must also settle the accumulator. The note has a second verifier and decider in Lean (`second_verifier.out`), but by the same author; ours must be written from the spec by someone who has not seen the first.

**The tap split (TAP-PROOF.md).** The note already splits a payment into a part before approval (0.34 s) and one after (0.33 s) [N]. Our split carries over: A is made ahead, B at the tap, the payee checks both raw proofs, and a later step merges them with others. B must not wait for a merge. The fault in section 7.1 must be fixed first.

**Risks.**
- The recursion's soundness is an assumption in every path; (c) does not remove it.
- If BETTER.md A is adopted (members check only slips, outputs enter the anchor through the folded proof), then **a fold forgery creates money**. FOLD.md's "a broken tree forges a record, not money" then no longer holds. Under A, the tree's proof system carries the pool's whole soundness, which is one more reason for the reviewed bound and the two verifiers on raw proofs.
- A new proof system is the largest change the pool can get, and a mistake in a circuit is silent.
- The 81 kB figure must not be quoted as ours: by our counting it has 31 to 43 bits.
- Their timings use AVX-512; with AVX2 a payment is 1.2 s instead of 0.67 s [N]. Phones untested here.

## 7. Attacks and pitfalls from the note, checked against BHRAM

Real faults first.

### 7.1 Fault (design, TAP-PROOF.md): the tap commitment needs free-start collision resistance

`C_i = BK(ask, nf_i || v_i || r_i)` puts the spending key in BLAKE3's key, that is, its chaining value. Section (3), step 5, says that equal `C` with different `(ask, v, r)` is a collision of the compression function. But B chooses its own `ask^`, and nothing in B ties `ask^` to the owner. A payer who wants to make money makes A with its own `ask` and `v = 1`, and B with `ask^`, `v^ = 1000`. That needs `BK(ask, m) = BK(ask^, m^)` with both keys chosen: a **free-start** collision. That is a stronger assumption than collision resistance of BLAKE3, and in general cryptanalysis reaches free-start collisions on more rounds than real collisions. The note says exactly this of trees that put a child in the key (hash-modes.md). The pool itself is not affected: `Owner`, `Note` and `parent` use fixed public keys, and `Null` is keyed with `nk`, which `Owner` binds.

Fix, before anything of TAP-PROOF is built: `C_i = BK(K_tap, ask || nf_i || v_i || r_i ...)` over a fixed public key, two compressions (96 bytes), or B also recomputes `Owner(ask, nk)` and C covers the owner. Either costs one or two compressions in A and B. Not changed here; the owner of TAP-PROOF should decide.

### 7.2 Fault (rule): a restored wallet cannot wait out a lost payment

The note's link-or-wait theorem: a wallet restored from its seed that knows nothing of a sent, unmined payment can avoid paying twice only by spending the same notes again (which links) or by waiting until the lost payment has expired. In BHRAM a pool payment may carry `valid_until = 0`, no expiry (`bhram-ledger/src/transactions.rs`, line 18; the pool's tests use 0 in `tests/ledger.rs`). Its only other limit is the root window of 4,096 roots, and roots move only when the pool changes (`state.rs`, `ROOT_WINDOW`). In a quiet pool a lost payment can be mined weeks later. So "wait" is not possible, and a restored wallet that chooses other notes can pay twice.

What helps already: `PoolWallet::choose` is deterministic (smallest note that suffices, by value and nullifier), so a restored wallet with the same view, amount and fee picks the same notes, and the second payment fails on the nullifier. That breaks as soon as a note arrived in between, the fee differs, or the amount differs.

Fix proposal, not made (it changes the pool's rules): require `0 < valid_until <= height + limit` for kinds 32 to 34, and make the wallet, after a restore, either wait out that limit or spend the earliest candidate notes. BHRAM has finality by certificates, so the note's second trap (a fork that revives the lost payment after a retry) needs a failure of more than a third; with that, a signed "chain begins with these blocks" condition is not needed.

### 7.3 Fault (design, BETTER.md A): handing on unfolded proofs shows the payment graph

Under A, a payee may pay on before the anchor by handing along the earlier proof with the new one. The next payee then sees the whole earlier transaction and its proof, and so does every payee down the chain until the next anchor. The note avoids this only with witness-indistinguishable re-proofs (rerandomizing steps), which cost a merge (0.6 s) each. Either A's hand-on must carry a re-proof, or the app must say plainly that paying on before the anchor shows the earlier payment to the next payee.

### 7.4 Leaks by refusing to pay (privacy, not money)

The note's finding: most leaks are a wallet refusing for a reason that depends on a secret, seen by an attacker who can ask it to pay. In BHRAM:

| refusal | where | who learns what |
|---|---|---|
| no one or two notes cover the amount, though the balance does ("merge notes first") | `wallet.rs`, `choose`, `spend` | a shop or payee that asks for amounts learns how the balance is split |
| the two notes are in different trees | `spend` | rare, only after 2^28 notes |
| root older than 4,096 pool changes, payment must be made again | `state.rs` | when the wallet last synced |
| tap fast or slow, depending on whether A was prepared for those notes | TAP-PROOF (design) | which notes the wallet holds |
| fee below the minimum | ledger | nothing secret (public fee) |

Remedies: merge notes in the background on a random schedule so that "merge first" is never shown at a payment; make an unprepared tap take the same visible path as a prepared one, or prepare A for every note. None is a fault in money; they belong in the wallet's privacy notes.

### 7.5 Checked, does not apply or already handled

| pitfall in the note | BHRAM |
|---|---|
| Fiat-Shamir attack of KRS (2025/118) on uncommitted intermediate values | our fold circuit is a Plonky3 AIR; every column is committed. Cells nothing reads are listed (fold 6e61330) |
| a proof that is its own descendant can vouch for anything; the descent must end | tree node not built. **Requirement for the node:** every record carries its layer and the range of payments it covers, a child must have a lower layer and lie inside the range, ranges of two children may not overlap |
| a public counter that accepts any larger value lets a sync service mark proofs | same requirement: layer fixed by the rule, not chosen |
| block proofs not rerandomized are recognizable | our records list their payments in public; nothing to hide |
| one rival payment with the same nullifier spoils a whole merge | fold only payments already in a block (today) or already voted (under A) |
| a child's maker can mark its proof through fields the step reads | only matters for hiding records; ours are public |
| repeated system randomness shows repeated requests | pool randomness is hashed with the spending key and the whole payment (PRIVATE-POOL.md, Strength) |
| cached secret lets a copy spend | TAP-PROOF already keys `C` with `ask` (but see 7.1) |
| a malicious miner's block exceeds a relay-only cap | our per-block proof work is a consensus rule |
| refusing bundles with no input fails Tachyon's privacy notions | every pool transaction spends two notes, dummies allowed |
| the payee's check and the folded check disagree, the note is stuck | the two-verifier rule above; the fold circuit must implement the same statement, including the order of refusals in PRIVATE-SPEC 7.4 |
| wallet restored, devices without memory, conditional signatures on a chain prefix | not needed while finality holds (7.2) |

## Reproducing

```
mkdir -p R/src/code/shared R/src/code/sets
cp -r 000012-pq-zcash/code/shared/{recursive-proof,neon} R/src/code/shared/
cp -r 000012-pq-zcash/code/sets/pruned-epoch-nonspend R/src/code/sets/
cd R/src/code/shared/recursive-proof
CARGO_TARGET_DIR=R/target CARGO_PROFILE_RELEASE_DEBUG=0 cargo build --release -j 1 --offline --bin lay --bin timings
xz -dc parts.tar.xz | tar -x -C D; rm -rf D/cube-root D/unique   # for johnson or unique: mv D/VARIANT/p.* D first
R/target/release/lay setting seeded D; R/target/release/lay D      # prints the registry key
R/target/release/timings D store; R/target/release/timings D cold; R/target/release/timings D steps; R/target/release/timings D wide 10 75
```

Build 7 minutes, circuits 1 minute and 0.65 GB per variant. The build of `seeded` is kept in `/home/claude/pqz-run` (0.8 GB); delete it when no longer needed.
