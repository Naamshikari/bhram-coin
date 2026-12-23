# Paying in under a second: the proof split in two (design, not built)

Goal set by the owner, 22 Dec 2026: a private payment is final for the payee within one second. Today the whole proof (1.5 s of processor time, docs/PRIVATE-POOL.md) is made at the moment of paying, and it cannot be made earlier, because it includes whom the payment goes to.

This note is a design with measurements. Nothing in the pool changes before the present pool has been reviewed, and this design needs its own review.

## The idea

Most of the work concerns the payer's own notes, and those are known in advance. Only the recipient, the amount and the change are new at the tap.

**A, made ahead, in the background, for each own note (dummies too).** One proof per pair of spent notes, the present circuit with its two output slots replaced:

1. for each spent note: owner from `ask, nk`, commitment, membership under a root `R` (or value 0), nullifier `nf`, value below 2^49 (as today, rules 1 to 4 of PRIVATE-SPEC.md section 1);
2. for each spent note, a *tap commitment* `C_i = BK(K_tap, ask || v_i || r_i)`: BLAKE3 keyed with a fixed public key `K_tap = BLAKE3 derive_key(context = "BHRAM2 bhram-testnet-4 private pool v1 tap", empty input)`, like `K_owner` and `K_note`, with the spending key in the message. 64 bytes of message (32 + 8 + 24), one compression, `r_i` 24 fresh random bytes.

Public: `R, tree, nf_0, nf_1, C_0, C_1`. Nothing about the coming payment. Slots: 2 x 31 for the inputs, plus 2 for the tap commitments, so 64, the same as today. Same size and cost as today's proof: 158 KB, about 1.5 s, made while the wallet is idle.

**B, made at the tap.** It proves:

1. `C_i = BK(K_tap, ask || v_i || r_i)` for both inputs, with the same `ask` (2 compressions);
2. the two output notes `Note(owner', v', b')` (2 compressions);
3. `v_0 + v_1 + value_in = v'_0 + v'_1 + value_out` over the integers (the present balance rows);
4. context: the transaction id, which contains `nf_0, nf_1, C_0, C_1, R` and the outputs, as today.

4 slots, 128 rows. A transaction carries A and B beside its signers. The ledger checks both, and everything else as today.

## (1) Is the cache a bearer secret? No: B proves the spending key

What the wallet keeps for each prepared note is A, `v` and `r`. If `C` were `H(v || s)` with a stored secret `s`, then whoever copies that cache (a backup, cloud sync, swap, a second device that prepared it) could spend without the wallet's key. That would break the pool's rule that only the spending key spends.

So `C` contains `ask` itself, and B recomputes it in the circuit from `ask`. With `v`, `r` and A but without `ask`, nobody can make a B. Why this holds:

- If `BK(K_tap, ask' || v' || r') = BK(K_tap, ask || v || r)` with `(ask', v', r') != (ask, v, r)`, that is a collision of BLAKE3 under one fixed public key: an ordinary collision, the same assumption as the notes and the tree.
- So B shows the same `ask` that A used in the owner hash, and the same `v`.
- The cost is nothing: B needs one compression per input either way.

**Corrected 22 Dec 2026.** An earlier version put `ask` in the key, `C_i = BK(ask, nf_i || v_i || r_i)`. B chooses its own key, and nothing else in B ties it to the owner. Then equal `C` from A and B needs only a *free-start* collision, one where the attacker picks both chaining values. That is a stronger assumption than collision resistance of BLAKE3: a payer could prove `v = 1` in A and `v = 1000` in B with one such collision. Note 000012 makes the same point for trees that put a child in the key (`notes/systems/hash-modes.md`). With a fixed public key every hash of the pool and of the tap uses BLAKE3 the same way. The nullifier left `C` to make room for `ask`; step 6 below says why it is not needed.

The cache is *also* sealed under the wallet lock, as the wallet file is. It tells anyone who reads it which notes are the wallet's and what they are worth, and that is a privacy matter, not a spending one.

Not chosen: sealing alone. It would make the cache exactly as strong as wherever it is stored, and the cache lives in more places than the key (background prover, prepared on a computer for a phone).

Remaining condition: making A also needs `ask`, so the device that prepares in the background holds the key, as any wallet that pays does.

## (2) Sending A ahead (over Tor) so the tap carries only B

This is possible: nodes keep at most one waiting A per `nf`, refuse it if `R` is not current or `nf` is spent, and drop it when `R` leaves the root window. The tap then sends only B (about 125 KB) and names A by `nf_0`.

What an observer gains, which today it does not have:

- **Lifetime of a note.** Today `nf` appears once, at the spend. A waiting A shows `nf` from the moment it is prepared, and every refresh (new `R`) shows the same `nf` again. That shows how long each note was held, and when the wallet was online to refresh it.
- **Timing link between two network paths.** A arrives at time t1 over Tor, and B at t2 from the tap (a shop's point of sale, the payee's phone). t2 - t1 and the refresh pattern belong to one wallet. If A's path and B's path are watched by the same party, they can be joined.
- **Intent.** A waiting A says "this note is likely to be spent soon". With few users that narrows the crowd.

Partial remedies: send A for every note on a random schedule, spent or not, and refresh regularly, so that a waiting A predicts nothing; send B over Tor or stem too.

