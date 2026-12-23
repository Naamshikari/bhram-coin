//! The prover's speed: the hardware carry-less multiply (PCLMULQDQ on x86-64, PMULL on AArch64), with
//! detection at run time and the plain multiply as fallback, and a helper for threads. Verifiers never call
//! this module.
//!
//! A hot loop is a [`Kernel`], generic over the multiply; [`with`] runs it compiled for the hardware one.
//! On first use the hardware product is compared with the plain one on edge and pseudo-random values; on
//! any difference the plain one is used. A fault here could only make a proof fail, since every product
//! the verifier relies on is recomputed by it with the plain code.
#![allow(unsafe_code)]

use crate::field::{clmul, reduce, F, K};
use std::sync::{Mutex, OnceLock};

/// Three unreduced coordinates of F: a sum of products, reduced once at the end.
#[derive(Clone, Copy, Default)]
pub struct Wide([(u64, u64); 3]);

#[inline(always)]
fn x2(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    (a.0 ^ b.0, a.1 ^ b.1)
}

impl Wide {
    #[inline(always)]
    pub fn add(&mut self, o: Wide) {
        for i in 0..3 {
            self.0[i] = x2(self.0[i], o.0[i]);
        }
    }
    #[inline(always)]
    pub fn get(self) -> F {
        F(self.0.map(|(l, h)| K(reduce(l, h))))
    }
}

/// Products with one choice of carry-less multiply.
pub trait Arith: Copy + Send + Sync {
    fn cl(self, a: u64, b: u64) -> (u64, u64);
    #[inline(always)]
    fn k(self, a: K, b: K) -> K {
        let (l, h) = self.cl(a.0, b.0);
        K(reduce(l, h))
    }
    #[inline(always)]
    fn wide(self, a: F, b: F) -> Wide {
        let (a, b) = (a.0.map(|x| x.0), b.0.map(|x| x.0));
        let p = [self.cl(a[0], b[0]), self.cl(a[1], b[1]), self.cl(a[2], b[2])];
        let q01 = self.cl(a[0] ^ a[1], b[0] ^ b[1]);
        let q02 = self.cl(a[0] ^ a[2], b[0] ^ b[2]);
        let q12 = self.cl(a[1] ^ a[2], b[1] ^ b[2]);
        // c1 = q01 + p0 + p1, c2 = q02 + p0 + p1 + p2, c3 = q12 + p1 + p2, c4 = p2; y^3 = y + 1
        let p12 = x2(p[1], p[2]);
        let c3 = x2(q12, p12);
        Wide([x2(p[0], c3), x2(x2(x2(q01, x2(p[0], p[1])), c3), p[2]), x2(q02, x2(p[0], p[1]))])
    }
    #[inline(always)]
    fn wide_k(self, a: F, b: K) -> Wide {
        Wide(a.0.map(|x| self.cl(x.0, b.0)))
    }
    #[inline(always)]
    fn f(self, a: F, b: F) -> F {
        self.wide(a, b).get()
    }
    #[inline(always)]
    fn fk(self, a: F, b: K) -> F {
        self.wide_k(a, b).get()
    }
}

#[derive(Clone, Copy)]
pub struct Plain;
impl Arith for Plain {
    #[inline(always)]
    fn cl(self, a: u64, b: u64) -> (u64, u64) {
        clmul(a, b)
    }
}

/// The hardware multiply. A value exists only after the features were detected.
#[derive(Clone, Copy)]
pub struct Hard(());

#[cfg(target_arch = "x86_64")]
impl Arith for Hard {
    #[inline(always)]
    fn cl(self, a: u64, b: u64) -> (u64, u64) {
        use std::arch::x86_64::{_mm_clmulepi64_si128, _mm_cvtsi128_si64, _mm_cvtsi64_si128, _mm_unpackhi_epi64};
        // SAFETY: a `Hard` is made only by `detect`, after the features were found.
        unsafe {
            let p = _mm_clmulepi64_si128::<0>(_mm_cvtsi64_si128(a as i64), _mm_cvtsi64_si128(b as i64));
            (_mm_cvtsi128_si64(p) as u64, _mm_cvtsi128_si64(_mm_unpackhi_epi64(p, p)) as u64)
        }
    }
}
#[cfg(target_arch = "aarch64")]
impl Arith for Hard {
    #[inline(always)]
    fn cl(self, a: u64, b: u64) -> (u64, u64) {
        // SAFETY: a `Hard` is made only by `detect`, after the feature was found.
        let p = unsafe { std::arch::aarch64::vmull_p64(a, b) };
        (p as u64, (p >> 64) as u64)
    }
}
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
impl Arith for Hard {
    fn cl(self, a: u64, b: u64) -> (u64, u64) {
        clmul(a, b)
    }
}

