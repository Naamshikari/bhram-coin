//! SplitMix64. For experiments only.

#[derive(Debug, Clone)]
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// 0 up to but not including 1.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f64) as usize).min(n.saturating_sub(1))
    }
    pub fn between(&mut self, a: f64, b: f64) -> f64 {
        a + self.unit() * (b - a)
    }
    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }
    /// Index drawn by weight; `None` if all weights are zero.
    pub fn pick(&mut self, w: &[f64]) -> Option<usize> {
        let sum: f64 = w.iter().sum();
        if sum <= 0.0 {
            return None;
        }
        let mut x = self.unit() * sum;
        for (i, v) in w.iter().enumerate() {
            if x < *v {
                return Some(i);
            }
            x -= v;
        }
        w.iter().rposition(|v| *v > 0.0)
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}
