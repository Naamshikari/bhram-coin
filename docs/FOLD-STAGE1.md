# Stage 1: our payment in the new proof system (22 Dec 2026)

**For the owner's decision. In short:** our private payment, exactly as the pool defines it, was proved in the binary-field BLAKE3 system of note 000012. Proofs merge, and many payments end in one block proof. Everything uses only BLAKE3, and only the oldest proven coding bound. It works, and it is light:

| | today (Plonky3, BLAKE3) | new system, our payment |
|---|---|---|
| making a payment's proof | 1.5 s | **about 0.5 s** |
| memory | 288 MB | **about 550 MB** (all sixteen circuits loaded; one proof alone needs less) |
| proof size | 158 kB | **270 kB** |
| merging two proofs into one | about 125 s and 18 GB (estimate, never built) | **about 0.55 s** |
| block proof for all payments | none | **212 kB**, made in 0.33 s from a merged proof |
| checking a proof | 19 ms, both verifiers | about 20 to 35 ms |
| proven bits per round (counted our way) | 101.8 | 132 (the note's figure) |

Times are processor time on this shared 2-core machine (AVX-512), measured three times each. Wall time was about four times longer because the machine was busy (load 10 to 12).

**What this means.** Folding stops being the bottleneck. A merge takes half a second and half a gigabyte, so any member's computer can do it, and probably a phone. The price is a bigger payment proof: 270 kB instead of 158 kB. That is more data per payment on the network, unless the payee-checks design (BETTER.md A) is adopted, where only the payee gets the big proof.

**What it does not mean.** It is not ready to use. This is a measurement, not a product:
- the prover is a research prototype from note 000012: unreviewed, not constant-time, tuned for AVX-512;
- our statement was written by me in one afternoon and checked against our hash vectors and three wrong inputs only, not against the pool's 67 vectors or its 8,099 damaged proofs;
- that recursion is sound is an assumption, in this system as in every other one;
- there is no second verifier for it yet.

## Decision

**The owner said yes to stage 2 (22 Dec 2026, 20:00):** build it fully, with two separate checkers (verifiers), and every node keeps the raw proofs, so that a fault in the fold cannot make money. Stage 3 (replacing the pool's proof) still waits for the outside review.

## The question that was put

1. **Yes, go to stage 2.** We write our own prover and verifier for this system from a specification, with the same tests the pool has now, a second verifier written independently, and an outside review. Only after that (stage 3) does it replace the pool's proof, as a new pool version. Notes, nullifiers, addresses and money stay as they are. Expect weeks of work, then the review.
2. **No, or not yet.** The pool stays on Plonky3. The fold tree stays at layer 0 (records of payments), because the Plonky3 tree with BLAKE3 is too heavy to build. Validators keep checking every payment's proof themselves, as now.

My advice: yes to stage 2, without any promise of stage 3 until the review. The numbers make it worth it, and every risk above is one that stage 2 exists to remove.

## What exactly was proved

The leaf circuit proves, for two spent notes and two made notes, rules 1 to 5 of PRIVATE-SPEC.md section 1, with the pool's own hashes:
- `owner = BK(K_owner, ask || nk)`, `cm = BK(K_note, owner || v || b)`, `nf = BK(nk, cm || pos || tree || 0^24)`;
- membership at depth 28 under the root with `parent = BK(K_node, l || r)`, unless the note is a dummy, and a dummy is worth 0;
- the made notes `cm' = BK(K_note, owner' || v' || b')`;
- every value below 2^49, the value in and out below 2^52, and `v0 + v1 + value_in = v0' + v1' + value_out` over the integers.

Its public output is one keyed hash of the root, the tree number, the nullifiers, the commitments, value in and out, and the context (the transaction id), as the pool's 102 public values are today. The circuit has 68 BLAKE3 compressions and 4 64-bit adders. Its keyed hashes give the same bytes as `docs/private-vectors/vectors.json` for all three keys. Natively it refuses a made note one unit too large and a wrong sibling in the path.

The rest is the note's own frame, unchanged: masks for zero knowledge in the payment and merge proofs, an accumulator for the deferred matrix claims, and the unique-decoding variant. Its circuit registry is reproduced byte for byte (FOLD-CHOICE.md). The block proof is not masked, as in the note.

## Measured (`docs/research/fold-stage1/bhram_leaf-unique.out`)

| step | processor time, three runs | bytes |
|---|---|---|
| payment proof (leaf) | 0.53, 0.49, 0.50, 0.47, 0.53, 0.42 s | 269,728 |
| merge of two payments | 0.58, 0.55, 0.50 s | 269,728 |
| merge of two merges | 0.55, 0.54, 0.48 s | 269,728 |
| move (one child) | 0.52, 0.52, 0.45 s | 269,728 |
| block proof (seal) | 0.34, 0.33, 0.31 s | 212,096 |
| three checks together | 63 to 110 ms wall | |
| laying out the sixteen circuits, once per start | 21 s wall | |
| peak memory of the whole process | 554 MB | |

The proof size does not grow with merging. The figures are for the unique-decoding variant, the only one whose coding bound (BCIKS20, Theorem 4.1) is both proven and published long enough by our rule. The note sizes it to 2^-132 per round, including 14 to 23 bits of proof of work; we did not recompute that figure. At 100 bits the proofs would be smaller; not tried.

Not measured: a phone, AVX2-only machines (the note gives about twice the time), merges of many children at once (the note: about 25 to 50 ms per payment on its own statement), a whole ledger round trip.

## Stage 2, if yes

1. A specification of the proof system and of our leaf, written so that a second verifier can be built from it alone, as PRIVATE-SPEC.md is now.
2. Our own prover and verifier, in our crates, with no prototype code. The two verifiers (ours, and a second one written from the specification by someone who has not seen the first) must agree on vectors and damaged proofs, including the accumulator check.
3. The same tests the pool has: every constraint broken once, every free cell named, thousands of damaged proofs.
4. The tree node: every record names its layer and the range of payments it covers, so no proof can be its own descendant.
5. The fixed tap commitment (TAP-PROOF.md, corrected 22 Dec) as a second leaf, if the tap design goes ahead.
6. An outside review of the protocol, the coding bound and the circuits. Stage 3 waits for it.

## Running it

`bhram_leaf.rs` goes into `code/shared/recursive-proof/prover/src/bin/` of a copy of the note's code (see FOLD-CHOICE.md, Reproducing). Then `cargo build --release -p prover --bin bhram_leaf` and `bhram_leaf unique`. The build takes 7 minutes and the run under a minute.