They do not remove the lifetime leak, which is inherent in showing `nf` early. Hence the advice: keep A local by default (tap = A + B, about 285 KB). Sending ahead is a per-payment option that the app states plainly.

Spam: a waiting A pays no fee. Its cost is bounded by one slot per `nf`, and a note costs at least the minimum fee to create.

## (3) Why A and B together are as sound as the one proof

**Combined statement S.** Given A's public values `(R, tree, nf, C)` and B's `(C, cm', value_in, value_out, context)` with equal `C`, there exist two spent notes and two made notes satisfying rules 1 to 5 of PRIVATE-SPEC.md section 1.

**Claim.** If both proofs verify, then S holds except with probability at most `e_A + e_B + e_coll`. Here `e_A` and `e_B` are the soundness errors of the two STARKs, and `e_coll` is the chance of a BLAKE3 collision under the fixed key `K_tap`.

**Argument.**

1. Both are arguments of knowledge in the random-oracle model (FRI with the same bound as today).
2. Extract `w_A` from A and `w_B` from B.
3. `w_A` gives `ask, nk`, the notes, their paths and positions with rules 2 to 4, and `C_i = BK(K_tap, ask || v_i || r_i)`.
4. `w_B` gives `ask^, v^_i, r^_i` with `C_i = BK(K_tap, ask^ || v^_i || r^_i)`, the outputs (rule 1) and the balance over `v^`.
5. Equal `C_i` with different `(ask, v, r)` is a collision under the fixed key `K_tap`. So `ask^ = ask` and `v^_i = v_i`, and the balance holds for the spent notes' own values: rule 5.
6. A proves `nf_i` and `C_i` together for one note, and both are public values of A. So a `C` cannot be joined to another nullifier without another A for it, and that A must open it to its own note's value. Two A's with equal `C` would need the same `ask`, `v` and `r`: two notes of the same value, each spent by its own nullifier, which is harmless.
7. B's context is the transaction id, which contains A's public values, so neither half can be moved to another transaction.

Zero knowledge: each proof is zero-knowledge on its own, with independent masks. `C` hides `v`: BLAKE3 over the secret `ask` and 24 fresh random bytes `r`, with BLAKE3 treated as a random function as everywhere in the pool.

**Bits by the bound of 2020** (same arithmetic as `proof::security_2020`):

- A, the present parameters at 2^11 rows: 101.8.
- B at 2^7 rows: its domain is 16 times smaller, so the batching and folding terms are about 8 bits stronger, and the query term decides.
- The pair: `-log2(2^-101.8 + 2^-b_B + 2^-128)`. With b_B = 106.1, the pair has 101.7 bits.

## (4) The smallest B, measured

A table of B's size (2^7 rows x 333 columns, degree-3 constraints), with the pool's proof system and BLAKE3, varying only FRI. One thread on the 2.3 GHz shared machine under a load average near 15; processor time.

| rate | queries | grinding (queries/batch/fold) | prove | proof | check | bits by 2020 |
|---|---|---|---|---|---|---|
| 1/32 | 36 | 20/14/8 (today's) | 0.13 to 0.21 s | 125 KB | about 1 to 30 ms | 105.2 |
| **1/32** | **40** | **12/14/8** | **0.08 s** | **135 KB** | 1 to 30 ms | **106.1** |
| 1/32 | 42 | 10/12/6 | 0.08 s | 141 KB | | 107.1 |
| 1/64 | 34 | 12/12/6 | 0.16 s | 125 KB | | 105.8 |
| 1/128 | 29 | 12/12/6 | 0.31 s | 113 KB | | 104.0 |
| 1/256 | 25 | 12/12/6 | 0.64 s | 106 KB | | 102.9 |

At this size the grinding is half the time, so B is fastest with little grinding and four more queries. The smallest proofs need high rates, and they cost time. Peak memory: 161 MB.

The control: the same table at 2^11 rows took 1.67 s, against 1.5 s for the real pool proof, so the stand-in is fair. The real B has the pool's constraint set, not this table's; its cost should be within these figures.

**Proposed B:** rate 1/32, 40 queries, grinding 12/14/8. About 0.08 s on this machine, likely 0.03 to 0.05 s on a recent laptop or phone; 135 KB; 106 bits.

## The second in total, for the payee

| step | time |
|---|---|
| B at the tap | about 0.05 to 0.1 s |
| sending B only (A sent ahead) | 135 KB: 0.1 s at 10 Mbps, 0.5 s at 2 Mbps |
| sending A + B | 285 KB: 0.23 s at 10 Mbps, 1.1 s at 2 Mbps |
| checking A and B at a node | 2 x 1 to 30 ms |
| finality | must itself be sub-second: certificates of > 2/3 outside blocks (the study of `beyond`), not 1 to 2 s blocks |

So one second is reachable on a good connection with fast finality. On a slow uplink, either A goes ahead (with the leaks in (2)) or the second is not met.

## What it costs to build

- A second circuit (B) and a changed first one (tap commitments in place of output notes).
- Spec sections for both, and vectors for both.
- A body with `C_0, C_1`, and both proofs beside the signers.
- verify2 must implement both.
- Fold compresses A and B like any pool proof: two inner verifiers in its circuit.