fn detect() -> Option<Hard> {
    #[cfg(target_arch = "x86_64")]
    let there = std::arch::is_x86_feature_detected!("pclmulqdq")
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("bmi2");
    #[cfg(target_arch = "aarch64")]
    let there = std::arch::is_aarch64_feature_detected!("aes");
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let there = false;
    there.then_some(Hard(()))
}

/// A loop over field elements; `run` should be `#[inline(always)]`.
pub trait Kernel {
    type Out;
    fn run<A: Arith>(self, a: A) -> Self::Out;
}

#[cfg_attr(target_arch = "x86_64", target_feature(enable = "pclmulqdq,avx2,bmi2"))]
#[cfg_attr(target_arch = "aarch64", target_feature(enable = "aes"))]
unsafe fn hard<T: Kernel>(k: T, h: Hard) -> T::Out {
    k.run(h)
}

fn chosen() -> Option<Hard> {
    static C: OnceLock<Option<Hard>> = OnceLock::new();
    *C.get_or_init(|| detect().filter(|&h| agrees(h)))
}

/// Runs a kernel with the fastest multiply that agreed with the plain one.
pub fn with<T: Kernel>(k: T) -> T::Out {
    match chosen() {
        // SAFETY: `h` exists only if the features were detected.
        Some(h) => unsafe { hard(k, h) },
        None => k.run(Plain),
    }
}

/// Edge and pseudo-random pairs on which the hardware must agree with the plain product.
struct Agrees;
impl Kernel for Agrees {
    type Out = bool;
    #[inline(always)]
    fn run<A: Arith>(self, h: A) -> bool {
        let mut v: Vec<u64> = vec![0, 1, 2, 3, u64::MAX, 1 << 63, (1 << 63) | 1, 0x5555_5555_5555_5555, 0xaaaa_aaaa_aaaa_aaaa];
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..64 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            v.push(x);
        }
        v.iter().all(|&a| v.iter().all(|&b| h.cl(a, b) == clmul(a, b)))
    }
}
fn agrees(h: Hard) -> bool {
    // SAFETY: as in `with`.
    unsafe { hard(Agrees, h) }
}

/// Whether the hardware multiply is in use.
pub fn is_hardware() -> bool {
    chosen().is_some()
}

/// Threads that [`par`] uses.
pub fn threads() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let n = std::env::var("BHRAM_PROVER_THREADS").ok().and_then(|s| s.parse().ok());
        n.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get())).clamp(1, 64)
    })
}

/// f of every item, on several threads, results in the order of the items.
pub fn par<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let n = threads().min(items.len());
    if n <= 1 {
        return items.into_iter().map(f).collect();
    }
    let mut out: Vec<Option<R>> = items.iter().map(|_| None).collect();
    {
        let queue = Mutex::new(items.into_iter().zip(out.iter_mut()));
        std::thread::scope(|s| {
            for _ in 0..n {
                s.spawn(|| loop {
                    let next = queue.lock().unwrap().next();
                    let Some((x, slot)) = next else { break };
                    *slot = Some(f(x));
                });
            }
        });
    }
    out.into_iter().map(|x| x.expect("every item was done")).collect()
}

/// 0..n in pieces of at most `piece`.
pub fn pieces(n: usize, piece: usize) -> Vec<std::ops::Range<usize>> {
    (0..n.div_ceil(piece)).map(|i| i * piece..((i + 1) * piece).min(n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Products(Vec<u64>);
    impl Kernel for Products {
        type Out = bool;
        #[inline(always)]
        fn run<A: Arith>(self, a: A) -> bool {
            self.0.windows(6).all(|w| {
                let (x, y) = (F([K(w[0]), K(w[1]), K(w[2])]), F([K(w[3]), K(w[4]), K(w[5])]));
                let mut s = a.wide(x, y);
                s.add(a.wide_k(y, K(w[0])));
                a.k(K(w[0]), K(w[1])) == K(w[0]) * K(w[1]) && a.f(x, y) == x * y && a.fk(x, K(w[4])) == x.scale(K(w[4])) && s.get() == x * y + y.scale(K(w[0]))
            })
        }
    }

    #[test]
    fn the_fast_products_equal_the_plain_ones() {
        if let Some(h) = detect() {
            assert!(agrees(h), "the hardware carry-less multiply differs from the plain one");
        }
        let mut x = 7u64;
        let v: Vec<u64> = (0..3000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x
            })
            .collect();
        assert!(Products(v.clone()).run(Plain));
        assert!(with(Products(v)));
        println!("hardware carry-less multiply: {}", is_hardware());
        assert_eq!(par((0..1000).collect(), |i: u64| i * i), (0..1000).map(|i| i * i).collect::<Vec<_>>());
    }
}
