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

---

## 2. Self-naming note (`selfname` 63dce5c, docs/SELFNAME.md; crate `bhram-selfname` read as it stood uncommitted on 22 Dec, about 03:20)

### Verdict
The core idea holds: the arming circuit forces all 64 pairs to share one `s` under a real bond, two openings for different challenges give `s` exactly, and one opening is uniform. Two faults let money be stolen, both in the protocol text and in the code; they were reported to the coordinator at once. A third quietly removes the protection for victims of a copy. All three are local repairs.

### Findings

**S1 (D and C, critical). Anyone who sees a claim can take its money.**
The claim is `(N, k_p, n, t, O, payout)` (section 2), and nothing ties `payout` to the payee: `state.rs::claim` never calls `signed_by` and never compares `payout` with `req.payee`.
Run: payee P broadcasts `claim(N, req, O, payout = P)`. Mallory (any node relaying it, or the block producer) sends `claim(N, req, O, payout = Mallory)` with a higher fee. Mallory's lands first: `first = None`, so `pay_ms` is set. P's claim fails with "this payment was claimed already" because `c` is equal. After `settle_ms`, `tick` pays Mallory `v`. A second payee of a copy loses its harmed share the same way. The same works for a radio eavesdropper at the tap, or for a second "payee" who replays P's request.
Smallest fix: the claim transaction is signed by the key committed in `req.payee`, and the money goes to `req.payee` (or the signature covers `payout`). That is one `h.signed_by(&req.payee)` in `claim` and one line in section 2. Built work changed: none committed.

**S2 (D and C, critical once wired). The refund commitment is not proven, so it can mint money in the private pool.**
`NoteRecord.refund` is a pool commitment chosen by the payer, and `Host::to_pool` is specified as "back into the private pool as the note `commitment`". Neither the arming circuit nor `arm` checks that it commits to `record.value`; it is only absorbed through the context.
Run: arm a 1 BHRAM note whose `refund` is H_note(own owner, 1,000,000 BHRAM, r). Never open it. After `deadline`, the refund lands in the pool tree and 1 BHRAM is added to the pool's bucket. Spend that note in a pool transfer (the pool circuit balances 1,000,000 in against 1,000,000 out), then unshield in steps until the pool's bucket, which is everyone else's money, is empty. The turnstile stops only at zero. The doc's own version ("back to an address given at arming") avoids this, but it names the payer on chain, which breaks game 3.
Smallest fix: compute `refund = H_note(owner_r || v || blinding_r)` in the arming circuit with `v` public, which is one more compression (214 used slots become 215, still 256), and add `value` and `refund` to `Statement`. The alternative is to refund only through a pool transaction that proves its value. Changes: `circuit.rs`, `trace.rs`, `Statement`, `arm`; nothing in bhram-private.

**S3 (D, high). After a copy is proven, anyone can forge claims and take the victims' share.**
Once `s` is public and one opening of a note is on chain (every first claim is), anyone can compute `x[i, 1 - c_i] = x[i, c_i] ± s` and open that note for any new challenge. `claim` then adds `(payout, value)` to `harmed` for each forged claim, up to `MAX_CLAIMS` (1024) per note.
Run (code parameters, plain tier): bond 750, penalty 600, harmed pool 150. Take one real victim and an outsider who sends 1,023 forged claims, costing about 1,023 times the minimum fee. Each claimant gets 150/1024 BHRAM, so the outsider takes 99.9% of the 150. Section 8 names only "the cheat claiming his own bond back", but anyone can do it. OFFLINE.md's promise that harmed receivers are paid first therefore does not hold here.
Smallest fix: (a) at arming, also commit in the record to a per-note signing key (ML-DSA-44, 1.3 KB) that is independent of `s`. The payer signs `(N, c, req)` at the tap (2.4 KB), and a claim without that signature is refused, so outsiders can forge nothing. (b) Pay claims made before the flag in full, up to their value, before later claims share the rest. The cheat can still dilute; say so. Changes: sections 2 and 8, `NoteRecord`, `Opening`, `claim`.

