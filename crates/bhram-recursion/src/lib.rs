//! Merging proofs for the private pool (docs/FOLD-STAGE2.md). Built bottom up; what exists so far:
//!
//! * [`field`]: the word field K = GF(2^64) and the challenge field F = K[y]/(y^3 + y + 1);
//! * [`basis`]: the Cantor basis, the subspace polynomials and the additive FFT that encodes rows.
//!
//! Nothing here is used by the pool yet.
pub mod basis;
pub mod field;
