//! Per-peer speed limit. Going over it slows the peer down (QUIC flow
//! control stops it from sending more); it is not treated as an attack.
use tokio::time::{Duration, Instant};

#[derive(Debug)]
pub struct Bucket {
    per_sec: f64,
    burst: f64,
    level: f64,
    at: Instant,
}
impl Bucket {
    pub fn new(per_sec: u32, burst: u32) -> Self {
        Self {
            per_sec: f64::from(per_sec.max(1)),
            burst: f64::from(burst.max(1)),
            level: f64::from(burst.max(1)),
            at: Instant::now(),
        }
    }
    /// Take `n` and return how long to wait first. May go into debt, so
    /// one item larger than the burst is slow rather than stuck.
    pub fn take(&mut self, n: usize) -> Duration {
        let now = Instant::now();
        let gained = now.saturating_duration_since(self.at).as_secs_f64() * self.per_sec;
        self.at = now;
        self.level = (self.level + gained).min(self.burst) - n as f64;
        if self.level >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64((-self.level / self.per_sec).min(60.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn slows_down_after_the_burst_and_recovers() {
        let mut b = Bucket::new(10, 5);
        for _ in 0..5 {
            assert_eq!(b.take(1), Duration::ZERO);
        }
        assert!(b.take(1) >= Duration::from_millis(99));
        tokio::time::advance(Duration::from_secs(10)).await;
        assert_eq!(b.take(5), Duration::ZERO, "never more than the burst");
        assert!(b.take(1) > Duration::ZERO);
        assert!(b.take(usize::MAX) <= Duration::from_secs(60));
    }
}
