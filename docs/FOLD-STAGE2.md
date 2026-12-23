# Stage 2: our own merging proofs (started 22 Dec 2026)

The owner said yes on 22 Dec, 20:00: build it fully, with two separate verifiers, and every node keeps the raw payment proofs, so that a fault in merging cannot make money. The crate is `crates/bhram-recursion`. It is our own implementation of the protocol of note 000012 (see its NOTICE), not that note's code. Nothing in the pool uses it yet; replacing the pool's proof (stage 3) waits for an outside review.

## Rules it is built to

1. **Raw proofs stay the money rule.** A payment is accepted only when both of today's pool verifiers accept its raw proof. Every node keeps the raw proofs until the epoch's final merged proof has passed both merge verifiers. A merged proof never replaces a check of money; it lets a node that joins later trust a range of payments it can no longer fetch.
2. **Two merge verifiers.** Ours (`bhram-recursion`), and a second one written by another engineer from `docs/RECURSION-SPEC.md` alone. They must agree on every vector and every damaged proof, including the check of the accumulator.
3. **One statement.** The leaf proves PRIVATE-SPEC.md section 1a, kind 1, byte for byte, the same text the payee's check in slips uses.
4. **The tree cannot loop.** Every record names its layer and the range of payments it covers; a child has a lower layer and lies inside the range, and two children's ranges do not overlap.

## Soundness bits, computed by us

`crates/bhram-recursion/tools/bits.py` (output in `bits.out`) recomputes the error of every round from the shapes' parameters. It uses only the unique-decoding bound: Theorem 4.1 of Ben-Sasson, Carmon, Ishai, Kopparty and Saraf (ePrint 2020/654), which says that at most n challenges of a fold are bad when the agreement is above half the distance, multiplied by the number of rows folded (we keep that factor; dropping it, as Jo 2026/891 allows, changes nothing at these sizes).

| shape | weakest round | all rounds of one proof together |
|---|---|---|
| Pool (payment and merge proofs) | 132.10 | **130.75** |
| Seal (block proof) | 132.19 | 130.78 |
| Big (many children) | 132.43 | 131.10 |
| Mid | 132.44 | 131.18 |

The weakest round is always a spot-check test, e.g. Pool's second level: 122 queries, each at most (a-1)/n = 0.526 likely to pass a cheater, plus 19 bits of proof of work. The note's own figure for the same shapes is 132.1 and 130.7; ours agrees.

These numbers count bits per round, the usual measure (round-by-round soundness). "All rounds together" is the sum of all round errors, the bound for a prover that is not adaptive across rounds.

## Every assumption

1. **BLAKE3 is a random oracle** for the transcript (Fiat-Shamir) and **collision resistant** for the trees. With keyed calls under public keys, as the note's format uses, this is the note's own stronger assumption (hash-modes.md); we will use plain or fixed-key calls wherever the format allows and say where it does not.
2. **Extraction through the recursion**, at any depth, is assumed. No proof exists in any system (Barbara, Chiesa, Guan 2024/728). This is why rule 1 keeps the raw proofs.
3. **The circuits express the verifier and the fold correctly.** Tested (every constraint broken, damaged proofs), not proved. The note proves it for its own circuits in Lean; ours are new.
4. **No Fiat-Shamir attack of the Khovratovich-Rothblum-Soukhanov kind (2025/118).** Our steps commit to every wire; the inner proofs of the note's history are not used.
5. **The accumulator's fold:** at most 191 bad challenges of 2^192 per round (Theorem 2 of the format page), not counted in the table because it is far stronger.
6. **The front's rounds** before the folds have degree below 2^13 + 2^(3(b-5)) over 2^192; far above 150 bits; not counted.
7. **Grinding** counts as bits only against a prover whose hash rate is bounded; the 14 to 23 bits of each test are included above.
8. **Classical attackers.** No quantum bound for the whole is known.
9. **Zero knowledge** of payment and merge proofs: by masks and salted leaves (the note's Result 2, for any hash), given true randomness. The trapdoor constant for simulation must be drawn, not derived; we will draw it publicly and publish how.

## Where the factor to the note's prototype comes from (23 Dec)

Stage 1 measured the note's own code at unique decoding: 270 kB and about 0.5 s per merge on one core. Our first design counted at 409 kB and 5 to 15 s (`tools/size.py`). The causes, from the note's code (`circuits-unique.out`: room for 12,831 calls, a merge uses 12,719, so about 6,400 per child) and its format page:

| cause | ours, first design | the note | effect |
|---|---|---|---|
| queries | anywhere in the code, full Merkle path in the circuit (D = 21 compressions) | one per stratum of 2^d points; the path inside the stratum (d = 11, 9, 5) plus one tree over the strata | about 30% of all compressions |
| left/right in a Merkle path | glue products (4 per node) | a control bit inside the block selects the order | about 30,000 glue words per child |
| opened columns | copied into glue words | they are the message words of the leaf's hash blocks | about 23,000 words per child |
| glue | one word per product | also sums of eight products in one constraint | dot products 8 times cheaper |
| levels | 3 to 4, folding 6, 5, 5 | 3, folding 6, 4, 3 | about 15% of compressions, and smaller columns |
| glue words | a separate region, which made the table 2^24 | inside the 2^14 blocks | table 4 times larger, so encoding 4 to 7 times more work |
| codes | lengths a power of two (rate 1/8) | t 2^d points, any t | about 1.4 times more encoding |
| prover | carry-less multiply per element, one thread | AVX-512 with GFNI tables for the univariate skip and the FFT | several times per operation |

So the factor is in our design, not in the bound.

**New count (`tools/size2.py`, output `size2.out`).** With strata, control-bit swaps, columns in the leaf blocks, sums of eight products, folds 6, 4, 3, and the table's last part (one sixteenth or less) holding the glue words, while the hash region is the rest (a product-form indicator, so the bit lane's weights stay terms), a merge of two closes at:
- **2^22 words** (2^14 blocks), 13,348 compressions in all (6,562 per child), about 140,000 glue words;
- rate 1/8, grinding 22 bits, 3 levels of 128 strata (2^12, 2^7, 2^3 points each), at least 128.3 bits per round by unique decoding;
- **merged proof about 276 kB**; 35 million encoded field elements for the prover.

Time estimate, not measured: encoding about 0.7 billion carry-less products and the univariate skip over 2^22 constraint words. That makes about 1.5 s on one core with the hardware multiply, and about 0.5 s on four. Getting there needs the univariate skip by byte tables (as now) spread over threads; if it is still over 1 s, the next step is the note's approach to that round.

Johnson sizing (BCGM 2025) would cut the queries about 2.5 times. It is noted here only, not built, because the rule is unique decoding.

## State

| part | state |
|---|---|
| fields K, F; Cantor basis; additive FFT | written with tests (9867cda), not compiled yet (PC job 121-recursion) |
| Reed-Solomon encoding, Merkle trees, transcript | next |
| constraint system (blocks of one compression, glue) | |
| prover and verifier of one proof, unique-decoding shapes | |
| leaf: the pool statement | |
| merge, many-child merge, block proof, accumulator | |
| RECURSION-SPEC.md and vectors for the second verifier | |
| node side: records, ranges, resume after a stop, memory bound | |
