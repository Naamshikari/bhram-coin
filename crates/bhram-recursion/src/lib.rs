//! Merging proofs for the private pool (docs/FOLD-STAGE2.md, docs/RECURSION-SPEC.md). Built bottom up:
//!
//! * [`field`]: the word field K = GF(2^64) and the challenge field F = K[y]/(y^3 + y + 1);
//! * [`basis`]: the Cantor basis, the subspace polynomials and the additive FFT that encodes rows;
//! * [`transcript`]: Fiat-Shamir with plain BLAKE3 calls, and grinding;
//! * [`bits`], [`block`]: the constraints of one BLAKE3 compression as a block of 256 words;
//! * [`pcs`]: the shape of the table's proof, its error, commitments;
//! * [`verify`]: the verifier, written once for values and for circuits;
//! * [`table`]: the table of all circuits' matrices, on which the verifier's open claims are decided;
//! * [`prover`]: proofs and folds;
//! * [`gadget`]: building circuits, and the verifier as a circuit;
//! * [`payment`]: the leaf, the statement of one private payment (docs/PRIVATE-SPEC.md, section 1a, kind 1);
//! * [`merge`]: merges of two proofs into one, and the last check;
//! * [`fast`]: the prover's hardware carry-less multiply and threads.
//!
//! Nothing here is used by the pool yet.
pub mod basis;
pub mod bits;
pub mod block;
pub mod fast;
pub mod field;
pub mod gadget;
pub mod merge;
pub mod payment;
pub mod pcs;
pub mod prover;
pub mod table;
pub mod transcript;
pub mod verify;
