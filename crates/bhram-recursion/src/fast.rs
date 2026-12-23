//! The hardware carry-less multiply, for the prover only (PCLMULQDQ on x86-64, PMULL on AArch64), with
//! detection at run time and the plain multiply as fallback. Verifiers never call this module.
//!
//! On first use the hardware product is compared with the plain one on edge and pseudo-random values; on
//! any difference the plain one is used. A fault here could only make a proof fail, since every product
//! the verifier relies on is recomputed by it with the plain code.
#![allow(unsafe_code)]

use crate::field::{clmul, reduce, K};
use std::sync::OnceLock;

type Clmul = fn(u64, u64) -> (u64, u64);

#[cfg(target_arch = "x86_64")]
fn hardware() -> Option<Clmul> {
    use std::arch::x86_64::{__m128i, _mm_clmulepi64_si128, _mm_cvtsi64_si128, _mm_extract_epi64};
    #[target_feature(enable = "pclmulqdq,sse4.1")]
    unsafe fn mul(a: u64, b: u64) -> (u64, u64) {
        let x: __m128i = _mm_cvtsi64_si128(a as i64);
        let y: __m128i = _mm_cvtsi64_si128(b as i64);
        let p = _mm_clmulepi64_si128::<0>(x, y);
        (_mm_extract_epi64::<0>(p) as u64, _mm_extract_epi64::<1>(p) as u64)
    }
    fn safe(a: u64, b: u64) -> (u64, u64) {
        // SAFETY: chosen only after the features were detected below.
        unsafe { mul(a, b) }
    }
    (std::arch::is_x86_feature_detected!("pclmulqdq") && std::arch::is_x86_feature_detected!("sse4.1"))
        .then_some(safe as Clmul)
}

#[cfg(target_arch = "aarch64")]
fn hardware() -> Option<Clmul> {
    use std::arch::aarch64::vmull_p64;
    #[target_feature(enable = "aes")]
    unsafe fn mul(a: u64, b: u64) -> (u64, u64) {
        let p = vmull_p64(a, b);
        (p as u64, (p >> 64) as u64)
    }
    fn safe(a: u64, b: u64) -> (u64, u64) {
        // SAFETY: chosen only after the feature was detected below.
        unsafe { mul(a, b) }
    }
    std::arch::is_aarch64_feature_detected!("aes").then_some(safe as Clmul)
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn hardware() -> Option<Clmul> {
    None
}

/// Edge and pseudo-random pairs on which the hardware must agree with the plain product.
fn agrees(f: Clmul) -> bool {
    let mut v: Vec<u64> = vec![0, 1, 2, 3, u64::MAX, 1 << 63, (1 << 63) | 1, 0x5555_5555_5555_5555, 0xaaaa_aaaa_aaaa_aaaa];
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..256 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.push(x);
    }
    v.iter().all(|&a| v.iter().all(|&b| f(a, b) == clmul(a, b)))
}

fn chosen() -> Clmul {
    static C: OnceLock<Clmul> = OnceLock::new();
    *C.get_or_init(|| hardware().filter(|&f| agrees(f)).unwrap_or(clmul))
}

/// Whether the hardware multiply is in use.
pub fn is_hardware() -> bool {
    chosen() as usize != clmul as Clmul as usize
}

/// a * b in K, by the fastest product that agreed with the plain one.
#[inline]
pub fn mul(a: K, b: K) -> K {
    let (lo, hi) = chosen()(a.0, b.0);
    K(reduce(lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_product_equals_the_plain_one() {
        if let Some(f) = hardware() {
            assert!(agrees(f), "the hardware carry-less multiply differs from the plain one");
        }
        let mut x = 7u64;
        for _ in 0..10_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let (a, b) = (K(x), K(x.rotate_left(29) ^ 0x1234));
            assert_eq!(mul(a, b), a * b);
        }
        println!("hardware carry-less multiply: {}", is_hardware());
    }
}
