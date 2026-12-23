/// SplitMix64: small, well known, and the same everywhere.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    /// An independent stream for item `of` of a run.
    pub fn fork(seed: u64, of: u64) -> Self {
        let mut r = Self(seed ^ of.wrapping_mul(0xA24B_AED4_963E_E407));
        r.word();
        r
    }
    pub fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.word() % n.max(1)
    }
    pub fn pick(&mut self, n: usize) -> usize {
        self.below(n as u64) as usize
    }
    /// True in `per_million` of a million cases.
    pub fn chance(&mut self, per_million: u32) -> bool {
        self.below(1_000_000) < u64::from(per_million)
    }
    pub fn bytes(&mut self) -> [u8; 32] {
        let mut b = [0; 32];
        for c in b.chunks_exact_mut(8) {
            c.copy_from_slice(&self.word().to_le_bytes());
        }
        b
    }
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.pick(i + 1));
        }
    }
}