**S4 (D, medium, feasibility). The arming proof is probably too large for a phone, and the design requires arming on the paying phone.**
The trace is 8,192 rows x 377 columns, 4.5 times the pool's 2,048 x 333. The main low-degree extension alone is 16,384 x 64 x 377 x 4 bytes, about 1.6 GB. Scaled from the pool's measured 559 MB, the whole prover needs about 2.5 GB. Section 6 keeps `x` on the device that pays, so arming cannot move to a computer. Knobs: at most 35 pairs gives 128 slots and half the memory, with an escape chance of 2^-35 per pair of payees (the cheat cannot steer `c`); rate 1/32 halves it again for a larger proof. Measure first (section 10).

**S5 (C, medium). Every unbond or slash clears the list of accepted bond roots.**
`remove_from_tree` calls `new_root(tier, true)`, so every arming proof being made against an older root fails. With many users this happens often, and anyone holding bonds can do it on purpose. A slash needs no reset at all: the flagged `s` is known and its tags are refused.
Smallest fix: let roots expire by time, not by removal, and on unbond set `leaving_ms = now + root lifetime + drain_ms`, so a bond stays locked as long as any root that contains it can arm.

**S6 (D, medium, framing on plain devices).** Section 6 admits that restoring an older copy of the same storage frames an honest payer. On computers in the plain tier this is common, not exotic: system restore, VM snapshots, and folder sync (two machines with one app folder) all do it, and a key that "cannot leave the device" is weak on a computer without a TPM or Secure Enclave. One such restore and a re-tap costs an honest user 750 BHRAM and a permanent flag. Fix: offer the self-naming note only with a hardware-bound key and counter (chip phones, TPM 2.0, Secure Enclave), and keep the linkable bonded note for the rest.

**S7 (C, low).** `tick` walks every note and every bond in every block, although the ledger asks for bounded `on_block` work. A tier's tree is full after 2^20 deposits ever, because freed positions are not reused; after that, waiting bonds are retried every block and never enter. Fix: queues by due time, and reuse of freed positions. Also, the doc says a 30-minute plain window and a 500 bond, while the code uses a 10-minute window, three live windows and a 750 bond. Section 7's metadata argument depends on the window.

### Worth keeping once repaired? Yes, as the private option for devices with a hardware key
It is the only design in the project where an offline payment does not reveal the payer, and S1-S3 and S5 are small, local repairs. The principle (a second spend reveals the spender) is Chaum-Fiat-Naor 1988, which the doc already cites in section 9. What is new is the form without an issuer, using only hashes, so claims of a first must stay out.

**Simplest sound version:** the protocol as written, plus a signed claim paid to `req.payee` (S1), a refund commitment computed in the circuit with public value (S2), a per-note tap signature key with pre-flag claims paid first (S3), and roots that expire by time with unbond waiting for them (S5). Offer it only on devices with a hardware-bound key (S6); elsewhere the linkable bonded note stays. Build it only if the arming proof fits a phone (S4); otherwise build section 9's split variant, to which every one of these fixes applies unchanged.

### Checked and sound (do not repeat)
- **Arming circuit links.** `x1 = x0 + s` per 16-bit limb, through a boolean carry at the end of LEAF(i,0). `s` is one constant column, pinned to BOND's message (`s || 0`, range checked) and reused by TAG. Leaf words `i` and `b` and the zero tail are pinned. CHAIN(0) is keyed by the start key, CHAIN(i) by the previous digest (NK), and the last digest equals `R`. The bond path ends at the public root, and TAG carries the public window with `j < 2`. Padding slots feed nothing, and nothing runs through the last row. The BLAKE3 core is bhram-private's, checked in section 1.
- **Extraction.** The first differing bit gives `s = x[i,1] - x[i,0]` mod 2^16 per limb, with no field wrap. A cheat cannot steer `c`, because it is a hash of the payee's request.
- **One hop and framing by payees.** A payee knows one `x` per pair, so it can neither reopen nor frame. Under the journal rule, an honest payer opens one `c` per note.
- **Game 3, cryptographic part.** Every revealed `x[i, c_i]` is uniform, two notes of one bond share nothing visible, and tags are a PRF of `s`.
- **Timing of money.** `drain_ms` (window + life + grace + settle) covers every claim on notes armed before an unbond. A slashed bond cannot be withdrawn, and flagged tags are refused in later windows.

### Not judged here
- Arming funding and fee from the pool are not wired. It must be one atomic transaction, or the arming fee names the payer.
- Chip attestation and the monotonic counter that would close the rollback hole: a mobile-platform security specialist.
