# Compressed pool proofs

A record is one proof that a list of pool payments each had a valid proof (`crates/bhram-fold`, `epoch.rs`). Records of records make a tree, so that one proof stands for an epoch. State on 22 Dec 2026:

| part | state |
|---|---|
| record of one or more payments (layer 0) | built, tested |
| check of a compressed proof as a circuit (`recursive.rs`) | built; accepts real proofs, refuses 120 damaged ones and proofs of false tables, as the native check does; a proof made of it verifies |
| tree node: public values, keys of both kinds of child | not built; waits for the hash below |

## Settings

Rate 1/4, 96 queries, work 20/12/24 bits. By the bound of 2020: 104.6 bits for a record of one payment (batching 107.9, folding 107.1, queries 106.8); up to the Johnson bound of 2026: 119.5; by unique decoding alone: 89.1.

## Which hash the tree's layers use: open, the owner decides

The pool itself (notes, nullifiers, every payment's own proof) stays BLAKE3 in every case. Hashes and rows are counted from the written circuit (`examples/tree_rows.rs`, at least 100 bits by the bound of 2020). Memory and time are scaled by committed cells from the measured record; they are not measurements of a node.

| node at rate 1/4 | hashes | rows of the hash table | memory | processor time (Ryzen 5 4600H) |
|---|---|---|---|---|
| BLAKE3, two children | 41,566 | 1,330,112 (2^21) | about 18 GB | about 125 s |
| BLAKE3, one child (a chain, not a tree; new payments come on top) | 19,237 | 615,584 (2^20) | about 9 GB | about 63 s |
| Poseidon2, two children | 45,652 | 45,652 (2^16) | about 1.6 GB | about 11 s |
| Poseidon2, one child | 21,476 | 21,476 (2^15) | about 0.8 GB | about 5 s |

No other rate from 1/2 to 1/256 or arity 4, 8 or 16 makes the BLAKE3 node smaller. The Poseidon2 rows keep the other five tables as BLAKE3 needs them. That table is not built in our circuit.

Measured: record of one payment 1.2 GB, 5.3 s here and 8.3 s on the Ryzen, 541,970 bytes; the same with Poseidon2 outside 1.2 GB, 8.4 s here, 540,786 bytes, so layer 0 gains nothing. Proof that a small compressed proof (5 queries, not secure) was checked, at full outer settings: 616 MB, 495,178 bytes. The scaling above predicts 0.6 GB for it.

If the tree's hash is broken, someone can forge a record, not money: each payment's own BLAKE3 proof was checked by the validators when its block was made. A forged record can mislead a node that joins later and no longer finds the raw proofs, about payments that a dishonest two thirds would have to have accepted. Attacks on the Poseidon family improved during 2026 (docs/PRIVATE-POOL.md, "Which hash inside the circuit").
