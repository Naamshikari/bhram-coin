# Design check 1: private pool, self-naming note, consensus, island note

Reviewer: `designcheck` (wrote none of the reviewed code). Started 22 Dec 2026.
Method: state the property, try to break it, count a finding only with a concrete run of steps or a test. Design faults (D) and code faults (C) are kept apart. Ranked by damage within each part. "Sound" lists what was checked and held, so nobody repeats it.

Reviewed commits: `private` a1ccbc8 (circuit and trace unchanged since 867be6f), Plonky3 0.8.0 sources in the cargo registry.

---

## 1. Private pool (`private`, docs/PRIVATE-POOL.md, crates/bhram-private)

### Verdict
No way found to create money, spend a note twice, spend someone else's note, or learn who paid. Every constraint group was checked against the statement by hand (below). The weak points are margins and hardening, not breaks.

### Findings

**P1 (D, medium, margin). The 103 bits rest on 2025-2026 papers; under the 2020 bound the same parameters give roughly 89.**
The calculator's list-decoding figure uses ePrint 2026/2056. My estimate with the BCIKS20 Johnson-regime bound (the long-reviewed one), rate 1/64, |EF| = 2^154.6, LDE 2^18, best slack m = 3: one proximity-gap error is (3.5^7 / 3 rho^1.5) * n^2 / |EF| = 2^-98.5; Plonky3 batches about 690 opened columns (333 at two points, 4 quotient chunks of 5, the random codewords) with powers of one challenge, which multiplies it to about 2^-89. The query term at that slack is 28 * 2.78 + 20 = 98 bits. So the weak term is batching, not queries. The doc says "below 100" for this case, so the text is honest; the margin is thin. The 47-bit unique-decoding figure is a proof-technique floor, not an attack.
Smallest fix: `batch_proof_of_work_bits` 12 (it is 0 now; 2^12 hashes for the prover), `commit_proof_of_work_bits` 4, 30 queries; then put the 2020-bound figure from the calculator, not mine, in the doc. Changes: three constants in `proof.rs`, proof about +5%; no circuit change, no change to built work outside the pool. Who can judge the 2026 bound: a Reed-Solomon proximity-gaps specialist.

**P2 (C, low, privacy under bad entropy). A shield's randomness is hedged with a public value.**
`wallet::shield` seeds its rng with `tagged_hash("pool-rng", entropy, to.owner)`; `to.owner` is in the receiver's public address. If the caller's 32 bytes are weak or repeated, anyone can recompute the blinding for each candidate address and test it against the published commitment, which reveals who received a shield (the one hidden field of a shield). `spend` hedges with the spend key and has no such problem.
Smallest fix: hedge with a secret of the depositor (for example a key from the depositor's words), or say in the doc that a shield's receiver privacy rests on the caller's entropy alone. Changes: `wallet.rs::shield` signature.

**P3 (C, low, test gap). The cell-by-cell test cannot see cells that are free as a whole column inside a slot.**
`tests/circuit.rs::free` lists A/C on rows 0-1, CARRY on rows 0-2 and 31, DIR off NODE row 0. Three more groups are free when changed together over a slot, which a one-cell change never does: NK in slot 0 (input 0's OWNER), POS in every non-NODE slot, REAL in the two output slots. I checked each: none feeds a constraint, so nothing is unsound. The doc's "everything else is pinned" is stronger than the test shows.
Smallest fix: one test that changes each of these column runs as a block and expects no failure, plus one sentence in the doc. No code change.

**P4 (C, low, already being fixed). Extra Merkle roots in a commitment were accepted.**
Plonky3 0.8 reads only the first root of a cap. Before a1ccbc8 the same payment could be re-encoded with extra roots and a new transaction id (nullifiers still stop the second copy). a1ccbc8 refuses it (`a_commitment_has_one_root`). Remaining: the second verifier (checklist 16) must refuse the same shapes, or the two disagree on such proofs.

### Checked and sound (do not repeat)
- **BLAKE3 in the circuit.** Start state (key words, IV, counter 0, length 64, flags 27) pinned on row 2 of all 64 slots, each slot has exactly one key selector. Lane bookkeeping of column and diagonal half-rounds matches the reference G (diagonals (0,5,10,15), (1,6,11,12), (2,7,8,13), (3,4,9,14)). Message schedule: words packed from booleans on rows 0-1, kept, permuted after each round with PERM; round k uses perm^k. Rotations (16,12), (8,7). Output words v[j] ^ v[j+8] on row 31.
- **Additions.** a' = a+b+m: limbs 16-bit on both sides, carry 0..2, sums below 3*2^16, so exact over the integers. c' = c+d': `low` in {0, 2^16} and `all` in {0, 2^32}; since `all` is a multiple of 2^16 in (-2^32, 2^33) and p is odd, no wrap can imitate either value (checked the residue argument). Each half-round fixes the next state uniquely.
- **Links.** OWNER digest -> NOTE words 0-7; OWNER words 8-15 -> NK, kept to NULL's key; NOTE digest -> NULL words 0-7 and NODE 0 side; each NODE digest -> next level on the side of the next DIR; root check gated by REAL; nullifier and output commitment digests equal to the public limbs.
- **Position.** Top 4 bits zero, POS walks down by 2^k * dir_k and ends at 0, so the hashed position equals the path bits exactly (both below 2^28 < p). Tree number and the zero tail of the nullifier block pinned.
- **Values and balance.** Bits 49-63 zero for inputs and outputs; limbs 25 + 24 bits; running sums with Sign +1/-1; a dummy (REAL = 0) must have value 0 and REAL is one run per input from its NOTE row to its TreeEnd. Balance: |total_lo| < 3*2^25, carry -2..2, both equations exact over the integers. No wrap-around through the last row: every two-row constraint is off on row 2047.
- **Nullifiers.** One per leaf: nk is fixed by owner = H(sk || nk); position by the path; tree by the public value checked against `knows_root(tree, root)`. Two copies of one commitment (a sender can make them) are two notes with two nullifiers, both paid for. A viewing-key holder cannot burn a note: a dummy has value 0, so its commitment cannot equal a real note's. Same nullifier twice in one transaction refused by `parse` and `apply`; across a block, `apply` re-reads the store.
- **Spend authority.** Spending needs sk with H(sk || nk) = owner; the viewing key and the payer lack sk.
- **Dummies.** Random keys, random position, value 0; indistinguishable from outside except by the facts the doc already lists (root, tree number, shields always use tree 0's empty root).
- **Ledger turnstile.** `module_tx`: inputs + release = outputs + fee + deposit, release <= bucket, then the pool's own `balance_after`; the two counts are compared every epoch. Shield, transfer and unshield balances checked by hand.
- **Transcript binding.** Plonky3 0.8 absorbs all 102 public values, the context included, before `alpha` (`transcript.rs::constraint_phase`). Context covers chain, kind, inputs, outputs, fee, `valid_until` and the sealed notes. Domain tag `pool-proof-v1`.
- **Plonky3 use.** Periodic selectors are evaluated as `col[i % period]` on the trace subgroup, counted as degree 1, and the base domain is 2^11 with `degree_bits` pinned to 12. A hostile proof that panics inside the transcript cannot abort the node: the challenger's drop checks skip when already unwinding.
- **Masks.** Seed = keyed BLAKE3(entropy, whole trace, context); guessing the witness needs the spend key.

### Not judged here
- The ePrint 2026/2056 Johnson bound and Plonky3's hiding FRI (ePrint 2024/1037) as implemented: a STARK soundness specialist.
- Constant-time behaviour and memory wiping of the prover (documented as absent).
