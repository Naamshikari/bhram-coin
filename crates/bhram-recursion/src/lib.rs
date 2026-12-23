//! Merging proofs for the private pool (docs/FOLD-STAGE2.md). Built bottom up; what exists so far:
//!
//! * [`field`]: the word field K = GF(2^64) and the challenge field F = K[y]/(y^3 + y + 1);
//! * [`basis`]: the Cantor basis, the subspace polynomials and the additive FFT that encodes rows;
//! * [`merkle`]: trees over columns with salted leaves;
//! * [`transcript`]: Fiat-Shamir with plain BLAKE3 calls, and grinding;
//! * [`pcs`]: commitment and linear claims by levels of row folds;
//! * [`front`]: product constraints over words;
//! * [`bits`]: bit constraints inside blocks, packed 64 to a word;
//! * [`fast`]: the prover's hardware carry-less multiply.
//!
//! Nothing here is used by the pool yet.
pub mod basis;
pub mod bits;
pub mod block;
pub mod circuit;
pub mod fast;
pub mod field;
pub mod front;
pub mod gadget;
pub mod merkle;
pub mod pcs;
pub mod transcript;
